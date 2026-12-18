# Goble Windows CUA helper — DSH attribution

This directory contains the Windows computer-use helper engine adapted from the
MIT-licensed DeepSeek Harness (DSH) package `@deepseek-ai/dsh-cua-windows`
(`packages/experimental/cua-windows/native`, version `0.2.2-rc.5`, DSH source
commit `2e39e70496aa02986ca6a820c5d497e816b69d7e`).

- Upstream copyright: Copyright (c) 2026 DeepSeek
- Upstream license: MIT, copied verbatim in [`LICENSE-DSH-MIT`](LICENSE-DSH-MIT)
- Upstream source: `packages/experimental/cua-windows/native/{entry,protocol,tests,desktop-tests}`
  and `Directory.Build.props`, `cua-windows.slnx`, `protocol.schema.json`.

## What was reused

The `.NET`/Win32/UI Automation/Windows Graphics Capture helper machinery is
reused as a separate native helper executable:

- `protocol/` — strict JSONL admission/framing/selection/formatting helpers.
- `entry/` — AppsFolder discovery, HWND/window identity resolution, UI
  Automation tree/snapshots/actions, Windows Graphics Capture screenshots,
  Shell launch, clipboard and SendInput system-input primitives.
- `tests/` and `desktop-tests/` — portable protocol checks and the private
  WinForms fixture used for live Windows desktop verification.

The original DSH `--serve` / `--shared-server` / `--bridge` modes remain in the
source for upstream compatibility. Goble's Rust `goble-cua-helper` talks to the
renamed `goble-cua-windows.exe` process over the same Goble JSONL protocol.

## Goble modifications

All modifications are confined to the Goble integration and are documented
here so upstream diffs remain reviewable:

- `entry/CuaWindows.csproj`: assembly output renamed to `goble-cua-windows`.
- `desktop-tests/DesktopFixture.csproj`: fixture assembly output renamed to
  `goble-cua-desktop-fixture` for Goble smoke scripts; fixture behavior is
  unchanged from upstream.
- `entry/Applications.cs`: application authorization identity now matches
  Goble's `sha256("windows:aumid:" + AUMID)` / `sha256("windows:exe:" + path)`
  scheme and applications are persistable for remembered/session consent.
- `entry/DesktopWindows.cs`: AppsFolder catalog discovery is exposed to the
  Goble `findApps` adapter.
- `entry/ClipboardPaste.cs`: clipboard publishing helper is reusable by the
  Goble background paste path.
- `entry/Input.cs`: key/button resolution and release helpers exposed for
  background/system held-input tracking and target-layout key mapping.
- `entry/Win32.cs`: window-message, child-window hit-test/coordinate-map,
  class-name and scan-code P/Invokes added.
- `entry/GobleInput.cs` (new): window-message background input with no cursor
  movement (mouse, keyboard, drag, scroll, paste, held-input tracking/release,
  input gaps) and explicit SendInput system-input tracking.
- `entry/GobleOperations.cs` (new): Goble protocol operations over the retained
  helper engine, including `findApps`, `getActionSchema`, `requestPermission`,
  `getHeldInputs`/`releaseHeldInputs`, relative coordinates, background-first
  default routes and capability/permission payloads.
- `entry/GobleServer.cs` (new): direct `--goble-stdio` JSONL server with the
  Goble envelope, desktop lock, request timeout and cleanup.
- `entry/Program.cs`: adds the `--goble-stdio` entry point while preserving the
  upstream DSH launch modes.

No upstream DSH runtime/Node code is copied; only the Windows native helper
source and license notice are vendored, as approved for Goble TODO JT3.
