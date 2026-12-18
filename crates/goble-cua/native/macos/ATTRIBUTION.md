# macOS native helper attribution

This directory contains the macOS computer-use helper used by Goble's
`goble-cua-helper` process. It is reused from the MIT-licensed DSH macOS
computer-use helper (`packages/experimental/cua-macos/native`) with the
following licenses and notices preserved:

- Goble helper source: MIT, Copyright (c) 2026 DeepSeek — see `LICENSE.dsh`.
- Adapted CUA driver behavior and Swift reimplementation: MIT, Copyright
  (c) 2025 Cua AI, Inc. — see `LICENSE.cua-driver` and `upstream.json` for the
  pinned upstream tag/commit and the files adapted from it.
- Application icon (Lucide `mouse-pointer-click` derivative): ISC, Copyright
  (c) 2026 Lucide Icons and Contributors — see `LICENSE.computer-use-icon`.

## Goble modifications

The native AX/CoreGraphics/ScreenCaptureKit/AppKit machinery is kept in the
Swift helper rather than rewritten in Rust. Goble changed only the integration
and packaging surface:

- Rebranded the standalone bundle to `goble-cua-helper.app` (display name
  `Goble Computer Use`, bundle identifier `com.goble.computer-use`, executable
  `goble-cua-native`, dev variant `goble-cua-helper-dev.app` /
  `com.goble.computer-use.dev`).
- Moved the shared-service runtime directory to `/tmp/goble-cua-<uid>` and the
  standalone-copy cache to `~/Library/Application Support/Goble/Computer Use/`.
- Added the `useSystemInput` opt-in on `pressKey`, `typeText` and
  `sendKeyEvent`: the default remains PID-targeted window/application input;
  only an explicit opt-in posts key events through the HID event tap.
- Updated Swift unit fixtures and the build/packaging script for the Goble
  bundle names and license resources.

The Goble Rust provider (`crates/goble-cua/src/backend/macos.rs`) speaks the
same JSON-line protocol to this helper and adapts Goble coordinate/pixel
semantics, held-input tracking, permission payloads and the shared protocol
DTOs. No Apple frameworks are linked into the Rust binary.
