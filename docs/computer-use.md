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
| macOS | Declared in the same protocol/trait (`PLATFORM_PENDING`); signed `.app` helper phase (JT2) pending. |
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

## Tests

- `goble-cua`: protocol roundtrip/validation, vocabulary + four levels,
  system-input policy gating (host + helper), consent/revocation persistence,
  D-Bus marshal roundtrip, helper process JSONL roundtrip, conditional Xvfb
  smoke test (window discovery, screenshot, background click, relative hover,
  system-input rejection).
- `goble-core`: `[cua]` config parse/defaults, tool discovery admission,
  in-process policy/consent gating, audit log, and `computer_use` dispatch
  through `execute_tool_call`.
- Desktop UI: Plugins entry and surface save/reset.

No release is produced by this phase.
