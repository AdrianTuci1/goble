# Changelog

All notable changes to this project will be documented in this file.

## [0.4.0] - 2026-12-29

### Added

- **Linux/Windows custom title bar**: the app now owns the top edge with a real custom title bar — `Goble` + `File`/`Edit`/`View` menus on the left, minimize/maximize-restore/close on the right, on the secondary chrome grey; native OS decorations and the fake traffic-light dots are gone; drag, double-click maximize, borderless resize and the existing chrome row/side-panel separator alignment are preserved. macOS keeps its native traffic lights and menu bar.
- **Native file and directory pickers on Linux and Windows**: Linux uses xdg-desktop-portal (`rfd`, with `zenity`/`kdialog` fallbacks, no GTK build dependency); Windows uses the native COM common item dialog (`rfd`). `Add image` filters images, files/images support multi-select, and workspace/project folder and browser download-dir flows now work on both platforms.
- **Cross-platform path and directory listing fixes**: Windows drive paths (`C:\...`), UNC paths and mixed separators are handled by a shared separator-aware helper across sidebar/explorer trees, breadcrumbs, side tabs, file mentions, changed files, pickers and chat file targets.
- **Windows terminal/PTY**: the side-panel Terminal, `!` agent shell commands and terminal command blocks now work on Windows through an in-process ConPTY backend (`portable-pty`) with PowerShell 7 / Windows PowerShell / `cmd.exe` selection, PATHEXT lookup, quoting, replay and clean kill. Unix keeps the attachable PTY daemon.
- **Built-in Browser in release builds**: release builds enable the native `webview` feature — WKWebView on macOS, WebView2 on Windows and WebKitGTK on Linux — with URL bar/navigation, back/forward/reload, bounds syncing, downloads into the configured folder, guarded external links and an honest unavailable surface when the runtime is missing. Linux WebKitGTK runtime was verified under Xvfb.
- **CUA helpers in releases**: the Linux Rust helper, the signed macOS Swift helper app and the Windows `.NET`/UIA helper plus wrapper are built and packaged into the AppImage, `.deb`, tarball, `.app`/`.dmg` and Inno installer.
- **Platform-aware shortcuts and menus**: non-macOS shortcuts use Ctrl and platform labels (including split-down); the custom title-bar menus expose the same commands as the macOS native menu.
- **Platform documentation and tests**: `docs/platform-support.md` records a per-feature macOS/Linux/Windows matrix with what is packaged, verified, compile-only or untested; notification/updater command tests and packaging contract checks added.

### Changed

- Release and CI workflows now build with `--features webview` (with Linux GTK 3 + WebKitGTK 4.1 build deps), build/package the CUA helpers and Swift/.NET native helpers, omit the Unix PTY daemon on Windows, and run Linux/Windows desktop platform unit jobs.
- Packaging scripts (AppImage, `.deb`, tarball, macOS bundle, Windows installer, `scripts/release.sh`) carry the new helper set, webview runtime notes and Windows ConPTY packaging.
- Windows/Linux no longer draw decorative traffic-light dots; the general chrome row keeps its section boundaries and separator alignment with the side panel.

### Fixed

- Agent-mentioned photo files open in the side-panel ImagePreview tab; only user-attached photo tiles use the full-window photo overlay (a lingering overlay is dismissed when a file/mention opens).
- Photos and file mentions work through the real OS pickers on Linux/Windows; the composer and side-panel composer both attach picked images/files.
- The Windows CUA helper build accepts .NET 10 or newer SDKs, so runners whose default `dotnet` is a next-major SDK still build the helper.

## [0.3.0] - 2026-12-26

### Added

- **Real OS notifications**: the Notifications settings page now drives real operating-system alerts (action needed, turn finished, turn failed) with sounds and per-play volume; focus suppression, dedupe/throttle and click-to-open the conversation. Linux uses freedesktop `notify-send`/`paplay`/`pw-play`, with native macOS/Windows paths documented in `docs/notifications.md`.
- **Photo attachments in chat**: attaching photos expands the composer with frameless thumbnails and an X close button; sent photos render above the user message bubble (live and after history reload) with a full-window backdrop-only preview and X in the top-right corner; the first user message gets 50px of breathing room above it.
- **File tags and agent file mentions**: file attachments show the real file-type icon and basename only, with the chip appearing on hover; the agent can mention workspace files in chat with the same clickable tag (icon + name, optional `:line`), while the system prompt now asks for natural conversational replies and sparse, useful file mentions.
- **Settings**: round accent-coloured action buttons in Models and Environment (`Add model`, `Scan PATH`, `Add secret`, `Add variable`); Agent CLIs shows four rows with Load more; Light/System/Dark theme toggle with Lucide icons from Appearance.
- **Code view**: word wrap for diffs and standalone files, and a four-icon standalone-file topbar (`⋯` menu with Copy content, Download file, Copy path, Reveal in Finder; word-wrap toggle; refresh; sidebar toggle).
- **Side-panel tabs**: radial close-X dissolve on selected and hovered tabs, clipped long labels, and a round add-tab button.
- **Terminal cleanup**: removed the main-window terminal pane and custom composer; the terminal lives in the side panel and legacy layouts migrate to an agent view; natural command labels and "Worked for …" finished-run headers; Cmd+N opens a new conversation.

### Changed

- Process lifecycle hardening across shell commands, MCP clients, external harness CLIs, remote sandboxes, SSH windows, the goblin worker and PTY/CUA/WebView/update/telemetry shutdown.
- Streaming refresh is scoped to the affected chat/pane; transcript and settings snapshots are shared; highlights, diff metrics, transcript resolve, artifact parses and terminal sections are cached; filesystem, git, settings, image and telemetry work moved off the frame path where safe.

### Fixed

- SQLite lookups trim trailing newlines from macOS `sqlite3` output.
- Agent file mentions are normalized inline: normal word spacing, vertical alignment with prose, and a hover chip that paints without layout shift or a full-path tooltip.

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
