// Goble protocol operations over the retained DSH Windows helper machinery.
// Window-message background input is the default; explicit system input uses
// the original SendInput paths and requires --allow-system-input.
using System.Diagnostics;
using System.Globalization;
using System.Security.Principal;
using System.Text.Json;
using DeepSeek.Cua.Protocol;

namespace DeepSeek.Cua.Windows;

internal sealed record GobleConfig(
    bool AllowSystemInput,
    int InputGapMs,
    double TextEventIntervalMs,
    int MaxResponseBytes,
    int MaxClickHoldMs,
    int LaunchWaitMs)
{
    internal NativeConfig Native() => new(
        MaxRequestBytes: 1_048_576,
        MaxResponseBytes: MaxResponseBytes,
        AxTimeoutMs: 20_000,
        TextEventIntervalMs: TextEventIntervalMs,
        ScreenshotTimeoutMs: 20_000,
        TimeoutMs: 60_000,
        GraceMs: 5_000,
        PollIntervalMs: 25,
        LaunchWaitMs: LaunchWaitMs,
        MaxClickHoldMs: MaxClickHoldMs);

    internal RequestContext Context(MtaDispatcher mta, StaDispatcher sta, CancellationToken cancellation,
        Action<NativeFailure> reportFailure)
        => new(Native(), cancellation, mta, sta, reportFailure);
}

internal sealed partial class DesktopExecutor
{
    private readonly GobleInput gobleInput = new();

    internal object GetHeldInputs() => gobleInput.GetHeldInputs();
    internal object ReleaseHeldInputs() => gobleInput.ReleaseAll();

    private static readonly string[] GobleMethods =
    [
        "getCapabilities", "listApps", "findApps", "getApp", "launchApp", "activate", "show",
        "listWindows", "getState", "listActions", "getActionSchema", "performAction", "invoke",
        "setValue", "selectText", "toggleMouse", "mouseMove", "click", "drag", "scroll",
        "pressKey", "sendKeyEvent", "typeText", "paste", "screenshot", "permissionStatus",
        "requestPermission", "openPermissionSettings", "getHeldInputs", "releaseHeldInputs",
        "releaseHeldKeys", "releaseSystemButton", "applicationIcons",
    ];

    private static object[] DisruptionLevels() =>
    [
        new { level = 1, key = "system_input", label = "Level 1 — system input",
            description = "Moves the real cursor or sends global keyboard/mouse input; disabled by default and requires explicit approval." },
        new { level = 2, key = "foreground_activation", label = "Level 2 — foreground activation",
            description = "Explicitly activates or focuses the target application; changes the user's foreground app." },
        new { level = 3, key = "window_restore", label = "Level 3 — window restore",
            description = "Restores an unhidden/unminimized window without requesting foreground activation." },
        new { level = 4, key = "background", label = "Level 4 — background",
            description = "AX invoke/set/select or window-directed input with no cursor movement; background-first default." },
    ];

    private static string? GetString(JsonElement value, string key)
    {
        if (!value.TryGetProperty(key, out var item) || item.ValueKind is JsonValueKind.Null or JsonValueKind.Undefined)
            return null;
        return item.GetString();
    }

    private static string RequiredString(JsonElement value, string key)
    {
        var text = GetString(value, key);
        if (string.IsNullOrEmpty(text))
            throw new NativeFailure("INVALID_ARGUMENT", $"Missing required string parameter {key}");
        return text;
    }

    private static bool OptionalFlag(JsonElement value, string key)
        => value.TryGetProperty(key, out var item) && item.ValueKind is not JsonValueKind.Null
           && item.GetBoolean();

    private static int OptionalInt(JsonElement value, string key, int fallback)
    {
        if (!value.TryGetProperty(key, out var item) || item.ValueKind is JsonValueKind.Null) return fallback;
        if (!item.TryGetInt32(out var result))
            throw new NativeFailure("INVALID_ARGUMENT", $"{key} must be a 32-bit integer");
        return result;
    }

    private static double OptionalDouble(JsonElement value, string key, double fallback)
    {
        if (!value.TryGetProperty(key, out var item) || item.ValueKind is JsonValueKind.Null) return fallback;
        if (!item.TryGetDouble(out var result) || !double.IsFinite(result))
            throw new NativeFailure("INVALID_ARGUMENT", $"{key} must be a finite number");
        return result;
    }

    private static double RequiredDouble(JsonElement value, string key)
    {
        if (!value.TryGetProperty(key, out var item) || item.ValueKind is JsonValueKind.Null)
            throw new NativeFailure("INVALID_ARGUMENT", $"{key} is required");
        if (!item.TryGetDouble(out var result) || !double.IsFinite(result))
            throw new NativeFailure("INVALID_ARGUMENT", $"{key} must be a finite number");
        return result;
    }

    private static nint? OptionalWindowId(JsonElement value)
    {
        var raw = GetString(value, "windowId");
        if (string.IsNullOrEmpty(raw)) return null;
        if (!nint.TryParse(raw, NumberStyles.Integer, CultureInfo.InvariantCulture, out var id))
            throw new NativeFailure("INVALID_ARGUMENT", "windowId is outside the native handle range");
        return id;
    }

    private static string[] OptionalModifiers(JsonElement value)
        => value.TryGetProperty("modifiers", out var items) && items.ValueKind == JsonValueKind.Array
            ? items.EnumerateArray().Select(item => item.GetString()!).ToArray()
            : [];

    private static string[] OptionalStrings(JsonElement value, string key)
        => value.TryGetProperty(key, out var items) && items.ValueKind == JsonValueKind.Array
            ? items.EnumerateArray().Select(item => item.GetString()!).ToArray()
            : [];

    private static bool? ForegroundChanged(nint before)
        => before == 0 || Win32.GetForegroundWindow() == 0 ? null : before != Win32.GetForegroundWindow();

    private static object GobleActionResult(nint before, bool dispatched = true)
        => new { dispatched, foregroundChanged = ForegroundChanged(before) };

    private static WindowState DefaultWindow(AppState app, RequestContext context)
    {
        var windows = Windows.Refresh(app, context);
        return Windows.Default(app, windows)
            ?? throw new NativeFailure("WINDOW_NOT_FOUND", "The application has no window; open or launch it first");
    }

    private static WindowState ResolveWindow(AppState app, JsonElement parameters, RequestContext context,
        bool requireExplicit)
    {
        var id = OptionalWindowId(parameters);
        if (id is { } windowId) return Windows.Resolve(app, windowId, context);
        if (requireExplicit)
            throw new NativeFailure("WINDOW_REQUIRED", "This operation requires an explicit windowId from listWindows");
        return DefaultWindow(app, context);
    }

    private static WindowState SnapshotWindow(AppState app, JsonElement parameters, RequestContext context)
    {
        var id = OptionalWindowId(parameters);
        if (id is { } windowId) return Windows.Resolve(app, windowId, context);
        var snapshotId = RequiredString(parameters, "snapshotId");
        foreach (var pair in app.Snapshots)
        {
            if (pair.Value.Id != snapshotId) continue;
            if (pair.Value.Windows.Length == 1) return pair.Value.Windows[0];
            return Windows.Resolve(app, pair.Key, context);
        }
        throw new NativeFailure("STALE_SNAPSHOT", "Read fresh AX state before using element identifiers");
    }

    private static ElementReference ResolveElement(AppState app, JsonElement parameters, RequestContext context)
    {
        var window = SnapshotWindow(app, parameters, context);
        return Accessibility.Element(app, window, RequiredString(parameters, "snapshotId"),
            RequiredString(parameters, "elementId"), context);
    }

    private static (WindowState Window, double X, double Y) ElementCenter(AppState app, JsonElement parameters,
        RequestContext context)
    {
        var window = SnapshotWindow(app, parameters, context);
        var element = Accessibility.Element(app, window, RequiredString(parameters, "snapshotId"),
            RequiredString(parameters, "elementId"), context);
        var bounds = context.Ax(() => element.Element.Current.BoundingRectangle);
        if (bounds.IsEmpty)
            throw new NativeFailure("ELEMENT_BOUNDS_UNAVAILABLE", "The element has no pointer bounds");
        var geometry = window.RequireObservation(app, context);
        var x = bounds.X + bounds.Width / 2 - geometry.Pixels.Left;
        var y = bounds.Y + bounds.Height / 2 - geometry.Pixels.Top;
        if (x < 0 || y < 0 || x >= geometry.Bounds.Width || y >= geometry.Bounds.Height)
            throw new NativeFailure("ELEMENT_OUTSIDE_WINDOW",
                "Element center is outside the selected window; take a screenshot and click a visible point");
        return (window, x, y);
    }

    private static (WindowState Window, double X, double Y) ResolvePoint(AppState app, JsonElement parameters,
        RequestContext context, string xKey, string yKey, bool requireWindow)
    {
        var window = ResolveWindow(app, parameters, context, requireWindow);
        var snapshotId = GetString(parameters, "snapshotId");
        if (!string.IsNullOrEmpty(snapshotId))
            Accessibility.RequireSnapshot(app, snapshotId, window.Id);
        var x = RequiredDouble(parameters, xKey);
        var y = RequiredDouble(parameters, yKey);
        if (x < 0 || y < 0)
            throw new NativeFailure("INVALID_ARGUMENT", "Coordinates must be finite nonnegative numbers");
        var geometry = window.RequireObservation(app, context);
        if (OptionalFlag(parameters, "relative"))
        {
            if (x > 999 || y > 999)
                throw new NativeFailure("INVALID_ARGUMENT", "Relative coordinates must be integers from 0 to 999");
            var width = geometry.Pixels.Width;
            var height = geometry.Pixels.Height;
            return (window,
                Math.Clamp(x / 1000d * width, 0, Math.Max(0, width - 1)),
                Math.Clamp(y / 1000d * height, 0, Math.Max(0, height - 1)));
        }
        if (x >= geometry.Bounds.Width || y >= geometry.Bounds.Height)
            throw new NativeFailure("INVALID_ARGUMENT",
                $"Point ({x}, {y}) lies outside the {geometry.Bounds.Width}x{geometry.Bounds.Height} window");
        return (window, x, y);
    }

    private static (WindowState Window, double X, double Y) ResolvePointerTarget(AppState app,
        JsonElement parameters, RequestContext context)
    {
        var elementId = GetString(parameters, "elementId");
        if (!string.IsNullOrEmpty(elementId))
        {
            if (string.IsNullOrEmpty(GetString(parameters, "snapshotId")))
                throw new NativeFailure("STALE_SNAPSHOT",
                    "Element target requires snapshotId from the latest getState read");
            return ElementCenter(app, parameters, context);
        }
        return ResolvePoint(app, parameters, context, "x", "y", requireWindow: true);
    }

    private static WindowState KeyboardWindow(AppState app, JsonElement parameters, RequestContext context)
        => ResolveWindow(app, parameters, context, requireExplicit: false);

    private object Capabilities(GobleConfig config)
    {
        var locked = DesktopSession.Locked();
        var capture = WindowCapture.IsSupported;
        var status = $"Windows UIA helper goble-cua-windows (derived from MIT DSH cua-windows): "
            + $"AppsFolder discovery, HWND windows, UI Automation snapshots/actions and Windows Graphics Capture "
            + $"{(capture ? "available" : "unavailable")}; session "
            + (locked == true ? "locked" : locked == false ? "unlocked" : "unknown")
            + "; background window-message input is the default and moves no cursor; "
            + $"explicit SendInput system input is {(config.AllowSystemInput ? "enabled" : "disabled")} by --allow-system-input";
        return new
        {
            platform = "windows",
            permissions = new
            {
                accessibility = locked == false,
                screenRecording = locked == false && capture,
            },
            appLevelAccessibility = false,
            systemPointer = config.AllowSystemInput,
            keyboard = new[] { "window" },
            sessionLocked = locked,
            methods = GobleMethods,
            coordinateSpace = "screenshot-pixels",
            browser = false,
            systemInputAllowed = config.AllowSystemInput,
            disruptionLevels = DisruptionLevels(),
            platformStatus = status,
            sessionType = "windows",
            protocolVersion = 1,
        };
    }

    private object PermissionStatus(GobleConfig config)
    {
        var locked = DesktopSession.Locked();
        var capture = WindowCapture.IsSupported;
        var accessibility = locked == false;
        var screenRecording = locked == false && capture;
        using var identity = WindowsIdentity.GetCurrent();
        var elevated = new WindowsPrincipal(identity).IsInRole(WindowsBuiltInRole.Administrator);
        var status = locked == true
            ? "Windows session is locked or disconnected; unlock the interactive desktop before observing or sending input"
            : locked == false
                ? $"Windows interactive session ready; window capture {(capture ? "available" : "unavailable")}"
                : "Windows interactive desktop state could not be verified";
        return new
        {
            platform = "windows",
            sessionLocked = locked,
            captureAvailable = capture,
            accessibility,
            screenRecording,
            elevated,
            systemInputAllowed = config.AllowSystemInput,
            systemPointer = config.AllowSystemInput,
            helper = new
            {
                pid = Environment.ProcessId,
                path = Environment.ProcessPath,
                name = "goble-cua-windows",
                attribution = "Derived from DSH cua-windows (MIT); see LICENSE-DSH-MIT and NOTICE.md",
            },
            status,
        };
    }

    private object RequestPermission(JsonElement parameters, GobleConfig config)
    {
        var permission = GetString(parameters, "permission") ?? "accessibility";
        var locked = DesktopSession.Locked();
        var capture = WindowCapture.IsSupported;
        var granted = permission switch
        {
            "accessibility" => locked == false,
            "screenRecording" => locked == false && capture,
            "systemInput" => config.AllowSystemInput,
            _ => false,
        };
        return new
        {
            platform = "windows",
            permission,
            granted,
            opened = false,
            status = PermissionStatus(config),
            message = "Windows desktop access is owned by the interactive session: unlock the desktop and keep Windows Graphics Capture available. System input requires [cua] allow_system_input plus explicit per-call approval.",
        };
    }

    private static object OpenPermissionSettings(JsonElement parameters)
    {
        var permission = GetString(parameters, "permission") ?? "accessibility";
        return new
        {
            permission,
            opened = false,
            message = "Windows computer use has no per-permission settings pane; unlock the interactive desktop and adjust Goble Plugins → Computer Use and application consent.",
        };
    }

    private static async Task<object> ListApps(RequestContext context)
    {
        var catalog = await DesktopWindows.Discover(context);
        return catalog.Select(application => new
        {
            id = application.AppId,
            name = application.DisplayName,
            isRunning = application.IsRunning,
        }).ToArray();
    }

    private static async Task<object> FindApps(JsonElement parameters, RequestContext context)
    {
        var query = RequiredString(parameters, "query").Trim();
        if (query.Length == 0) throw new NativeFailure("INVALID_ARGUMENT", "findApps requires a non-empty query");
        var limit = Math.Clamp(OptionalInt(parameters, "maxAppMatches", 20), 1, 1000);
        var catalog = await DesktopWindows.Discover(context);
        var matches = catalog.Where(application =>
                application.AppId.Contains(query, StringComparison.OrdinalIgnoreCase)
                || application.DisplayName.Contains(query, StringComparison.OrdinalIgnoreCase)
                || (application.ExecutablePath?.Contains(query, StringComparison.OrdinalIgnoreCase) ?? false))
            .OrderBy(application => application.DisplayName, StringComparer.OrdinalIgnoreCase)
            .ThenBy(application => application.AppId, StringComparer.Ordinal)
            .ToArray();
        if (matches.Length > limit)
            throw new NativeFailure("APP_QUERY_TOO_BROAD",
                $"{matches.Length} applications matched {query:?}; narrow the query (limit {limit})");
        return matches.Select(application => new
        {
            id = application.AppId,
            displayName = application.DisplayName,
            path = application.ExecutablePath ?? application.AppId,
            isRunning = application.IsRunning,
        }).ToArray();
    }

    private static async Task<object> LaunchApp(AppState app, RequestContext context, GobleConfig config,
        CancellationToken cancellation, nint foreground)
    {
        var before = Windows.Refresh(app, context)
            .Select(window => (window.Handle, window.ProcessId, window.ProcessStarted)).ToHashSet();
        if (before.Count > 0) return GobleActionResult(foreground);
        await context.Sta.Invoke(() => ShellBroker.Launch(Path.IsPathFullyQualified(app.AppId)
            ? app.AppId : @"shell:AppsFolder\" + app.AppId), cancellation);
        var elapsed = Stopwatch.StartNew();
        while (true)
        {
            var windows = Windows.Refresh(app, context);
            if (!before.SetEquals(windows.Select(window => (window.Handle, window.ProcessId, window.ProcessStarted))))
                break;
            var remaining = config.LaunchWaitMs - elapsed.ElapsedMilliseconds;
            if (remaining <= 0) break;
            await Task.Delay((int)Math.Min(25, remaining), cancellation);
        }
        context.Check();
        return GobleActionResult(foreground);
    }

    private static object ActionSchema(ElementReference element, JsonElement parameters, RequestContext context)
    {
        var names = AccessibilityActions.Actions(element, context);
        var actions = names.Select(name => new
        {
            name,
            description = (string?)null,
            argumentSchema = (object?)null,
        }).ToArray();
        var defaultAction = names.FirstOrDefault(name =>
            name is "Invoke.Invoke" or "Toggle.Toggle" or "SelectionItem.Select") ?? names.FirstOrDefault();
        return new
        {
            snapshotId = RequiredString(parameters, "snapshotId"),
            elementId = RequiredString(parameters, "elementId"),
            actions,
            defaultAction,
            role = (string?)null,
            interfaces = (string[]?)null,
            disruptionLevels = DisruptionLevels(),
        };
    }

    internal async Task<object> ExecuteGoble(string method, JsonElement parameters, ClientState state,
        GobleConfig config, CancellationToken cancellation, Action<NativeFailure> reportFailure)
    {
        var context = config.Context(mta, sta, cancellation, reportFailure);
        await queue.WaitAsync(cancellation);
        try
        {
            context.Check();
            if (method == "getCapabilities") return Capabilities(config);
            if (method == "permissionStatus") return PermissionStatus(config);
            if (method == "requestPermission") return RequestPermission(parameters, config);
            if (method == "openPermissionSettings") return OpenPermissionSettings(parameters);
            if (method == "getHeldInputs") return gobleInput.GetHeldInputs();
            if (method is "releaseHeldInputs" or "releaseHeldKeys" or "releaseSystemButton")
                return gobleInput.ReleaseAll();
            if (method == "applicationIcons")
                return await sta.Invoke(_ => Applications.Icons(parameters, context), cancellation);
            DesktopSession.RequireInteractive();
            if (method == "listApps") return await ListApps(context);
            if (method == "findApps") return await FindApps(parameters, context);
            if (method == "getApp")
            {
                var selected = await DesktopWindows.Select(RequiredString(parameters, "selector"), context);
                state.Apps[selected.Handle] = selected;
                return new
                {
                    appHandle = selected.Handle,
                    name = selected.Name,
                    running = selected.IsRunning,
                    authorization = selected.Authorization,
                };
            }
            var app = state.App(RequiredString(parameters, "appHandle"));
            var foreground = Win32.GetForegroundWindow();
            switch (method)
            {
                case "launchApp":
                    return await LaunchApp(app, context, config, cancellation, foreground);
                case "activate":
                    Windows.Activate(app, null, context);
                    return GobleActionResult(foreground);
                case "show":
                    return Windows.Show(app, OptionalWindowId(parameters), context);
                case "listWindows":
                    return Windows.DescribeAll(app, Windows.Refresh(app, context), context).Values;
                case "getState":
                {
                    var window = ResolveWindow(app, parameters, context, requireExplicit: false);
                    var maxElements = Math.Clamp(OptionalInt(parameters, "maxElements", 2000), 1, 10000);
                    var maxDepth = Math.Clamp(OptionalInt(parameters, "maxDepth", 25), 1, 100);
                    return await mta.Invoke(() => Accessibility.State(app, window.Id, maxElements, maxDepth,
                        OptionalFlag(parameters, "includeMenus"), OptionalFlag(parameters, "details"), context),
                        cancellation);
                }
                case "listActions":
                    return await mta.Invoke(() => AccessibilityActions.Actions(
                        ResolveElement(app, parameters, context), context), cancellation);
                case "getActionSchema":
                    return await mta.Invoke(() => ActionSchema(
                        ResolveElement(app, parameters, context), parameters, context), cancellation);
                case "performAction":
                {
                    var action = RequiredString(parameters, "action");
                    var argument = parameters.TryGetProperty("argument", out var raw)
                                   && raw.ValueKind is not JsonValueKind.Null
                        ? raw : (JsonElement?)null;
                    await mta.Invoke(() =>
                    {
                        var element = ResolveElement(app, parameters, context);
                        AccessibilityActions.Perform(element, action, argument, context);
                        return true;
                    }, cancellation);
                    return GobleActionResult(foreground);
                }
                case "invoke":
                {
                    var dispatched = await mta.Invoke(() => AccessibilityActions.Invoke(
                        ResolveElement(app, parameters, context), context), cancellation);
                    return new { dispatched, foregroundChanged = ForegroundChanged(foreground) };
                }
                case "setValue":
                {
                    if (!parameters.TryGetProperty("value", out var value))
                        throw new NativeFailure("INVALID_ARGUMENT", "setValue requires value");
                    await mta.Invoke(() =>
                    {
                        AccessibilityActions.SetValue(ResolveElement(app, parameters, context), value, context);
                        return true;
                    }, cancellation);
                    return GobleActionResult(foreground);
                }
                case "selectText":
                {
                    var text = RequiredString(parameters, "text");
                    var selectionType = GetString(parameters, "selectionType") ?? "text";
                    if (selectionType is not ("text" or "cursor_before" or "cursor_after"))
                        throw new NativeFailure("INVALID_ARGUMENT", "selectionType must be text, cursor_before or cursor_after");
                    await mta.Invoke(() =>
                    {
                        AccessibilityActions.SelectText(ResolveElement(app, parameters, context), text,
                            GetString(parameters, "prefix"), GetString(parameters, "suffix"),
                            selectionType, context);
                        return true;
                    }, cancellation);
                    return GobleActionResult(foreground);
                }
                case "toggleMouse":
                {
                    var window = ResolveWindow(app, parameters, context, requireExplicit: true);
                    var button = GetString(parameters, "mouseButton") ?? "left";
                    var direction = RequiredString(parameters, "direction");
                    var system = OptionalFlag(parameters, "useSystemPointer");
                    if (system)
                    {
                        if (!config.AllowSystemInput)
                            throw new NativeFailure("SYSTEM_INPUT_DISABLED", "System input is disabled by default; enable it explicitly in config and pass useSystemPointer/useSystemInput on the operation");
                        gobleInput.SystemToggleMouse(app, window, button, direction == "down", context);
                    }
                    else
                    {
                        gobleInput.BackgroundToggle(app, window, button, direction == "down", context, config);
                    }
                    return GobleActionResult(foreground);
                }
                case "mouseMove":
                {
                    var target = ResolvePointerTarget(app, parameters, context);
                    var system = OptionalFlag(parameters, "useSystemPointer");
                    if (system)
                    {
                        if (!config.AllowSystemInput)
                            throw new NativeFailure("SYSTEM_INPUT_DISABLED", "System input is disabled by default; enable it explicitly in config and pass useSystemPointer/useSystemInput on the operation");
                        return Input.MouseMove(app, target.Window, target.X, target.Y, context);
                    }
                    await gobleInput.BackgroundMove(app, target.Window, target.X, target.Y, context, config);
                    return new
                    {
                        dispatched = true,
                        foregroundChanged = (bool?)null,
                        hoverRoute = "accessibility",
                        systemPointerMoved = false,
                    };
                }
                case "click":
                {
                    var target = ResolvePointerTarget(app, parameters, context);
                    var button = GetString(parameters, "mouseButton") ?? "left";
                    var count = OptionalInt(parameters, "clickCount", 1);
                    if (button != "left" && count != 1)
                        throw new NativeFailure("UNSUPPORTED", "Only left clicks support double-click");
                    var hold = parameters.TryGetProperty("holdMs", out var holdItem)
                               && holdItem.ValueKind is not JsonValueKind.Null
                        ? holdItem.GetInt32() : (int?)null;
                    if (hold is < 0 || hold > config.MaxClickHoldMs)
                        throw new NativeFailure("INVALID_ARGUMENT", "The requested click exceeds maxClickHoldMs");
                    var modifiers = OptionalModifiers(parameters);
                    var system = OptionalFlag(parameters, "useSystemPointer");
                    if (system)
                    {
                        if (!config.AllowSystemInput)
                            throw new NativeFailure("SYSTEM_INPUT_DISABLED", "System input is disabled by default; enable it explicitly in config and pass useSystemPointer/useSystemInput on the operation");
                        if (hold is { } held)
                            await Input.HoldClick(app, target.Window, target.X, target.Y, button, count, modifiers, held, context);
                        else
                            Input.Click(app, target.Window, target.X, target.Y, button, count, modifiers, context);
                    }
                    else
                    {
                        await gobleInput.BackgroundClick(app, target.Window, target.X, target.Y, button, count,
                            modifiers, hold ?? 0, context, config);
                    }
                    return GobleActionResult(foreground);
                }
                case "drag":
                {
                    var window = ResolveWindow(app, parameters, context, requireExplicit: true);
                    var snapshotId = GetString(parameters, "snapshotId");
                    if (!string.IsNullOrEmpty(snapshotId))
                        Accessibility.RequireSnapshot(app, snapshotId, window.Id);
                    var from = ResolvePoint(app, parameters, context, "fromX", "fromY", requireWindow: true);
                    var to = ResolvePoint(app, parameters, context, "toX", "toY", requireWindow: true);
                    var button = GetString(parameters, "mouseButton") ?? "left";
                    var modifiers = OptionalModifiers(parameters);
                    var duration = OptionalInt(parameters, "durationMs", 400);
                    var steps = OptionalInt(parameters, "steps", 20);
                    if (duration is < 1 or > 5000)
                        throw new NativeFailure("INVALID_ARGUMENT", "durationMs must be between 1 and 5000");
                    if (steps is < 1 or > 240)
                        throw new NativeFailure("INVALID_ARGUMENT", "steps must be between 1 and 240");
                    var system = OptionalFlag(parameters, "useSystemPointer");
                    if (system)
                    {
                        if (!config.AllowSystemInput)
                            throw new NativeFailure("SYSTEM_INPUT_DISABLED", "System input is disabled by default; enable it explicitly in config and pass useSystemPointer/useSystemInput on the operation");
                        await Input.Drag(app, window, from.X, from.Y, to.X, to.Y, button, modifiers,
                            duration, steps, context);
                    }
                    else
                    {
                        await gobleInput.BackgroundDrag(app, window, from.X, from.Y, to.X, to.Y, button,
                            modifiers, duration, steps, context, config);
                    }
                    return GobleActionResult(foreground);
                }
                case "scroll":
                {
                    var target = ResolvePoint(app, parameters, context, "x", "y", requireWindow: true);
                    var deltaX = OptionalInt(parameters, "deltaLinesX", 0);
                    var deltaY = OptionalInt(parameters, "deltaLinesY", 0);
                    if (deltaX is < -10 or > 10 || deltaY is < -10 or > 10)
                        throw new NativeFailure("INVALID_ARGUMENT", "scroll deltas must each be between -10 and 10");
                    if (deltaX == 0 && deltaY == 0)
                        throw new NativeFailure("INVALID_ARGUMENT", "scroll requires at least one nonzero delta");
                    if (OptionalFlag(parameters, "useSystemPointer"))
                    {
                        if (!config.AllowSystemInput)
                            throw new NativeFailure("SYSTEM_INPUT_DISABLED", "System input is disabled by default; enable it explicitly in config and pass useSystemPointer/useSystemInput on the operation");
                        Input.Scroll(app, target.Window, target.X, target.Y, deltaX, deltaY, context);
                    }
                    else
                    {
                        await gobleInput.BackgroundScroll(app, target.Window, target.X, target.Y, deltaX, deltaY,
                            context, config);
                    }
                    return GobleActionResult(foreground);
                }
                case "pressKey":
                {
                    var window = KeyboardWindow(app, parameters, context);
                    var key = RequiredString(parameters, "key");
                    var modifiers = OptionalModifiers(parameters);
                    var system = OptionalFlag(parameters, "useSystemInput");
                    if (system)
                    {
                        if (!config.AllowSystemInput)
                            throw new NativeFailure("SYSTEM_INPUT_DISABLED", "System input is disabled by default; enable it explicitly in config and pass useSystemPointer/useSystemInput on the operation");
                        Input.Press(app, window, key, modifiers, context);
                    }
                    else
                    {
                        await gobleInput.BackgroundPressKey(app, window, key, modifiers, context, config);
                    }
                    return GobleActionResult(foreground);
                }
                case "sendKeyEvent":
                {
                    var window = KeyboardWindow(app, parameters, context);
                    var key = RequiredString(parameters, "key");
                    var direction = RequiredString(parameters, "direction");
                    var down = direction == "down";
                    var system = OptionalFlag(parameters, "useSystemInput");
                    bool dispatched;
                    if (system)
                    {
                        if (!config.AllowSystemInput)
                            throw new NativeFailure("SYSTEM_INPUT_DISABLED", "System input is disabled by default; enable it explicitly in config and pass useSystemPointer/useSystemInput on the operation");
                        dispatched = gobleInput.SystemKeyEvent(app, window, key, down, context);
                    }
                    else
                    {
                        dispatched = gobleInput.BackgroundKeyEvent(app, window, key, down, context, config);
                    }
                    return new { dispatched, foregroundChanged = ForegroundChanged(foreground) };
                }
                case "typeText":
                {
                    var window = KeyboardWindow(app, parameters, context);
                    var text = GetString(parameters, "text")
                               ?? throw new NativeFailure("INVALID_ARGUMENT", "typeText requires text");
                    var system = OptionalFlag(parameters, "useSystemInput");
                    if (system)
                    {
                        if (!config.AllowSystemInput)
                            throw new NativeFailure("SYSTEM_INPUT_DISABLED", "System input is disabled by default; enable it explicitly in config and pass useSystemPointer/useSystemInput on the operation");
                        await Input.Type(app, window, text, context);
                    }
                    else
                    {
                        await gobleInput.BackgroundTypeText(app, window, text, context, config);
                    }
                    return GobleActionResult(foreground);
                }
                case "paste":
                {
                    var window = KeyboardWindow(app, parameters, context);
                    var text = GetString(parameters, "text")
                               ?? throw new NativeFailure("INVALID_ARGUMENT", "paste requires text");
                    var format = GetString(parameters, "format") ?? "text";
                    if (format is not ("text" or "html"))
                        throw new NativeFailure("INVALID_ARGUMENT", "paste format must be text or html");
                    var maximum = OptionalInt(parameters, "maxClipboardBytes", 32 * 1024 * 1024);
                    if (maximum < 1024) maximum = 1024;
                    if (OptionalFlag(parameters, "useSystemInput"))
                    {
                        if (!config.AllowSystemInput)
                            throw new NativeFailure("SYSTEM_INPUT_DISABLED", "System input is disabled by default; enable it explicitly in config and pass useSystemPointer/useSystemInput on the operation");
                        await clipboard.Paste(app, window, text, format, maximum, context);
                    }
                    else
                    {
                        await sta.Invoke(control =>
                        {
                            ClipboardPaste.SetClipboard(control, text, format, maximum);
                            return true;
                        }, cancellation);
                        await gobleInput.BackgroundPaste(app, window, context, config);
                    }
                    return GobleActionResult(foreground);
                }
                case "screenshot":
                {
                    var window = ResolveWindow(app, parameters, context, requireExplicit: true);
                    return await capture.Capture(app, window, context);
                }
                default:
                    throw new NativeFailure("UNSUPPORTED", "Unknown native CUA operation");
            }
        }
        finally { queue.Release(); }
    }
}
