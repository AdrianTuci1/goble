# Platform support matrix

This document is the honest status of Goble on macOS, Linux and Windows. It
separates **implemented** (code exists), **packaged** (the packaging scripts
and release pipeline carry it), and **runtime-tested** (executed in this
branch's verification environment, or explicitly marked compile-only/untested).

The verification host is a headless Linux x86_64 worker. No live macOS desktop
and no live Windows desktop were available; Linux GUI checks are headless
render/unit tests plus an Xvfb-qualified WebKitGTK probe. macOS/Windows runtime
behavior is therefore **not claimed as passed** where noted.

> **Workflow patch note.** The release/CI workflow edits are carried in
> [`docs/workflow-patches/`](workflow-patches/README.md)
> (`release.yml.patch` and `ci.yml.patch`) because this branch's OAuth token
> lacks the GitHub `workflow` scope and GitHub rejects workflow edits from such
> tokens. `scripts/release.sh` and the packaging scripts already implement the
> new build/packaging set (webview feature, CUA helpers, Windows in-process
> ConPTY). **Until the owner applies the two workflow patches on GitHub (or
> pushes them with a workflow-scoped token), GitHub-triggered release builds
> still use the old build set.** The packaging contract test accepts either the
> applied workflow or the exact patch and checks that the patch still applies
> cleanly.

## Feature matrix

Legend: ✅ implemented/packaged/verified on the listed host; ⚠️ implemented or
packaged with an explicit limitation; **—** not applicable.

| Feature | macOS | Linux | Windows |
| --- | --- | --- | --- |
| Native desktop app (wgpu + winit) | ✅ native transparent titlebar with real traffic lights, native app menu/status item; packaged in `.app`/`.dmg`; compile-only on this Linux worker | ✅ custom title bar (app name `Goble` + `File`/`Edit`/`View` menus, real minimize/maximize/close, OS decorations off, no fake dots) + chrome row; packaged; headless render/unit tests and previews run; no physical-display GUI run | ⚠️ same custom title bar and window controls as Linux; installed by the Inno installer; **`cargo check -p goble-app --target x86_64-pc-windows-gnu` (default and `--features webview`) passed** on this worker; no live Windows GUI run |
| Terminal / PTY side panel + `!` shell commands | ✅ Unix PTY daemon (`goble-pty`), attach/detach/replay; packaged | ✅ Unix PTY daemon (`goble-pty`), attach/detach/replay; packaged; Linux tests run | ⚠️ implemented in-process with ConPTY via `portable-pty` (`goble-pty::local`, `win_shell`): PowerShell 7 / Windows PowerShell / `cmd.exe` selection, PATHEXT lookup, quoting, resize/input/exit, replay and clean kill; no Unix-socket daemon/install on Windows (packaging + workflow patch). `cargo check -p goble-pty --target x86_64-pc-windows-gnu` passed; shared local/win_shell tests (30+11+3) run on Linux; **no live Windows terminal run on this worker** |
| Agent notifications (OS banners) | ✅ `UNUserNotificationCenter` via objc2; packaged; command-construction unit tests run on Linux; live TCC permission/click behavior untested (requires macOS) | ✅ `notify-send`; packaged (`.deb` Recommends `libnotify-bin`); fake-tool e2e runs on Linux; real desktop session not present on worker | ✅ PowerShell/WinRT toast script; packaged; script construction/escaping/group tests run on Linux; real toast needs a Windows desktop and Start-menu identity, runtime untested |
| Notification sounds | ✅ `afplay -v` with system sounds then bundled WAV fallback; command-construction unit tests on Linux; runtime untested | ✅ `paplay`/`pw-play`/`canberra-gtk-play`/`mpv`/`ffplay`/`aplay` with bundled WAV fallback; e2e with fake players run on Linux | ✅ PowerShell `MediaPlayer` + `SoundPlayer` fallback playing the bundled WAV; script/volume/escaping tests run on Linux; real WPF playback untested |
| Open OS notification settings | ✅ `open x-apple.systempreferences:...Notifications-Settings.extension`; command test | ✅ `gnome-control-center notifications`, `systemsettings5`, `systemsettings`; command test | ✅ `explorer ms-settings:notifications`; command test |
| Auto-update | ✅ signed manifest, DMG swap plan, local rollback; unit tests run on Linux; live signed/notarized update untested | ✅ signed manifest; AppImage self-replace end-to-end (manifest → plan → apply → pending/healthy) tested on Linux; `.deb`/`.tar.gz` manual update path documented/tested | ✅ signed manifest; Inno Setup plan with `/SILENT /NORESTART /NOCLOSEAPPLICATIONS /update=1 /DIR=<current install dir>` tested at command/plan level; live installer swap requires Windows |
| Computer use — Linux X11 | — | ✅ implemented (EWMH, AT-SPI, XGetImage, background XSendEvent, XTEST opt-in) and packaged (`goble-cua-helper` beside `goble-app` in AppImage/.deb/.tar.gz); unit/contract tests run; live X11 desktop smoke is opt-in/Xvfb-dependent | — |
| Computer use — Linux Wayland | — | ✅ portal ScreenCast/RemoteDesktop + AT-SPI implemented; helper packaged; mock-portal tests run; **live Wayland qualification blocked** (no compositor/portal/PipeWire session). Shipped helper is built without `wayland-pipewire`, so PipeWire screenshot capture returns `PIPEWIRE_UNAVAILABLE` until built with that feature; portal input/AT-SPI work | — |
| Computer use — macOS | ✅ implemented: Rust helper + signed Swift `.app` (`goble-cua-helper.app`); packaging scripts place them in `Goble.app/Contents/MacOS/goble-cua-helper` and `Contents/Helpers/goble-cua-helper.app`; release workflow patch builds/signs the Swift helper app; Rust adapter tests run on Linux; live AX/ScreenCaptureKit/AppKit qualification untested | — | — |
| Computer use — Windows | — | — | ✅ implemented: Rust wrapper + `.NET`/UIA `goble-cua-windows.exe`; packaging scripts install both in the Inno installer; release workflow patch builds the .NET/UIA helper; protocol/contract tests run on Linux; live UIA/WGC/SendInput fixture has **not** been run on an interactive Windows desktop, so Windows CUA is not qualified at runtime |
| Browser tab (native WebView) | ⚠️ WKWebView via `wry` behind the optional `webview` feature; release scripts build with `--features webview`; workflow patch enables it in CI; compile-only on this Linux worker | ✅ WebKitGTK via `wry`; release scripts build with `--features webview`; workflow patch adds GTK 3 + WebKitGTK 4.1 build deps and `.deb` `Depends`; **real WebKitGTK WebView verified under Xvfb X11** (probe: page render, JS redirect URL sync, history, child windows; screenshot `docs/design/previews/browser-webview-linux-x11.png`); default/test builds stay GTK-free | ⚠️ WebView2 via `wry` behind `webview`; release scripts/workflow patch build it; needs the Microsoft Edge WebView2 Evergreen Runtime and degrades to the unavailable notice when absent; compile/unit-only on this worker |
| File/directory pickers | ✅ native AppKit `NSOpenPanel` for files/folders; images/files multi-select and folder flows wired | ✅ real chooser: xdg-desktop-portal `FileChooser` via `rfd` (with `zenity`/`kdialog` fallbacks; no GTK build dependency); multi-select images/files, folder, download-dir flows; headless reports honestly when no backend; unit tests run; no physical dialog click on the headless worker | ✅ real chooser: Windows Common Item Dialog (`IFileOpenDialog`) via `rfd` taking the UI thread through COM; images/files multi-select + folder/download-dir flows; unit tests/compile only on this worker |
| Release packaging | ✅ `.app` + `.dmg`; scripts include CUA helpers, webview feature and Swift helper; signing/notarization wired (unsigned path supported); workflow patch pending | ✅ AppImage + `.deb` + `.tar.gz`; scripts include `goble-cua-helper`, webview build and GTK/WebKit runtime notes; packaging contract test runs; workflow patch pending | ✅ Inno Setup per-user `.exe`; scripts include CUA helpers, skip the Unix PTY daemon, use the ConPTY app; signing plumbing present; workflow patch pending |
| CI coverage | Release workflow patch builds app + CUA helpers on `macos-26-intel` (compile/package only); no macOS unit CI job in current workflow | Existing Linux CI plus workflow patch adds `desktop-platform-unit-linux`; local verification run on the worker | Workflow patch adds `desktop-platform-unit-windows` (C# protocol + Rust CUA/updater tests); no GUI launch/live CUA qualification |

## Release packaging contents

The shipping set (after the release workflow patch is applied, and what
`scripts/release.sh` already builds) carries five binaries on Linux/macOS and
six files on Windows:

- `goble-app` (built with `--features webview`; the desktop app)
- `goble-pty-daemon` (Unix PTY daemon; **not** built/packaged on Windows, which
  uses the in-process ConPTY backend)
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

- **Workflow patches are pending owner application.** GitHub release/CI
  workflows cannot be pushed from this branch's OAuth token (no `workflow`
  scope). Until `docs/workflow-patches/release.yml.patch` and `ci.yml.patch` are
  applied, GitHub release builds still build the old set (no webview feature,
  no CUA helpers, old Windows packaging) and the new Windows/Linux CI jobs do
  not run. `scripts/release.sh` already has the new behavior; the packaging
  contract test accepts either the applied workflow or the exact patch.
- **Windows GUI cannot be run on the Linux worker.** Windows behavior is
  covered by cross-compile checks (default and `--features webview` passed on
  this worker), unit/contract coverage (once workflow CI patch is applied) and
  manual qualification instructions; live Windows GUI, installer, toast,
  ConPTY terminal and CUA desktop runs are not claimed here.
- **Picker dialogs were not clicked on a physical desktop.** Backend selection,
  fake picker flows, image/file attach and path handling are unit-tested and
  previewed headlessly; real portal/zenity/COM dialogs require a desktop host.
- **Wayland portals** are implemented but live-qualified only against mocks in
  this branch; no compositor/portal/PipeWire session exists on the worker.
  Release Linux helper builds omit `wayland-pipewire`.
- **Browser on Linux** was verified with a real WebKitGTK probe under Xvfb;
  the full app's Browser chrome was not re-linked in the saturated shared target
  (rendering/fallback covered by app tests and previews). Windows/macOS WebView
  creation is compile-only here. WebKitGTK/GTK runtime libraries are not
  bundled into AppImage/tarball (documented and declared for `.deb`).
- **CUA helper qualification**: Linux X11 common/live-opt-in tests exist;
  Wayland mock tests exist; macOS and Windows native helpers compile and have
  portable tests but require target-OS desktop qualification
  (`scripts/verify-macos-cua.sh --desktop-qualification`,
  `scripts/verify-windows-cua.ps1 -RunDesktopFixture`). See
  [cua-qualification.md](cua-qualification.md).
- **Signing credentials** (Apple Developer ID/notarization, Windows
  Authenticode) are wired into the release workflow but have not been exercised
  with real certificates in this branch.
- **ConPTY** uses `portable-pty` in-process on Windows; Windows terminal
  sessions do not survive an app restart the way the Unix daemon sessions do.
  This is a deliberate difference in this implementation and is not a claim of
  daemon-equivalent Windows attach/detach.

## Verification commands and evidence

Commands run on the Linux host (headless worker, HEAD `aa6137b0` plus the
packaging-contract test fix):

```sh
cargo test -p goble-app --lib                 # 1528 passed, 0 failed, 0 ignored
cargo test -p goble-app --lib notification    # 32 passed
cargo test -p goble-app --lib native_controls # 10 passed
cargo test -p goble-app --lib picker          # 40 passed
cargo test -p goble-app --lib paths           # 28 passed
cargo test -p goble-update                    # passed
cargo test -p goble-cua --test packaging_contract  # 2 passed (after patch-aware check)
cargo check --workspace --all-targets         # workspace compile gate, exit 0 (orchestrator gate)
# Windows cross-compile checks (Linux host, mingw-w64 gcc installed):
cargo check -p goble-pty --target x86_64-pc-windows-gnu       # exit 0
cargo check -p goble-app --target x86_64-pc-windows-gnu       # exit 0
cargo check -p goble-app --features webview --target x86_64-pc-windows-gnu  # exit 0
```

WebView on Linux: see [browser-webview.md](browser-webview.md) — feature compile,
25 app + 14 UI tests, and a real WebKitGTK probe under Xvfb with
`docs/design/previews/browser-webview-linux-x11.png`; default GTK-free test
build verified by the full `goble-app --lib` run above.

CUA packaging contract (`crates/goble-cua/tests/packaging_contract.rs`) runs the
Linux AppImage/.deb/.tar.gz scripts against fake shipping binaries and inspects
that `goble-cua-helper` is present (and that the `.deb` recommends the
notifications/portal runtime), and statically checks the Windows/macOS packaging
scripts and the release workflow or its pending patch wire the helpers.

## Evidence status in this branch

- Linux: full `goble-app --lib` 1528 passed, 0 failed, 0 ignored; targeted
  picker/path/native-controls/notification/updater/CUA packaging tests passed
  (packaging contract after the patch-aware check); workspace check run by the
  orchestrator; WebKitGTK probe verified under Xvfb; previews in
  `docs/design/previews/` (`native-titlebar-*`, `picker-*`,
  `browser-webview-linux-x11.png`). No physical-display GUI, portal file dialog
  click or Wayland session was available.
- macOS: no runtime verification; Swift/Cocoa code and
  `build-macos-cua-helper.sh` are packaged by the release workflow patch when
  the macOS release runner runs. Rust macOS adapter logic is tested on Linux
  against a fake JSONL helper.
- Windows: no runtime verification on this host. Cross-compile checks for
  `goble-pty`, `goble-app` and `goble-app --features webview` passed against
  `x86_64-pc-windows-gnu`; the workflow CI patch runs the portable C# tests,
  Rust CUA/updater tests and updater tests. Live installer/toast/ConPTY/CUA
  checks remain manual and require an interactive Windows desktop.
