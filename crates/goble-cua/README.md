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
- **Wayland portal** (`portal.rs`, `pipewire_capture.rs`, `wayland.rs`):
  - Real xdg-desktop-portal combined ScreenCast + RemoteDesktop session:
    `RemoteDesktop.CreateSession` -> `SelectDevices` (keyboard/pointer +
    `persist_mode`/`restore_token`) -> `ScreenCast.SelectSources`
    (monitor/window, cursor mode) -> `RemoteDesktop.Start`, plus
    `ScreenCast.OpenPipeWireRemote` for the PipeWire fd. Request/Response
    signals, cancellation/denial recording, `Request.Close`, `Session.Close`
    and `Session::Closed` handling are implemented over the pure-Rust D-Bus
    client (Unix-fd SCM_RIGHTS passing included).
  - Durable portal state at `~/.goble/cua-portal.json` (override
    `GOBLE_CUA_PORTAL_STORE`, mode 0600): stores the single-use restore token,
    persisted permission mode, granted devices/source types/cursor mode, last
    session streams and error/denial records. Every Start rotates the token and
    a later connection sends it to `SelectDevices`; the session is closed on
    drop/rebuild.
  - `RemoteDesktop` input: absolute pointer motion/button (Linux evdev codes),
    discrete axis scroll, keyboard keysyms (including Unicode and modifier
    chords), held-key/button tracking and release. Input is system-level on
    Wayland (no window-directed background input exists): the normal click/
    drag/scroll/mouse/keyboard methods require `useSystemPointer` or
    `useSystemInput: true` (level 1: host `[cua] allow_system_input`,
    explicit helper `--allow-system-input`, no sub-agents). Without the flag
    they fail honestly with `BACKGROUND_INPUT_UNAVAILABLE` and point at AT-SPI
    AX actions instead.
  - PipeWire capture: optional `wayland-pipewire` Cargo feature links
    libpipewire-0.3 (`pipewire` crate) to connect the capture stream to the
    portal node, negotiate raw video (RGBA/RGBx/BGRx/BGRA/RGB/BGR), copy each
    dequeued frame into owned pixels, crop the target window from the portal
    stream mapping and encode PNG. Without the feature the portal session,
    restore/input and AT-SPI still work and capture fails honestly with
    `PIPEWIRE_UNAVAILABLE`. Build with
    `cargo build -p goble-cua --features wayland-pipewire` on systems with
    `libpipewire-0.3-dev` (and libclang/bindgen for `libspa-sys`).
  - Limitations: portal chooser selects monitors/windows at desktop level, so
    screenshots crop the target AT-SPI window bounds from the granted stream
    (outside the stream returns `CAPTURE_OUTSIDE_STREAM`); `activate`/`show`
    have no portal equivalent and remain unsupported on Wayland; clipboard
    paste types text via keysyms rather than modifying the desktop clipboard;
    portal input is global/system-level and follows the level-1 gate.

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

### Qualification status and remaining stubs

- **Wayland portal ScreenCast + RemoteDesktop**: implemented on Linux in pure
  Rust D-Bus plus optional PipeWire capture; the mock-portal session/restore/
  input/fd tests run on Linux. Live Wayland qualification needs an unlocked
  Wayland compositor with xdg-desktop-portal and PipeWire (not available in
  the container host); see `docs/cua-qualification.md` for exact blocked
  evidence.
- **macOS desktop end-to-end qualification**: real AX/capture/input behavior
  requires granting Accessibility + Screen Recording to the built helper app in
  a logged-in macOS desktop session and running
  `scripts/verify-macos-cua.sh --desktop-qualification --evidence <file>`; the
  AppKit fixture and script are in `native/macos/tests/desktop_qualify.py` /
  `DesktopFixture.swift`. Release signing/notarization is deferred to the
  release pipeline.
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
- **Screenshot image delivery** is wired: `computer_use` screenshot results are
  decoded, validated as PNG, written atomically to
  `<workspace>/attachments/cua-screenshot-*.png` (or `~/.goble/attachments`,
  mode 0600), stripped of inline base64, and returned with `savedPath`,
  `attachment` metadata and a markdown image link. The stored path is replayed
  into the model tool result as a `MessageImage` attachment (OpenAI-compatible
  endpoints receive a following user image_url part; Anthropic receives base64
  image blocks; Ollama receives its images list) and rendered in the expanded
  tool card. Remaining limit: providers/models without vision support will
  ignore or reject image parts; the tool result still names the attachment path.
