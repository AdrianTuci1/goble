# Goble macOS native helper (`goble-cua-helper.app`)

This directory contains the Swift 6 macOS native helper reused from the
MIT-licensed DSH macOS computer-use helper (`packages/experimental/cua-macos/native`)
with attribution preserved in `ATTRIBUTION.md`, `LICENSE.dsh`,
`LICENSE.cua-driver` and `LICENSE.computer-use-icon`. The Swift helper owns the
native Accessibility (AXUIElement), CoreGraphics, ScreenCaptureKit, AppKit
permission guide and window-directed input machinery. Goble's Rust provider
(`crates/goble-cua/src/backend/macos/`) launches this helper through its stdio
proxy and adapts the shared Goble/DSH JSONL protocol.

## Bundle identity and TCC

- Release app: `goble-cua-helper.app` — display name `Goble Computer Use`,
  bundle id `com.goble.computer-use`, executable `Contents/MacOS/goble-cua-native`.
- Development app: `goble-cua-helper-dev.app` — display name `Goble Computer Use Dev`,
  bundle id `com.goble.computer-use.dev`.
- Accessibility and Screen Recording grants belong to this standalone signed
  app, not to the host Goble app or the Rust `goble-cua-helper` binary. The
  Swift launcher starts the app through LaunchServices; when nested inside
  another `.app`, it copies and verifies the signed bundle under
  `~/Library/Application Support/Goble/Computer Use/<runtime-key>/` before
  launching it.
- The shared service uses an owner-only Unix socket under `/tmp/goble-cua-<uid>`
  keyed by the helper executable SHA-256. The service exits after its last
  connection finishes cleanup. The Rust provider lazily relaunches a dead
  proxy on the next request without replaying uncertain input.

## Build

On macOS 14+ with Xcode Command Line Tools / Swift 6:

```sh
scripts/build-macos-cua-helper.sh                       # dev, host arch, ad-hoc signed
scripts/build-macos-cua-helper.sh --variant release     # release bundle name/identity
scripts/build-macos-cua-helper.sh --variant release \
  --identity "Developer ID Application: Example (TEAMID)" --keychain /path/signing.keychain-db
```

The build script invokes `build_app.py`, compiles the Swift package, stages a
content-addressed generation with `current.json`, signs with hardened runtime
(`codesign --force --sign … --options runtime`), and verifies it with
`codesign --verify --strict`. Packaged release builds additionally need
notarization by the release pipeline; this task does not publish or release.

The Rust provider discovers the helper in this order:

1. `GOBLE_CUA_MACOS_HELPER` / `GOBLE_CUA_MACOS_HELPER_APP` (executable, `.app`
   bundle, or `current.json` receipt directory),
2. `goble-cua-helper.app` (or dev) beside the current executable, or under
   `Goble.app/Contents/{Helpers,Resources}/`,
3. this directory's `bin/darwin-<arch>/current.json` for source checkouts.

`crates/goble-cua/native/macos/` can be built with `--variant dev` into
`bin/darwin-<arch>/`; build output is git-ignored.

## Local verification

Run on a logged-in macOS desktop session:

```sh
scripts/verify-macos-cua.sh
```

The script builds and signs the bundle, verifies the signature, runs the Swift
unit tests, runs the packaged native protocol smoke (`tests/smoke.py`), runs
`cargo test -p goble-cua` and `cargo test -p goble-core --lib cua`, and runs the
Rust `goble-cua-helper` → Swift helper bridge smoke (`tests/bridge_smoke.py`).
The smoke checks do not request Accessibility/Screen Recording or operate on
other applications. Full desktop behavior requires granting both permissions
to the built helper app in System Settings → Privacy & Security.

After granting both permissions, run the targeted live desktop qualification:

```sh
scripts/verify-macos-cua.sh --desktop-qualification \
  --evidence target/cua-macos-qualification.json
# optional explicit level-1 system pointer check (moves the real cursor):
scripts/verify-macos-cua.sh --desktop-qualification --system-input
```

`tests/desktop_qualify.py` builds `tests/DesktopFixture.swift` (an AppKit
window with an editable field and a button that only mutates its own state),
drives it through the Rust `goble-cua-helper`, and verifies capabilities/four
levels, permissionStatus, getApp/listWindows/getState, level-4 AX invoke and
setValue without cursor movement, screenshot capture, level-4 background
click without cursor movement, the system-input disabled gate, and held-input
cleanup. Missing TCC permissions exit with code 2 and a concrete blocked
reason in the evidence file; run this on a logged-in macOS 14+ desktop
session (it cannot run on Linux).

## Protocol and Goble additions

The helper keeps the DSH JSONL vocabulary (`getCapabilities`, `listApps`,
`findApps`, `getApp`, `launchApp`, `activate`, `show`, `listWindows`,
`getState`, `listActions`, `performAction`, `invoke`, `setValue`, `selectText`,
`toggleMouse`, `mouseMove`, `click`, `drag`, `scroll`, `pressKey`,
`sendKeyEvent`, `typeText`, `paste`, `screenshot`, `permissionStatus`,
`requestPermission`, `openPermissionSettings`, `applicationIcons`,
`releaseHeldKeys`, `releaseSystemButton`). Goble's Rust provider adds:

- screenshot-pixel coordinates in the Goble protocol mapped to macOS window
  points (including relative 0–999 coordinates),
- snapshot expiry/staleness checks and Goble error-code adaptation,
- synthesized `getActionSchema` from `listActions`,
- `getHeldInputs` / `releaseHeldInputs` tracking and cleanup for held keys and
  mouse buttons (including system-pointer holds),
- explicit `useSystemInput` opt-in on `pressKey`, `typeText` and `sendKeyEvent`
  (Swift HID event-tap path, gated by host/helper `allow_system_input`),
- permission payload normalization and English permission-guide copy,
- shared-desktop lock (`goble-cua-desktop-macos.lock`), helper supervision and
  relaunch handling.

DSH input pacing/input gaps are preserved: Unicode text event intervals
(default 0.25 ms, bounded by the Swift helper), modifier transition sleeps,
click press/release timings, interpolated drag movement, and the post-release
settling gap before the next input request.

Background paths use AX actions and window-directed input without moving the
cursor; explicit `activate` is level 2, `show` is level 3, and explicit
`useSystemPointer` / `useSystemInput` is level 1, disabled unless the host
policy and helper CLI flag allow it. Keyboard input on macOS targets the
selected application's current focus (App-level), matching DSH macOS
semantics; the adapter accepts and drops `windowId` on keyboard/paste calls.
