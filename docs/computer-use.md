# Computer Use (goble-cua)

Goble's computer-use foundation lives in `crates/goble-cua` with a separate
helper binary `goble-cua-helper`. One JSON protocol (`method`/`params`
requests, `result`/`error` responses) is shared by every platform backend, and
one trait (`CuaBackend`) drives the helper dispatch. The codebase compiles one
native backend per OS with `cfg(target_os)`; there is no duplicated per-OS
helper.

## Status

| Platform | Status |
| --- | --- |
| Linux X11 | Implemented: EWMH app/window discovery, AT-SPI AX tree, XGetImage screenshots, background window-directed input, opt-in XTEST system input, clipboard/paste, scroll/drag, consent/policy gating, locks, snapshots, held-input release. |
| Linux Wayland | Partial: AT-SPI observation + xdg-desktop-portal presence reported; ScreenCast/RemoteDesktop capture/input session not implemented and reported unsupported (`UNSUPPORTED_ON_WAYLAND`). |
| macOS | Implemented: Rust provider over the bundled signed MIT-licensed DSH Swift helper app (`goble-cua-helper.app`); native AX/CoreGraphics/ScreenCaptureKit/AppKit helper with TCC identity, permission prompts/status, app icons, window Space flags, screenshots with coordinate metadata, window-directed background input, opt-in system pointer/keyboard input, held-input release, session lock, stale/window-changed checks. Build/verify on macOS with `scripts/verify-macos-cua.sh`. |
| Windows | Declared in the same protocol/trait (`PLATFORM_PENDING`); UIA/Win32 helper phase (JT3) pending. |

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
`releaseHeldInputs`.

Application access is checked against the per-app consent store before any
app-scoped observation, capture, activation or input. `getApp` returns an
authorization identity (executable path/desktop id/AT-SPI name hash); `ask`
requires a saved grant, `always` records one, `deny` refuses all. Revocation
invalidates old handles (`APP_ACCESS_REVOKED`).

## Disruption levels

1. **Level 1 — system input** (`useSystemPointer` / `useSystemInput`):
   physical pointer/keyboard; disabled by default, requires
   `allow_system_input = true`, explicit per-call flag, host policy, helper
   `--allow-system-input`, and is forbidden in sub-agents.
2. **Level 2 — foreground activation**: explicit `activate` only.
3. **Level 3 — window restore**: `show` restores/unminimizes without activation.
4. **Level 4 — background**: default AX `performAction`/`invoke`/`setValue`/
   `selectText` and window-directed input with no cursor movement.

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

## Tests

- `goble-cua`: protocol roundtrip/validation, vocabulary + four levels,
  system-input policy gating (host + helper), consent/revocation persistence,
  D-Bus marshal roundtrip, helper process JSONL roundtrip, macOS adapter tests
  (coordinate conversion, stale snapshots, held inputs, relaunch, permission
  payloads, error mapping) and conditional Xvfb smoke test (window discovery,
  screenshot, background click, relative hover, system-input rejection).
- `goble-core`: `[cua]` config parse/defaults, tool discovery admission,
  in-process policy/consent gating, audit log, and `computer_use` dispatch
  through `execute_tool_call`.
- Desktop UI: Plugins entry and surface save/reset.

No release is produced by this phase.
