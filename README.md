<p align="center">
  <img src="packaging/icons/goble.svg" alt="Goble" width="88" height="88">
  <br>
  <strong>A harness for agents, with remote sandboxes and a gateway.</strong>
  <br><br>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="License: MIT"></a>
  <img src="https://img.shields.io/badge/rust-1.86%2B-orange.svg" alt="Rust 1.86 or newer">
  <img src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-lightgrey.svg" alt="Platforms: macOS, Linux, Windows">
</p>

## Install

macOS and Linux:

```sh
curl -fsSL https://get.octomus.dev/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://get.octomus.dev/install.ps1 | iex
```

The installer puts `Goble.app` in `~/Applications` on macOS and the AppImage in
`~/.local/bin` on Linux. The current release is
[v0.3.0](https://github.com/AdrianTuci1/goble/releases/tag/v0.3.0); builds also
ship as `.dmg`, `.deb`, `.tar.gz` and `Goble-<version>-win-x64-setup.exe` on
[the releases page](https://github.com/AdrianTuci1/goble/releases/latest).
Full per-platform feature and qualification status (including what is
compile-only on the headless Linux worker): [docs/platform-support.md](docs/platform-support.md).

<p align="center">
  <img src="docs/design/previews/hero-dark.png" alt="The Goble app: projects and conversations in the sidebar, a focused agent conversation, and Review diffs in the side panel" width="1200">
</p>

## What it does

- Runs the agent harness you already use in real terminal panes, with transcripts, tool calls and
  sub-agents beside the prompt that produced them.
- Keeps a per-turn ledger, so any turn can be forked, replayed or reverted.
- Runs locally, in a remote sandbox on Modal, E2B, Daytona, Cloud Run, Docker or SSH, or through a
  gateway the phone app pairs with.

Configuration, remote access and the phone client are documented in `~/.goble/docs/user-guide` and
in [`docs/`](docs): [architecture](docs/ARCHITECTURE.md),
[platform support](docs/platform-support.md),
[substrate](docs/substrate-architecture.md), [remote sandboxes](docs/remote-sandboxes.md),
[mobile client](docs/mobile-remote.md).

## Build from source

```sh
rustup toolchain install stable
cargo build --release -p goble-app
./scripts/dev-ui.sh   # builds and launches the app
```

The terminal core is vendored under `vendor/alacritty_terminal`; restore it with
`./scripts/fetch-alacritty-terminal.sh --install` if your checkout lacks it. Packaging recipes are
in [`packaging/`](packaging/README.md).

## License

MIT. The vendored `alacritty_terminal` is Apache-2.0; its notice is in
[`THIRD-PARTY-NOTICES.md`](THIRD-PARTY-NOTICES.md).
