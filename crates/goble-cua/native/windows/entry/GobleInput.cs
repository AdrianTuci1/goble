// Goble extension over the DSH Windows helper: background-first window-message
// input (no cursor movement), explicit SendInput system input, held-input
// tracking/release, and configurable input gaps. Derived from the MIT-licensed
// DSH cua-windows helper; see LICENSE-DSH-MIT and NOTICE.md.
using System.Text;
using DeepSeek.Cua.Protocol;

namespace DeepSeek.Cua.Windows;

internal sealed record HeldKeyInfo(string Name, ushort VirtualKey, bool Extended, nint Window, nint BackgroundTarget, bool System);
internal sealed record HeldButtonInfo(string Name, nint Window, nint BackgroundTarget, int ClientX, int ClientY, bool System);

/// <summary>
/// Window-directed input through Win32 messages (WM_*) with no cursor
/// movement and no foreground requirement, plus explicit system input through
/// SendInput when the caller asks for it and the helper allows level 1.
/// </summary>
internal sealed class GobleInput
{
    private const uint WmKeyDown = 0x0100;
    private const uint WmKeyUp = 0x0101;
    private const uint WmChar = 0x0102;
    private const uint WmMouseMove = 0x0200;
    private const uint WmLButtonDown = 0x0201;
    private const uint WmLButtonUp = 0x0202;
    private const uint WmLButtonDblClk = 0x0203;
    private const uint WmRButtonDown = 0x0204;
    private const uint WmRButtonUp = 0x0205;
    private const uint WmRButtonDblClk = 0x0206;
    private const uint WmMButtonDown = 0x0207;
    private const uint WmMButtonUp = 0x0208;
    private const uint WmMButtonDblClk = 0x0209;
    private const uint WmMouseWheel = 0x020A;
    private const uint WmMouseHWheel = 0x020E;
    private const uint WmPaste = 0x0302;
    private const uint MkLButton = 0x0001;
    private const uint MkRButton = 0x0002;
    private const uint MkShift = 0x0004;
    private const uint MkControl = 0x0008;
    private const uint MkMButton = 0x0010;
    private const ushort VkReturn = 0x0D;
    private const ushort VkTab = 0x09;

    private readonly object gate = new();
    private readonly List<HeldKeyInfo> heldKeys = [];
    private readonly List<HeldButtonInfo> heldButtons = [];
    private readonly Dictionary<nint, (int X, int Y)> lastPoints = [];

    internal object GetHeldInputs()
    {
        lock (gate)
        {
            var keys = heldKeys.Select(item => item.Name).Distinct(StringComparer.Ordinal).ToArray();
            var buttons = heldButtons.Select(item => item.Name).Distinct(StringComparer.Ordinal).ToArray();
            return new { keys, buttons, count = keys.Length + buttons.Length };
        }
    }

    internal object ReleaseAll()
    {
        HeldKeyInfo[] keys;
        HeldButtonInfo[] buttons;
        lock (gate)
        {
            keys = [.. heldKeys];
            buttons = [.. heldButtons];
            heldKeys.Clear();
            heldButtons.Clear();
        }
        foreach (var key in keys.AsEnumerable().Reverse())
        {
            try
            {
                if (key.System) Input.ReleaseSystemKey(key.VirtualKey, key.Extended);
                else if (key.BackgroundTarget != 0 && Win32.IsWindow(key.BackgroundTarget))
                    _ = Win32.PostMessage(key.BackgroundTarget, WmKeyUp, (nuint)key.VirtualKey,
                        KeyLParam(key.VirtualKey, down: false, key.Extended));
            }
            catch (Exception) { /* Best-effort cleanup: continue releasing remaining input. */ }
        }
        foreach (var button in buttons.AsEnumerable().Reverse())
        {
            try
            {
                if (button.System) Input.ReleaseSystemButton(button.Name);
                else if (button.BackgroundTarget != 0 && Win32.IsWindow(button.BackgroundTarget))
                    _ = Win32.PostMessage(button.BackgroundTarget, ButtonUpMessage(button.Name), (nuint)0,
                        MakeLParam(button.ClientX, button.ClientY));
            }
            catch (Exception) { /* Best-effort cleanup: continue releasing remaining input. */ }
        }
        return new
        {
            released = true,
            keys = keys.Select(item => item.Name).Distinct(StringComparer.Ordinal).ToArray(),
            buttons = buttons.Select(item => item.Name).Distinct(StringComparer.Ordinal).ToArray(),
        };
    }

    // ---------------------------------------------------------------- pointer

    internal async Task BackgroundMove(AppState app, WindowState window, double x, double y,
        RequestContext context, GobleConfig config)
    {
        DesktopSession.RequireInteractive();
        var geometry = window.RequireObservation(app, context);
        var screen = WindowState.Point(geometry, x, y);
        var localX = screen.X - geometry.Pixels.Left;
        var localY = screen.Y - geometry.Pixels.Top;
        var target = TargetAt(window.Handle, screen, out var client);
        PostOrThrow(target, WmMouseMove, 0, MakeLParam(client.X, client.Y));
        RememberPoint(window.Handle, localX, localY);
        await Pause(config, context.Cancellation);
    }

    internal async Task BackgroundClick(AppState app, WindowState window, double x, double y, string button,
        int count, string[] modifiers, int holdMs, RequestContext context, GobleConfig config)
    {
        if (button != "left" && count != 1)
            throw new NativeFailure("UNSUPPORTED", "Only left clicks support double-click");
        DesktopSession.RequireInteractive();
        var geometry = window.RequireObservation(app, context);
        var screen = WindowState.Point(geometry, x, y);
        var localX = screen.X - geometry.Pixels.Left;
        var localY = screen.Y - geometry.Pixels.Top;
        var target = TargetAt(window.Handle, screen, out var client);
        var flags = ModifierFlags(modifiers);
        var downFlag = ButtonDownFlag(button);
        var keyboard = KeyboardTarget(window.Handle);
        var lParam = MakeLParam(client.X, client.Y);
        await WithBackgroundModifiers(modifiers, keyboard, async () =>
        {
            PostOrThrow(target, WmMouseMove, flags, lParam);
            await Pause(config, context.Cancellation);
            for (var click = 0; click < count; click++)
            {
                var downMessage = click == 1 && button == "left" ? WmLButtonDblClk : ButtonDownMessage(button);
                PostOrThrow(target, downMessage, flags | downFlag, lParam);
                if (holdMs > 0) await Task.Delay(holdMs, context.Cancellation);
                else await Pause(config, context.Cancellation);
                PostOrThrow(target, ButtonUpMessage(button), flags, lParam);
                if (click + 1 < count) await Pause(config, context.Cancellation);
            }
        }, context, config);
        RememberPoint(window.Handle, localX, localY);
    }

    internal async Task BackgroundDrag(AppState app, WindowState window, double fromX, double fromY,
        double toX, double toY, string button, string[] modifiers, int durationMs, int steps,
        RequestContext context, GobleConfig config)
    {
        DesktopSession.RequireInteractive();
        var geometry = window.RequireObservation(app, context);
        var fromScreen = WindowState.Point(geometry, fromX, fromY);
        var toScreen = WindowState.Point(geometry, toX, toY);
        var target = TargetAt(window.Handle, fromScreen, out var fromClient);
        var toClient = MapScreenPoint(target, toScreen);
        var flags = ModifierFlags(modifiers);
        var downFlag = ButtonDownFlag(button);
        var keyboard = KeyboardTarget(window.Handle);
        var pressed = false;
        try
        {
            await WithBackgroundModifiers(modifiers, keyboard, async () =>
            {
                PostOrThrow(target, WmMouseMove, flags, MakeLParam(fromClient.X, fromClient.Y));
                await Pause(config, context.Cancellation);
                PostOrThrow(target, ButtonDownMessage(button), flags | downFlag,
                    MakeLParam(fromClient.X, fromClient.Y));
                pressed = true;
                await Pause(config, context.Cancellation);
                var stepCount = Math.Max(1, steps);
                var stepDelay = durationMs > 0 ? TimeSpan.FromMilliseconds(durationMs / (double)stepCount) : TimeSpan.Zero;
                for (var step = 1; step <= stepCount; step++)
                {
                    if (stepDelay > TimeSpan.Zero) await Task.Delay(stepDelay, context.Cancellation);
                    else await Pause(config, context.Cancellation);
                    var progress = step / (double)stepCount;
                    var point = new Win32.Point
                    {
                        X = (int)Math.Round(fromScreen.X + (toScreen.X - fromScreen.X) * progress),
                        Y = (int)Math.Round(fromScreen.Y + (toScreen.Y - fromScreen.Y) * progress),
                    };
                    var mapped = MapScreenPoint(target, point);
                    PostOrThrow(target, WmMouseMove, flags | downFlag, MakeLParam(mapped.X, mapped.Y));
                }
                PostOrThrow(target, ButtonUpMessage(button), flags,
                    MakeLParam(toClient.X, toClient.Y));
                pressed = false;
            }, context, config);
        }
        finally
        {
            if (pressed)
            {
                try
                {
                    _ = Win32.PostMessage(target, ButtonUpMessage(button), (nuint)flags,
                        MakeLParam(toClient.X, toClient.Y));
                }
                catch (Exception) { /* Best-effort release after cancellation/failure. */ }
            }
        }
        RememberPoint(window.Handle, toScreen.X - geometry.Pixels.Left,
            toScreen.Y - geometry.Pixels.Top);
    }

    internal async Task BackgroundScroll(AppState app, WindowState window, double x, double y,
        int deltaX, int deltaY, RequestContext context, GobleConfig config)
    {
        DesktopSession.RequireInteractive();
        var geometry = window.RequireObservation(app, context);
        var screen = WindowState.Point(geometry, x, y);
        var target = TargetAt(window.Handle, screen, out _);
        uint lines = 1, columns = 1;
        if (deltaY != 0 && (!Win32.SystemParametersInfo(0x0068, 0, out lines, 0)
                || lines == uint.MaxValue || lines == 0)
            || deltaX != 0 && (!Win32.SystemParametersInfo(0x006C, 0, out columns, 0) || columns == 0))
            throw new NativeFailure("UNSUPPORTED", "Windows wheel scrolling does not currently use line/character units");
        var location = MakeLParam(screen.X, screen.Y);
        if (deltaY != 0)
        {
            var delta = unchecked((short)Math.Round(deltaY * 120d / lines));
            PostOrThrow(target, WmMouseWheel, WheelWParam(delta), location);
            await Pause(config, context.Cancellation);
        }
        if (deltaX != 0)
        {
            var delta = unchecked((short)Math.Round(-deltaX * 120d / columns));
            PostOrThrow(target, WmMouseHWheel, WheelWParam(delta), location);
            await Pause(config, context.Cancellation);
        }
        RememberPoint(window.Handle, screen.X - geometry.Pixels.Left, screen.Y - geometry.Pixels.Top);
    }

    internal void BackgroundToggle(AppState app, WindowState window, string button, bool down,
        RequestContext context, GobleConfig config)
    {
        DesktopSession.RequireInteractive();
        var geometry = window.RequireObservation(app, context);
        if (down)
        {
            var (localX, localY) = RememberedPoint(geometry, window.Handle);
            var screen = new Win32.Point
            {
                X = geometry.Pixels.Left + localX,
                Y = geometry.Pixels.Top + localY,
            };
            var target = TargetAt(window.Handle, screen, out var client);
            PostOrThrow(target, ButtonDownMessage(button), ButtonDownFlag(button),
                MakeLParam(client.X, client.Y));
            lock (gate)
            {
                heldButtons.RemoveAll(item => !item.System && item.Window == window.Handle
                    && item.Name == button);
                heldButtons.Add(new(button, window.Handle, target, client.X, client.Y, false));
            }
            RememberPoint(window.Handle, localX, localY);
            Thread.Sleep(Math.Max(0, config.InputGapMs));
            return;
        }
        nint releaseTarget = 0;
        int releaseX = 0, releaseY = 0;
        lock (gate)
        {
            var held = heldButtons.FindLast(item => !item.System && item.Window == window.Handle
                && item.Name == button);
            if (held is not null)
            {
                releaseTarget = held.BackgroundTarget;
                releaseX = held.ClientX;
                releaseY = held.ClientY;
                heldButtons.Remove(held);
            }
        }
        if (releaseTarget != 0)
        {
            if (Win32.IsWindow(releaseTarget))
                _ = Win32.PostMessage(releaseTarget, ButtonUpMessage(button), (nuint)0,
                    MakeLParam(releaseX, releaseY));
            return;
        }
        var (fallbackX, fallbackY) = RememberedPoint(geometry, window.Handle);
        var fallbackScreen = new Win32.Point
        {
            X = geometry.Pixels.Left + fallbackX,
            Y = geometry.Pixels.Top + fallbackY,
        };
        var fallbackTarget = TargetAt(window.Handle, fallbackScreen, out var fallbackClient);
        PostOrThrow(fallbackTarget, ButtonUpMessage(button), 0,
            MakeLParam(fallbackClient.X, fallbackClient.Y));
        Thread.Sleep(Math.Max(0, config.InputGapMs));
    }

    // --------------------------------------------------------------- keyboard

    internal bool BackgroundKeyEvent(AppState app, WindowState window, string key, bool down,
        RequestContext context, GobleConfig config)
    {
        DesktopSession.RequireInteractive();
        window.Geometry(app, context);
        var resolved = Input.ResolveKeyForWindow(key, includeModifiers: true, window.Handle);
        if (resolved.Modifiers.Length != 0)
            throw new NativeFailure("UNSUPPORTED",
                "This key requires modifiers in the target keyboard layout; send each modifier and the base key separately");
        lock (gate)
        {
            var already = heldKeys.Any(item => !item.System && item.Window == window.Handle
                && item.VirtualKey == resolved.Key && item.Extended == resolved.Extended);
            if (already == down) return false;
        }
        var target = KeyboardTarget(window.Handle);
        PostKey(target, resolved.Key, resolved.Extended, down);
        lock (gate)
        {
            if (down)
            {
                if (!heldKeys.Any(item => !item.System && item.Window == window.Handle
                        && item.VirtualKey == resolved.Key && item.Extended == resolved.Extended))
                    heldKeys.Add(new(key, resolved.Key, resolved.Extended, window.Handle, target, false));
            }
            else
            {
                heldKeys.RemoveAll(item => !item.System && item.Window == window.Handle
                    && item.VirtualKey == resolved.Key && item.Extended == resolved.Extended);
            }
        }
        Thread.Sleep(Math.Max(0, config.InputGapMs));
        return true;
    }

    internal async Task BackgroundPressKey(AppState app, WindowState window, string key,
        string[] modifiers, RequestContext context, GobleConfig config)
    {
        DesktopSession.RequireInteractive();
        window.Geometry(app, context);
        var heldModifiers = KeyChord.ModifiersForPress(key, modifiers);
        var resolved = Input.ResolveKeyForWindow(key, includeModifiers: false, window.Handle);
        var target = KeyboardTarget(window.Handle);
        var names = heldModifiers.Concat(resolved.Modifiers).Distinct(StringComparer.Ordinal).ToArray();
        var attempted = new List<(ushort Key, bool Extended)>();
        var keyDown = false;
        try
        {
            foreach (var name in names)
            {
                var modifier = Input.ResolveKeyForWindow(name, includeModifiers: true, window.Handle);
                if (attempted.Any(item => item.Key == modifier.Key)) continue;
                attempted.Add((modifier.Key, modifier.Extended));
                PostKey(target, modifier.Key, modifier.Extended, down: true);
                await Pause(config, context.Cancellation);
            }
            PostKey(target, resolved.Key, resolved.Extended, down: true);
            keyDown = true;
            await Pause(config, context.Cancellation);
            PostKey(target, resolved.Key, resolved.Extended, down: false);
            keyDown = false;
            await Pause(config, context.Cancellation);
        }
        finally
        {
            if (keyDown)
            {
                try { PostKey(target, resolved.Key, resolved.Extended, down: false); }
                catch (Exception) { /* Best-effort release. */ }
            }
            foreach (var modifier in attempted.AsEnumerable().Reverse())
            {
                try { PostKey(target, modifier.Key, modifier.Extended, down: false); }
                catch (Exception) { /* Best-effort release. */ }
            }
        }
    }

    internal async Task BackgroundTypeText(AppState app, WindowState window, string text,
        RequestContext context, GobleConfig config)
    {
        if (text.Contains('\0')) throw new NativeFailure("INVALID_ARGUMENT", "Text input cannot contain NUL");
        DesktopSession.RequireInteractive();
        window.Geometry(app, context);
        var target = KeyboardTarget(window.Handle);
        for (var index = 0; index < text.Length; index++)
        {
            var character = text[index];
            if (character == '\r' && index + 1 < text.Length && text[index + 1] == '\n') index++;
            if (character is '\r' or '\n')
            {
                PostKey(target, VkReturn, false, down: true);
                PostOrThrow(target, WmChar, VkReturn, 1);
                PostKey(target, VkReturn, false, down: false);
            }
            else if (character == '\t')
            {
                PostKey(target, VkTab, false, down: true);
                PostOrThrow(target, WmChar, VkTab, 1);
                PostKey(target, VkTab, false, down: false);
            }
            else if (char.IsHighSurrogate(character) && index + 1 < text.Length
                     && char.IsLowSurrogate(text[index + 1]))
            {
                PostOrThrow(target, WmChar, character, 1);
                PostOrThrow(target, WmChar, text[index + 1], 1);
                index++;
            }
            else
            {
                PostOrThrow(target, WmChar, character, 1);
            }
            await PauseText(config, context.Cancellation);
        }
    }

    internal async Task BackgroundPaste(AppState app, WindowState window, RequestContext context,
        GobleConfig config)
    {
        DesktopSession.RequireInteractive();
        window.Geometry(app, context);
        var target = KeyboardTarget(window.Handle);
        var name = new StringBuilder(256);
        _ = Win32.GetClassName(target, name, name.Capacity);
        var className = name.ToString();
        if (className.Contains("EDIT", StringComparison.OrdinalIgnoreCase)
            || className.Contains("RichEdit", StringComparison.OrdinalIgnoreCase)
            || className.Contains("TEdit", StringComparison.OrdinalIgnoreCase))
        {
            PostOrThrow(target, WmPaste, 0, 0);
            await PauseText(config, context.Cancellation);
            return;
        }
        var ctrl = Input.ResolveKeyForWindow("ctrl", includeModifiers: true, window.Handle);
        var v = Input.ResolveKeyForWindow("v", includeModifiers: false, window.Handle);
        var attempts = new List<(ushort Key, bool Extended)>();
        var vDown = false;
        try
        {
            attempts.Add((ctrl.Key, ctrl.Extended));
            PostKey(target, ctrl.Key, ctrl.Extended, down: true);
            await Pause(config, context.Cancellation);
            attempts.Add((v.Key, v.Extended));
            PostKey(target, v.Key, v.Extended, down: true);
            vDown = true;
            await Pause(config, context.Cancellation);
            PostKey(target, v.Key, v.Extended, down: false);
            vDown = false;
            await Pause(config, context.Cancellation);
        }
        finally
        {
            if (vDown)
            {
                try { PostKey(target, v.Key, v.Extended, down: false); }
                catch (Exception) { /* Best-effort release. */ }
            }
            foreach (var key in attempts.AsEnumerable().Reverse())
            {
                try { PostKey(target, key.Key, key.Extended, down: false); }
                catch (Exception) { /* Best-effort release. */ }
            }
        }
        await PauseText(config, context.Cancellation);
    }

    // ---------------------------------------------------------------- system

    internal bool SystemKeyEvent(AppState app, WindowState window, string key, bool down,
        RequestContext context)
    {
        var dispatched = Input.KeyEvent(app, window, key, down ? "down" : "up", context);
        var resolved = Input.ResolveKey(key, includeModifiers: true);
        lock (gate)
        {
            if (down)
            {
                if (dispatched && !heldKeys.Any(item => item.System && item.VirtualKey == resolved.Key
                        && item.Extended == resolved.Extended))
                    heldKeys.Add(new(key, resolved.Key, resolved.Extended, window.Handle, 0, true));
            }
            else
            {
                heldKeys.RemoveAll(item => item.System && item.VirtualKey == resolved.Key
                    && item.Extended == resolved.Extended);
            }
        }
        return dispatched;
    }

    internal void SystemToggleMouse(AppState app, WindowState window, string button, bool down,
        RequestContext context)
    {
        Input.ToggleMouse(app, window, button, down ? "down" : "up", context);
        lock (gate)
        {
            if (down)
            {
                if (!heldButtons.Any(item => item.System && item.Name == button))
                    heldButtons.Add(new(button, window.Handle, 0, 0, 0, true));
            }
            else
            {
                heldButtons.RemoveAll(item => item.System && item.Name == button);
            }
        }
    }

    // --------------------------------------------------------------- helpers

    private void RememberPoint(nint window, int x, int y)
    {
        lock (gate) lastPoints[window] = (x, y);
    }

    private (int X, int Y) RememberedPoint(WindowGeometry geometry, nint window)
    {
        lock (gate)
        {
            if (lastPoints.TryGetValue(window, out var point)
                && point.X >= 0 && point.Y >= 0
                && point.X < geometry.Pixels.Width && point.Y < geometry.Pixels.Height)
                return point;
        }
        return (Math.Max(0, geometry.Pixels.Width / 2), Math.Max(0, geometry.Pixels.Height / 2));
    }

    private static async Task Pause(GobleConfig config, CancellationToken cancellation)
    {
        var gap = Math.Clamp(config.InputGapMs, 0, 1000);
        if (gap > 0) await Task.Delay(gap, cancellation);
    }

    private static async Task PauseText(GobleConfig config, CancellationToken cancellation)
    {
        var gap = Math.Clamp(config.InputGapMs, 0, 1000);
        var interval = Math.Clamp((int)Math.Round(config.TextEventIntervalMs), 0, 1000);
        var delay = Math.Max(gap, interval);
        if (delay > 0) await Task.Delay(delay, cancellation);
    }

    private static uint ModifierFlags(string[] modifiers)
    {
        var flags = 0u;
        foreach (var name in modifiers)
        {
            switch (KeyChord.NormalizeModifier(name))
            {
                case "shift": flags |= MkShift; break;
                case "ctrl": flags |= MkControl; break;
            }
        }
        return flags;
    }

    private async Task WithBackgroundModifiers(string[] modifiers, nint keyboardTarget,
        Func<Task> action, RequestContext context, GobleConfig config)
    {
        var names = modifiers.Select(KeyChord.NormalizeModifier).Distinct(StringComparer.Ordinal).ToArray();
        var pressed = new List<(ushort Key, bool Extended)>();
        try
        {
            foreach (var name in names)
            {
                var resolved = Input.ResolveKeyForWindow(name, includeModifiers: true, keyboardTarget);
                if (pressed.Any(item => item.Key == resolved.Key)) continue;
                pressed.Add((resolved.Key, resolved.Extended));
                PostKey(keyboardTarget, resolved.Key, resolved.Extended, down: true);
                await Pause(config, context.Cancellation);
            }
            await action();
        }
        finally
        {
            foreach (var key in pressed.AsEnumerable().Reverse())
            {
                try { PostKey(keyboardTarget, key.Key, key.Extended, down: false); }
                catch (Exception) { /* Best-effort release. */ }
            }
        }
    }

    private static nint TargetAt(nint root, Win32.Point screen, out Win32.Point client)
    {
        var target = root;
        for (var depth = 0; depth < 32; depth++)
        {
            var point = screen;
            _ = Win32.MapWindowPoints(0, target, ref point, 1);
            var child = Win32.ChildWindowFromPointEx(target, point, 0x0001 | 0x0002);
            if (child == 0 || child == target) break;
            target = child;
        }
        client = MapScreenPoint(target, screen);
        return target;
    }

    private static Win32.Point MapScreenPoint(nint target, Win32.Point screen)
    {
        var point = screen;
        _ = Win32.MapWindowPoints(0, target, ref point, 1);
        return point;
    }

    private static nint KeyboardTarget(nint root)
    {
        var thread = Win32.GetWindowThreadProcessId(root, out _);
        if (thread != 0)
        {
            var info = new Win32.GuiThreadInfo { Size = (uint)System.Runtime.InteropServices.Marshal.SizeOf<Win32.GuiThreadInfo>() };
            if (Win32.GetGUIThreadInfo(thread, ref info))
            {
                var focused = info.Focus != 0 ? info.Focus : info.Active;
                if (focused != 0 && (focused == root || Win32.GetAncestor(focused, 2) == root))
                    return focused;
            }
        }
        // Windows may not expose a thread focus window while the target is in
        // the background. Prefer a visible text-input child so background
        // WM_CHAR/paste still reaches the application's editable control.
        nint fallback = 0;
        _ = Win32.EnumChildWindows(root, (child, _) =>
        {
            if (!Win32.IsWindowVisible(child) || !Win32.IsWindowEnabled(child)) return true;
            var name = new StringBuilder(256);
            if (Win32.GetClassName(child, name, name.Capacity) == 0) return true;
            var className = name.ToString();
            if (className.Contains("EDIT", StringComparison.OrdinalIgnoreCase)
                || className.Contains("RichEdit", StringComparison.OrdinalIgnoreCase)
                || className.Contains("TEdit", StringComparison.OrdinalIgnoreCase)
                || className.Contains("TextBox", StringComparison.OrdinalIgnoreCase))
            {
                fallback = child;
                return false;
            }
            return true;
        }, 0);
        return fallback != 0 ? fallback : root;
    }

    private static void PostKey(nint target, ushort key, bool extended, bool down)
        => PostOrThrow(target, down ? WmKeyDown : WmKeyUp, key, KeyLParam(key, down, extended));

    private static void PostOrThrow(nint target, uint message, uint wParam, nint lParam)
    {
        if (target == 0 || !Win32.IsWindow(target))
            throw new NativeFailure("WINDOW_CHANGED", "The target window disappeared; read fresh application state");
        if (!Win32.PostMessage(target, message, (nuint)wParam, lParam))
            throw new NativeFailure("INPUT_BLOCKED",
                "Windows refused a background window message; the window may be closing or at a higher privilege");
    }

    private static nint KeyLParam(ushort key, bool down, bool extended)
    {
        var scan = Win32.MapVirtualKey(key, 0) & 0xFF;
        var value = 1u | (scan << 16);
        if (extended) value |= 1u << 24;
        if (!down) value |= 0xC0000000u;
        return unchecked((nint)(long)value);
    }

    private static nint MakeLParam(int x, int y)
        => unchecked((nint)(long)((uint)(ushort)(short)x | ((uint)(ushort)(short)y << 16)));

    private static uint WheelWParam(short delta)
        => (uint)(ushort)delta << 16;

    private static uint ButtonDownFlag(string button) => button switch
    {
        "left" => MkLButton,
        "right" => MkRButton,
        "middle" => MkMButton,
        _ => throw new NativeFailure("INVALID_ARGUMENT", "Unknown mouse button"),
    };

    private static uint ButtonDownMessage(string button) => button switch
    {
        "left" => WmLButtonDown,
        "right" => WmRButtonDown,
        "middle" => WmMButtonDown,
        _ => throw new NativeFailure("INVALID_ARGUMENT", "Unknown mouse button"),
    };

    private static uint ButtonUpMessage(string button) => button switch
    {
        "left" => WmLButtonUp,
        "right" => WmRButtonUp,
        "middle" => WmMButtonUp,
        _ => throw new NativeFailure("INVALID_ARGUMENT", "Unknown mouse button"),
    };
}
