# Remote daemon transport (SSH window / browser-hosted UI)

This document describes the UI-facing remote backend added for remote SSH
windows and the browser-native UI direction. One protocol
(`goble_core::protocol`, protocol version 2) serves the native desktop SSH
window, a future browser-hosted UI and the gateway/worker links; the local
embedded daemon path on This Computer is unchanged.

## Protocol (`crates/goble-core/src/protocol.rs`)

The original desktop/worker frames are kept. Version 2 adds:

| Area | Desktop → Worker | Worker → Desktop |
| --- | --- | --- |
| Handshake | `hello` (protocol version, client id, token, origin, capabilities) | `hello_ack` (worker id, version, protocol version, capabilities) |
| Pairing | existing `pair_request` | existing `paired` |
| Snapshots / settings | `snapshot_request`, `settings_request`, `set_setting_request` | `snapshot`, `settings_snapshot`, `setting_updated` |
| Projects / chats / messages | `projects_request`, `chats_request`, `chat_request`, `create_chat_request`, `append_chat_message_request`, `delete_chat_request`, existing `query_entities` | `projects`, `chats`, `chat`, `message_stored`, `chat_deleted`, existing `entity_list` |
| Files / media | `list_dir_request`, `read_file_request`, `read_media_request`, `write_file_request` | `dir_listing`, `file_chunk`, `media_chunk`, `file_written` |
| Git review | `changed_files_request`, `diff_request` | `changed_files`, `diff` |
| PTY (durable) | existing `open_pty`, `pty_input`, `pty_resize`, `close_pty`, new `attach_pty` | existing `pty_opened`, `pty_output`, `pty_exit`, `pty_error` (includes replay output after attach) |
| Agent turns / approvals | existing `run_agent`, `run_agent_for_thread_reply`, `answer_user`, `answer_command`, `cancel_run`, `get_trace` | existing stream events (`assistant_delta`, `tool_call_*`, `ask_user`, `command_proposed`, `thread_agent_reply`, `agent_finished`, …) |
| Cancellation / subscriptions | `cancel_request`, `subscribe` | `request_cancelled`, `subscribed`, `event` |
| Notifications / errors | — | `notification`, `operation_error`, `event` |

Capabilities advertised in `hello_ack`: `pty`, `agents`, `files`, `media`,
`ui_state`, `git`, `events`. Request-correlated frames carry a `request_id`
so the transport can route replies to a waiter, time out/cancel them, and
multiplex streams (PTY output is demultiplexed by `pane_id`).

## Authentication, pairing and Origins

* `POST /pair` issues a random session `auth_token` (stored on the worker) and
  returns it with the worker id. On a worker where `/pair` has issued a token,
  `GET /ws` requires `Authorization: Bearer <token>` or `?token=<token>`;
  missing/wrong tokens get HTTP 401. The SSH start script sets
  `GOBLIN_REQUIRE_AUTH=1`, so every server launched for a remote window
  rejects unauthenticated `/ws` from start. A worker started without that
  variable (older gateway/tests) keeps the legacy WebSocket `PairRequest`
  flow until `/pair` issues its first token.
* Browser `Origin` headers are checked on `/pair` and `/ws`: no origin
  (native/gateway client) is allowed; loopback origins (`localhost`,
  `127.0.0.1`, `[::1]`, http/https/ws/wss) are allowed; `GOBLIN_ALLOWED_ORIGINS`
  can add exact origins. Cross-site origins get HTTP 403.
* The SSH window pairs through the tunnel (`/pair`) and then opens the
  authenticated WebSocket at `SshRemoteReady.tunnel_local_addr/ws`, sending
  `hello` → `hello_ack` and `pair_request` (hash issued in `/pair`) → `paired`.
  The SSH `-L` tunnel remains the trust boundary; the token/Origin checks stop
  a local browser page or stray process from reusing the forwarded port.
* No worker port is exposed publicly by the SSH window: the remote server binds
  `127.0.0.1` and is reached only through the tunnel.

## Transport (`crates/goble-daemon-client/src/remote.rs`)

`RemoteClient` owns one background thread running a `tokio-tungstenite`
connection and exposes a thread-safe synchronous handle:

* `RemoteConfig` carries URL, token, origin, handshake/pairing config, timeouts,
  bounded `queue_capacity`, `event_capacity` and `BackoffConfig`.
* Connect timeout; `hello/hello_ack` negotiation; optional `pair_request/paired`;
  fatal classification for auth/origin rejection.
* Reconnect with bounded exponential backoff (`initial`, `max`, `multiplier`,
  optional `max_attempts`). Phase transitions are published as
  `ConnectionPhase::{Connecting, Connected, Reconnecting, Failed, Stopped}`
  and `RemoteEvent::State`.
* Outgoing commands go through a bounded FIFO; a full queue returns
  `RemoteError::Backpressure` instead of growing without bound. Incoming
  events go through a bounded broadcast channel; a slow subscriber observes
  `Lagged`.
* Request correlation maps `request_id` to a waiter; `request()` blocks up to a
  timeout and sends `CancelRequest` on timeout; `cancel_request()` fails the
  local waiter immediately; worker-side cancellation answers
  `RequestCancelled`.
* PTY output/exit/replay is demultiplexed per `pane_id` (`PtyEvent`), and
  `open_pty_sync`/`attach_pty_sync` are correlated by pane id.
* Safe shutdown sends a Close frame, drains/aborts pending waiters with an
  honest disconnected error, and joins the transport thread (bounded; never
  self-joins).

## Worker-side implementation (`crates/goblin-worker`)

* `pairing.rs`/`state.rs`: token issue/enforcement and Origin policy.
* `websocket.rs`: `/ws` auth/origin gate; handshake and RPC dispatch;
  disconnect now **detaches** durable PTY panes instead of killing them.
* `pty.rs`: pane ownership is transferable; a bounded 256 KiB replay ring is
  kept per pane; `OpenPty`/`AttachPty` for an existing pane transfers ownership,
  resizes and replays `PtyOutput` frames. `ClosePty` (or worker shutdown) kills
  the shell and reports `PtyExit` with its exit code. Shell integrations
  continue to report cwd (`OSC 7`/hooks) via the terminal emulator.
* `remote_ops.rs`: snapshot/settings/chats/projects, directory listing,
  workspace-confined file read/write, chunked media range reads with MIME
  detection, git changed-files/diff, request cancellation and subscriptions.
  Limits: whole file read 4 MiB (`too_large` above), media chunk max 2 MiB,
  write max 4 MiB; path escapes `..`/outside workspace are refused
  (`forbidden`); missing paths `not_found`; bad ranges `invalid_range`.
  Errors carry stable `code` + message in `operation_error`.

## Desktop integration (`apps/desktop`)

* `remote_backend.rs`: `RemoteBackend` is the synchronous UI-facing facade
  (connection phase/errors/notices, snapshot/settings, async file/media/
  directory/changed/diff caches with `Loading | Ready | Error`, chunked media
  assembly, PTY sink registry with reattach on reconnect, agent turn/cancel/
  answer/command/query methods, upload/attachment and blocking helpers,
  subscribe/event/error/notification flow). It never reads local files or
  starts a local PTY for remote content.
* `state/ui_state/ssh_window.rs`: `SshWindowSession` accepts a
  `RemoteTransportConnector`; production uses `TunnelRemoteConnector` which
  calls `/pair` at `ready.tunnel_local_addr` and connects the authenticated
  WebSocket there. A monitor thread reflects backend `Reconnecting`/`Failed`
  phases into `SshConnectionState::Reconnecting` / `Failed` (sidebar and
  connect surface show the honest state, never a fake prompt).
* `state/ui_state/remote.rs`: pumps the backend each frame, mirrors remote
  snapshots/turns into the window's in-memory view state (main creates an
  in-memory `DesktopState` + in-memory `ThreadStore` for SSH windows — no local
  user store, config, scheduler or control socket), routes prompts to
  `RunAgentForThreadReply`, approvals/questions/cancel to the transport, and
  updates workspace cwd/projects.
* Terminal: `TerminalRegistry::set_remote_backend` makes pane/agent shells open
  durable remote PTYs (`pane-N`, `agent-N`) with `TerminalSession::spawn_remote`;
  input/resize/kill travel as `PtyInput`/`PtyResize`/`ClosePty`; output/replay/
  exit stream into the VT emulator. Local terminal/ConPTY/PTY-daemon paths are
  untouched when no remote backend is attached.
* Files/media/review: `FileCache`/`DiffFileCache` read through
  `RemoteBackend::file_state` (`FileBody::Loading`/`Error`, read-only remote
  buffers so remote files are never silently written to a local path);
  explorer lists via `dir_state`; image previews fetch chunked bytes over the
  transport and decode from memory (`decode_image_bytes_cancellable`) with
  honest loading/error; changed-files/diff come from the worker's git RPCs.
  Composer attachments upload to the worker workspace before the turn.
* Browser-native build: the same protocol/`RemoteClient`/`RemoteBackend` API
  is the UI-facing surface; no local daemon, filesystem or PTY is involved in
  remote mode. A wasm WebSocket adapter can replace `RemoteClient`'s native
  background thread while keeping the same frames and methods (not compiled in
  this change — see qualification below).

## Qualification / evidence

Verified by running tests locally (Linux x86_64, `CARGO_TARGET_DIR=/workspace/target`):

* `cargo test -p goble-core --lib protocol::tests` — protocol v2 round-trips.
* `cargo test -p goble-daemon-client --lib` — backoff schedule, bounded queue
  backpressure, URL/token encoding, reconnect after server drop, bounded retry
  failure, request timeout + `CancelRequest`.
* `cargo test -p goblin-worker --lib` — pairing token/origin unit tests, durable
  PTY detach/replay/attach, worker RPC helpers (file range/MIME/size/forbidden/
  missing, media chunking, dir/write, snapshot/settings/chats, git changed/diff).
* `cargo test -p goblin-worker --test remote_transport` — **real integration**:
  locally spawned `goblin --mode=local` behind a TCP stand-in for the SSH `-L`
  tunnel; `/pair` token, 401/403 token/origin rejection, authenticated WS +
  Hello/pairing, snapshot/settings/chats, file/media/git reads, PTY
  open→input→resize→exit, disconnect→reconnect→durable PTY replay/resume,
  agent turn via mock provider, subscription + pushed event, cancellation.
* `cargo test -p goble-app --lib remote_backend::tests` — mock-WS desktop
  backend: snapshots/files/media/dirs/git + full RPC action frames, reconnect
  phase/snapshot refresh, remote terminal registry open/input/resize/close,
  remote image preview decode + missing-media error.
* `cargo test -p goble-app --lib ui::build::tests::ssh_window` (14 existing SSH
  window tests still green), `ui::build::tests::ssh_remote_transport` (fake SSH
  runner + fake tunnel opener + mock remote worker window wiring,
  tunnel-endpoint handoff, remote snapshot sidebar/project/cwd, remote turn,
  remote image preview, read-only remote file tab, remote PTY pane, transport
  failure state, reconnecting state render).
* Previews: `docs/design/previews/ssh-window-remote-reconnecting-{dark,light}.png`
  generated from the real tree (`examples/ssh_window_preview.rs`).
* Compile-only / not runtime-qualified: browser wasm build (no wasm app target
  exists in this repo); macOS/Windows native SSH-window runtime (compile check
  only via `cargo check --workspace --all-targets`); real remote SSH host
  (tunnel flow is exercised with a TCP/WS stand-in plus existing
  `ssh_remote` fake-runner tests).
