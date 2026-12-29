//! UI-facing remote backend over the shared daemon transport.
//!
//! One protocol serves the SSH window and a browser-hosted UI: this module owns
//! the client-side state machine around [`goble_daemon_client::RemoteClient`]
//! — connection status and errors, snapshot/settings/chat refresh, async file,
//! media, directory and diff caches with honest loading/error states, durable
//! PTY attachment with replay, agent turns and approval/cancel/resume, and
//! notification delivery. It never touches the local filesystem or a local PTY:
//! every read and action travels over the transport.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use goble_core::agent::{AgentId, AgentSpec, McpServer};
use goble_core::harness::CommandDecision;
use goble_core::protocol::{
    decode_attachment_bytes, decode_pty_bytes, DesktopMessage, WorkerMessage,
};
use goble_daemon_client::remote::{
    ConnectedInfo, ConnectionPhase, PtyEvent, RemoteClient, RemoteConfig, RemoteError, RemoteEvent,
};

/// State of one asynchronous remote text-file read.
#[derive(Clone, Debug)]
pub enum FileSlot {
    Loading,
    Ready {
        bytes: Arc<Vec<u8>>,
        total_size: u64,
        mime: String,
    },
    Error(String),
}

/// State of one asynchronous remote media (image/video) read.
#[derive(Clone, Debug)]
pub enum MediaSlot {
    Loading,
    Ready {
        bytes: Arc<Vec<u8>>,
        mime: String,
        total_size: u64,
    },
    Error(String),
}

/// One directory entry returned by `ListDir`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteDirEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub size: u64,
}

/// State of one remote directory listing.
#[derive(Clone, Debug)]
pub enum DirSlot {
    Loading,
    Ready(Vec<RemoteDirEntry>),
    Error(String),
}

/// State of one remote git changed-files / diff read.
#[derive(Clone, Debug)]
pub enum DiffSlot {
    Loading,
    Ready(serde_json::Value),
    Error(String),
}

/// A remote notification/error surfaced by the worker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteNotice {
    pub level: String,
    pub message: String,
    pub code: Option<String>,
    pub at: Instant,
}

/// Callback receiving one pane's PTY events (output/exit/error/replay).
pub type PtySink = Arc<dyn Fn(PtyEvent) + Send + Sync>;

struct PaneEntry {
    cwd: String,
    cols: u16,
    rows: u16,
    /// True once this pane id has ever received `PtyOpened` on this backend, so
    /// a reconnect knows to reopen/reattach it (and replay its scrollback).
    ever_acked: bool,
}

struct BackendData {
    phase: ConnectionPhase,
    connected_info: Option<ConnectedInfo>,
    connected_generation: u64,
    snapshot: Option<serde_json::Value>,
    snapshot_pending: Option<String>,
    snapshot_dirty: bool,
    settings: Option<serde_json::Value>,
    settings_pending: Option<String>,
    files: HashMap<String, FileSlot>,
    pending_file: HashMap<String, String>,
    media: HashMap<String, MediaSlot>,
    pending_media: HashMap<String, MediaChunkPending>,
    dirs: HashMap<String, DirSlot>,
    pending_dir: HashMap<String, String>,
    changed: HashMap<String, DiffSlot>,
    pending_changed: HashMap<String, String>,
    diff: HashMap<String, DiffSlot>,
    pending_diff: HashMap<String, (String, Option<String>)>,
    pty_panes: HashMap<String, PaneEntry>,
    pty_sinks: HashMap<String, PtySink>,
    /// Worker events the UI should fold into its state (turns, approvals,
    /// notifications, errors).
    ui_events: VecDeque<WorkerMessage>,
    notices: VecDeque<RemoteNotice>,
    last_error: Option<String>,
}

struct MediaChunkPending {
    path: String,
    bytes: Vec<u8>,
    total_size: u64,
    mime: String,
}

/// The synchronous UI-facing handle to one remote worker connection.
pub struct RemoteBackend {
    client: RemoteClient,
    data: Mutex<BackendData>,
    rx: Mutex<tokio::sync::broadcast::Receiver<RemoteEvent>>,
    counter: AtomicU64,
    instance: String,
    /// The SSH/tunnel endpoint this backend talks to, for honest status lines.
    endpoint: String,
}

impl std::fmt::Debug for RemoteBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteBackend")
            .field("endpoint", &self.endpoint)
            .field("phase", &self.phase())
            .finish()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

/// Parse an HTTP JSON response from the worker's `/pair` endpoint.
fn http_post_json(
    endpoint: &str,
    path: &str,
    body: &str,
    timeout: Duration,
) -> Result<(u16, String), String> {
    use std::io::{Read, Write};
    let address = endpoint
        .trim()
        .strip_prefix("http://")
        .unwrap_or(endpoint.trim())
        .trim_end_matches('/');
    let address = address.strip_prefix("ws://").unwrap_or(address);
    let mut stream = std::net::TcpStream::connect(address)
        .map_err(|error| format!("connect to worker at {address}: {error}"))?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|error| format!("write pair request: {error}"))?;
    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .map_err(|error| format!("read pair response: {error}"))?;
    let text = String::from_utf8_lossy(&response).to_string();
    let (head, body) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| "malformed HTTP response from worker /pair".to_string())?;
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| "missing HTTP status from worker /pair".to_string())?;
    Ok((status, body.to_string()))
}

/// What `/pair` answered, used to build the authenticated WebSocket config.
#[derive(Clone, Debug)]
pub struct PairingOutcome {
    pub worker_id: String,
    pub auth_token: String,
    pub pairing_code_hash: String,
}

/// Pair with a remote worker over the SSH tunnel's local endpoint and return
/// the session token/hash; the caller then opens [`RemoteBackend`].
pub fn pair_over_tunnel(endpoint: &str, timeout: Duration) -> Result<PairingOutcome, String> {
    let code = format!(
        "goble-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    );
    let hash = goble_core::crypto::hash_pairing_code(&code, &[0u8; 16])
        .map_err(|error| format!("hash pairing code: {error}"))?;
    let body = serde_json::json!({ "pairing_code_hash": hash }).to_string();
    let (status, reply) = http_post_json(endpoint, "/pair", &body, timeout)?;
    if !(200..300).contains(&status) {
        return Err(format!(
            "worker /pair answered HTTP {status}: {}",
            reply.trim()
        ));
    }
    let value: serde_json::Value = serde_json::from_str(&reply)
        .map_err(|error| format!("invalid /pair JSON: {error}"))?;
    let worker_id = value
        .get("worker_id")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let auth_token = value
        .get("auth_token")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    if auth_token.is_empty() {
        return Err("worker /pair did not return an auth token".to_string());
    }
    Ok(PairingOutcome {
        worker_id,
        auth_token,
        pairing_code_hash: hash,
    })
}

/// Connect to a remote worker behind the SSH tunnel, pairing over `/pair` and
/// then completing the Hello + pairing handshake on `/ws`.
pub fn connect_over_tunnel(
    endpoint: &str,
    timeout: Duration,
) -> Result<(Arc<RemoteBackend>, PairingOutcome), String> {
    let pairing = pair_over_tunnel(endpoint, timeout)?;
    let config = RemoteConfig::for_tunnel(endpoint.trim())
        .with_token(Some(pairing.auth_token.clone()))
        .with_pairing(goble_daemon_client::PairingConfig {
            worker_id: Some(goble_core::worker::WorkerId(pairing.worker_id.clone())),
            pairing_code_hash: Some(pairing.pairing_code_hash.clone()),
            link_id: None,
        })
        .with_timeouts(timeout, timeout.max(Duration::from_secs(5)));
    let client = RemoteClient::connect_blocking(config)
        .map_err(|error| format!("connect remote daemon transport: {error}"))?;
    Ok((RemoteBackend::from_client(client, endpoint), pairing))
}

impl RemoteBackend {
    /// Wrap an already-connected (or reconnecting) transport client.
    pub fn from_client(client: RemoteClient, endpoint: &str) -> Arc<Self> {
        let rx = client.subscribe();
        let phase = client.phase();
        let info = client.connected_info();
        let data = BackendData {
            phase,
            connected_info: info,
            connected_generation: 0,
            snapshot: None,
            snapshot_pending: None,
            snapshot_dirty: false,
            settings: None,
            settings_pending: None,
            files: HashMap::new(),
            pending_file: HashMap::new(),
            media: HashMap::new(),
            pending_media: HashMap::new(),
            dirs: HashMap::new(),
            pending_dir: HashMap::new(),
            changed: HashMap::new(),
            pending_changed: HashMap::new(),
            diff: HashMap::new(),
            pending_diff: HashMap::new(),
            pty_panes: HashMap::new(),
            pty_sinks: HashMap::new(),
            ui_events: VecDeque::new(),
            notices: VecDeque::new(),
            last_error: None,
        };
        Arc::new(Self {
            client,
            data: Mutex::new(data),
            rx: Mutex::new(rx),
            counter: AtomicU64::new(1),
            instance: uuid::Uuid::new_v4().simple().to_string(),
            endpoint: endpoint.to_string(),
        })
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    pub fn client(&self) -> &RemoteClient {
        &self.client
    }

    pub fn phase(&self) -> ConnectionPhase {
        lock(&self.data).phase.clone()
    }

    /// True when the transport is currently connected and usable.
    pub fn is_connected(&self) -> bool {
        self.phase().is_connected()
    }

    pub fn connected_info(&self) -> Option<ConnectedInfo> {
        lock(&self.data).connected_info.clone()
    }

    pub fn last_error(&self) -> Option<String> {
        lock(&self.data).last_error.clone()
    }

    pub fn snapshot(&self) -> Option<serde_json::Value> {
        lock(&self.data).snapshot.clone()
    }

    pub fn settings(&self) -> Option<serde_json::Value> {
        lock(&self.data).settings.clone()
    }

    pub fn take_snapshot_dirty(&self) -> bool {
        let mut data = lock(&self.data);
        std::mem::replace(&mut data.snapshot_dirty, false)
    }

    /// Drain worker events that belong to the UI state (agent/tool/approval/
    /// notification/error).
    pub fn take_ui_events(&self) -> Vec<WorkerMessage> {
        let mut data = lock(&self.data);
        data.ui_events.drain(..).collect()
    }

    pub fn take_notices(&self) -> Vec<RemoteNotice> {
        let mut data = lock(&self.data);
        data.notices.drain(..).collect()
    }

    fn next_request_id(&self, prefix: &str) -> String {
        let value = self.counter.fetch_add(1, Ordering::Relaxed);
        format!("{prefix}-{}-{value}", self.instance)
    }

    /// Drain transport events, update phase/caches and dispatch PTY streams.
    /// Call once before each UI frame.
    pub fn pump(&self) {
        // Drain the broadcast receiver without holding the data lock.
        let mut drained = Vec::new();
        {
            let mut rx = lock(&self.rx);
            loop {
                match rx.try_recv() {
                    Ok(event) => drained.push(event),
                    Err(tokio::sync::broadcast::error::TryRecvError::Empty) => break,
                    Err(tokio::sync::broadcast::error::TryRecvError::Lagged(skipped)) => {
                        let mut data = lock(&self.data);
                        if skipped > 0 {
                            data.notices.push_back(RemoteNotice {
                                level: "warning".to_string(),
                                message: format!(
                                    "remote event stream lagged; {skipped} event(s) skipped"
                                ),
                                code: Some("lagged".to_string()),
                                at: Instant::now(),
                            });
                        }
                    }
                    Err(tokio::sync::broadcast::error::TryRecvError::Closed) => break,
                }
            }
        }
        // Sync the current phase too (in case an event was dropped after a lag).
        {
            let phase = self.client.phase();
            let mut data = lock(&self.data);
            if data.phase != phase {
                drained.push(RemoteEvent::State(phase));
            }
        }
        let mut pty_delivery: Vec<(String, PtyEvent)> = Vec::new();
        for event in drained {
            match event {
                RemoteEvent::State(phase) => self.handle_phase(phase),
                RemoteEvent::Pty { pane_id, event } => {
                    if matches!(event, PtyEvent::Opened) {
                        if let Some(entry) = lock(&self.data).pty_panes.get_mut(&pane_id) {
                            entry.ever_acked = true;
                        }
                    }
                    pty_delivery.push((pane_id, event));
                }
                RemoteEvent::Worker(msg) => self.handle_worker_message(msg),
            }
        }
        for (pane_id, event) in pty_delivery {
            let sink = lock(&self.data).pty_sinks.get(&pane_id).cloned();
            if let Some(sink) = sink {
                sink(event);
            }
        }
        // A connected backend with no snapshot yet asks for one once.
        let request_snapshot = {
            let mut data = lock(&self.data);
            if data.phase.is_connected()
                && data.snapshot.is_none()
                && data.snapshot_pending.is_none()
            {
                let id = self.next_request_id("snapshot");
                data.snapshot_pending = Some(id.clone());
                Some(id)
            } else {
                None
            }
        };
        if let Some(request_id) = request_snapshot {
            let sent = self.client.send_request_async(
                request_id.clone(),
                DesktopMessage::SnapshotRequest {
                    request_id: request_id.clone(),
                },
            );
            if let Err(error) = sent {
                let mut data = lock(&self.data);
                if data.snapshot_pending.as_deref() == Some(request_id.as_str()) {
                    data.snapshot_pending = None;
                }
            }
        }
    }

    fn handle_phase(&self, phase: ConnectionPhase) {
        let mut data = lock(&self.data);
        let was_connected = data.phase.is_connected();
        data.phase = phase.clone();
        match &phase {
            ConnectionPhase::Connected { .. } => {
                data.connected_info = self.client.connected_info();
                data.last_error = None;
                data.connected_generation = data.connected_generation.wrapping_add(1);
                // Retry slots that failed because the socket was down, so the
                // next frame re-issues their reads against the live worker.
                for slot in data.files.values_mut() {
                    if matches!(slot, FileSlot::Error(_)) {
                        *slot = FileSlot::Loading;
                    }
                }
                data.files.retain(|_, slot| !matches!(slot, FileSlot::Loading));
                for slot in data.media.values_mut() {
                    if matches!(slot, MediaSlot::Error(_)) {
                        *slot = MediaSlot::Loading;
                    }
                }
                data.media.retain(|_, slot| !matches!(slot, MediaSlot::Loading));
                for slot in data.dirs.values_mut() {
                    if matches!(slot, DirSlot::Error(_)) {
                        *slot = DirSlot::Loading;
                    }
                }
                data.dirs.retain(|_, slot| !matches!(slot, DirSlot::Loading));
                for slot in data.diff.values_mut() {
                    if matches!(slot, DiffSlot::Error(_)) {
                        *slot = DiffSlot::Loading;
                    }
                }
                data.diff.retain(|_, slot| !matches!(slot, DiffSlot::Loading));
                // Refresh the snapshot on every reconnect so the UI reflects
                // what changed while the link was down.
                data.snapshot = None;
                data.snapshot_pending = None;
                data.settings = None;
                // Every previously opened durable PTY is reattached on the new
                // connection; the worker replays its scrollback ring.
                let panes: Vec<(String, String, u16, u16)> = data
                    .pty_panes
                    .iter()
                    .filter(|(_, pane)| pane.ever_acked)
                    .map(|(id, pane)| (id.clone(), pane.cwd.clone(), pane.cols, pane.rows))
                    .collect();
                for (pane_id, cwd, cols, rows) in panes {
                    let _ = self.client.open_pty(&pane_id, &cwd, cols, rows);
                }
                if !was_connected {
                    let _ = data.notices.push_back(RemoteNotice {
                        level: "info".to_string(),
                        message: format!("connected to remote worker at {}", self.endpoint),
                        code: Some("connected".to_string()),
                        at: Instant::now(),
                    });
                }
            }
            ConnectionPhase::Reconnecting {
                attempt,
                last_error,
                ..
            } => {
                data.last_error = Some(last_error.clone());
                fail_pending_reads(&mut data, &format!("reconnecting (attempt {attempt}): {last_error}"));
                data.notices.push_back(RemoteNotice {
                    level: "warning".to_string(),
                    message: format!("remote worker disconnected; reconnecting: {last_error}"),
                    code: Some("reconnecting".to_string()),
                    at: Instant::now(),
                });
            }
            ConnectionPhase::Failed(error) => {
                data.last_error = Some(error.clone());
                fail_pending_reads(&mut data, &format!("connection failed: {error}"));
                data.ui_events.push_back(WorkerMessage::OperationError {
                    request_id: None,
                    code: "connection_failed".to_string(),
                    message: error.clone(),
                });
            }
            ConnectionPhase::Connecting => {}
            ConnectionPhase::Stopped => {
                data.last_error = Some("connection stopped".to_string());
                fail_pending_reads(&mut data, "connection stopped");
            }
        }
    }

    fn handle_worker_message(&self, msg: WorkerMessage) {
        // Correlated async request answers.
        match &msg {
            WorkerMessage::FileChunk {
                request_id,
                path,
                total_size,
                mime,
                data,
                eof,
                ..
            } => {
                let bytes = decode_attachment_bytes(data).unwrap_or_default();
                let _ = eof;
                let mut data_guard = lock(&self.data);
                if data_guard.pending_file.remove(request_id).is_some() {
                    data_guard.files.insert(
                        path.clone(),
                        FileSlot::Ready {
                            bytes: Arc::new(bytes),
                            total_size: *total_size,
                            mime: mime.clone(),
                        },
                    );
                }
                return;
            }
            WorkerMessage::MediaChunk {
                request_id,
                offset: _,
                total_size,
                mime,
                data,
                eof,
                ..
            } => {
                let bytes = decode_attachment_bytes(data).unwrap_or_default();
                let next = {
                    let mut data_guard = lock(&self.data);
                    let Some(pending) = data_guard.pending_media.remove(request_id) else {
                        return;
                    };
                    let path = pending.path.clone();
                    let mut pending = pending;
                    pending.bytes.extend_from_slice(&bytes);
                    pending.total_size = *total_size;
                    pending.mime = mime.clone();
                    if *eof {
                        data_guard.media.insert(
                            path,
                            MediaSlot::Ready {
                                bytes: Arc::new(pending.bytes),
                                mime: pending.mime,
                                total_size: pending.total_size,
                            },
                        );
                        None
                    } else {
                        let next_id = self.next_request_id("media");
                        let offset = pending.bytes.len() as u64;
                        data_guard.pending_media.insert(
                            next_id.clone(),
                            MediaChunkPending {
                                path: path.clone(),
                                bytes: pending.bytes,
                                total_size: pending.total_size,
                                mime: pending.mime,
                            },
                        );
                        Some((next_id, path, offset))
                    }
                };
                if let Some((next_id, path, offset)) = next {
                    let request = DesktopMessage::ReadMediaRequest {
                        request_id: next_id.clone(),
                        path: path.clone(),
                        offset: Some(offset),
                        max_bytes: None,
                    };
                    if self.client.send_message(request).is_err() {
                        let mut data_guard = lock(&self.data);
                        data_guard.pending_media.remove(&next_id);
                        data_guard.media.insert(
                            path,
                            MediaSlot::Error("remote media read failed".to_string()),
                        );
                    }
                }
                return;
            }
            WorkerMessage::DirListing {
                request_id,
                entries,
                ..
            } => {
                let mut data_guard = lock(&self.data);
                if let Some(path) = data_guard.pending_dir.remove(request_id) {
                    let parsed = entries
                        .into_iter()
                        .filter_map(|entry| {
                            Some(RemoteDirEntry {
                                name: entry.get("name")?.as_str()?.to_string(),
                                path: entry.get("path")?.as_str()?.to_string(),
                                is_dir: entry.get("is_dir").and_then(|v| v.as_bool()).unwrap_or(false),
                                is_symlink: entry
                                    .get("is_symlink")
                                    .and_then(|v| v.as_bool())
                                    .unwrap_or(false),
                                size: entry.get("size").and_then(|v| v.as_u64()).unwrap_or(0),
                            })
                        })
                        .collect();
                    data_guard.dirs.insert(path, DirSlot::Ready(parsed));
                }
                return;
            }
            WorkerMessage::ChangedFiles {
                request_id,
                root,
                branch,
                files,
            } => {
                let mut data_guard = lock(&self.data);
                if let Some(cwd) = data_guard.pending_changed.remove(request_id) {
                    let mut value = serde_json::json!({
                        "root": root,
                        "branch": branch,
                        "files": files,
                    });
                    // Preserve the request key context for callers.
                    if let Some(obj) = value.as_object_mut() {
                        obj.insert("cwd".to_string(), serde_json::Value::String(cwd.clone()));
                    }
                    data_guard.changed.insert(cwd, DiffSlot::Ready(value));
                }
                return;
            }
            WorkerMessage::Diff { request_id, diff } => {
                let mut data_guard = lock(&self.data);
                if let Some((cwd, _file)) = data_guard.pending_diff.remove(request_id) {
                    data_guard.diff.insert(cwd, DiffSlot::Ready(diff.clone()));
                }
                return;
            }
            WorkerMessage::SettingsSnapshot {
                request_id,
                settings,
            } => {
                let mut data_guard = lock(&self.data);
                if data_guard.settings_pending.as_deref() == Some(request_id.as_str()) {
                    data_guard.settings_pending = None;
                    data_guard.settings = Some(settings.clone());
                }
                return;
            }
            WorkerMessage::Snapshot { request_id, snapshot } => {
                let mut data_guard = lock(&self.data);
                if data_guard.snapshot_pending.as_deref() == Some(request_id.as_str()) {
                    data_guard.snapshot_pending = None;
                    data_guard.snapshot = Some(snapshot.clone());
                    data_guard.snapshot_dirty = true;
                    if let Some(settings) = snapshot.get("settings") {
                        data_guard.settings = Some(settings.clone());
                    }
                }
                return;
            }
            WorkerMessage::OperationError {
                request_id: Some(request_id),
                code,
                message,
            } => {
                let mut routed = false;
                {
                    let mut data_guard = lock(&self.data);
                    if let Some(path) = data_guard.pending_file.remove(request_id) {
                        data_guard
                            .files
                            .insert(path, FileSlot::Error(format!("{code}: {message}")));
                        routed = true;
                    }
                    if let Some(path) = data_guard.pending_dir.remove(request_id) {
                        data_guard
                            .dirs
                            .insert(path, DirSlot::Error(format!("{code}: {message}")));
                        routed = true;
                    }
                    if let Some(cwd) = data_guard.pending_changed.remove(request_id) {
                        data_guard
                            .changed
                            .insert(cwd, DiffSlot::Error(format!("{code}: {message}")));
                        routed = true;
                    }
                    if let Some((cwd, _)) = data_guard.pending_diff.remove(request_id) {
                        data_guard
                            .diff
                            .insert(cwd, DiffSlot::Error(format!("{code}: {message}")));
                        routed = true;
                    }
                    if data_guard.snapshot_pending.as_deref() == Some(request_id.as_str()) {
                        data_guard.snapshot_pending = None;
                        routed = true;
                    }
                    if data_guard.settings_pending.as_deref() == Some(request_id.as_str()) {
                        data_guard.settings_pending = None;
                        routed = true;
                    }
                    if let Some(pending) = data_guard.pending_media.remove(request_id) {
                        data_guard
                            .media
                            .insert(pending.path, MediaSlot::Error(format!("{code}: {message}")));
                        routed = true;
                    }
                }
                if routed {
                    return;
                }
                // A non-file correlated error (agent turn, etc.) still reaches
                // the UI event stream below.
            }
            WorkerMessage::Notification {
                level,
                message,
                code,
            } => {
                lock(&self.data).notices.push_back(RemoteNotice {
                    level: level.clone(),
                    message: message.clone(),
                    code: code.clone(),
                    at: Instant::now(),
                });
            }
            _ => {}
        }
        lock(&self.data).ui_events.push_back(msg);
    }

    /// Current state of a remote text file; issues the read once on first ask.
    pub fn file_state(&self, path: &str) -> FileSlot {
        let mut data = lock(&self.data);
        if let Some(slot) = data.files.get(path) {
            return slot.clone();
        }
        data.files.insert(path.to_string(), FileSlot::Loading);
        if !data.phase.is_connected() {
            let reason = match &data.phase {
                ConnectionPhase::Reconnecting { last_error, .. } => {
                    format!("reconnecting: {last_error}")
                }
                ConnectionPhase::Failed(error) => format!("connection failed: {error}"),
                ConnectionPhase::Stopped => "connection stopped".to_string(),
                _ => "connecting to remote worker".to_string(),
            };
            data.files.insert(path.to_string(), FileSlot::Error(reason));
            return FileSlot::Loading;
        }
        let request_id = self.next_request_id("file");
        data.pending_file.insert(request_id.clone(), path.to_string());
        drop(data);
        let request = DesktopMessage::ReadFileRequest {
            request_id: request_id.clone(),
            path: path.to_string(),
            offset: None,
            max_bytes: None,
        };
        if let Err(error) = self.client.send_message(request) {
            let mut data = lock(&self.data);
            if data.pending_file.remove(&request_id).is_some() {
                data.files
                    .insert(path.to_string(), FileSlot::Error(error.to_string()));
            }
        }
        FileSlot::Loading
    }

    /// Re-read a file on the next frame (refresh control).
    pub fn invalidate_file(&self, path: &str) {
        let mut data = lock(&self.data);
        data.files.remove(path);
        let ids: Vec<String> = data
            .pending_file
            .iter()
            .filter(|(_, p)| p.as_str() == path)
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            data.pending_file.remove(&id);
            self.client.cancel_request(&id);
        }
    }

    /// Current state of a remote media file; issues a chunked fetch on ask.
    pub fn media_state(&self, path: &str) -> MediaSlot {
        let mut data = lock(&self.data);
        if let Some(slot) = data.media.get(path) {
            return slot.clone();
        }
        data.media.insert(path.to_string(), MediaSlot::Loading);
        if !data.phase.is_connected() {
            let reason = match &data.phase {
                ConnectionPhase::Reconnecting { last_error, .. } => {
                    format!("reconnecting: {last_error}")
                }
                ConnectionPhase::Failed(error) => format!("connection failed: {error}"),
                ConnectionPhase::Stopped => "connection stopped".to_string(),
                _ => "connecting to remote worker".to_string(),
            };
            data.media
                .insert(path.to_string(), MediaSlot::Error(reason));
            return MediaSlot::Loading;
        }
        let request_id = self.next_request_id("media");
        data.pending_media.insert(
            request_id.clone(),
            MediaChunkPending {
                path: path.to_string(),
                bytes: Vec::new(),
                total_size: 0,
                mime: String::new(),
            },
        );
        drop(data);
        let request = DesktopMessage::ReadMediaRequest {
            request_id: request_id.clone(),
            path: path.to_string(),
            offset: None,
            max_bytes: None,
        };
        if let Err(error) = self.client.send_message(request) {
            let mut data = lock(&self.data);
            data.pending_media.remove(&request_id);
            data.media
                .insert(path.to_string(), MediaSlot::Error(error.to_string()));
        }
        MediaSlot::Loading
    }

    /// State of a remote directory listing.
    pub fn dir_state(&self, path: &str) -> DirSlot {
        let mut data = lock(&self.data);
        if let Some(slot) = data.dirs.get(path) {
            return slot.clone();
        }
        data.dirs.insert(path.to_string(), DirSlot::Loading);
        if !data.phase.is_connected() {
            let reason = phase_reason(&data.phase);
            data.dirs.insert(path.to_string(), DirSlot::Error(reason));
            return DirSlot::Loading;
        }
        let request_id = self.next_request_id("dir");
        data.pending_dir.insert(request_id.clone(), path.to_string());
        drop(data);
        let request = DesktopMessage::ListDirRequest {
            request_id: request_id.clone(),
            path: path.to_string(),
        };
        if let Err(error) = self.client.send_message(request) {
            let mut data = lock(&self.data);
            if data.pending_dir.remove(&request_id).is_some() {
                data.dirs
                    .insert(path.to_string(), DirSlot::Error(error.to_string()));
            }
        }
        DirSlot::Loading
    }

    /// State of the remote working tree's changed files for `cwd`.
    pub fn changed_state(&self, cwd: &str) -> DiffSlot {
        let mut data = lock(&self.data);
        if let Some(slot) = data.changed.get(cwd) {
            return slot.clone();
        }
        data.changed.insert(cwd.to_string(), DiffSlot::Loading);
        if !data.phase.is_connected() {
            let reason = phase_reason(&data.phase);
            data.changed.insert(cwd.to_string(), DiffSlot::Error(reason));
            return DiffSlot::Loading;
        }
        let request_id = self.next_request_id("changed");
        data.pending_changed
            .insert(request_id.clone(), cwd.to_string());
        drop(data);
        let request = DesktopMessage::ChangedFilesRequest {
            request_id: request_id.clone(),
            path: cwd.to_string(),
        };
        if let Err(error) = self.client.send_message(request) {
            let mut data = lock(&self.data);
            if data.pending_changed.remove(&request_id).is_some() {
                data.changed
                    .insert(cwd.to_string(), DiffSlot::Error(error.to_string()));
            }
        }
        DiffSlot::Loading
    }

    /// State of the remote working tree's diff for `cwd`.
    pub fn diff_state(&self, cwd: &str, file: Option<&str>) -> DiffSlot {
        let key = cwd.to_string();
        let mut data = lock(&self.data);
        if let Some(slot) = data.diff.get(&key) {
            if file.is_none() {
                return slot.clone();
            }
        }
        data.diff.insert(key.clone(), DiffSlot::Loading);
        if !data.phase.is_connected() {
            let reason = phase_reason(&data.phase);
            data.diff.insert(key.clone(), DiffSlot::Error(reason));
            return DiffSlot::Loading;
        }
        let request_id = self.next_request_id("diff");
        data.pending_diff
            .insert(request_id.clone(), (key.clone(), file.map(str::to_string)));
        drop(data);
        let request = DesktopMessage::DiffRequest {
            request_id: request_id.clone(),
            path: cwd.to_string(),
            file: file.map(str::to_string),
        };
        if let Err(error) = self.client.send_message(request) {
            let mut data = lock(&self.data);
            if data.pending_diff.remove(&request_id).is_some() {
                data.diff
                    .insert(key, DiffSlot::Error(error.to_string()));
            }
        }
        DiffSlot::Loading
    }

    pub fn request_settings_async(&self) -> Result<(), String> {
        let request_id = {
            let mut data = lock(&self.data);
            if !data.phase.is_connected() {
                return Err(phase_reason(&data.phase));
            }
            let id = self.next_request_id("settings");
            data.settings_pending = Some(id.clone());
            id
        };
        self.client
            .send_message(DesktopMessage::SettingsRequest {
                request_id: request_id.clone(),
            })
            .map_err(|error| error.to_string())
    }

    // --- PTY ---

    /// Open a durable remote PTY and route its events to `sink`. On reconnects
    /// the backend reattaches the same pane id so the workflow survives the GUI
    /// dropping its socket.
    pub fn open_pty(
        &self,
        pane_id: &str,
        cwd: &str,
        cols: u16,
        rows: u16,
        sink: PtySink,
    ) -> Result<(), String> {
        {
            let mut data = lock(&self.data);
            data.pty_panes.insert(
                pane_id.to_string(),
                PaneEntry {
                    cwd: cwd.to_string(),
                    cols,
                    rows,
                    ever_acked: false,
                },
            );
            data.pty_sinks.insert(pane_id.to_string(), sink);
        }
        self.client
            .open_pty(pane_id, cwd, cols, rows)
            .map_err(|error| error.to_string())
    }

    pub fn pty_input(&self, pane_id: &str, bytes: &[u8]) -> Result<(), String> {
        self.client
            .pty_input(pane_id, bytes)
            .map_err(|error| error.to_string())
    }

    pub fn pty_resize(&self, pane_id: &str, cols: u16, rows: u16) -> Result<(), String> {
        if let Some(entry) = lock(&self.data).pty_panes.get_mut(pane_id) {
            entry.cols = cols;
            entry.rows = rows;
        }
        self.client
            .pty_resize(pane_id, cols, rows)
            .map_err(|error| error.to_string())
    }

    pub fn close_pty(&self, pane_id: &str) {
        {
            let mut data = lock(&self.data);
            data.pty_panes.remove(pane_id);
            data.pty_sinks.remove(pane_id);
        }
        let _ = self.client.close_pty(pane_id);
    }

    /// Cancel all remote panes on window close/shutdown.
    pub fn close_all_pty(&self) {
        let pane_ids: Vec<String> = {
            let mut data = lock(&self.data);
            data.pty_sinks.clear();
            data.pty_panes.drain().map(|(id, _)| id).collect()
        };
        for pane_id in pane_ids {
            let _ = self.client.close_pty(&pane_id);
        }
    }

    // --- agent turns / approvals / cancel / resume ---

    pub fn run_agent_turn(
        &self,
        trace_id: String,
        thread_id: String,
        agent_id: AgentId,
        prompt: String,
        spec: AgentSpec,
        mcp_servers: Vec<McpServer>,
    ) -> Result<(), String> {
        self.client
            .send_message(DesktopMessage::RunAgentForThreadReply {
                trace_id,
                thread_id,
                agent_id,
                prompt,
                spec,
                mcp_servers,
            })
            .map_err(|error| error.to_string())
    }

    pub fn cancel_run(&self, trace_id: &str) -> Result<(), String> {
        self.client
            .send_message(DesktopMessage::CancelRun {
                trace_id: trace_id.to_string(),
            })
            .map_err(|error| error.to_string())
    }

    pub fn answer_user(&self, trace_id: &str, answer: &str) -> Result<(), String> {
        self.client
            .send_message(DesktopMessage::AnswerUser {
                trace_id: trace_id.to_string(),
                answer: answer.to_string(),
            })
            .map_err(|error| error.to_string())
    }

    pub fn answer_command(&self, trace_id: &str, decision: CommandDecision) -> Result<(), String> {
        self.client
            .send_message(DesktopMessage::AnswerCommand {
                trace_id: trace_id.to_string(),
                decision,
            })
            .map_err(|error| error.to_string())
    }

    pub fn query_entities(&self, entity_type: &str, query: Option<&str>) -> Result<(), String> {
        self.client
            .send_message(DesktopMessage::QueryEntities {
                entity_type: entity_type.to_string(),
                query: query.map(str::to_string),
            })
            .map_err(|error| error.to_string())
    }

    pub fn cancel_request(&self, request_id: &str) {
        self.client.cancel_request(request_id);
    }

    /// Subscribe to worker state-change topics (browser/SSH UI live updates).
    pub fn subscribe(&self, topics: &[&str]) -> Result<String, String> {
        let request_id = self.next_request_id("subscribe");
        self.client
            .send_message(DesktopMessage::Subscribe {
                request_id: request_id.clone(),
                topics: topics.iter().map(|topic| topic.to_string()).collect(),
            })
            .map_err(|error| error.to_string())?;
        Ok(request_id)
    }

    /// Fetch an entity list synchronously over the transport (`chats`,
    /// `subagents`, `agents`, `tasks`, …); the reply is forwarded as the
    /// worker's `EntityList` frame on the event stream for async callers.
    pub fn entity_list_blocking(
        &self,
        entity_type: &str,
        query: Option<&str>,
    ) -> Result<WorkerMessage, String> {
        let request_id = self.next_request_id("entities");
        let mut rx = self.client.subscribe();
        self.client
            .send_message(DesktopMessage::QueryEntities {
                entity_type: entity_type.to_string(),
                query: query.map(str::to_string),
            })
            .map_err(|error| error.to_string())?;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(format!(
                    "timed out waiting for the worker's {entity_type} entities (request {request_id})"
                ));
            }
            match rx.try_recv() {
                Ok(RemoteEvent::Worker(msg @ WorkerMessage::EntityList { .. })) => {
                    return Ok(msg)
                }
                Ok(RemoteEvent::Worker(WorkerMessage::OperationError { message, .. })) => {
                    return Err(message)
                }
                Ok(_) => {}
                Err(tokio::sync::broadcast::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_)) => {}
                Err(tokio::sync::broadcast::error::TryRecvError::Closed) => {
                    return Err("remote transport closed".to_string());
                }
            }
        }
    }

    // --- blocking helpers for tests/tooling ---

    /// Read a remote text file synchronously over the transport (honours range
    /// chunking and returns the worker's error text for limits/not-found).
    pub fn read_file_blocking(&self, path: &str) -> Result<Vec<u8>, String> {
        let mut offset: u64 = 0;
        let mut out = Vec::new();
        loop {
            let request_id = self.next_request_id("read-file");
            let reply = self
                .client
                .request(
                    request_id.clone(),
                    DesktopMessage::ReadFileRequest {
                        request_id,
                        path: path.to_string(),
                        offset: Some(offset),
                        max_bytes: None,
                    },
                    Duration::from_secs(10),
                )
                .map_err(|error| error.to_string())?;
            match reply {
                WorkerMessage::FileChunk { data, eof, .. } => {
                    let bytes = decode_attachment_bytes(&data).map_err(|e| e.to_string())?;
                    out.extend_from_slice(&bytes);
                    if eof {
                        return Ok(out);
                    }
                    offset = out.len() as u64;
                }
                other => return Err(format!("unexpected reply to file read: {other:?}")),
            }
        }
    }

    /// Fetch a remote media file synchronously (chunked).
    pub fn media_blocking(&self, path: &str) -> Result<(Vec<u8>, String), String> {
        let mut offset: u64 = 0;
        let mut out = Vec::new();
        let mut mime;
        loop {
            let request_id = self.next_request_id("read-media");
            let reply = self
                .client
                .request(
                    request_id.clone(),
                    DesktopMessage::ReadMediaRequest {
                        request_id,
                        path: path.to_string(),
                        offset: Some(offset),
                        max_bytes: None,
                    },
                    Duration::from_secs(10),
                )
                .map_err(|error| error.to_string())?;
            match reply {
                WorkerMessage::MediaChunk {
                    data, eof, mime: m, ..
                } => {
                    let bytes = decode_attachment_bytes(&data).map_err(|e| e.to_string())?;
                    out.extend_from_slice(&bytes);
                    mime = m;
                    if eof {
                        return Ok((out, mime));
                    }
                    offset = out.len() as u64;
                }
                other => return Err(format!("unexpected reply to media read: {other:?}")),
            }
        }
    }

    /// Upload a local attachment to the worker and return its remote path.
    pub fn upload_attachment_blocking(&self, name: &str, bytes: &[u8]) -> Result<String, String> {
        let upload_id = uuid::Uuid::new_v4().simple().to_string();
        let mut rx = self.client.subscribe();
        self.client
            .send_message(DesktopMessage::UploadAttachment {
                upload_id: upload_id.clone(),
                name: name.to_string(),
                data: goble_core::protocol::encode_attachment_bytes(bytes),
            })
            .map_err(|error| error.to_string())?;
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err("timed out waiting for the worker to store the attachment".to_string());
            }
            match rx.try_recv() {
                Ok(RemoteEvent::Worker(WorkerMessage::AttachmentStored {
                    upload_id: id,
                    path,
                    error,
                })) if id == upload_id => {
                    return match (path, error) {
                        (Some(path), _) => Ok(path),
                        (_, Some(error)) => Err(error),
                        _ => Err("worker stored the attachment without a path".to_string()),
                    };
                }
                Ok(_) => {}
                Err(tokio::sync::broadcast::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_)) => {}
                Err(tokio::sync::broadcast::error::TryRecvError::Closed) => {
                    return Err("remote transport closed".to_string());
                }
            }
        }
    }

    /// Close the transport and wait (bounded) for its thread.
    pub fn shutdown(&self, timeout: Duration) {
        self.close_all_pty();
        self.client.shutdown_blocking(timeout);
    }
}

fn phase_reason(phase: &ConnectionPhase) -> String {
    match phase {
        ConnectionPhase::Connecting => "connecting to remote worker".to_string(),
        ConnectionPhase::Connected { .. } => "connected".to_string(),
        ConnectionPhase::Reconnecting { last_error, .. } => format!("reconnecting: {last_error}"),
        ConnectionPhase::Failed(error) => format!("connection failed: {error}"),
        ConnectionPhase::Stopped => "connection stopped".to_string(),
    }
}

fn fail_pending_reads(data: &mut BackendData, reason: &str) {
    data.settings_pending = None;
    for path in data.pending_file.drain().map(|(_, path)| path) {
        if data.files.get(&path).is_some_and(|slot| matches!(slot, FileSlot::Loading)) {
            data.files
                .insert(path, FileSlot::Error(reason.to_string()));
        }
    }
    for (_, pending) in data.pending_media.drain() {
        if data
            .media
            .get(&pending.path)
            .is_some_and(|slot| matches!(slot, MediaSlot::Loading))
        {
            data.media
                .insert(pending.path, MediaSlot::Error(reason.to_string()));
        }
    }
    for path in data.pending_dir.drain().map(|(_, path)| path) {
        if data.dirs.get(&path).is_some_and(|slot| matches!(slot, DirSlot::Loading)) {
            data.dirs
                .insert(path, DirSlot::Error(reason.to_string()));
        }
    }
    for path in data.pending_changed.drain().map(|(_, path)| path) {
        if data
            .changed
            .get(&path)
            .is_some_and(|slot| matches!(slot, DiffSlot::Loading))
        {
            data.changed
                .insert(path, DiffSlot::Error(reason.to_string()));
        }
    }
    for (_, (path, _)) in data.pending_diff.drain() {
        if data.diff.get(&path).is_some_and(|slot| matches!(slot, DiffSlot::Loading)) {
            data.diff
                .insert(path, DiffSlot::Error(reason.to_string()));
        }
    }
    if let Some(id) = data.snapshot_pending.take() {
        let _ = id;
    }
}

/// Small wrapper used by tests/integration to connect using a config.
pub fn connect_with_config(config: RemoteConfig) -> Result<Arc<RemoteBackend>, String> {
    let endpoint = config.url.clone();
    let client = RemoteClient::connect_blocking(config).map_err(|error| error.to_string())?;
    Ok(RemoteBackend::from_client(client, &endpoint))
}

/// Decode a base64 PTY frame (used by tests to check wire payloads).
pub fn decode_pty_output(data: &str) -> Vec<u8> {
    decode_pty_bytes(data).unwrap_or_default()
}

/// Utility for tests: a short reason string for a failed backend op.
pub fn describe_error(error: RemoteError) -> String {
    error.to_string()
}
