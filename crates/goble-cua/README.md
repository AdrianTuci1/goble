# goble-cua

Full-Rust computer-use foundation for Goble: one JSON protocol, one helper
process, and compile-time per-OS native backends.

## Processes and protocol

- Library crate `goble-cua` (host client, consent store, policy, protocol,
  server dispatch, native backends).
- Separate helper binary `goble-cua-helper` (`src/bin/goble-cua-helper.rs`).
- Transport is JSON Lines on stdin/stdout: requests are
  `{"id":"...","method":"...","params":{...}}`; replies are
  `{"id":"...","result":...}` or
  `{"id":"...","error":{"code":"...","message":"..."}}`. A host cancel frame
  `{"type":"cancel","id":"..."}` is accepted.
- The same operation vocabulary is used on every OS:
  `getCapabilities`, `listApps`, `findApps`, `getApp`, `launchApp`, `activate`,
  `show`, `listWindows`, `getState`, `listActions`, `getActionSchema`,
  `performAction`, `invoke`, `setValue`, `selectText`, `toggleMouse`,
  `mouseMove`, `click`, `drag`, `scroll`, `pressKey`, `sendKeyEvent`,
  `typeText`, `paste`, `screenshot`, plus native-only `permissionStatus`,
  `requestPermission`, `openPermissionSettings`, `getHeldInputs`,
  `releaseHeldInputs` (and DSH cleanup aliases).
- `goble-cua-helper --allow-system-input` is the only way to enable level 1
  physical/system input in the helper; the host passes that flag only when
  `[cua] allow_system_input = true`. Background/window-directed paths never
  move the cursor.

## Four disruption levels

| Level | Key | Meaning |
| --- | --- | --- |
| 1 | `system_input` | Physical cursor/keyboard (XTEST / CGEvent / SendInput). Disabled by default, explicit approval, never in sub-agents. |
| 2 | `foreground_activation` | Explicit `activate` (changes the user's focused app). |
| 3 | `window_restore` | `show` restores/unminimizes without foreground activation. |
| 4 | `background` | Default: AT-SPI AX invoke/set/select, window-directed input, screenshots with no cursor move. |

## Security and semantics

- Per-application consent store (`ConsentStore`, JSON + advisory lock +
  atomic 0600 writes) with session grants, persistent grants, denials,
  revocation generations and `retry_approval`. Host config consent mode is
  `ask` (require saved grant), `always` (grant on selection) or `deny`.
- Host checks policy and consent before dispatch; helper also enforces its
  system-input flag.
- X11 screen-lock detection via MIT-SCREEN-SAVER where available; macOS uses
  the native helper's session-lock check.
- Shared-desktop concurrency through a per-display/per-desktop advisory file
  lock around activation/capture/input (`DESKTOP_BUSY` after 5 s contention).
- Input tracking and `getHeldInputs` / `releaseHeldInputs`; helper releases
  remaining keys/buttons on EOF/exit.
- Snapshot IDs expire on the next `getState` for the application handle;
  stale snapshot reads return `STALE_SNAPSHOT`; windows that disappear or
  change geometry return `WINDOW_CHANGED`; absolute pixel input requires a
  screenshot and relative input requires an AX observation or screenshot.

## Linux backend (this phase)

Implemented in `src/backend/linux/`:

- **X11** (`x11.rs`, pure Rust via `x11rb`, no C dev headers needed):
  - EWMH window discovery (`_NET_CLIENT_LIST`, `_NET_ACTIVE_WINDOW`,
    `_NET_WM_STATE`, `_NET_WM_DESKTOP`, `_NET_WM_PID`, `WM_CLASS`,
    `_NET_WM_NAME`) with a root-tree fallback for bare X servers without a WM.
  - Installed `.desktop` discovery (`findApps`), running app grouping by PID,
    `getApp` consent identity by canonical executable path (fallback WM_CLASS),
    and `launchApp` spawning the desktop entry executable.
  - Window screenshot via `XGetImage` with a root-window crop fallback, PNG
    encoding, screenshot-pixel coordinate metadata.
  - Window-directed background input through `XSendEvent` (deepest child at
    point, ButtonPress/Release, MotionNotify, KeyPress/Release, double click,
    modifiers, holdMs, drag, scroll buttons 4–7).
  - Opt-in XTEST system input when `--allow-system-input` is set.
  - Clipboard `paste` via temporary CLIPBOARD selection ownership, serving
    SelectionRequest for `UTF8_STRING`/`TEXT`/`TARGETS`/`text/html`, sending
    Ctrl+V window-directed, restoring the previous selection owner, and
    reporting `PASTE_NOT_CONSUMED` on timeout.
  - AT-SPI accessibility over a minimal pure-Rust D-Bus client (`dbus.rs`,
    `atspi.rs`): tree projection with opaque element IDs, actions/invoke,
    setValue (Value/EditableText), selectText with prefix/suffix and cursor
    modes, action schema.
- **Wayland**: detects session type and probes
  `org.freedesktop.portal.Desktop` availability; reports AT-SPI accessibility
  honestly, supports AT-SPI app/window observation when available, and reports
  screen capture/input unsupported with an explicit `platformStatus` and
  `UNSUPPORTED_ON_WAYLAND` (no pretend X11 capture/input). A real
  ScreenCast + RemoteDesktop/PipeWire session is next-phase work.

## macOS backend

Implemented in `src/backend/macos/` as a pure-Rust provider over the bundled
MIT-licensed DSH Swift helper:

- The Swift 6 helper source, `Info.plist`, icon, build script and Swift tests
  live under `native/macos/` with attribution in `ATTRIBUTION.md` and
  `THIRD-PARTY-NOTICES.md`. It is packaged as a standalone signed `.app`
  (`goble-cua-helper.app`, display name `Goble Computer Use`, bundle id
  `com.goble.computer-use`, dev variant `goble-cua-helper-dev.app`) so
  Accessibility + Screen Recording TCC grants belong to the helper, not the
  host app.
- Native AX tree with element IDs/snapshots/actions/value/text selection, app
  discovery + running apps + launched-app background opening, window
  enumeration with global points and Space flags, ScreenCaptureKit window
  screenshots with coordinate metadata, window-directed background input (no
  cursor), explicit `useSystemPointer`/`useSystemInput` opt-in (level 1),
  activation (level 2), restore (level 3), background-first AX/input (level 4),
  paste menu routing, scroll/drag/pressKey/typeText/sendKeyEvent, held-input
  tracking/release, session-lock checks, window-changed/stale-snapshot checks,
  permission status/request/settings, app icons and native permission prompts.
- The Rust adapter speaks JSONL to the Swift helper's stdio proxy, maps
  screenshot-pixel coordinates to macOS window points, normalizes results and
  error codes, synthesizes `getActionSchema`, enforces Goble policy/held-input
  semantics, serializes desktop operations with a shared lock, and lazily
  relaunches a dead proxy without replaying uncertain input.
- Build/verify on macOS only (Swift/Apple frameworks are unavailable on Linux):
  `scripts/build-macos-cua-helper.sh` and `scripts/verify-macos-cua.sh`; see
  `native/macos/README.md`. The Rust adapter itself is compiled and tested on
  Linux against a fake JSONL helper (`tests/macos_adapter.rs`).

### Stubbed / next phase

- **Wayland portal ScreenCast + RemoteDesktop**: not implemented; only portal
  presence detection and clear capability reporting plus AT-SPI observation.
- **macOS desktop end-to-end qualification**: real AX/capture/input behavior
  requires granting Accessibility + Screen Recording to the built helper app in
  a logged-in macOS desktop session and running `scripts/verify-macos-cua.sh`
  plus targeted desktop fixtures; release signing/notarization is deferred to
  the release pipeline.
- **Windows backend (TODO JT3)**: implemented via the separately packaged,
  MIT-DSH-derived `.NET`/UIA helper `goble-cua-windows.exe` (source under
  `native/windows/`, attribution in `native/windows/NOTICE.md` and
  `THIRD-PARTY-NOTICES.md`). Rust `src/backend/windows.rs` is
  `cfg(target_os = "windows")` only and is a client over the helper speaking
  the same Goble JSONL protocol; `goble-cua-helper` remains the one tool/runtime
  surface. See `docs/computer-use.md` for discovery/AUMID identities, UIA,
  WGC screenshots, background window-message input, explicit SendInput system
  input, held input release, input gaps, session lock, limitations and the
  Windows CI/local VM plan. Linux builds compile only the common crate and do
  not compile UIA.
- **AT-SPI text offsets** use byte offsets from `GetText`; some toolkits may
  report character offsets — verify on target desktops.
- **Clipboard HTML** is exposed as a target but treated as text payload for
  the common paste path; rich HTML clipboard serialization needs portal/toolkit
  verification.
- **Screenshot image delivery into the model transcript** is not yet wired in
  Goble's core harness (the tool returns the protocol PNG result; image
  attachment admission is a separate UI/session phase).
