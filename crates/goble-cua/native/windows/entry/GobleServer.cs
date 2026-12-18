// Direct JSONL transport for Goble's helper protocol. Keeps the shared Goble
// method/params/result contract while reusing the renamed DSH Windows helper
// engine and adding background-first input and held-input release.
using System.Globalization;
using System.Text;
using System.Text.Json;
using System.Windows.Automation;
using DeepSeek.Cua.Protocol;

namespace DeepSeek.Cua.Windows;

internal static class GobleServer
{
    private const int DefaultMaxResponseBytes = 64 * 1024 * 1024;
    private const int GraceMs = 5_000;
    private const int RequestTimeoutMs = 60_000;

    internal static async Task<int> RunAsync(string[] args)
    {
        var allowSystemInput = args.Contains("--allow-system-input", StringComparer.Ordinal);
        var inputGap = ParseInt(args, "--input-gap-ms", 4, 0, 1000);
        var textInterval = ParseDouble(args, "--text-event-interval-ms", 0, 0, 1000);
        var maxResponse = ParseInt(args, "--max-response-bytes", DefaultMaxResponseBytes, 4096, int.MaxValue);
        var launchWait = ParseInt(args, "--launch-wait-ms", 1500, 0, 600_000);
        var config = new GobleConfig(allowSystemInput, inputGap, textInterval, maxResponse, 5000, launchWait);
        using var lifetime = new CancellationTokenSource();
        await using var mta = new MtaDispatcher();
        await using var sta = new StaDispatcher();
        await sta.Invoke(() => { }, lifetime.Token);
        await mta.Invoke(() => true, lifetime.Token);
        await using var executor = new DesktopExecutor(mta, sta);
        var state = new ClientState();
        using var input = new StreamReader(Console.OpenStandardInput(), new UTF8Encoding(false));
        using var output = new StreamWriter(Console.OpenStandardOutput(), new UTF8Encoding(false))
        {
            AutoFlush = true,
            NewLine = "\n",
        };
        try
        {
            while (await input.ReadLineAsync() is { } line)
            {
                if (string.IsNullOrWhiteSpace(line)) continue;
                string? response;
                try
                {
                    response = await HandleLine(line, state, executor, config, lifetime.Token);
                }
                catch (NativeFailure error)
                {
                    response = ErrorFrame("", error.Code, error.Message);
                }
                catch (JsonException error)
                {
                    response = ErrorFrame("", "INVALID_REQUEST", $"Invalid JSON frame: {error.Message}");
                }
                catch (Exception error)
                {
                    Console.Error.WriteLine($"NATIVE_CONNECTION: {error.GetType().Name}: {error.Message}");
                    response = ErrorFrame("", "NATIVE_OPERATION", error.Message);
                }
                if (response is not null) await output.WriteLineAsync(response);
            }
        }
        catch (Exception error)
        {
            Console.Error.WriteLine($"NATIVE_CONNECTION: {error.GetType().Name}: {error.Message}");
        }
        finally
        {
            try { executor.ReleaseHeldInputs(); }
            catch (Exception) { /* Best-effort cleanup on EOF. */ }
            state.Clear();
        }
        return 0;
    }

    private static async Task<string?> HandleLine(string line, ClientState state, DesktopExecutor executor,
        GobleConfig config, CancellationToken lifetime)
    {
        var root = WireJson.Parse(line);
        if (root.ValueKind != JsonValueKind.Object)
            throw new NativeFailure("INVALID_REQUEST", "Expected a JSON object frame");
        if (root.TryGetProperty("type", out var type))
        {
            if (type.ValueKind == JsonValueKind.String && type.GetString() == "cancel") return null;
            if (type.ValueKind == JsonValueKind.String && type.GetString() == "close") return null;
            throw new NativeFailure("INVALID_REQUEST", "Unsupported native control frame");
        }
        var names = root.EnumerateObject().Select(item => item.Name).Order(StringComparer.Ordinal).ToArray();
        if (!names.SequenceEqual(new[] { "id", "method", "params" }))
            throw new NativeFailure("INVALID_REQUEST", "Expected exactly id, method and params");
        var id = root.GetProperty("id").GetString();
        var method = root.GetProperty("method").GetString();
        var parameters = root.GetProperty("params");
        if (string.IsNullOrEmpty(id) || string.IsNullOrEmpty(method) || parameters.ValueKind != JsonValueKind.Object)
            throw new NativeFailure("INVALID_REQUEST", "Request requires non-empty id and method and object params");
        DesktopLock? desktop = null;
        if (NeedsDesktopLock(method))
        {
            desktop = DesktopLock.TryAcquire(TimeSpan.FromSeconds(5));
            if (desktop is null)
                return ErrorFrame(id, "DESKTOP_BUSY",
                    "Another computer-use operation holds the shared Windows desktop lock; observe and retry");
        }
        try
        {
            using var timeout = CancellationTokenSource.CreateLinkedTokenSource(lifetime);
            timeout.CancelAfter(RequestTimeoutMs);
            var failure = new TaskCompletionSource<NativeFailure>(TaskCreationOptions.RunContinuationsAsynchronously);
            var operation = Task.Run(() => executor.ExecuteGoble(method, parameters, state, config,
                timeout.Token, error => failure.TrySetResult(error)));
            object result;
            try
            {
                result = await WatchOperation(operation, failure.Task, timeout.Token);
            }
            catch (OperationCanceledException)
            {
                timeout.Cancel();
                return ErrorFrame(id, "NATIVE_CANCELLED",
                    "Native operation cancelled; observe before deciding on further input");
            }
            catch (NativeFailure error)
            {
                if (error.Code is "AX_TIMEOUT" or "NATIVE_CLEANUP") timeout.Cancel();
                return ErrorFrame(id, error.Code, error.Message);
            }
            catch (NotImplementedException error) { return ErrorFrame(id, "NOT_IMPLEMENTED", error.Message); }
            catch (ElementNotAvailableException)
            {
                return ErrorFrame(id, "STALE_SNAPSHOT",
                    "An accessibility element disappeared; read fresh state");
            }
            catch (ElementNotEnabledException)
            {
                return ErrorFrame(id, "ELEMENT_DISABLED", "The selected control is disabled");
            }
            catch (UnauthorizedAccessException)
            {
                return ErrorFrame(id, "PERMISSION_DENIED",
                    "Windows refused access to the selected application");
            }
            catch (Exception error)
            {
                return ErrorFrame(id, "NATIVE_OPERATION",
                    $"Windows operation failed (0x{error.HResult:X8}); observe before retrying");
            }
            var bytes = JsonSerializer.SerializeToUtf8Bytes(new { id, result }, WireJson.Options);
            if (bytes.Length + 1 > config.MaxResponseBytes)
                return ErrorFrame(id, "NATIVE_RESPONSE_LIMIT",
                    "Native response exceeded its configured byte limit");
            return Encoding.UTF8.GetString(bytes);
        }
        finally
        {
            desktop?.Dispose();
        }
    }

    private static async Task<object> WatchOperation(Task<object> operation, Task<NativeFailure> failure,
        CancellationToken cancellation)
    {
        var completed = Task.WhenAny(operation, failure);
        try { await completed.WaitAsync(cancellation); }
        catch (OperationCanceledException) when (cancellation.IsCancellationRequested)
        {
            try { await completed.WaitAsync(TimeSpan.FromMilliseconds(GraceMs)); }
            catch (TimeoutException)
            {
                throw new NativeFailure("NATIVE_CLEANUP",
                    "A cancelled desktop operation did not stop before the grace deadline; its outcome is unknown");
            }
        }
        if (failure.IsCompleted) throw await failure;
        return await operation;
    }

    private static bool NeedsDesktopLock(string method) => method is not (
        "getCapabilities" or "permissionStatus" or "requestPermission" or "openPermissionSettings"
        or "getHeldInputs" or "releaseHeldInputs" or "releaseHeldKeys" or "releaseSystemButton"
        or "applicationIcons");

    private static string ErrorFrame(string id, string code, string message)
        => JsonSerializer.Serialize(new { id, error = new { code, message } }, WireJson.Options);

    private static int ParseInt(string[] args, string name, int fallback, int minimum, int maximum)
    {
        var value = Option(args, name);
        if (value is null) return fallback;
        if (!int.TryParse(value, NumberStyles.Integer, CultureInfo.InvariantCulture, out var number)
            || number < minimum || number > maximum)
            throw new NativeFailure("INVALID_CONFIG", $"{name} must be an integer between {minimum} and {maximum}");
        return number;
    }

    private static double ParseDouble(string[] args, string name, double fallback, double minimum, double maximum)
    {
        var value = Option(args, name);
        if (value is null) return fallback;
        if (!double.TryParse(value, NumberStyles.Float, CultureInfo.InvariantCulture, out var number)
            || !double.IsFinite(number) || number < minimum || number > maximum)
            throw new NativeFailure("INVALID_CONFIG", $"{name} must be a finite number between {minimum} and {maximum}");
        return number;
    }

    private static string? Option(string[] args, string name)
    {
        for (var index = 0; index < args.Length; index++)
        {
            if (args[index] != name) continue;
            if (index + 1 >= args.Length)
                throw new NativeFailure("INVALID_CONFIG", $"{name} requires a value");
            return args[index + 1];
        }
        return null;
    }

    /// <summary>
    /// Cross-process advisory lock for one interactive Windows desktop session.
    /// A file opened with FileShare.None is released by the OS if a helper
    /// crashes, unlike a named semaphore that could leak its count.
    /// </summary>
    private sealed class DesktopLock : IDisposable
    {
        private readonly FileStream stream;

        private DesktopLock(FileStream stream) { this.stream = stream; }

        internal static DesktopLock? TryAcquire(TimeSpan timeout)
        {
            var path = Path.Combine(Path.GetTempPath(),
                $"goble-cua-windows-desktop-{Applications.SessionId}.lock");
            var started = System.Diagnostics.Stopwatch.StartNew();
            while (true)
            {
                try
                {
                    var stream = new FileStream(path, FileMode.OpenOrCreate, FileAccess.ReadWrite,
                        FileShare.None, 1, FileOptions.None);
                    return new DesktopLock(stream);
                }
                catch (IOException)
                {
                    if (started.Elapsed >= timeout) return null;
                    Thread.Sleep(25);
                }
            }
        }

        public void Dispose() => stream.Dispose();
    }
}
