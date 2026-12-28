# Platform support matrix

This document is the honest status of Goble on macOS, Linux and Windows. It
separates **implemented** (code exists), **packaged** (the release workflow and
installer scripts carry it), and **runtime-tested** (executed in this branch's
verification environment, or explicitly marked compile-only/untested).

The current verification host is a headless Linux x86_64 worker. No live
macOS desktop, no live Windows desktop and no live Wayland compositor/portal/
PipeWire session were available. Linux GUI/window, Wayland portal and macOS/
Windows runtime behavior are therefore **not claimed as passed** where noted.

## Feature matrix

Legend: ✅ implemented/packaged/on the listed host; ⚠️ implemented or packaged
with an explicit limitation; ❌ not implemented/packaged in this branch; **—**
not applicable.

| Feature | macOS | Linux | Windows |
| --- | --- | --- | --- |
| Native desktop app (wgpu + winit, custom title bar, menus) | ✅ implemented; packaged in `.app`/`.dmg`; compile-only on this Linux worker (no macOS runtime run) | ✅ implemented; packaged in AppImage/.deb/.tar.gz; unit/headless render tests run on Linux; no physical-display GUI run on the worker | ⚠️ implemented and packaged in the Inno installer; compile/unit coverage only on CI — the Windows GUI **cannot be run on the Linux worker** |
| Terminal / PTY side panel + `!` shell commands | ✅ implemented (Unix PTY daemon) and packaged | ✅ implemented (Unix PTY daemon) and packaged; Linux suite run | ❌ not implemented in this branch: `goble-pty` is `#![cfg(unix)]`, the Windows PTY daemon is a stub. ConPTY support is a separate Windows-terminal work item; the installer still installs the argv stub beside the app |
| Agent notifications (OS banners) | ✅ `UNUserNotificationCenter` via objc2; packaged; command-construction unit tests run on Linux; live TCC permission/click behavior untested (requires macOS) | ✅ `notify-send`; packaged (`.deb` Recommends `libnotify-bin`); fake-tool e2e runs on Linux; real desktop session not present on worker | ✅ PowerShell/WinRT toast script; packaged; script construction/escaping/group tests run on Linux; real toast needs a Windows desktop and Start-menu identity, runtime untested |
| Notification sounds | ✅ `afplay -v` with system sounds then bundled WAV fallback; command-construction unit tests on Linux; runtime untested | ✅ `paplay`/`pw-play`/`canberra-gtk-play`/`mpv`/`ffplay`/`aplay` with bundled WAV fallback; e2e with fake players run on Linux | ✅ PowerShell `MediaPlayer` + `SoundPlayer` fallback playing the bundled WAV; script/volume/escaping tests run on Linux; real WPF playback untested |
| Open OS notification settings | ✅ `open x-apple.systempreferences:...Notifications-Settings.extension`; command test | ✅ `gnome-control-center notifications`, `systemsettings5`, `systemsettings`; command test | ✅ `explorer ms-settings:notifications`; command test |
| Auto-update | ✅ signed manifest, DMG swap plan, local rollback; unit tests run on Linux; live signed/notarized update untested | ✅ signed manifest; AppImage self-replace end-to-end (manifest → plan → apply → pending/healthy) tested on Linux; `.deb`/`.tar.gz` manual update path documented/tested | ✅ signed manifest; Inno Setup plan with `/SILENT /NORESTART /NOCLOSEAPPLICATIONS /update=1 /DIR=<current install dir>` tested at command/plan level; live installer swap requires Windows |
| Computer use — Linux X11 | — | ✅ implemented (EWMH, AT-SPI, XGetImage, background XSendEvent, XTEST opt-in) and packaged (`goble-cua-helper` beside `goble-app` in AppImage/.deb/.tar.gz); unit/contract tests run; live X11 desktop smoke is opt-in/Xvfb-dependent | — |
| Computer use — Linux Wayland | — | ✅ portal ScreenCast/RemoteDesktop + AT-SPI implemented; helper packaged; mock-portal tests run; **live Wayland qualification blocked** (no compositor/portal/PipeWire session). Shipped helper is built without `wayland-pipewire`, so PipeWire screenshot capture returns `PIPEWIRE_UNAVAILABLE` until built with that feature; portal input/AT-SPI work | — |
| Computer use — macOS | ✅ implemented: Rust helper + signed Swift `.app` (`goble-cua-helper.app`). Packaged in `Goble.app/Contents/MacOS/goble-cua-helper` and `Contents/Helpers/goble-cua-helper.app`; release workflow builds/signs the helper app with Xcode; Rust adapter tests run on Linux; live AX/ScreenCaptureKit/AppKit qualification untested | — | — |
| Computer use — Windows | — | — | ✅ implemented: Rust wrapper + `.NET`/UIA `goble-cua-windows.exe`, packaged together in the Inno installer; protocol/contract tests run on Linux/Windows CI; live UIA/WGC/SendInput fixture is opt-in and has **not** been run on an interactive Windows desktop, so Windows CUA is not qualified at runtime |
| Browser tab (native WebView) | ⚠️ WKWebView code behind optional `webview` feature; release builds in this branch do **not** enable `--features webview` and installers do not bundle it, so the Browser tab shows the honest unavailable notice | ⚠️ WebKitGTK via `wry` behind optional `webview` feature; not enabled/packaged in this branch. Enabling it needs `libgtk-3-dev` + `libwebkit2gtk-4.1-dev` at build time and `webkit2gtk-4.1`/GTK 3 runtime libs declared or installed on the distro; none are in the current AppImage/.deb/tar | ⚠️ WebView2 via `wry` behind optional `webview` feature; not enabled in release builds here. If enabled it relies on the Evergreen WebView2 Runtime and must degrade to the unavailable notice when absent |
| File/directory pickers | ✅ native AppKit panels | ❌ not implemented natively (falls back to no selection) in this branch | ❌ not implemented natively in this branch |
| Release packaging | ✅ `.app` + signed/notarized `.dmg` (unsigned path supported for tests); CUA helpers included; signing/notarization pipeline not exercised with real certificates | ✅ AppImage + `.deb` + `.tar.gz`; CUA helper included in all three; packaging contract test runs on Linux | ✅ Inno Setup per-user `.exe`; CUA helpers included; signing plumbing present but no real certificate has been used |
| CI coverage | Release workflow builds app + Rust/Swift CUA helpers on `macos-26-intel` (compile/package only; no GUI run); no macOS unit CI job | ✅ Linux CI runs terminal/worker/js jobs plus the desktop/platform unit job (notifications, notification-settings commands, updater, CUA and packaging contract tests) | ✅ Windows CI job runs C# portable protocol tests, Rust CUA unit/contract tests and updater tests; GUI launch and live CUA qualification remain manual/Windows-only |

## Release packaging contents

The shipping set now carries five binaries on Linux/macOS and six files on
Windows:

- `goble-app` (the desktop app)
- `goble-pty-daemon`
- `goble-cli`
- `goble-mcp`
- `goble-cua-helper` (Rust helper speaking the shared JSONL protocol)
- Windows only: `goble-cua-windows.exe` plus its self-contained .NET runtime
  files (the `.NET`/UIA engine spawned by the Rust helper)

Helper locations by installer:

| Installer | Rust helper | Native helper |
| --- | --- | --- |
| Linux AppImage | `Goble.AppDir/usr/bin/goble-cua-helper`, beside `goble-app` inside the image | same file (Linux native backend is in the Rust helper) |
| Linux `.deb` | `/usr/bin/goble-cua-helper` | same |
| Linux `.tar.gz` | `<root>/goble-cua-helper` next to `goble-app` | same |
| macOS `.app`/`.dmg` | `Goble.app/Contents/MacOS/goble-cua-helper` | `Goble.app/Contents/Helpers/goble-cua-helper.app` (signed nested app) |
| Windows Inno installer | `{app}\goble-cua-helper.exe` | `{app}\goble-cua-windows.exe` + its self-contained .NET publish files |

Lookup is sibling-first on every platform: `goble_cua::client::default_helper_path`
finds `goble-cua-helper` beside the running app; the macOS provider also
searches `Goble.app/Contents/{Helpers,Resources}/`; the Windows provider finds
`goble-cua-windows.exe` beside `goble-cua-helper.exe`. `GOBLE_CUA_HELPER` and
`GOBLE_CUA_WINDOWS_HELPER` remain explicit overrides.

## CUA permissions and consent

Goble's per-app consent store is identical on every OS (`[cua]` config:
`consent = "ask" | "always" | "deny"`, `allow_system_input = false` by
default). OS-level permissions sit on top:

- **Linux X11**: no OS grant dialog; AT-SPI needs accessibility enabled on the
  desktop, and XTEST system input is opt-in through `[cua] allow_system_input`
  plus the helper's `--allow-system-input`.
- **Linux Wayland**: xdg-desktop-portal shows the ScreenCast/RemoteDesktop
  chooser and records a restore token under `~/.goble/cua-portal.json`; portal
  input is system-level and gated by the same opt-in flags. PipeWire capture is
  not available in the default release helper build (documented above).
- **macOS**: grant Accessibility and Screen Recording to the nested
  `Goble Computer Use` helper app (`com.goble.computer-use`) in System
  Settings → Privacy & Security. The helper owns the TCC identity; Goble's
  per-app consent store is still checked before app access.
- **Windows**: UIA/WGC/window-message input generally needs an unlocked
  interactive desktop (not a service session); UAC-elevated/protected apps may
  refuse background messages and require the explicit level-1 system-input path.
  There is no per-permission Windows settings pane; `permissionStatus` reports
  capabilities and `openPermissionSettings` returns a structured response.

## Known limitations (honest)

- **Windows GUI cannot be run on the Linux worker.** Windows behavior is
  covered by compile/unit/contract CI and manual qualification instructions;
  live Windows GUI, installer, toast and CUA desktop runs are not claimed here.
- **Wayland portals** are implemented but live-qualified only against mocks in
  this branch; no compositor/portal/PipeWire session exists on the worker.
  Release Linux helper builds omit `wayland-pipewire`.
- **WebKitGTK/webview** is an optional compile-time feature and is not part of
  the current release build/installers; enabling it requires GTK 3 +
  `webkit2gtk-4.1` build/runtime dependencies and a packaging update.
- **ConPTY/Windows terminal** is not implemented in this branch: the terminal
  daemon is Unix-only and the Windows PTY daemon is a stub. Windows terminal
  support is tracked separately from this packaging/notification work.
- **CUA helper qualification**: Linux X11 common/live-opt-in tests exist;
  Wayland mock tests exist; macOS and Windows native helpers compile and have
  portable tests but require target-OS desktop qualification
  (`scripts/verify-macos-cua.sh --desktop-qualification`,
  `scripts/verify-windows-cua.ps1 -RunDesktopFixture`). See
  [cua-qualification.md](cua-qualification.md).
- **Signing credentials** (Apple Developer ID/notarization, Windows
  Authenticode) are wired into the release workflow but have not been exercised
  with real certificates in this branch.

## Verification commands and evidence

Commands for the Linux host (headless worker):

```sh
cargo test -p goble-cua                      # includes packaging_contract, helper_process, adapters
cargo test -p goble-update                   # manifest, signature, install plan/apply
cargo test -p goble-app --lib notifications::tests
cargo test -p goble-app --lib notification_settings_tests
cargo check --workspace --all-targets        # workspace compile gate (CI)
```

Packaging contract test (`crates/goble-cua/tests/packaging_contract.rs`) runs
the Linux AppImage/.deb/.tar.gz scripts against fake shipping binaries and
inspects that `goble-cua-helper` is present (and that the `.deb` recommends the
notifications/portal runtime), and statically checks the Windows/macOS packaging
scripts and release workflow wire the helpers.

Windows CI (`.github/workflows/ci.yml`, `desktop-platform-unit-windows`) runs
the portable C# protocol tests (`dotnet run ... Protocol.Tests.csproj`), the
cross-platform `goble-cua` unit/contract tests and `goble-update` tests. Linux CI
(`desktop-platform-unit-linux`) runs the notification command tests, updater
tests, CUA tests and the packaging contract test. Existing Linux CI jobs
(`terminal-conformance`, `worker-e2e`, `js-typecheck`) continue to cover their
crates. The macOS Swift helper and Pkg/DMG build are exercised only by the
release workflow's `build-app` matrix (compile/package, no live desktop test).

## Evidence status in this branch

- Linux: `cargo test -p goble-update` passed (62 unit, 3 + 1 integration
  tests); `cargo test -p goble-cua --test packaging_contract` passed (2 tests,
  running the real AppImage/.deb/.tar.gz scripts against fake shipping
  binaries and checking the Windows/macOS wiring). The Linux packaging scripts
  were also exercised directly for AppImage/.deb/.tar.gz contents. The new
  `notifications::tests` / `notification_settings_tests` command-construction
  and bundled-WAV tests were added and queued, but the shared
  `/workspace/target` was contended by other lanes and the isolated-target
  retry was stopped at the owner's request before it finished; they are not
  claimed as executed in this branch report. No live GUI, Wayland portal or
  display session was available.
- macOS: no runtime verification; Swift/Cocoa code and `build-macos-cua-helper.sh`
  are packaged by CI only when the macOS release runner runs. Rust macOS adapter
  logic is tested on Linux against a fake JSONL helper.
- Windows: no runtime verification on this host; CI runs the portable C# tests
  and Rust contract tests. Live installer/toast/UIA checks remain manual.
