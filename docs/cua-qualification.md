# Computer-use qualification and evidence (TODO 2150–2154)

This document records what was actually verified, where, and what remains
blocked by the host OS. No live macOS or Windows qualification is claimed from
a Linux host, and no Wayland capture qualification is claimed without a live
compositor/portal/PipeWire session.

## 1. What was verified on the Linux implementation host

Environment observed while implementing this change:

- Linux container (Debian 12, x86_64), no Wayland/Wayland compositor session, no
  `org.freedesktop.portal.Desktop` service, no PipeWire daemon, no macOS host,
  no Windows host/.NET SDK.
- `libpipewire-0.3-dev` 0.3.65 and `libclang-dev` were installed locally only to
  compile-check the optional `wayland-pipewire` feature; the default build does
  not require them.

Commands and results (run in `/workspace/.lanes/cuafollow`):

- `cargo test -p goble-cua --lib backend::linux::portal` — PASS: mock-portal
  D-Bus session creation, device/source selection, stream parsing, restore
  token rotation and second-connection restore, RemoteDesktop input
  notifications, SCM_RIGHTS PipeWire fd receipt, cancellation recording, and
  owner-only portal store file.
- `cargo test -p goble-cua --lib backend::linux::pipewire_capture` — PASS:
  strided BGRx packing/RGBA conversion, negative stride, crop/outside-stream
  error, PNG signature.
- `cargo check -p goble-cua --lib --features wayland-pipewire` — PASS against
  libpipewire 0.3.65 (compile/type check of the real PipeWire capture stream;
  no live PipeWire server exists here to capture a frame).
- `cargo test -p goble-core --lib harness::tests::cua` and the image/model
  tests (`screenshot_is_admitted_to_the_attachment_store_and_model_history`,
  `openai_sends_screenshot_attachment_as_an_image_url_content_part`,
  `openai_uses_content_array_only_for_messages_with_images`,
  `anthropic_serializes_image_blocks_with_base64_source`,
  `ollama_passes_image_base64_list`) — PASS.
- `cargo test -p goble-ui --lib expanded_computer_use_screenshot` — PASS: the
  stored screenshot attachment is decoded and drawn inside the expanded tool
  detail.
- `cargo test -p goble-cua`, `cargo test -p goble-core --lib cua` — see the
  final commit report for the exact passing lines.

### Linux Wayland limitation / live qualification checklist

Blocked here: no Wayland compositor, xdg-desktop-portal (`ScreenCast` and
`RemoteDesktop`) or PipeWire daemon is running in this container, so no real
portal permission dialog, screen frame or RemoteDesktop input can be exercised.
To qualify on a real Wayland desktop:

1. Install `libpipewire-0.3-dev` and a Rust clang/bindgen toolchain, build with
   `cargo build -p goble-cua --features wayland-pipewire`.
2. Run a user session with `xdg-desktop-portal` + backend (`xdg-desktop-portal-gnome`,
   `-wlr`, `-kde`, ...) and PipeWire.
3. `requestPermission` for `screenRecording`/`systemInput`, approve the portal
   dialog (select a monitor/window and allow keyboard/pointer), then verify
   `getCapabilities` reports `portalAvailable`, `screenRecording`,
   `portalSessionActive` and `sessionRestored` on a second run.
4. `screenshot` a window reported by AT-SPI `listWindows`; verify PNG pixels
   and coordinate metadata. With `allow_system_input=true` and
   `--allow-system-input`, verify explicit `useSystemPointer`/`useSystemInput`
   clicks/keys move the compositor pointer/focus; verify the same calls without
   those flags return `BACKGROUND_INPUT_UNAVAILABLE`.
5. Confirm `~/.goble/cua-portal.json` rotates the restore token and that
   denying the portal dialog records `PORTAL_CANCELLED`/`PORTAL_DENIED`.

## 2. macOS end-to-end qualification (TODO 2152)

Status on this Linux host: **BLOCKED — not executed** (no macOS/Swift/Xcode,
no logged-in macOS desktop, no Accessibility + Screen Recording TCC grants).
The pure-Rust macOS adapter is still tested against a fake JSONL Swift helper
on Linux (`cargo test -p goble-cua --test macos_adapter`).

Completed deliverables ready for a real macOS host:

- `scripts/build-macos-cua-helper.sh` builds/signs the standalone
  `goble-cua-helper.app` (dev or release identity; ad-hoc or Developer ID;
  hardened runtime, `codesign --verify --strict`). No release/notarization is
  performed.
- `scripts/verify-macos-cua.sh --desktop-qualification --evidence <path>`
  builds/signs the app, runs Swift tests, packaged protocol smoke, Rust tests,
  Rust-helper -> Swift bridge smoke, and the live desktop fixture.
- `crates/goble-cua/native/macos/tests/DesktopFixture.swift` is a minimal
  AppKit window owning an editable field and a button (mutates only its own
  state).
- `crates/goble-cua/native/macos/tests/desktop_qualify.py` drives the fixture
  through the Rust helper and checks: four disruption levels in capabilities,
  `permissionStatus` (accessibility + screenRecording + unlocked session),
  `getApp`, `listWindows`, `getState` AX tree, level-4 AX `invoke` and
  `setValue` without cursor movement, ScreenCaptureKit `screenshot` PNG with
  dimensions, level-4 background click without cursor movement, the
  `SYSTEM_INPUT_DISABLED` gate when `--allow-system-input` is absent,
  optional level-1 system pointer click with `--system-input`, and clean
  `getHeldInputs`. Missing TCC permissions exit with code 2 and record the
  concrete blocked reason in the evidence JSON.

Expected run on a logged-in macOS 14+ session:

```sh
scripts/verify-macos-cua.sh --desktop-qualification \
  --evidence target/cua-macos-qualification.json
```

## 3. Windows end-to-end qualification (TODO 2153)

Status on this Linux host: **BLOCKED — not executed** (no Windows/UIA desktop,
no .NET 10 SDK, no interactive Windows VM/CI dispatch in this session).
What exists and is checked on Linux: Rust contract/wire-shape tests, C# helper
source and WinForms desktop fixture, Windows CI workflow
(active `desktop-platform-unit-windows` job in `.github/workflows/ci.yml`
running portable protocol tests and Rust CUA/updater contract tests on
`windows-latest`; `docs/cua-windows-ci.yml` also carries the publish/fixture
qualification workflow template).

Completed deliverables ready for a Windows host/CI:

- `scripts/verify-windows-cua.ps1 -TargetRelease -RunDesktopFixture` builds
  helper/fixture/Rust helper, checks artifacts, runs portable protocol tests,
  Rust CUA contract/policy/attachment tests, then the opt-in
  `windows_smoke` fixture smoke on an unlocked interactive desktop, writing
  `cua-windows-qualification.json` evidence. Its fixture checks discovery,
  AUMID/exe identity, window/HWND, UIA tree/snapshot/actions, WGC screenshot,
  background window-message input without cursor movement, held-input release,
  and the explicit SendInput system-input gate.
- The qualification workflow template `docs/cua-windows-ci.yml` (not active as
  `.github/workflows/cua-windows.yml` in this branch; the portable protocol
  tests and Rust CUA contract tests run in the active
  `desktop-platform-unit-windows` CI job) supports manual dispatch input
  `qualify_desktop` for the live fixture step (non-blocking if a runner has no
  interactive desktop); no pass is claimed until logs/evidence exist.

Expected run on an unlocked Windows 10 19041+/11 desktop/VM:

```powershell
./scripts/verify-windows-cua.ps1 -TargetRelease -RunDesktopFixture
```

## 3.5 Release packaging of the CUA helpers (TODO 2570)

The release packaging scripts now ship the helper set: Linux AppImage/.deb/
tar include `goble-cua-helper`; the Windows Inno installer includes
`goble-cua-helper.exe` + `goble-cua-windows.exe`; the macOS bundle includes
`Contents/MacOS/goble-cua-helper` + `Contents/Helpers/goble-cua-helper.app`
(built/signed by `scripts/build-macos-cua-helper.sh --variant release` in the
release workflow). `crates/goble-cua/tests/packaging_contract.rs` runs the
Linux packaging scripts against fake binaries and inspects the artifacts, and
statically checks the Windows/macOS scripts and release workflow. This does
not change the runtime qualification status above: macOS/Windows desktop and
live Wayland portal qualification remain target-OS manual work, and the
shipped Linux helper is built without `wayland-pipewire` so PipeWire capture
returns `PIPEWIRE_UNAVAILABLE` until rebuilt with that feature. See
`docs/platform-support.md` for the feature matrix.

## 4. Four-level / consent / background-first semantics

- Level 1 system input is disabled by default on every platform, requires host
  `[cua] allow_system_input = true` and helper `--allow-system-input`, and is
  rejected for sub-agents (`SUBAGENT_SYSTEM_INPUT_FORBIDDEN`). On Wayland
  RemoteDesktop input is system-level, so all pointer/keyboard operations
  require explicit `useSystemPointer`/`useSystemInput: true`; background
  pointer/keyboard calls fail honestly with `BACKGROUND_INPUT_UNAVAILABLE`.
- Level 2 `activate` and level 3 `show` are implemented on X11/macOS/Windows;
  Wayland has no portal activation/restore API and returns an explicit
  unsupported error.
- Level 4 background remains the default and first choice: AT-SPI AX actions
  on Linux (X11 + Wayland), AX on macOS, UIA on Windows, and window-directed
  input on X11/macOS/Windows with no cursor movement. Screenshots are level 4
  capture with no cursor movement.
- Per-app consent (`ask`/`always`/`deny`), revocation, audit logging and the
  shared desktop lock remain host-side and identical across backends. Portal
  restore tokens/TCC grants/Windows permissions remain owned by the OS prompt
  and are recorded separately from Goble per-app consent.

## 5. Remaining limitations (honest)

- Live Wayland portal/ScreenCast/PipeWire capture and RemoteDesktop input are
  implemented but not qualified on a real compositor in this environment;
  PipeWire path requires `--features wayland-pipewire` plus libpipewire; no
  window-id-aware compositor capture, no portal activate/show, paste types
  keysyms instead of setting the clipboard.
- macOS and Windows live qualification require their target OS sessions; the
  scripts/fixtures are present and syntax checked, not falsely marked passed.
- Vision delivery depends on the selected model/provider accepting image
  parts; providers without vision still receive the saved attachment path and
  metadata. Tool cards render screenshots only when expanded (tool rows
  remain collapsed by default).
- Windows background window-message input is best-effort for UWP/DirectInput/
  elevated apps; Windows Wayland-like background gaps are documented in
  `docs/computer-use.md`.
- AT-SPI text offsets use byte offsets from `GetText`; some toolkits may report
  character offsets. Rich HTML clipboard serialization remains text payload.
