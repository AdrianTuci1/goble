# Computer Use (goble-cua)

Goble's computer-use foundation lives in `crates/goble-cua` with a separate
helper binary `goble-cua-helper`. One JSON protocol (`method`/`params`
requests, `result`/`error` responses) is shared by every platform backend, and
one trait (`CuaBackend`) drives the helper dispatch. The codebase compiles one
native backend per OS with `cfg(target_os)`; there is no duplicated per-OS
helper. The host still exposes exactly one `computer_use` tool and one policy/
consent surface on every platform.

## Status

| Platform | Status |
| --- | --- |
| Linux X11 | Implemented: EWMH app/window discovery, AT-SPI AX tree, XGetImage screenshots, background window-directed input, opt-in XTEST system input, clipboard/paste, scroll/drag, consent/policy gating, locks, snapshots, held-input release. |
| Linux Wayland | Implemented on Linux with xdg-desktop-portal ScreenCast + RemoteDesktop session (D-Bus request/response, session restore tokens, permissions store, RemoteDesktop pointer/keyboard input) and optional PipeWire capture (`--features wayland-pipewire`); AT-SPI observation remains available. Portal input is system-level level 1; background pointer/keyboard input does not exist on Wayland. Live Wayland qualification is blocked on this host (no compositor/portal/PipeWire session); mock portal session/restore/input/fd tests and feature compile are green. |
| macOS | Implemented and packaged: Rust provider over the bundled signed MIT-licensed DSH Swift helper app (`goble-cua-helper.app`) shipped in `Goble.app/Contents/Helpers/` beside `Goble.app/Contents/MacOS/goble-cua-helper`; native AX/CoreGraphics/ScreenCaptureKit/AppKit helper with TCC identity, permission prompts/status, app icons, window Space flags, screenshots with coordinate metadata, window-directed background input, opt-in system pointer/keyboard input, held-input release, session lock, stale/window-changed checks. Build/verify on macOS with `scripts/verify-macos-cua.sh`; opt-in live AppKit desktop qualification with `--desktop-qualification` (`native/macos/tests/desktop_qualify.py`). Live macOS qualification was not run here (Linux host, blocked by OS); unit/adapter tests are green. |
| Windows | Implemented and packaged: MIT DSH-derived `.NET`/UIA helper (`goble-cua-windows.exe`) shipped next to the Rust wrapper `goble-cua-helper.exe` in the Inno installer behind the same Goble protocol/helper surface; AppsFolder/AUMID discovery, running windows, HWND window IDs, UIA tree/actions/value/text, Windows Graphics Capture screenshots, background window-message input (no cursor), explicit SendInput system input, held-input release, input gaps, session lock, consent/policy gating. Portable protocol/contract tests and the WinForms fixture smoke exist; live Windows CI/UIA fixture/VM qualification was not run in this Linux session and is not claimed as passed (`scripts/verify-windows-cua.ps1`, workflow_dispatch `qualify_desktop`). |

## Configuration (`~/.goble/config.toml`)

```toml
[cua]
enabled = true             # expose the computer_use tool and allow helper calls
allow_system_input = false # system/XTEST/CGEvent/SendInput input stays off by default
consent = "ask"            # "ask" (saved grant required), "always" (auto-grant), "deny"
# helper_path = "/path/to/goble-cua-helper"
# consent_store = "~/.goble/cua-consent.json"
# audit_log = "~/.goble/cua-audit.jsonl"
```

On macOS the Rust `goble-cua-helper` launches the standalone signed
`goble-cua-helper.app` bundle (display name `Goble Computer Use`, bundle id
`com.goble.computer-use`; dev variant `goble-cua-helper-dev.app`). Point
`GOBLE_CUA_MACOS_HELPER` at the built helper executable or `.app` when
developing outside the packaged layout; otherwise the provider finds the app
beside the helper or under `Goble.app/Contents/{Helpers,Resources}/`. The
helper app is the TCC identity for Accessibility + Screen Recording.

Settings → Plugins (Customizations) → **Computer use** has a save/reset surface
for `enabled`, `allow_system_input` and consent mode. The Plugins page also
shows the current policy summary.

On Windows the outer `goble-cua-helper.exe` locates the packaged
`goble-cua-windows.exe` beside itself (or through `GOBLE_CUA_WINDOWS_HELPER`).
The optional `GOBLE_CUA_INPUT_GAP_MS` environment variable overrides the
helper's default 4 ms gap between synthetic background events.

## Installed builds: packaged helpers, permissions and consent

The release workflow builds and packages the computer-use helpers on every
desktop platform:

| Platform | Artifact | Packaged helper files |
| --- | --- | --- |
| Linux | AppImage, `.deb`, `.tar.gz` | `goble-cua-helper` beside `goble-app` (`/usr/bin/goble-cua-helper` in the `.deb`, `usr/bin/goble-cua-helper` in the AppImage, archive root in the tarball) |
| macOS | `Goble-<v>-*.dmg` / `Goble.app` | `Contents/MacOS/goble-cua-helper` (Rust wrapper) and `Contents/Helpers/goble-cua-helper.app` (signed Swift helper app, release variant `com.goble.computer-use`) |
| Windows | `Goble-<v>-win-x64-setup.exe` | `{app}\goble-cua-helper.exe` and `{app}\goble-cua-windows.exe` with its self-contained .NET runtime files next to `goble-app.exe` |

Helper discovery is sibling-first: `goble_cua::client::default_helper_path()`
checks `goble-cua-helper` (`.exe` on Windows) beside the running app, then
`PATH`; `GOBLE_CUA_HELPER` overrides it. The macOS provider also searches
`Goble.app/Contents/{Helpers,Resources}/goble-cua-helper.app` (or the dev app
name). The Windows provider searches for `goble-cua-windows.exe` beside the
Rust helper and up to four parent directories, with `GOBLE_CUA_WINDOWS_HELPER`
as the explicit override.

### Permissions and consent by platform

Goble's own policy and per-app consent apply identically everywhere:
`[cua] enabled = true`, `consent = "ask" | "always" | "deny"`,
`allow_system_input = false` by default, consent grants stored in
`~/.goble/cua-consent.json` (override with `GOBLE_CUA_CONSENT_STORE` or
`[cua] consent_store`), audit log in `~/.goble/cua-audit.jsonl`. The OS also
has its own permission layer:

- **Linux X11**: no OS permission prompt. AT-SPI observation requires the
  desktop's accessibility bus (most desktops enable it; otherwise capabilities
  report it unavailable). Level-1 XTEST system input requires
  `allow_system_input = true` and the helper `--allow-system-input` flag.
- **Linux Wayland**: the first screenshot/input request opens the
  xdg-desktop-portal ScreenCast/RemoteDesktop chooser; approval and the
  single-use restore token are stored in `~/.goble/cua-portal.json` (0600,
  `GOBLE_CUA_PORTAL_STORE` override). Portal input is system-level, so
  pointer/keyboard calls require explicit `useSystemPointer`/`useSystemInput`
  plus the helper/config gate; background pointer/keyboard does not exist.
  The release helper is built without the optional `wayland-pipewire` feature,
  so Wayland screenshot capture returns `PIPEWIRE_UNAVAILABLE` in shipped
  builds; AT-SPI actions/observation and portal input still work. Rebuild with
  `cargo build -p goble-cua --features wayland-pipewire` (requires
  libpipewire-0.3) to enable capture.
- **macOS**: the nested `Goble Computer Use` helper app (`goble-cua-helper.app`,
  bundle id `com.goble.computer-use`) owns the TCC identity. On first use macOS
  prompts for **Accessibility** and **Screen Recording**; grant both to that
  app under System Settings → Privacy & Security (or use
  `requestPermission`/`openPermissionSettings`). The outer Goble app needs
  neither grant. Denied permissions are reported by `permissionStatus` and
  block AX/capture/input accordingly. The release workflow signs the nested
  helper before sealing `Goble.app`; live macOS TCC qualification is still a
  manual/desktop task (see `docs/cua-qualification.md`).
- **Windows**: no TCC-style grant, but UIA/WGC/background window-message input
  needs an unlocked interactive desktop session (not a service session), and
  Windows Graphics Capture needs graphics support. UAC-elevated/protected apps
  may ignore window messages; use explicit level-1 SendInput (foreground/target
  checks apply) or UIA patterns. `permissionStatus` reports session lock,
  elevation, capture availability and helper diagnostics; Windows exposes no
  per-permission notification/computer-use settings pane, so
  `requestPermission`/`openPermissionSettings` return structured responses.
  Live Windows UIA qualification is not claimed from the Linux worker; see
  `scripts/verify-windows-cua.ps1`.

The installer/package verification test
`crates/goble-cua/tests/packaging_contract.rs` checks that the Linux
AppImage/.deb/.tar.gz artifacts contain `goble-cua-helper` and that the
Windows/macOS packaging scripts and release workflow wire their helpers.
`docs/platform-support.md` records the implemented/packaged/runtime-tested
matrix and the honest unqualified platforms.

## Tool integration

When `enabled = true`, `goble-core` advertises one `computer_use` tool in the
normal harness tool discovery catalog (`Harness::list_tools` and mission tool
definitions) and dispatches it through `execute_tool_call`. Arguments are
`{"method": "<CUA method>", "params": {...}}` using the shared CUA vocabulary:
`getCapabilities`, `listApps`, `findApps`, `getApp`, `launchApp`, `activate`,
`show`, `listWindows`, `getState`, `listActions`, `getActionSchema`,
`performAction`, `invoke`, `setValue`, `selectText`, `toggleMouse`,
`mouseMove`, `click`, `drag`, `scroll`, `pressKey`, `sendKeyEvent`,
`typeText`, `paste`, `screenshot`, and native-only `permissionStatus`,
`requestPermission`, `openPermissionSettings`, `getHeldInputs`,
`releaseHeldInputs` (plus the DSH cleanup aliases `releaseHeldKeys` and
`releaseSystemButton`) and `applicationIcons`.

Application access is checked against the per-app consent store before any
app-scoped observation, capture, activation or input. `getApp` returns an
authorization identity (`linux:desktop`/`linux:exe`/`linux:wmclass`,
`windows:aumid`/`windows:exe`, etc.); `ask` requires a saved grant, `always`
records one (`grant_always` when persistable, otherwise `grant_session`), and
revocation invalidates old handles (`APP_ACCESS_REVOKED`). On Windows an AUMID
application is identified by `app_identity_id("windows:aumid", AUMID)` and an
exact executable selection by `app_identity_id("windows:exe", canonical_path)`,
matching the helper's 64-hex authorization `id`; the host consent store handles
remembered/session grants and revocation identically to Linux.

## Disruption levels

1. **Level 1 — system input** (`useSystemPointer` / `useSystemInput`):
   physical pointer/keyboard; disabled by default, requires
   `allow_system_input = true`, explicit per-call flag, host policy, helper
   `--allow-system-input`, and is forbidden in sub-agents.
2. **Level 2 — foreground activation**: explicit `activate` only.
3. **Level 3 — window restore**: `show` restores/unminimizes without activation.
4. **Level 4 — background**: default AX `performAction`/`invoke`/`setValue`/
   `selectText` and window-directed input with no cursor movement.

### Screenshot delivery into attachments and model transcript

`computer_use` screenshot results are admitted into Goble's attachment store
after the platform returns PNG: `goble-core` validates the PNG, writes it
atomically (mode 0600) to `<workspace>/attachments/cua-screenshot-*.png` (or
`~/.goble/attachments` when no workspace is supplied), strips the inline
base64 `data`, and adds `savedPath`, `attachment` metadata (id, kind, path,
mime type, bytes, sha256, width, height) and a `markdown` image link to the
tool result. The persisted tool row therefore no longer balloons with base64.
When history is rebuilt for a model request, the attachment path is read back
into a `MessageImage` (base64) and sent as multimodal content: OpenAI-compatible
providers get the tool result plus a following user `image_url` part (tool
messages themselves stay text-only per the API), Anthropic gets base64 image
blocks, and Ollama gets its `images` list. The expanded tool detail card
decodes and draws the stored image inline. Providers/models without image
support still receive the concise attachment path and may ignore the image
part; the transcript keeps the path as the honest fallback.

### Qualification status (honest, per environment)

| Area | Implemented/verified on Linux here | Requires target OS/desktop (blocked here) |
| --- | --- | --- |
| Linux Wayland portal | Mock-portal D-Bus tests (session, restore token rotation, driver input notifications, SCM_RIGHTS fd), portal store unit tests, frame conversion/crop/PNG tests; optional `wayland-pipewire` feature compiles against libpipewire 0.3.65. No compositor/portal/PipeWire daemon in this container, so live Wayland capture/input qualification is blocked. | Live Wayland session with xdg-desktop-portal (`ScreenCast`/`RemoteDesktop`) and PipeWire; `cargo test -p goble-cua --features wayland-pipewire` plus manual `requestPermission`/screenshot/click checks. |
| macOS | Rust adapter tests against fake Swift JSONL helper + Swift unit tests in source are runnable only with macOS toolchain; the build/sign/verify/desktop-qualify scripts and AppKit fixture are complete and checked for syntax here. | Logged-in macOS 14+ with Xcode CLT/Swift 6: `scripts/verify-macos-cua.sh --desktop-qualification --evidence target/cua-macos-qualification.json`, granting Accessibility + Screen Recording to the built `goble-cua-helper.app`. |
| Windows | Rust contract tests (`windows_contract.rs`) and portable protocol tests are present; C# helper source and WinForms desktop fixture live under `native/windows/`. No Windows/.NET 10/interactive desktop on this Linux host, so Windows CI/UIA fixture/VM qualification is not claimed. | Windows `windows-latest` CI and/or unlocked interactive Windows 10 19041+/11 VM: `scripts/verify-windows-cua.ps1 -TargetRelease -RunDesktopFixture` (or workflow_dispatch with `qualify_desktop=true`). |

### Four-level semantics across platforms

| Level | Linux X11 | Linux Wayland | macOS | Windows |
| --- | --- | --- | --- | --- |
| 1 system input | XTEST, `useSystemPointer`/`useSystemInput`, helper/config gate, no sub-agents | RemoteDesktop Notify* input; only with explicit system flags + helper/config gate | CGEvent/HID opt-in `useSystemPointer`/`useSystemInput` + gate | SendInput opt-in `useSystemPointer`/`useSystemInput` + foreground/hit checks + gate |
| 2 foreground activation | `activate` via EWMH | unsupported (portal has no activation API) | `activate` via AppKit/AX | `activate`, `FOREGROUND_DENIED` possible |
| 3 window restore | `show` via EWMH | unsupported (no window-restore API) | `show` restores/unminimizes | `show` via `ShowWindowAsync` |
| 4 background | AT-SPI AX + XSendEvent window-directed input, no cursor | AT-SPI AX actions; background pointer/keyboard does not exist (honest `BACKGROUND_INPUT_UNAVAILABLE`) | AX actions + PID/window-directed input, no cursor | UIA patterns + PostMessage window input, no cursor |

Portal sessions and macOS/Windows permissions still require the platform's own
consent prompt (xdg-desktop-portal ScreenCast/RemoteDesktop dialog, TCC grants,
or Windows interactive desktop); per-app Goble consent/revocation and the
`ask`/`always`/`deny` policy apply identically on top.

## Linux backend details

- Pure-Rust X11 via `x11rb` (no libX11/libXtst/AT-SPI dev headers needed).
- AT-SPI over a minimal pure-Rust D-Bus client (unix socket auth + message
  marshal/unmarshal); unavailable accessibility is reported honestly in
  capabilities/status.
- X11 session lock detection via MIT-SCREEN-SAVER when available.
- Shared-desktop concurrency lock per display (`goble-cua-desktop-*.lock`).
- Screenshot: `XGetImage` on the window, root crop fallback, PNG result with
  `screenshot-pixels` coordinate metadata.
- Background input targets the deepest child window at the point via
  `XSendEvent`; clipboard `paste` temporarily owns CLIPBOARD, serves selection
  requests while sending Ctrl+V, restores the previous owner, and reports
  `PASTE_NOT_CONSUMED` if nobody read it.
- Held input tracking: `sendKeyEvent`/`toggleMouse` track downs;
  `getHeldInputs` lists them; `releaseHeldInputs` releases tracked keys/buttons
  and helper EOF cleanup releases any remaining input.

### Wayland portal details

- Session flow: `RemoteDesktop.CreateSession` -> `SelectDevices`
  (`types` keyboard|pointer, `persist_mode`, optional `restore_token`) ->
  `ScreenCast.SelectSources` (monitor|window, cursor mode) ->
  `RemoteDesktop.Start`; then `ScreenCast.OpenPipeWireRemote` returns the
  PipeWire fd over SCM_RIGHTS. `Request.Response` waits honor
  `GOBLE_CUA_PORTAL_TIMEOUT_MS` (default 60 s); timeout closes the request.
  `GOBLE_CUA_PORTAL_SOURCES=monitor|window` narrows source selection;
  `GOBLE_CUA_PORTAL_PERSIST_MODE=0|1|2` changes persistence (default 2).
- Portal state is persisted at `~/.goble/cua-portal.json`
  (`GOBLE_CUA_PORTAL_STORE` overrides) with mode 0600 and a single-use rotating
  restore token, granted devices/source types/cursor mode and last denial/error.
- `ScreenCast` streams are matched to AT-SPI window bounds by position/size;
  screenshots crop the target window, record screenshot-pixel mapping, and
  return `CAPTURE_OUTSIDE_STREAM` when the granted monitor/window does not
  cover the window. PipeWire frames are copied per frame into owned pixels and
  converted/cropped to RGBA before PNG encoding.
- Build the real capture path with `cargo build -p goble-cua --features
  wayland-pipewire` (needs `libpipewire-0.3-dev` and clang/bindgen for
  `libspa-sys`). Without the feature the portal session/restore/input and
  AT-SPI work, and capture returns `PIPEWIRE_UNAVAILABLE` honestly.
- Portal input is system-level (level 1). `click`/`drag`/`scroll`/`mouseMove`/
  `toggleMouse` require `useSystemPointer: true`, and keyboard/`typeText`/
  `pressKey`/`sendKeyEvent`/`paste` require `useSystemInput: true`; all require
  host `[cua] allow_system_input = true` and helper `--allow-system-input`.
  Held keys/buttons are tracked and released by `releaseHeldInputs`/EOF.
- Limitations: Wayland has no window-directed background input, no portal
  `activate`/`show`, and no window-id-aware compositor capture; `paste` types
  text via keysyms rather than replacing the desktop clipboard; rich HTML
  clipboard and AT-SPI text offset byte/character verification remain open.

## macOS backend details

- The Swift 6 native helper source is reused from the MIT-licensed DSH macOS
  computer-use helper with attribution/licenses under
  `crates/goble-cua/native/macos/` (`ATTRIBUTION.md`, `LICENSE.dsh`,
  `LICENSE.cua-driver`, `LICENSE.computer-use-icon`) and in
  `THIRD-PARTY-NOTICES.md`. Native AXUIElement/CoreGraphics/ScreenCaptureKit/
  AppKit machinery stays in Swift; no Apple frameworks are linked into Rust.
- `scripts/build-macos-cua-helper.sh` builds and signs the standalone app
  (hardened runtime, `codesign --verify --strict`, content-addressed
  generations + `current.json`). `goble-cua-helper.app` / dev variant keep
  their own bundle identity, standalone copy under
  `~/Library/Application Support/Goble/Computer Use/`, shared socket under
  `/tmp/goble-cua-<uid>` and lazy relaunch handling.
- The Rust provider (`src/backend/macos/`) adapts the shared protocol:
  screenshot-pixel absolute coordinates (and relative 0–999 coordinates) map
  to macOS window points, snapshots are tracked per `getState`, `getActionSchema`
  is synthesized from `listActions`, permissions report helper identity/status,
  permission prompts use the helper's native drag guide + app icon, and
  `getHeldInputs`/`releaseHeldInputs` track/release keys and mouse buttons.
- Background paths use AX actions and window-directed PID input with no cursor
  movement. Explicit `activate` is level 2, `show` is level 3, and
  `useSystemPointer`/`useSystemInput` are level 1 and gated by host policy plus
  `--allow-system-input`. macOS keyboard input targets the selected app's
  current focus (App-level); `windowId` on keyboard/paste calls is accepted and
  dropped because DSH macOS follows app focus.
- Session lock, window-changed/stale-snapshot checks, ScreenCaptureKit window
  geometry validation, app icons and screen/permission status come from the
  Swift helper; the provider also serializes desktop operations with
  `goble-cua-desktop-macos.lock` and relaunches a dead proxy on the next
  request without replaying uncertain input.
- Local macOS verification (not runnable on Linux): `scripts/verify-macos-cua.sh`
  builds/signs the app, runs Swift unit tests, packaged protocol smoke
  (`native/macos/tests/smoke.py`), Rust tests with the built helper, and the
  Rust-helper → Swift-helper bridge smoke (`native/macos/tests/bridge_smoke.py`).
  On Linux the pure-Rust macOS adapter is compiled and tested against a fake
  JSONL helper (`tests/macos_adapter.rs`).

## Windows backend details (TODO JT3)

### Reused MIT helper and attribution

The Windows engine is a separate `.NET` executable derived from the
MIT-licensed DeepSeek Harness Windows helper source
(`@deepseek-ai/dsh-cua-windows` `native/`), vendored with attribution under
`crates/goble-cua/native/windows/`:

- `LICENSE-DSH-MIT` — upstream MIT license (Copyright (c) 2026 DeepSeek).
- `NOTICE.md` — exact upstream location/commit and the list of Goble
  modifications.
- `entry/` — UIA/Win32/WGC helper source (renamed output
  `goble-cua-windows.exe`), with Goble additions in `GobleInput.cs`,
  `GobleOperations.cs` and `GobleServer.cs`.
- `protocol/`, `tests/`, `desktop-tests/` — upstream protocol helpers, portable
  checks, and the private WinForms desktop fixture.
- `THIRD-PARTY-NOTICES.md` at the repository root records the vendored source.

On Windows, Rust `crates/goble-cua/src/backend/windows.rs` implements the
`CuaBackend` trait over a child-process client (`--goble-stdio`) of that
helper. `goble-cua-helper.exe` still speaks the one Goble JSONL protocol to the
host; `goble-cua-windows.exe` is an internal native engine, not a second tool
surface. The upstream DSH `--serve`/`--shared-server`/`--bridge` modes remain in
the copied source for upstream compatibility but Goble uses the direct
stdio mode.

### Discovery, identities and selection

- `listApps` / `findApps` enumerate the current user's Shell AppsFolder catalog
  (the `Get-StartApps` scope) merged with accessible running top-level
  windows, matching DSH semantics. App IDs are AUMIDs; an executable path is
  the fallback identity when Windows supplies no AUMID. Running state means an
  associated accessible window was found.
- `getApp` accepts an exact AUMID from `listApps` or an existing absolute
  `.exe` path. It returns the authorization identity used by the host consent
  store (`windows:aumid` or `windows:exe` hash, `executablePath` when known,
  `persistable: true`); it selects but does not launch or activate.
- `launchApp` dispatches through the Explorer Shell (without foregrounding),
  waits for new windows, and reports `dispatched`; `activate` is level 2
  (`FOREGROUND_DENIED` when Windows refuses foreground); `show` is level 3
  (`ShowWindowAsync(SW_SHOW)` without activation, `WINDOW_NOT_FOUND` /
  `AMBIGUOUS_WINDOW` for absent/ambiguous defaults).
- Window IDs are opaque decimal HWND strings. Each operation revalidates that
  the window still exists, belongs to the selected AUMID/exe, and that the
  owning process/start time is unchanged; stale windows return `WINDOW_CHANGED`
  and remove their snapshots.

### UIA tree, snapshots, actions and text

- `getState` reads a window-scoped UI Automation tree (ControlView) with
  opaque slash-separated RuntimeId element IDs (`"12/345/6"`), defaults
  2000 nodes / depth 25 (per-read `maxElements` 1–10000, `maxDepth` 1–100,
  `includeMenus`, `details`), and `truncated` when limits cut the tree.
  Windows has no app-level accessibility (`appLevelAccessibility: false`).
- Snapshots are scoped to the selected window and invalidated by a new read or
  window change; old snapshot/element IDs return `STALE_SNAPSHOT` /
  `INVALID_ELEMENT`. Element IDs are retained UIA references only for that
  snapshot.
- `listActions` returns case-sensitive `Pattern.Action` names
  (`Invoke.Invoke`, `Value.SetValue`, `Toggle.Toggle`, `SelectionItem.Select`,
  `ExpandCollapse.Expand`, `RangeValue.SetValue`, `ScrollPattern.*`,
  `Transform.*`, `Window.*`, …). `performAction` dispatches the exact action
  with a validated argument; `invoke` picks the default pattern;
  `setValue` uses Value/RangeValue; `selectText` uses TextPattern literal
  matching with prefix/suffix context and `text`/`cursor_before`/`cursor_after`
  modes; `getActionSchema` exposes descriptors and the four disruption levels.

### Screenshots

- `screenshot` uses Windows Graphics Capture for the explicit window, excludes
  the cursor, encodes PNG, and returns `pixelWidth`/`pixelHeight`, window
  `bounds`, `windowId` and coordinate metadata (`window-pixels` in the native
  result). Capture fails honestly when WGC is unsupported; a size/DPI change
  during capture returns `WINDOW_CHANGED`. `permissionStatus` reports
  `captureAvailable`, `sessionLocked`, `elevated`, `systemInputAllowed` and
  helper diagnostics. `requestPermission`/`openPermissionSettings` return
  structured "no per-permission Windows pane" responses rather than pretending
  a macOS-style toggle exists.

### Background-first input, system input, held release and gaps

- Default input is **window-message background input** (`PostMessage` to the
  target window/child control at the mapped point) with no cursor movement and
  no foreground requirement: `mouseMove` (hover route uses the shared
  non-system `accessibility` value), `click` (element or screenshot-pixel/
  relative coordinates, double click, modifiers, hold), `drag`, `scroll`,
  `toggleMouse`, `pressKey` (key chords), `sendKeyEvent` (down/up),
  `typeText` (`WM_CHAR`), and `paste` (system clipboard set on the STA thread,
  then `WM_PASTE` for edit controls or background Ctrl+V messages).
- Explicit **system input** (`useSystemPointer: true` on pointer operations,
  including `scroll`, or `useSystemInput: true` on keyboard/paste operations)
  uses the retained DSH `SendInput` paths, requires the target/foreground/hit
  checks, requires
  `[cua] allow_system_input = true` on the host and `--allow-system-input` on
  both helpers, and returns `SYSTEM_INPUT_DISABLED` otherwise; sub-agents are
  refused by host policy.
- Held input: background `sendKeyEvent`/`toggleMouse` downs and system
  `SendInput` downs are tracked; `getHeldInputs` lists `keys`/`buttons`/`count`;
  `releaseHeldInputs` (and aliases) posts the matching up messages or releases
  SendInput state; helper EOF/exit cleanup releases anything left held.
- Input gaps: a configurable delay between synthetic events
  (`--input-gap-ms`, default 4 ms, override with `GOBLE_CUA_INPUT_GAP_MS`) and
  drag `durationMs`/`steps` pacing plus `--text-event-interval-ms` keep
  window-message input from arriving in an unprocessable burst.
- Session lock: WTS session state + input desktop detection reports
  `sessionLocked` in `getCapabilities`/`permissionStatus` and refuses
  observation/input with `SESSION_LOCKED` while locked/disconnected.
  Operations share a per-session desktop lock file
  (`goble-cua-windows-desktop-<session>.lock`, `DESKTOP_BUSY` after 5 s), and
  each request is serialized with a 60 s timeout and cleanup grace.

### Windows limitations

- Window-message input is best-effort by nature: some UWP/store, DirectInput,
  game, elevated, or protected applications only accept real system input and
  may ignore `WM_*` messages. Escape hatches are explicit level-1 system input
  with the target foreground (and the host approval flags), or AX patterns.
- Background clicks do not perform the topmost/obscured pointer hit test that
  the system-pointer path does; they direct messages inside the selected
  window tree. System pointer clicks/drags still require foreground and hit
  testing, and drag checks only the start point like DSH.
- `findApps` is implemented as a sorted, case-insensitive match over the
  AppsFolder/running-window catalog; Windows selector matching in `getApp` is
  exact AUMID or exact absolute `.exe`, as in DSH.
- Background paste chooses `WM_PASTE` for classic edit/RichEdit controls and
  Ctrl+V key messages otherwise; observe the result before continuing.
- Windows helper packaging is now part of the release installer: both
  `goble-cua-helper.exe` and `goble-cua-windows.exe` are installed beside the
  app. The helper requires Windows 10 build 19041+ and an unlocked interactive
  desktop; WGC capture also needs graphics support. Release installer contents
  are covered by the packaging contract test; live UIA qualification still
  requires a Windows desktop.

## Build and test plan for Windows

Remote Linux cannot execute UIA/Win32; it verifies the common Rust crate and
protocol, can cross-check the Rust Windows backend compile, and can compile the
C# helper with `EnableWindowsTargeting=true`. Real UIA/window/capture/input
behavior is verified on Windows CI and/or a local interactive Windows VM.
No release is produced by this phase.

### 1. Linux/common (this phase, required gate)

```sh
cargo test -p goble-cua
cargo check -p goble-cua --target x86_64-pc-windows-gnu   # Rust cfg(windows) check
cargo test -p goble-core --lib cua                       # host tool/policy/consent
```

With a .NET 10 SDK on Linux (optional compile check):
`dotnet restore crates/goble-cua/native/windows/cua-windows.slnx --locked-mode -p:EnableWindowsTargeting=true`,
`dotnet build crates/goble-cua/native/windows/entry/CuaWindows.csproj -p:EnableWindowsTargeting=true`,
and `dotnet run --project crates/goble-cua/native/windows/tests/Protocol.Tests.csproj`.

Covered without a Windows desktop: protocol/error envelopes, four disruption
levels, system-input gating (host + helper server), Windows AUMID/executable
identity hashes, session/persistent consent grants and revocation, helper
result/parameter wire shapes, and Linux/Xvfb backend smoke.

### 2. Windows CI (`.github/workflows/ci.yml`, job `desktop-platform-unit-windows`; full qualification template in `docs/cua-windows-ci.yml`)

- `windows-latest` job (`desktop-platform-unit-windows` in `ci.yml`):
  checkout; restore vendored terminal dependency;
  install Rust stable + .NET 10; restore locked C# solution; run
  `Protocol.Tests` (portable admission/framing/text/HTML checks);
  `dotnet publish entry/CuaWindows.csproj --runtime win-x64 --self-contained true`
  into `target/debug` (and optionally `win-arm64`); build Rust
  `goble-cua-helper.exe`; run `cargo test -p goble-cua` so the helper process
  test exercises the packaged `.NET` helper on Windows and the opt-in live
  desktop smoke is available when a runner has an interactive desktop. The CI
  workflow also runs the common Linux tests for `goble-cua` and `goble-core`.
- Builds are unsigned test artifacts; the workflow does not release or sign.

### 3. Local Windows VM verification (interactive desktop)

1. Sign in to an unlocked interactive Windows 10 19041+/11 desktop session
   (not a service session; WGC capture needs a desktop/GPU).
2. From the repo root:
   ```powershell
   ./scripts/cua-windows-build.ps1 -TargetRelease
   cd crates\goble-cua\native\windows
   dotnet run --project tests\Protocol.Tests.csproj --configuration Release
   ```
   The build script restores/tests the C# helper, publishes
   `target\release\goble-cua-windows.exe`, and builds
   `target\release\goble-cua-helper.exe`.
3. Run the automated desktop fixture/contract checks:
   ```powershell
   cd <repo root>
   cargo test -p goble-cua --release
   $env:GOBLE_CUA_WINDOWS_DESKTOP_TEST = '1'
   $env:GOBLE_CUA_WINDOWS_FIXTURE = '<repo>\target\release\goble-cua-desktop-fixture.exe'
   cargo test -p goble-cua --release --test windows_smoke -- --nocapture
   ```
   (The fixture is published from
   `crates/goble-cua/native/windows/desktop-tests/DesktopFixture.csproj`.)
   The opt-in smoke checks helper capabilities/permission status, AppsFolder
   discovery, exact AUMID/exe selection, window enumeration/HWND identity,
   UIA `getState`/element snapshot, screenshot capture, background click/type/
   key/scroll/drag without moving the cursor, held-input release, and the
   system-input gate (disabled unless explicitly enabled).
   `scripts/verify-windows-cua.ps1 -TargetRelease -RunDesktopFixture` wraps
   the build, portable tests, packaging artifact checks and live fixture smoke
   and writes `target/**/cua-windows-qualification.json` evidence. The CI
   workflow exposes the same live smoke as a manual `qualify_desktop` dispatch
   input; no qualification result is claimed until it is run on a Windows
   interactive desktop.
4. Manual/real-application spot checks: select a visible app with `listApps` +
   `getApp` (`consent = "always"` for the test profile), exercise
   `listWindows`/`getState`/`screenshot`, then background input while the app is
   behind another window and confirm the cursor/foreground do not change;
   verify `activate` changes foreground, `show` restores minimized windows,
   `getHeldInputs`/`releaseHeldInputs` clear held keys/buttons, locked-session
   refusal, and WGC capability reporting on a headless/unsupported session.
5. Run the same matrix on arm64 if available (`-Arch arm64` and
   `--runtime win-arm64`), and record results in the PR/issue; do not publish a
   release.

## Tests

- `goble-cua`: protocol roundtrip/validation, vocabulary + four levels,
  system-input policy gating (host + helper), consent/revocation persistence,
  D-Bus marshal roundtrip, helper process JSONL roundtrip, macOS adapter tests
  (coordinate conversion, stale snapshots, held inputs, relaunch, permission
  payloads, error mapping) and conditional Xvfb smoke test (window discovery,
  screenshot, background click, relative hover, system-input rejection),
  Windows identity/consent/wire-shape contract tests (`windows_contract.rs`).
- Windows helper (`.NET`): `Protocol.Tests` portable admission/framing/selection/
  keyboard/HTML checks plus the private WinForms fixture for live desktop
  verification.
- `goble-core`: `[cua]` config parse/defaults, tool discovery admission,
  in-process policy/consent gating, audit log, and `computer_use` dispatch
  through `execute_tool_call`.
- Desktop UI: Plugins entry and surface save/reset.

No release is produced by this phase.
