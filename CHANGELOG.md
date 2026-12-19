# Changelog

All notable changes to this project will be documented in this file.

## [0.2.0] - 2026-12-19

### Added

- **Desktop redesign**: projects and conversations in the sidebar with inline Review diffs, source review, terminal and background-task rails, and a floating side-panel composer.
- **Composer model picker**: provider/model lists with real reasoning levels, inline harness variants, hover-open Thinking effort, Agent teamwork row with side On/Off popover, and a context-usage ring with a usage breakdown popover.
- **Harness integrations**: Antigravity, ACP registry, Codex, Claude, Cursor and Pi providers ported to Rust; Antigravity harness turns run through the harness instead of an API fallback.
- **Settings**: redesigned Application page (Notifications, Remote control, Version, Advanced Settings), pill selectors and segmented controls, Send message shortcut (Enter / Cmd+Enter), Agent CLIs clickable config overlays, compact overlays, About information and list spacing.
- **SSH workspaces**: separate remote window/session with workspace selector and popover, remote chrome tint, one-line connect/install progress, SCP runtime selection in development, idempotent reconnect, and remote projects shown as normal folders isolated from local.
- **Sidebar shortcuts**: Command-held shortcut chips (Cmd N, Cmd 1..9), compact conversation actions, and hidden conflict actions on hover.
- **Announcements**: bottom-right staircase toast stack (max 4, progressively smaller cards, one-at-a-time dismissal, list on hover).
- **Landing**: refreshed hero and section-2 real app crops, gradient frames, new octopus logo/favicon, rounded hero image and larger navbar logo; deployed to octomus.dev.

### Changed

- Message footer is left-aligned with copy, branch and time; token usage removed from it.
- New-turn tool and thinking rows start below the newest user message; context ring is hidden on empty conversations.
- Side-question composer accepts every printable character with the shared caret/IME path.

### Fixed

- Context usage popover opens on press and survives the per-frame composer rebuild.
- Live tool rows no longer attach to the previous turn's assistant message above a new user prompt.

## [0.1.0] - 2026-07-26

### Added

- **MCP support**: full 4-level backend implementation for Model Context Protocol servers.
  - Search and install MCP servers from npm/GitHub/local/URL/stdio sources.
  - Discover tool definitions from a running MCP server.
  - Execute tools directly or through a generic `mcp_<server>_<tool>` fallback.
  - Persist per-server metadata: selected vault secrets and enabled tools.
  - Tauri commands for `install_mcp_server`, `update_mcp_server`, `update_mcp_server_meta`, `delete_mcp_server`, `discover_mcp_tools`, `list_mcp_servers`, `search_mcp_servers`.
- **Desktop UI**: React + Tailwind + Zustand pages for chat, connectors, agents, workflows, workers, and vault.
  - MCP Connectors page with side drawer for secret selection and tool enable/disable toggles.
- **Encrypted credential vault**: passphrase-protected vault for API keys and MCP secrets.
- **Autonomous worker**: `goblin` binary with axum server, scheduler, task store, and WebSocket/mTLS support.
- **CLI**: `goble-cli` utility for worker management and scheduled tasks.
- **Testing**: workspace unit/integration tests, plus desktop component tests.
- **Release build**: Tauri builds `.deb`, `.rpm`, and `.AppImage` bundles.

### Changed

- N/A

### Fixed

- N/A

## [Unreleased]

### Added

- **Computer use — Wayland portal backend (TODO 2150)**: xdg-desktop-portal
  ScreenCast + RemoteDesktop D-Bus session/restore-token/permission store,
  PipeWire fd transfer over SCM_RIGHTS, RemoteDesktop pointer/keyboard input
  behind the level-1 gate, optional `wayland-pipewire` capture feature over
  libpipewire-0.3 (per-frame strided buffer copy, crop, PNG), mock-portal
  session/restore/input/fd tests.
- **Computer use — screenshot delivery (TODO 2151)**: CUA PNG results are
  admitted into `<workspace>/attachments` (mode 0600, metadata/markdown),
  inline base64 is stripped, stored attachments replay into model requests as
  multimodal images (OpenAI-compatible, Anthropic, Ollama) and render in the
  expanded tool card.
- **Computer use — qualification (TODO 2152-2154)**: macOS AppKit desktop
  fixture + `--desktop-qualification` verify flow, Windows
  `verify-windows-cua.ps1` + manual CI desktop fixture input, and honest
  qualification/limitations documentation in `docs/cua-qualification.md`.

- **Computer use — Windows backend (TODO JT3)**: MIT DSH-derived
  `.NET`/UIA helper (`crates/goble-cua/native/windows/`, attribution in
  `NOTICE.md`/`THIRD-PARTY-NOTICES.md`) behind the same Goble helper JSONL
  protocol and `computer_use` tool. AppsFolder/AUMID + running-window
  discovery, AUMID/executable consent identities with remembered/session
  grants and revocation, HWND window enumeration, UIA trees/snapshots/actions/
  value/text, Windows Graphics Capture screenshots, background window-message
  input (no cursor), explicit SendInput system input, held-input release,
  input gaps, session lock and stale/window-changed checks. Windows build/CI
  and local VM verification plan in `docs/computer-use.md`. No release.
