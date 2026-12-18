# Third-party notices

Goble is MIT licensed (see `LICENSE`). It embeds the following third-party
source. Everything listed here is permissive; nothing in the dependency tree is
copyleft.

## Vendored source

### alacritty_terminal 0.26.0

- Upstream: <https://github.com/alacritty/alacritty> (crate
  `alacritty_terminal`, published from that repository)
- License: Apache-2.0 — full text in
  `vendor/alacritty_terminal/LICENSE-APACHE`
- Published crate archive: `alacritty_terminal-0.26.0.crate`,
  SHA-256 `bda177466b9524d59f1b12f0dd30b68696788e9992a7e959021c4a0ed96fcf59`
- Location: `vendor/alacritty_terminal/`
- Used by: `crates/goble-terminal` (the VT emulator and its parser)

It is the terminal emulator core: the grid, cursor, modes, alternate screen,
reflow, and the `vte` escape-sequence parser. `goble-terminal` depends on it by
path and always reaches the parser through the crate's own `pub use vte`
re-export, so the parser and the handler cannot drift apart.

#### What was changed

The published archive is used as published, with two deletions and no edits to
any source file:

- `tests/` removed (about 46 MB of recorded reference fixtures). The crate is
  excluded from the workspace, so those tests never run from here. To run them
  against the published sources, extract a fresh copy of the archive:

  ```sh
  scripts/fetch-alacritty-terminal.sh /tmp/alacritty
  cargo test --manifest-path /tmp/alacritty/alacritty_terminal-0.26.0/Cargo.toml
  ```

- `Cargo.lock` removed, since the crate is built as part of our workspace.

`scripts/fetch-alacritty-terminal.sh` downloads the archive, checks its
SHA-256 against the value above, and diffs it against `vendor/` — so any
accidental edit to vendored source shows up as a reported difference.

#### Upgrading

The crate is pinned by path in the root `Cargo.toml`. Upgrading means
re-extracting the new archive into `vendor/alacritty_terminal`, updating the
version and SHA-256 here, and re-running `cargo test -p goble-terminal`.

### DSH macOS computer-use helper (`cua-macos/native`)

`crates/goble-cua/native/macos/` reuses the MIT-licensed Swift 6 macOS native
computer-use helper from DSH, with attribution to both DSH and the
MIT-licensed CUA driver sources it adapts.

- Upstream DSH license: MIT, Copyright (c) 2026 DeepSeek — full text in
  `crates/goble-cua/native/macos/LICENSE.dsh`
- Upstream CUA driver adaptation: <https://github.com/trycua/cua> tag
  `cua-driver-rs-v0.28.0` (commit `1b50c02e2d34734f64d2d22f54eb76cc97b4a663`),
  MIT, Copyright (c) 2025 Cua AI, Inc. — full text in
  `crates/goble-cua/native/macos/LICENSE.cua-driver`; the adapted files and
  changes are recorded in `crates/goble-cua/native/macos/upstream.json`
- Application icon adapted from Lucide `mouse-pointer-click`: ISC,
  Copyright (c) 2026 Lucide Icons and Contributors — full text in
  `crates/goble-cua/native/macos/LICENSE.computer-use-icon`
- Location: `crates/goble-cua/native/macos/`
- Used by: `goble-cua-helper` on macOS (`crates/goble-cua/src/backend/macos/`)
  built as the standalone `goble-cua-helper.app` TCC helper bundle
- Goble modifications (bundle/executable identity, runtime/cache paths,
  `useSystemInput` HID opt-in, packaging/resources) are listed in
  `crates/goble-cua/native/macos/ATTRIBUTION.md`.

### DSH Windows CUA helper (goble-cua-windows.exe)

- Upstream: DeepSeek Harness (DSH) `@deepseek-ai/dsh-cua-windows`
  `packages/experimental/cua-windows/native` (source commit
  `2e39e70496aa02986ca6a820c5d497e816b69d7e`, version `0.2.2-rc.5`)
- License: MIT, Copyright (c) 2026 DeepSeek — full text in
  `crates/goble-cua/native/windows/LICENSE-DSH-MIT`
- Location: `crates/goble-cua/native/windows/` (source, attribution and build
  project), compiled as the separate `.NET` helper `goble-cua-windows.exe`
- Used by: `crates/goble-cua` Windows backend on `cfg(target_os = "windows")`
- Attribution/modifications: `crates/goble-cua/native/windows/NOTICE.md`

The vendored source is the DSH Windows `.NET`/Win32/UI Automation/Windows
Graphics Capture helper. Goble renames the output assembly to
`goble-cua-windows.exe`, maps application authorization to Goble's AUMID and
executable identity hashes, and adds the Goble protocol adapter
(`GobleServer.cs`, `GobleOperations.cs`), background window-message input with
held-input tracking and input gaps (`GobleInput.cs`), and the matching Win32
interop declarations. Host policy, consent, protocol, and the single
`computer_use` tool remain Goble's Rust code; no DSH JavaScript runtime is
vendored. The helper is MIT-licensed and is not part of any release in this
phase.

## Harness marks

`crates/goble-ui/assets/icons/harness-claude.svg`, `harness-codex.svg`,
`harness-grok.svg` and `harness-gemini.svg` are the provider marks from the
Paseo repository's asset set, reduced to a single-colour silhouette for the
sidebar's icon atlas:

- Upstream: <https://github.com/getpaseo/paseo> (`packages/app/assets/icons`
  and `packages/app/src/assets/acp-provider-icons`)
- License: Apache-2.0, Copyright (c) 2025-present Mohamed Boudra
- Location: `crates/goble-ui/assets/icons/`
- Used by: the conversation sidebar's harness mark and the harness chip in a
  pane's topbar, one mark per id in `crates/goble-core/src/harness/catalog.rs`

The Claude, OpenAI, Grok and Gemini names and marks are trademarks of their
respective owners and are used only to identify the provider a conversation
runs against. `harness-goble.svg` is our own mark.

## Reference-only, not linked or copied

Warp's terminal implementation (studied for its command-block model) is
AGPL-3.0-only. No code from it is used, linked, or vendored anywhere in this
repository; it was read to map behaviour, and the mapping is written up in
`.agents/06-renderer/terminal-blocks.md`.
