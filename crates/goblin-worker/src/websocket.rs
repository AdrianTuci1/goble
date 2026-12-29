use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use futures::{SinkExt, StreamExt};
use goble_core::protocol::{
    decode_attachment_bytes, DesktopMessage, ScheduledTaskSummary, WorkerMessage,
};
use goble_core::worker::WorkerStatus;
use goble_daemon::DaemonPort;
use goble_harness_types::SessionId;
use goble_workflow::{WorkflowHostRequest, WorkflowRun};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use uuid::Uuid;

use crate::dsh_runner::{self, DshConfig};
use crate::runner::Runner;
use crate::state::{map_daemon_event, AppState};

/// Frames buffered in each direction of a connection bridge.
pub(crate) const FRAME_QUEUE: usize = 64;

/// One WebSocket frame in transport-independent form.
///
/// [`run_connection`] speaks this type, so the inbound axum endpoint
/// ([`ws_handler`]) and the outbound gateway client share one implementation of
/// the desktop protocol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WorkerFrame {
    Text(String),
    Binary(Vec<u8>),
    Close,
}

/// A bridge task that is aborted when the connection future is dropped, so a
/// cancelled connection (a shutdown, an aborted task) leaves no socket reader
/// or writer behind.
pub(crate) struct ConnectionTask(JoinHandle<()>);

impl ConnectionTask {
    pub(crate) fn spawn<F>(future: F) -> Self
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        Self(tokio::spawn(future))
    }

    /// Stop the task immediately.
    pub(crate) async fn abort(mut self) {
        self.0.abort();
        let _ = (&mut self.0).await;
    }

    /// Give the task `grace` to finish, then abort it.
    pub(crate) async fn settle(mut self, grace: Duration) {
        if tokio::time::timeout(grace, &mut self.0).await.is_err() {
            self.0.abort();
            let _ = (&mut self.0).await;
        }
    }
}

impl Drop for ConnectionTask {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Authorization header / query token extraction for `/ws`.
fn presented_token(headers: &HeaderMap, query: &std::collections::HashMap<String, String>) -> Option<String> {
    if let Some(value) = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
    {
        if let Some(token) = value.strip_prefix("Bearer ").or_else(|| value.strip_prefix("bearer ")) {
            if !token.trim().is_empty() {
                return Some(token.trim().to_string());
            }
        }
    }
    query
        .get("token")
        .or_else(|| query.get("access_token"))
        .filter(|token| !token.trim().is_empty())
        .cloned()
}

pub async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<Arc<AppState>>,
    Query(query): Query<std::collections::HashMap<String, String>>,
    headers: HeaderMap,
) -> impl IntoResponse {
    // A browser Origin from another site must not reach a localhost worker
    // port. Native/gateway clients send no Origin and are allowed.
    let origin = headers
        .get(axum::http::header::ORIGIN)
        .and_then(|value| value.to_str().ok());
    if !AppState::origin_allowed(origin) {
        return (
            StatusCode::FORBIDDEN,
            "origin not allowed to open a worker WebSocket",
        )
            .into_response();
    }
    // Once `/pair` has issued a session token it is required on `/ws`; a
    // freshly started worker that was never paired keeps the legacy path.
    let token = presented_token(&headers, &query);
    if !state.accepts_auth_token(token.as_deref()) {
        return (
            StatusCode::UNAUTHORIZED,
            "missing or invalid worker auth token",
        )
            .into_response();
    }
    ws.on_upgrade(|socket| handle_socket(socket, state))
}

/// axum adapter: translate socket frames to [`WorkerFrame`]s and back, then run
/// the shared connection loop.
async fn handle_socket(socket: WebSocket, state: Arc<AppState>) {
    let (mut sender, mut receiver) = socket.split();
    let (incoming_tx, incoming) = mpsc::channel(FRAME_QUEUE);
    let (outgoing, mut outgoing_rx) = mpsc::channel(FRAME_QUEUE);

    let reader = ConnectionTask::spawn(async move {
        while let Some(message) = receiver.next().await {
            let frame = match message {
                Ok(Message::Text(text)) => WorkerFrame::Text(text.to_string()),
                Ok(Message::Binary(bytes)) => WorkerFrame::Binary(bytes.to_vec()),
                Ok(Message::Close(_)) => WorkerFrame::Close,
                // Control frames are answered by axum; they carry no protocol.
                Ok(Message::Ping(_) | Message::Pong(_)) => continue,
                Err(_) => WorkerFrame::Close,
            };
            let closed = matches!(frame, WorkerFrame::Close);
            if incoming_tx.send(frame).await.is_err() || closed {
                break;
            }
        }
    });

    let writer = ConnectionTask::spawn(async move {
        while let Some(frame) = outgoing_rx.recv().await {
            let message = match frame {
                WorkerFrame::Text(text) => Message::Text(text.into()),
                WorkerFrame::Binary(bytes) => Message::Binary(bytes.into()),
                WorkerFrame::Close => {
                    let _ = sender.send(Message::Close(None)).await;
                    break;
                }
            };
            if sender.send(message).await.is_err() {
                break;
            }
        }
    });

    run_connection(state, incoming, outgoing).await;

    reader.abort().await;
    // `run_connection` drops the outgoing sender when it returns, so the writer
    // ends on its own; give it a moment to flush its close frame.
    writer.settle(Duration::from_millis(500)).await;
}

/// Run one worker connection over transport-independent frames.
///
/// Events from the worker's broadcast channel are forwarded as text frames;
/// incoming desktop messages are dispatched exactly as the axum endpoint did.
/// The connection owns the panes it opens, and closes them when it ends.
pub(crate) async fn run_connection(
    state: Arc<AppState>,
    mut incoming: mpsc::Receiver<WorkerFrame>,
    outgoing: mpsc::Sender<WorkerFrame>,
) {
    let mut rx = state.event_tx.subscribe();
    let mut shutdown = state.shutdown_receiver();

    let runner = Runner::new(state.clone());
    // Panes are owned by this connection: they are opened by it and closed
    // when it goes away, so another client cannot attach to or keep them alive.
    let pane_owner = Uuid::new_v4().to_string();
    loop {
        if *shutdown.borrow() {
            break;
        }
        tokio::select! {
            biased;
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    break;
                }
            }
            msg = rx.recv() => {
                match msg {
                    Ok(msg) => {
                        let json = match serde_json::to_string(&msg) {
                            Ok(j) => j,
                            Err(_) => continue,
                        };
                        if outgoing.send(WorkerFrame::Text(json)).await.is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
            frame = incoming.recv() => {
                match frame {
                    Some(WorkerFrame::Text(text)) => {
                        match serde_json::from_str::<DesktopMessage>(&text) {
                            Ok(desktop_msg) => {
                                // PTY traffic is intercepted before the connection-independent
                                // handlers so the manager knows who owns the pane.
                                if let Some(events) =
                                    handle_pty_desktop_message(&state, &pane_owner, &desktop_msg)
                                {
                                    for event in events {
                                        state.emit(event);
                                    }
                                    continue;
                                }
                                // A remote-DSH turn runs in its own task instead of
                                // blocking this connection: the loop has to stay free
                                // to read a `cancel_run` (and the next request) while
                                // the harness is working. The native runtime keeps the
                                // existing sequential handling.
                                if dsh_runner::dsh_runtime_selected()
                                    && dsh_runner::spawn_thread_reply(state.clone(), &desktop_msg)
                                        .is_some()
                                {
                                    continue;
                                }
                                let trace_id = desktop_trace_id(&desktop_msg);
                                if let Err(e) =
                                    handle_desktop_message(&state, &runner, desktop_msg).await
                                {
                                    // A request whose trace failed says so on
                                    // that trace, so the client that asked can
                                    // show the reason instead of waiting for a
                                    // run that never started.
                                    if let Some(trace_id) = trace_id {
                                        state.emit(WorkerMessage::AgentLog {
                                            trace_id: trace_id.clone(),
                                            step_id: "worker".to_string(),
                                            level: goble_core::execution::LogLevel::Error,
                                            message: e.to_string(),
                                        });
                                        state.emit(WorkerMessage::AgentFinished {
                                            trace_id,
                                            status:
                                                goble_core::execution::ExecutionStatus::Failure(
                                                    e.to_string(),
                                                ),
                                        });
                                    } else {
                                        state.emit(WorkerMessage::AgentFinished {
                                            trace_id: "unknown".to_string(),
                                            status:
                                                goble_core::execution::ExecutionStatus::Failure(
                                                    e.to_string(),
                                                ),
                                        });
                                    }
                                }
                            }
                            Err(error) => {
                                // A frame whose `kind` this worker does not know
                                // comes from a newer client: ignore it rather than
                                // failing a connection this worker cannot answer. A
                                // known frame with a broken payload is still reported.
                                if goble_core::protocol::is_unknown_kind(&error) {
                                    tracing::warn!("ignoring a desktop frame: {error}");
                                    continue;
                                }
                                state.emit(WorkerMessage::AgentFinished {
                                    trace_id: "unknown".to_string(),
                                    status: goble_core::execution::ExecutionStatus::Failure(
                                        format!("invalid message: {error}"),
                                    ),
                                });
                            }
                        }
                    }
                    // Binary frames carry no desktop protocol; they have never
                    // been dispatched.
                    Some(WorkerFrame::Binary(_)) => {}
                    Some(WorkerFrame::Close) | None => break,
                }
            }
        }
    }

    // The socket is gone, but its terminals are durable: detach only so a
    // reconnecting GUI can reattach to the still-running shell and replay its
    // scrollback. `ClosePty` (or worker shutdown) is what kills a child.
    let detached = state.pty.detach_owned(&pane_owner);
    if detached > 0 {
        tracing::debug!("detached {detached} PTY pane(s) after WebSocket close");
    }
}

/// Handle the PTY [`DesktopMessage`]s for the connection named `owner`.
///
/// Returns `Some(events)` when `msg` is one of the four PTY messages, `None`
/// when it belongs to another handler. The caller emits the events; output and
/// exits arrive on the same channel from the manager's reader and waiter tasks.
pub fn handle_pty_desktop_message(
    state: &Arc<AppState>,
    owner: &str,
    msg: &DesktopMessage,
) -> Option<Vec<WorkerMessage>> {
    use DesktopMessage as DM;
    let events = match msg {
        DM::OpenPty {
            pane_id,
            cwd,
            cols,
            rows,
        } => state.pty.spawn(owner, pane_id, cwd, *cols, *rows),
        DM::PtyInput { pane_id, data } => state.pty.input(owner, pane_id, data),
        DM::PtyResize {
            pane_id,
            cols,
            rows,
        } => state.pty.resize(owner, pane_id, *cols, *rows),
        DM::ClosePty { pane_id } => state.pty.close(owner, pane_id),
        DM::AttachPty {
            pane_id,
            cols,
            rows,
        } => state.pty.attach(owner, pane_id, *cols, *rows),
        _ => return None,
    };
    Some(events)
}

/// The run a message belongs to, when it names one. A failure is reported on
/// that trace so the client that asked is the one that hears about it.
fn desktop_trace_id(msg: &DesktopMessage) -> Option<String> {
    match msg {
        DesktopMessage::RunAgent { trace_id, .. }
        | DesktopMessage::RunAgentForThreadReply { trace_id, .. }
        | DesktopMessage::AnswerUser { trace_id, .. }
        | DesktopMessage::AnswerCommand { trace_id, .. }
        | DesktopMessage::CancelRun { trace_id } => Some(trace_id.clone()),
        _ => None,
    }
}

/// goble-core's command decision and the daemon protocol's name the same three
/// answers in separate enums; the worker is where one becomes the other.
fn command_decision_to_daemon(
    decision: goble_core::harness::CommandDecision,
) -> goble_harness_types::CommandDecision {
    use goble_core::harness::CommandDecision as Core;
    match decision {
        Core::Approve(text) => goble_harness_types::CommandDecision::Approve(text),
        Core::Edit(text) => goble_harness_types::CommandDecision::Edit(text),
        Core::Reject(reason) => goble_harness_types::CommandDecision::Reject(reason),
    }
}

/// Largest attachment the worker accepts, after base64 decoding.
const MAX_ATTACHMENT_BYTES: usize = 16 * 1024 * 1024;

/// Write an uploaded file under `<workspace>/attachments` and return its path.
fn store_attachment(upload_id: &str, name: &str, data: &str) -> anyhow::Result<String> {
    let bytes = decode_attachment_bytes(data)?;
    if bytes.len() > MAX_ATTACHMENT_BYTES {
        anyhow::bail!(
            "the attachment is {} bytes; the limit is {}",
            bytes.len(),
            MAX_ATTACHMENT_BYTES
        );
    }
    let dir = crate::pty::workspace_root().join("attachments");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!(
        "{}-{}",
        safe_component(upload_id),
        safe_component(name)
    ));
    std::fs::write(&path, &bytes)?;
    Ok(path.display().to_string())
}

/// A path component that stays inside the workspace: directories are dropped,
/// anything awkward becomes `_`, and an empty result is named `attachment`.
fn safe_component(value: &str) -> String {
    let base = value
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(value)
        .trim()
        .trim_start_matches('.');
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches('_').trim_start_matches('.');
    if cleaned.is_empty() {
        "attachment".to_string()
    } else {
        cleaned.chars().take(80).collect()
    }
}

fn pty_pane_id(msg: &DesktopMessage) -> Option<String> {
    match msg {
        DesktopMessage::OpenPty { pane_id, .. }
        | DesktopMessage::PtyInput { pane_id, .. }
        | DesktopMessage::PtyResize { pane_id, .. }
        | DesktopMessage::AttachPty { pane_id, .. }
        | DesktopMessage::ClosePty { pane_id } => Some(pane_id.clone()),
        _ => None,
    }
}

async fn handle_desktop_message(
    state: &Arc<AppState>,
    runner: &Runner,
    msg: DesktopMessage,
) -> anyhow::Result<()> {
    // Request-correlated UI backend RPCs (snapshot/settings/chats/files/media/
    // git/cancel) are self-contained and answered from `remote_ops`.
    if let Some(result) = crate::remote_ops::handle_rpc(state, &msg) {
        match result {
            Ok(reply) => {
                let topic = match &reply {
                    WorkerMessage::SettingUpdated { .. } => Some("settings"),
                    WorkerMessage::MessageStored { .. }
                    | WorkerMessage::ChatDeleted { .. }
                    | WorkerMessage::Chat { .. } => Some("chats"),
                    WorkerMessage::FileWritten { .. } => Some("files"),
                    _ => None,
                };
                state.emit(reply);
                if let Some(topic) = topic {
                    state.emit(WorkerMessage::Event {
                        topic: topic.to_string(),
                        payload: serde_json::json!({}),
                    });
                }
            }
            Err((request_id, error)) => {
                state.emit(crate::remote_ops::RpcError::error(request_id, error));
            }
        }
        return Ok(());
    }
    match msg {
        DesktopMessage::Hello {
            protocol_version,
            client_id,
            token,
            capabilities,
            origin,
        } => {
            if let Some(origin) = origin {
                if !AppState::origin_allowed(Some(&origin)) {
                    state.emit(WorkerMessage::OperationError {
                        request_id: None,
                        code: "origin_rejected".to_string(),
                        message: format!("origin {origin} is not allowed"),
                    });
                    return Ok(());
                }
            }
            if !state.accepts_auth_token(token.as_deref()) {
                state.emit(WorkerMessage::OperationError {
                    request_id: None,
                    code: "auth_rejected".to_string(),
                    message: "missing or invalid worker auth token".to_string(),
                });
                return Ok(());
            }
            tracing::debug!(
                "client {client_id} hello: protocol {protocol_version}, capabilities {capabilities:?}"
            );
            state.emit(WorkerMessage::HelloAck {
                worker_id: state.worker_id.clone(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                protocol_version: goble_core::protocol::PROTOCOL_VERSION,
                capabilities: goble_core::protocol::worker_capabilities(),
            });
        }
        // Handled at the top of this function; these arms keep the match
        // exhaustive.
        DesktopMessage::SnapshotRequest { .. }
        | DesktopMessage::SettingsRequest { .. }
        | DesktopMessage::SetSettingRequest { .. }
        | DesktopMessage::ProjectsRequest { .. }
        | DesktopMessage::ChatsRequest { .. }
        | DesktopMessage::ChatRequest { .. }
        | DesktopMessage::CreateChatRequest { .. }
        | DesktopMessage::AppendChatMessageRequest { .. }
        | DesktopMessage::DeleteChatRequest { .. }
        | DesktopMessage::ListDirRequest { .. }
        | DesktopMessage::ReadFileRequest { .. }
        | DesktopMessage::ReadMediaRequest { .. }
        | DesktopMessage::WriteFileRequest { .. }
        | DesktopMessage::ChangedFilesRequest { .. }
        | DesktopMessage::DiffRequest { .. }
        | DesktopMessage::CancelRequest { .. }
        | DesktopMessage::Subscribe { .. } => {}
        // Daemon transcript reversibility + workflow host requests are handled
        // by the shared (and independently testable) `handle_daemon_desktop_message`.
        msg @ (DesktopMessage::Rewind { .. }
        | DesktopMessage::Fork { .. }
        | DesktopMessage::Replay { .. }
        | DesktopMessage::Checkpoints { .. }
        | DesktopMessage::Select { .. }
        | DesktopMessage::Apply { .. }
        | DesktopMessage::Release { .. }
        | DesktopMessage::Discard { .. }
        | DesktopMessage::RunWorkflow { .. }) => {
            handle_daemon_desktop_message(state, &msg)?;
        }
        // PTY messages are connection-scoped and are intercepted in
        // `handle_socket`, which knows the owner. This arm only keeps the match
        // exhaustive; it answers a caller that bypassed that interception.
        msg @ (DesktopMessage::OpenPty { .. }
        | DesktopMessage::PtyInput { .. }
        | DesktopMessage::PtyResize { .. }
        | DesktopMessage::AttachPty { .. }
        | DesktopMessage::ClosePty { .. }) => {
            if let Some(pane_id) = pty_pane_id(&msg) {
                state.emit(WorkerMessage::PtyError {
                    pane_id,
                    message: "PTY messages are handled per connection".to_string(),
                });
            }
        }
        DesktopMessage::PairRequest {
            worker_id,
            pairing_code_hash,
            link_id,
        } => {
            if worker_id == state.worker_id {
                if state.is_mtls_active()
                    || state.is_paired(pairing_code_hash.as_deref().unwrap_or_default())
                {
                    // The link travels only on the pairing handshake, and only
                    // once the worker has accepted the desktop. A worker that
                    // does not run telemetry yet keeps it for the build that
                    // does.
                    if let Some(link_id) = link_id {
                        state.adopt_link_id(&link_id);
                    }
                    state.emit(WorkerMessage::Paired);
                }
            }
        }
        DesktopMessage::RunAgent {
            trace_id,
            agent_id,
            spec,
            mcp_servers,
        } => {
            state.store_agent(spec.clone());
            for server in mcp_servers.clone() {
                state.store_mcp(server);
            }
            let secrets = state.secrets.lock().values().cloned().collect();
            runner
                .run_agent(trace_id, agent_id, spec, mcp_servers, secrets)
                .await?;
        }
        DesktopMessage::ScheduleAgent {
            agent_id,
            trigger,
            mcp_servers,
        } => {
            for server in mcp_servers.clone() {
                state.store_mcp(server);
            }
            let scheduler = state
                .scheduler()
                .ok_or_else(|| anyhow::anyhow!("scheduler not available"))?;
            scheduler.schedule(agent_id.clone(), trigger)?;
            state.emit(WorkerMessage::AgentLog {
                trace_id: format!("schedule-{}", agent_id),
                step_id: "scheduler".to_string(),
                level: goble_core::execution::LogLevel::Info,
                message: "scheduled".to_string(),
            });
        }
        DesktopMessage::PushSecrets { secrets } => {
            // A push is a seed, not the mechanism: only the names this
            // workspace does not already hold are taken. The worker's vault is
            // authoritative for the workspace, so a client whose local key
            // differs must not change what the remote turns authenticate with
            // — that is the explicit `SetVaultSecret` act.
            let fresh: Vec<goble_core::secret::Secret> = secrets
                .into_iter()
                .filter(|secret| !state.holds_secret(&secret.name))
                .collect();
            if fresh.is_empty() {
                return Ok(());
            }
            {
                let mut vault = state.file_vault.lock();
                for secret in &fresh {
                    vault.set(&secret.name, &secret.encrypted_value, b"").ok();
                }
            }
            for secret in fresh {
                state.store_secret(secret);
            }
            // `save_vault` takes the same lock, so it is released first.
            state.save_vault(b"").ok();
        }
        DesktopMessage::PushMcpServers { servers } => {
            for server in servers {
                state.store_mcp(server);
            }
        }
        // An agent edited on a client is written to the store as well as the
        // in-memory map, so `query_entities` lists it after a reconnect and the
        // next run resolves the same spec a restart would.
        DesktopMessage::UpdateAgent { agent_id, spec } => {
            if spec.id == agent_id {
                if let Ok(store) = state.store() {
                    let json = serde_json::to_string(&spec).unwrap_or_default();
                    let _ = store.insert_agent(
                        &spec.id.0,
                        &spec.name,
                        &json,
                        &spec.created_at,
                        &spec.updated_at,
                    );
                }
                state.store_agent(spec);
            }
        }
        DesktopMessage::RemoveAgent { agent_id } => {
            state.agents.lock().remove(&agent_id);
            if let Ok(store) = state.store() {
                let _ = store.delete_agent(&agent_id.0);
            }
        }
        DesktopMessage::RunTeam { trace_id, team_id } => {
            runner.run_team(trace_id, team_id).await?;
        }
        DesktopMessage::RunAgentForThreadReply {
            trace_id,
            thread_id,
            agent_id,
            prompt,
            spec,
            mcp_servers,
        } => {
            state.store_agent(spec.clone());
            for server in mcp_servers.clone() {
                state.store_mcp(server);
            }
            {
                // Remember which conversation the trace belongs to, so an answer
                // that arrives later continues the same one. The map is only
                // read for traces that paused on a question; cap it so a worker
                // running for weeks does not grow without bound.
                let mut threads = state.threads_by_trace.lock();
                if threads.len() > 512 {
                    threads.clear();
                }
                threads.insert(trace_id.clone(), thread_id.clone());
            }
            // A worker image built with the remote DSH runtime drives the
            // harness installed in its sandbox (through the same
            // `run_agent_for_thread_reply` frame, so clients and the gateway need
            // no new request kind). Every other worker keeps the native harness.
            if dsh_runner::dsh_runtime_selected() {
                let config = DshConfig::from_env(Some(state.config.lock().workspace_root.clone()));
                let content = dsh_runner::run_thread_reply(
                    state,
                    &config,
                    trace_id.clone(),
                    thread_id.clone(),
                    agent_id,
                    prompt,
                )
                .await?;
                if let Some(content) = content {
                    state.emit(WorkerMessage::ThreadAgentReply {
                        trace_id,
                        thread_id,
                        content,
                    });
                }
                return Ok(());
            }
            let secrets = state.secrets.lock().values().cloned().collect();
            let content = runner
                .run_agent_for_thread_reply(
                    trace_id.clone(),
                    thread_id.clone(),
                    agent_id,
                    spec,
                    prompt,
                    mcp_servers,
                    secrets,
                )
                .await?;
            // A turn that paused on a question or a proposal has no answer
            // yet; the reply is posted when the client's answer settles it.
            if let Some(content) = content {
                state.emit(WorkerMessage::ThreadAgentReply {
                    trace_id,
                    thread_id,
                    content,
                });
            }
        }
        // Stop a running harness: first a remote DSH run, then the in-process
        // native harness session (whose daemon cancel flips the harness cancel
        // bit, dropping any active shell command's process group). A trace that
        // already settled is a no-op, so a client racing the end of a turn is
        // not punished.
        DesktopMessage::CancelRun { trace_id } => {
            let cancelled = state.dsh_runs.cancel(&trace_id)
                || state
                    .daemon()
                    .cancel(&SessionId::new(trace_id.clone()))
                    .is_ok();
            if !cancelled {
                state.emit(WorkerMessage::AgentLog {
                    trace_id,
                    step_id: "worker".to_string(),
                    level: goble_core::execution::LogLevel::Warn,
                    message: "no cancellable run is live for this trace".to_string(),
                });
            }
        }
        DesktopMessage::Ping => {
            state.emit(WorkerMessage::Pong);
            state.emit(WorkerMessage::StatusReport {
                worker_id: state.worker_id.clone(),
                status: WorkerStatus::Online,
                load: 0,
            });
        }
        DesktopMessage::SetVaultSecret { name, value } => {
            if state.file_vault.lock().set(&name, &value, b"").is_ok() {
                state.save_vault(b"")?;
            }
            state.emit(WorkerMessage::VaultSecret {
                name,
                value: Some(value),
            });
        }
        DesktopMessage::GetVaultSecret { name } => {
            let value = state.file_vault.lock().get(&name, b"").ok().flatten();
            state.emit(WorkerMessage::VaultSecret { name, value });
        }
        DesktopMessage::ListScheduledTasks => {
            let tasks: Vec<ScheduledTaskSummary> = state
                .scheduler()
                .map(|s| {
                    s.list_tasks()
                        .unwrap_or_default()
                        .into_iter()
                        .map(|t| ScheduledTaskSummary {
                            id: t.id,
                            agent_id: t.agent_id,
                            trigger: t.trigger,
                            enabled: t.enabled,
                        })
                        .collect()
                })
                .unwrap_or_default();
            state.emit(WorkerMessage::ScheduledTasks { tasks });
        }
        DesktopMessage::CancelScheduledTask { task_id } => {
            if let Some(scheduler) = state.scheduler() {
                scheduler.cancel_task(&task_id)?;
            }
            state.emit(WorkerMessage::TaskCancelled { task_id });
        }
        DesktopMessage::GetTrace { trace_id } => {
            let trace = state.get_trace(&trace_id);
            state.emit(WorkerMessage::Trace { trace_id, trace });
        }
        // A client answered an `AskUser`; the daemon resumes the suspended run
        // with that answer, and its remaining events arrive on the normal
        // stream under the same trace id.
        DesktopMessage::AnswerUser { trace_id, answer } => {
            let thread_id = state.threads_by_trace.lock().get(&trace_id).cloned();
            let daemon = state.daemon();
            let session = SessionId::new(trace_id.clone());
            // Subscribe before resuming, or the first frames of the
            // continuation land between the resume and the subscription.
            let mut rx = daemon.subscribe();
            daemon.resume(&session, &answer, None)?;
            let runner = Runner::new(state.clone());
            tokio::spawn(async move {
                runner.settle_resumed(trace_id, thread_id, &mut rx).await;
            });
        }
        // A client decided the command a run proposed. The resume runs the
        // approved line (or fails the call on a refusal) and the rest of the
        // turn arrives on the normal stream under the same trace id.
        DesktopMessage::AnswerCommand { trace_id, decision } => {
            let thread_id = state.threads_by_trace.lock().get(&trace_id).cloned();
            let daemon = state.daemon();
            let session = SessionId::new(trace_id.clone());
            let mut rx = daemon.subscribe();
            daemon.resume_command(&session, command_decision_to_daemon(decision))?;
            let runner = Runner::new(state.clone());
            tokio::spawn(async move {
                runner.settle_resumed(trace_id, thread_id, &mut rx).await;
            });
        }
        // A file from the phone lands in the worker's workspace, so the agent
        // reads it like any other file there and the path the answer carries
        // is real on the machine that runs the turn.
        DesktopMessage::UploadAttachment {
            upload_id,
            name,
            data,
        } => match store_attachment(&upload_id, &name, &data) {
            Ok(path) => state.emit(WorkerMessage::AttachmentStored {
                upload_id,
                path: Some(path),
                error: None,
            }),
            Err(error) => state.emit(WorkerMessage::AttachmentStored {
                upload_id,
                path: None,
                error: Some(error.to_string()),
            }),
        },
        // The phone's dictation segments. The provider call runs off the socket
        // loop, so a slow transcription never holds up the connection's other
        // frames, and the answer lands under the request it belongs to.
        DesktopMessage::TranscribeAudio {
            request_id,
            provider,
            model,
            mime,
            data,
        } => {
            let state = Arc::clone(state);
            tokio::spawn(async move {
                let secrets = state.secrets.lock().clone();
                let result = match decode_attachment_bytes(&data) {
                    Ok(bytes) => {
                        crate::transcribe::transcribe(&secrets, &provider, &model, &mime, bytes)
                            .await
                    }
                    Err(error) => Err(anyhow::anyhow!("the recording is not base64: {error}")),
                };
                let (text, error) = match result {
                    Ok(text) => (Some(text), None),
                    Err(error) => (None, Some(error.to_string())),
                };
                state.emit(WorkerMessage::TranscriptionResult {
                    request_id,
                    text,
                    error,
                });
            });
        }
        DesktopMessage::QueryEntities { entity_type, query } => {
            let (entity_type, items) = query_store_entities(state, &entity_type, query.as_deref())?;
            state.emit(WorkerMessage::EntityList { entity_type, items });
        }
        DesktopMessage::TriggerSnapshot => {
            // The DeepSeek account credentials live in the harness home while a
            // run is in flight; a snapshot of the sandbox filesystem must not
            // carry them (dsh-remote deletes them before its snapshot for the
            // same reason). A run that is still active re-installs the file it
            // needs from the vault or the sandbox environment.
            let dsh_config = DshConfig::from_env(Some(state.config.lock().workspace_root.clone()));
            if let Err(error) = dsh_config.cleanup_before_snapshot() {
                tracing::warn!("could not remove the DSH credentials before snapshot: {error}");
            }
            if let Some(provider) = state.snapshot_provider() {
                if let Some(cluster_key) = state.cluster_key() {
                    let store = state.store()?;
                    let worker_id = state.worker_id.clone();
                    let snapshot = goble_core::snapshot::Snapshot::from_store(
                        &store,
                        &worker_id,
                        &cluster_key,
                    )?;
                    provider.upload_snapshot(&worker_id, &snapshot)?;
                    state.emit(WorkerMessage::AgentLog {
                        trace_id: "snapshot".to_string(),
                        step_id: "snapshot".to_string(),
                        level: goble_core::execution::LogLevel::Info,
                        message: "snapshot uploaded".to_string(),
                    });
                }
            }
        }
    }
    Ok(())
}

/// Handle the daemon reversibility and workflow [`DesktopMessage`]s.
///
/// These drive the embedded daemon's harness-agnostic transcript reversibility
/// (rewind/fork/replay/checkpoints/settle) and its workflow host, mapping each to
/// the corresponding [`DaemonPort`] method and forwarding the resulting
/// [`DaemonEvent`]s / results onto the worker's [`WorkerMessage`] event channel.
///
/// Returns `Ok(true)` when `msg` was one of these daemon messages (and was
/// handled), `Ok(false)` when it is not. Kept independent of the [`Runner`] so it
/// can be unit/integration tested without driving a full agent turn.
pub fn handle_daemon_desktop_message(
    state: &Arc<AppState>,
    msg: &DesktopMessage,
) -> anyhow::Result<bool> {
    use DesktopMessage as DM;
    match msg {
        DM::Rewind { session_id, at } => {
            let sid = SessionId::new(session_id.clone());
            let removed = state.daemon_state().rewind(&sid, *at)?;
            state.emit(WorkerMessage::RewindResult {
                session_id: sid.0,
                removed,
            });
            Ok(true)
        }
        DM::Fork {
            session_id,
            at,
            new_session_id,
        } => {
            let sid = SessionId::new(session_id.clone());
            let new_sid =
                state
                    .daemon_state()
                    .fork(&sid, *at, SessionId::new(new_session_id.clone()))?;
            state.emit(WorkerMessage::ForkResult {
                session_id: sid.0,
                new_session_id: new_sid.0,
            });
            Ok(true)
        }
        DM::Replay { session_id, at } => {
            let sid = SessionId::new(session_id.clone());
            let events = state.daemon_state().replay(&sid, *at)?;
            for event in events {
                if let Some(msg) = map_daemon_event(event) {
                    state.emit(msg);
                }
            }
            state.emit(WorkerMessage::ReplayResult {
                session_id: sid.0,
                at: *at,
            });
            Ok(true)
        }
        DM::Checkpoints { session_id } => {
            let sid = SessionId::new(session_id.clone());
            let checkpoints = state
                .daemon_state()
                .checkpoints(&sid)?
                .into_iter()
                .map(|c| serde_json::to_value(c).unwrap_or_default())
                .collect();
            state.emit(WorkerMessage::CheckpointsResult {
                session_id: sid.0,
                checkpoints,
            });
            Ok(true)
        }
        DM::Select { session_id, at } => {
            let sid = SessionId::new(session_id.clone());
            state.daemon_state().select(&sid, *at)?;
            state.emit(WorkerMessage::SelectResult {
                session_id: sid.0,
                at: *at,
            });
            Ok(true)
        }
        DM::Apply { session_id, at } => {
            let sid = SessionId::new(session_id.clone());
            let removed = state.daemon_state().apply(&sid, *at)?;
            state.emit(WorkerMessage::ApplyResult {
                session_id: sid.0,
                removed,
            });
            Ok(true)
        }
        DM::Release { session_id, at } => {
            let sid = SessionId::new(session_id.clone());
            let released = state.daemon_state().release(&sid, *at)?;
            state.emit(WorkerMessage::ReleaseResult {
                session_id: sid.0,
                released,
            });
            Ok(true)
        }
        DM::Discard { session_id, at } => {
            let sid = SessionId::new(session_id.clone());
            let removed = state.daemon_state().discard(&sid, *at)?;
            state.emit(WorkerMessage::DiscardResult {
                session_id: sid.0,
                removed,
            });
            Ok(true)
        }
        DM::RunWorkflow { request } => {
            let req: WorkflowHostRequest = serde_json::from_value(request.clone())?;
            let run: WorkflowRun = state.daemon_state().run_workflow(req)?;
            state.emit(WorkerMessage::WorkflowRun {
                run: serde_json::to_value(&run)?,
            });
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// Read one `query_entities` request, returning the `entity_type` its answer
/// must carry and the items.
///
/// Almost every entity answers under the type the client asked for. A single
/// chat is the exception: it answers under `chat:<id>`, a kind that names the
/// chat it is about. The relay carries no request id, so that distinct kind is
/// what lets a client with two transcript reads in flight pair each reply with
/// the request that asked for it. [`query_chat`] owns that kind.
fn query_store_entities(
    state: &Arc<AppState>,
    entity_type: &str,
    query: Option<&str>,
) -> anyhow::Result<(String, Vec<serde_json::Value>)> {
    if entity_type == "chat" {
        return query_chat(state, query);
    }
    let items = query_entity_items(state, entity_type)?;
    Ok((entity_type.to_string(), items))
}

/// One chat and its transcript, answered under `chat:<id>`. A child chat is
/// readable here too: its own messages live under its own id, never the
/// parent's. An unknown id is an empty list, not an error, because a client
/// asking for a conversation the worker no longer has should see nothing
/// rather than a failed request.
fn query_chat(
    state: &Arc<AppState>,
    query: Option<&str>,
) -> anyhow::Result<(String, Vec<serde_json::Value>)> {
    let Some(chat_id) = query else {
        return Ok(("chat".to_string(), Vec::new()));
    };
    let response_type = format!("chat:{chat_id}");
    let store = state.store()?;
    let Some((id, title, parent_chat_id, created_at, updated_at)) = store.get_chat(chat_id)? else {
        return Ok((response_type, Vec::new()));
    };
    let messages = store
        .list_chat_messages(&id)?
        .into_iter()
        .map(|(message_id, role, content, _tool_calls, created_at)| {
            serde_json::json!({
                "id": message_id,
                "role": role,
                "content": content,
                "created_at": created_at,
            })
        })
        .collect::<Vec<_>>();
    Ok((
        response_type,
        vec![serde_json::json!({
            "id": id,
            "title": title,
            "parent_chat_id": parent_chat_id,
            "created_at": created_at,
            "updated_at": updated_at,
            "messages": messages,
        })],
    ))
}

/// Read one non-chat entity type from the worker's store.
fn query_entity_items(
    state: &Arc<AppState>,
    entity_type: &str,
) -> anyhow::Result<Vec<serde_json::Value>> {
    let store = state.store()?;
    match entity_type {
        "agents" => {
            let rows = store.list_agents()?;
            let mut items = Vec::new();
            for (id, name, spec, created_at, updated_at) in rows {
                let spec: serde_json::Value = serde_json::from_str(&spec).unwrap_or_default();
                items.push(serde_json::json!({
                    "id": id,
                    "name": name,
                    "spec": spec,
                    "created_at": created_at,
                    "updated_at": updated_at,
                }));
            }
            Ok(items)
        }
        "teams" => {
            let rows = store.list_teams()?;
            let mut items = Vec::new();
            for (id, name, metadata, created_at) in rows {
                let members: Vec<String> = store
                    .list_team_members(&id)?
                    .into_iter()
                    .map(|(_, agent_id)| agent_id)
                    .collect();
                let metadata: serde_json::Value =
                    serde_json::from_str(&metadata).unwrap_or_default();
                items.push(serde_json::json!({
                    "id": id,
                    "name": name,
                    "metadata": metadata,
                    "members": members,
                    "created_at": created_at,
                }));
            }
            Ok(items)
        }
        "workflows" => {
            let rows = store.list_workflows()?;
            let mut items = Vec::new();
            for (id, name, description, spec, trigger, enabled, created_at, updated_at) in rows {
                let spec: serde_json::Value = serde_json::from_str(&spec).unwrap_or_default();
                items.push(serde_json::json!({
                    "id": id,
                    "name": name,
                    "description": description,
                    "spec": spec,
                    "trigger": trigger,
                    "enabled": enabled,
                    "created_at": created_at,
                    "updated_at": updated_at,
                }));
            }
            Ok(items)
        }
        // A phone lists runs; the full trace JSON is large enough to dwarf the
        // list and no client reads it here, so each item keeps only the run's
        // identity and outcome. The cap keeps the newest fifty runs in one frame.
        "executions" => {
            let rows = store.list_executions()?;
            let items = rows
                .into_iter()
                .take(50)
                .map(
                    |(id, agent_id, worker_id, status, _trace, started_at, finished_at)| {
                        serde_json::json!({
                            "id": id,
                            "agent_id": agent_id,
                            "worker_id": worker_id,
                            "status": status,
                            "started_at": started_at,
                            "finished_at": finished_at,
                        })
                    },
                )
                .collect();
            Ok(items)
        }
        // The conversations the worker has stored, newest first, each with its
        // transcript. A phone lists them to show history that outlives its own
        // process; the cap keeps one frame small enough to cross the relay.
        "chats" => {
            let rows = store.list_chats()?;
            let mut items = Vec::new();
            for (id, title, _provider, _model, created_at, updated_at) in rows.into_iter().take(50)
            {
                let messages = store
                    .list_chat_messages(&id)?
                    .into_iter()
                    .map(|(message_id, role, content, _tool_calls, created_at)| {
                        serde_json::json!({
                            "id": message_id,
                            "role": role,
                            "content": content,
                            "created_at": created_at,
                        })
                    })
                    .collect::<Vec<_>>();
                items.push(serde_json::json!({
                    "id": id,
                    "title": title,
                    "created_at": created_at,
                    "updated_at": updated_at,
                    "messages": messages,
                }));
            }
            Ok(items)
        }
        // A sub-agent is stored as a child chat, so the "chats" arm above does
        // not carry it. The listing joins the parent's title and the child's
        // message facts in the store's single read; the cap keeps the newest
        // hundred cards in one frame.
        "subagents" => {
            let rows = store.list_subagent_chats(100)?;
            let items = rows
                .into_iter()
                .map(|chat| {
                    serde_json::json!({
                        "id": chat.id,
                        "title": chat.title,
                        "parent_chat_id": chat.parent_chat_id,
                        "parent_title": chat.parent_title,
                        "created_at": chat.created_at,
                        "updated_at": chat.updated_at,
                        "message_count": chat.message_count,
                        "last_message": chat.last_message,
                        "last_role": chat.last_role,
                        "last_message_at": chat.last_message_at,
                    })
                })
                .collect();
            Ok(items)
        }
        "mcp_servers" => {
            let rows = store.list_mcp_servers()?;
            let items = rows
                .into_iter()
                .map(
                    |(
                        id,
                        name,
                        source,
                        source_value,
                        manifest,
                        credentials_key,
                        secret_ids,
                        enabled_tools,
                        installed_at,
                        updated_at,
                    )| {
                        let manifest: serde_json::Value =
                            serde_json::from_str(&manifest).unwrap_or_default();
                        let secret_ids: serde_json::Value =
                            serde_json::from_str(&secret_ids).unwrap_or_default();
                        let enabled_tools: serde_json::Value =
                            serde_json::from_str(&enabled_tools).unwrap_or_default();
                        serde_json::json!({
                            "id": id,
                            "name": name,
                            "source": source,
                            "source_value": source_value,
                            "manifest": manifest,
                            "credentials_key": credentials_key,
                            "secret_ids": secret_ids,
                            "enabled_tools": enabled_tools,
                            "installed_at": installed_at,
                            "updated_at": updated_at,
                        })
                    },
                )
                .collect();
            Ok(items)
        }
        _ => anyhow::bail!("unknown entity type: {entity_type}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use goble_core::secret::Secret;
    use goble_core::worker::WorkerId;

    /// A worker whose vault lives in a temp dir, so nothing touches
    /// `/var/goblin/vault.json`.
    fn test_state() -> (tempfile::TempDir, Arc<AppState>) {
        let tmp = tempfile::tempdir().unwrap();
        let state = AppState::new(WorkerId::generate());
        state.set_vault_path(tmp.path().join("vault.json"));
        (tmp, state)
    }

    fn pushed(value: &[u8]) -> DesktopMessage {
        DesktopMessage::PushSecrets {
            secrets: vec![Secret::new("llm_api_key", "openai", value.to_vec())],
        }
    }

    #[tokio::test]
    async fn test_pty_messages_are_intercepted_per_connection() {
        let (_tmp, state) = test_state();

        assert!(
            handle_pty_desktop_message(&state, "conn", &DesktopMessage::Ping).is_none(),
            "non-PTY messages fall through to the regular handler"
        );

        let missing = handle_pty_desktop_message(
            &state,
            "conn",
            &DesktopMessage::PtyInput {
                pane_id: "missing".to_string(),
                data: goble_core::protocol::encode_pty_bytes(b"x"),
            },
        )
        .expect("PtyInput is a PTY message");
        assert!(matches!(
            &missing[..],
            [WorkerMessage::PtyError { pane_id, .. }] if pane_id == "missing"
        ));

        let closed = handle_pty_desktop_message(
            &state,
            "conn",
            &DesktopMessage::ClosePty {
                pane_id: "missing".to_string(),
            },
        )
        .expect("ClosePty is a PTY message");
        assert!(closed.is_empty(), "closing an absent pane is a no-op");
    }

    /// The transport-agnostic loop answers the desktop `Ping` with `Pong` and a
    /// status report, without an axum socket in the way.
    #[tokio::test]
    async fn test_run_connection_dispatches_ping_through_channels() {
        let (_tmp, state) = test_state();
        let (incoming_tx, incoming) = tokio::sync::mpsc::channel(8);
        let (outgoing, mut outgoing_rx) = tokio::sync::mpsc::channel(8);

        let connection = tokio::spawn(run_connection(state.clone(), incoming, outgoing));
        incoming_tx
            .send(WorkerFrame::Text(
                serde_json::to_string(&DesktopMessage::Ping).unwrap(),
            ))
            .await
            .unwrap();

        let mut pong = false;
        let mut status = false;
        let answered = tokio::time::timeout(Duration::from_secs(5), async {
            while let Some(frame) = outgoing_rx.recv().await {
                let WorkerFrame::Text(text) = frame else {
                    continue;
                };
                match serde_json::from_str::<WorkerMessage>(&text).unwrap() {
                    WorkerMessage::Pong => pong = true,
                    WorkerMessage::StatusReport { .. } => status = true,
                    _ => {}
                }
                if pong && status {
                    return;
                }
            }
        })
        .await;
        assert!(answered.is_ok(), "the connection did not answer the ping");
        assert!(pong && status, "pong={pong} status={status}");

        incoming_tx.send(WorkerFrame::Close).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), connection)
            .await
            .expect("the connection did not end on close")
            .unwrap();
    }

    /// A freshly provisioned worker holds nothing; the push is what fills it.
    #[tokio::test]
    async fn test_push_secrets_fills_a_worker_that_holds_nothing() {
        let (_tmp, state) = test_state();
        let runner = Runner::new(state.clone());

        handle_desktop_message(&state, &runner, pushed(b"sk-client"))
            .await
            .unwrap();

        assert!(
            state
                .secrets
                .lock()
                .values()
                .any(|s| s.name == "llm_api_key" && s.encrypted_value == b"sk-client"),
            "the worker holds the pushed key under the name it resolves"
        );
    }

    /// What `goble secret set --worker …` leaves behind: the vault holds the
    /// value this workspace authenticates with. A client that connects with a
    /// different local key must not rewrite it.
    ///
    /// `CredentialVault::set` refuses an empty passphrase and the message
    /// handlers pass `b""`, so this vault is written under one — the state a
    /// vault written by an explicit act is in.
    #[tokio::test]
    async fn test_push_secrets_does_not_overwrite_a_name_the_vault_holds() {
        let (_tmp, state) = test_state();
        state
            .file_vault
            .lock()
            .set("llm_api_key", b"sk-worker", b"passphrase")
            .unwrap();
        let runner = Runner::new(state.clone());

        handle_desktop_message(&state, &runner, pushed(b"sk-client"))
            .await
            .unwrap();

        assert_eq!(
            state
                .file_vault
                .lock()
                .get("llm_api_key", b"passphrase")
                .unwrap(),
            Some(b"sk-worker".to_vec()),
            "the worker's vault is authoritative"
        );
        assert!(
            state
                .secrets
                .lock()
                .values()
                .all(|s| s.name != "llm_api_key"),
            "nor is the pushed value taken into memory"
        );
    }

    /// The same rule for a name the worker already holds in memory: the second
    /// push is a gap that is not there.
    #[tokio::test]
    async fn test_push_secrets_does_not_overwrite_a_name_already_held() {
        let (_tmp, state) = test_state();
        state.store_secret(Secret::new("llm_api_key", "openai", b"sk-first".to_vec()));
        let runner = Runner::new(state.clone());

        handle_desktop_message(&state, &runner, pushed(b"sk-second"))
            .await
            .unwrap();

        let held: Vec<Vec<u8>> = state
            .secrets
            .lock()
            .values()
            .map(|s| s.encrypted_value.clone())
            .collect();
        assert_eq!(
            held,
            vec![b"sk-first".to_vec()],
            "the value the worker holds stays the one it resolves"
        );
    }

    /// An upload name cannot walk out of the attachments directory, and an
    /// empty one still produces a file.
    #[test]
    fn attachment_names_stay_inside_the_workspace() {
        assert_eq!(safe_component("../../etc/passwd"), "passwd");
        assert_eq!(safe_component("a b.png"), "a_b.png");
        assert_eq!(safe_component("../.hidden"), "hidden");
        assert_eq!(safe_component(""), "attachment");
        assert_eq!(safe_component(".."), "attachment");
        assert_eq!(safe_component("shot-1.jpeg"), "shot-1.jpeg");
    }

    /// `subagents` lists the child chats the `chats` listing leaves out, and
    /// `chat` with a query answers under `chat:<id>` with the child's own
    /// transcript. An unknown id answers nothing rather than failing.
    #[test]
    fn test_query_entities_lists_subagents_and_opens_a_chat_by_id() {
        let (tmp, state) = test_state();
        state.set_store_path(tmp.path().join("worker.db")).unwrap();
        let store = state.store().unwrap();
        store
            .insert_chat(
                "parent",
                "Parent talk",
                None,
                None,
                "2024-01-01T00:00:00Z",
                "2024-01-01T00:00:00Z",
            )
            .unwrap();
        store
            .insert_subagent_chat(
                "child",
                "Child talk",
                "parent",
                None,
                None,
                "2024-01-01T00:00:01Z",
                "2024-01-01T00:00:02Z",
            )
            .unwrap();
        store
            .insert_chat_message(
                "m1",
                "child",
                "user",
                "do the thing",
                None,
                "2024-01-01T00:00:01Z",
            )
            .unwrap();
        store
            .insert_chat_message(
                "m2",
                "child",
                "assistant",
                "done",
                None,
                "2024-01-01T00:00:02Z",
            )
            .unwrap();

        let (kind, items) = query_store_entities(&state, "subagents", None).unwrap();
        assert_eq!(kind, "subagents");
        assert_eq!(items.len(), 1, "the top-level parent is not a subagent");
        assert_eq!(items[0]["id"], "child");
        assert_eq!(items[0]["parent_title"], "Parent talk");
        assert_eq!(items[0]["message_count"], 2);
        assert_eq!(items[0]["last_message"], "done");

        let (kind, items) = query_store_entities(&state, "chat", Some("child")).unwrap();
        assert_eq!(kind, "chat:child");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["id"], "child");
        assert_eq!(items[0]["parent_chat_id"], "parent");
        let messages = items[0]["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(
            messages[0]["content"], "do the thing",
            "the child's own transcript comes back"
        );
        assert_eq!(messages[1]["content"], "done");

        let (kind, items) = query_store_entities(&state, "chat", Some("missing")).unwrap();
        assert_eq!(kind, "chat:missing");
        assert!(items.is_empty(), "an unknown chat id answers nothing");

        assert!(
            query_store_entities(&state, "bogus", None).is_err(),
            "unknown entity types are still rejected"
        );
    }

    /// The executions list is capped and carries no trace JSON: the trace is
    /// the heavy part of a run and the list does not show it.
    #[test]
    fn test_query_entities_trims_and_caps_executions() {
        let (tmp, state) = test_state();
        state.set_store_path(tmp.path().join("worker.db")).unwrap();
        let store = state.store().unwrap();
        for index in 0..55 {
            store
                .insert_execution(
                    &format!("run-{index}"),
                    Some("agent-1"),
                    Some("worker-1"),
                    "succeeded",
                    "{\"steps\":[]}",
                    &format!("2024-01-01T00:00:{index:02}Z"),
                    None,
                )
                .unwrap();
        }

        let (kind, items) = query_store_entities(&state, "executions", None).unwrap();
        assert_eq!(kind, "executions");
        assert_eq!(items.len(), 50, "the newest fifty runs only");
        let item = &items[0];
        assert_eq!(item["id"], "run-54");
        assert!(
            item.get("trace").is_none(),
            "the full trace JSON is not in the list payload"
        );
        for field in [
            "id",
            "agent_id",
            "worker_id",
            "status",
            "started_at",
            "finished_at",
        ] {
            assert!(item.get(field).is_some(), "the item keeps {field}");
        }
    }
}
