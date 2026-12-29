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
            let data = lock(&self.data);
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
            if let Err(_error) = sent {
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
                    if snapshot.get("settings").is_some() {
                        data_guard.settings = Some(snapshot.clone());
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

    /// Create a chat on the worker (composer/new conversation in a remote UI).
    pub fn create_chat_async(&self, chat_id: &str, title: &str) -> Result<(), String> {
        let request_id = self.next_request_id("create-chat");
        self.client
            .send_message(DesktopMessage::CreateChatRequest {
                request_id,
                chat_id: chat_id.to_string(),
                title: title.to_string(),
            })
            .map_err(|error| error.to_string())
    }

    /// Append a message to a remote chat (composer/transcript persistence).
    pub fn append_chat_message_async(
        &self,
        chat_id: &str,
        role: &str,
        content: &str,
    ) -> Result<(), String> {
        let request_id = self.next_request_id("append-message");
        self.client
            .send_message(DesktopMessage::AppendChatMessageRequest {
                request_id,
                chat_id: chat_id.to_string(),
                role: role.to_string(),
                content: content.to_string(),
            })
            .map_err(|error| error.to_string())
    }

    pub fn delete_chat_async(&self, chat_id: &str) -> Result<(), String> {
        let request_id = self.next_request_id("delete-chat");
        self.client
            .send_message(DesktopMessage::DeleteChatRequest {
                request_id,
                chat_id: chat_id.to_string(),
            })
            .map_err(|error| error.to_string())
    }

    /// Persist a setting on the worker and wait for its correlated answer.
    pub fn set_setting_blocking(&self, key: &str, value: &str) -> Result<(), String> {
        let request_id = self.next_request_id("set-setting");
        let reply = self
            .client
            .request(
                request_id.clone(),
                DesktopMessage::SetSettingRequest {
                    request_id,
                    key: key.to_string(),
                    value: value.to_string(),
                },
                Duration::from_secs(10),
            )
            .map_err(|error| error.to_string())?;
        match reply {
            WorkerMessage::SettingUpdated {
                error: Some(error), ..
            } => Err(error),
            WorkerMessage::SettingUpdated { .. } => Ok(()),
            other => Err(format!("unexpected setting reply: {other:?}")),
        }
    }

    /// Refresh the settings snapshot asynchronously (over `SettingsRequest`).
    pub fn set_setting_async(&self, key: &str, value: &str) -> Result<(), String> {
        let request_id = self.next_request_id("set-setting");
        self.client
            .send_message(DesktopMessage::SetSettingRequest {
                request_id,
                key: key.to_string(),
                value: value.to_string(),
            })
            .map_err(|error| error.to_string())
    }

    /// Write a file in the remote workspace over the transport.
    pub fn write_file_blocking(&self, path: &str, bytes: &[u8]) -> Result<u64, String> {
        let request_id = self.next_request_id("write-file");
        let reply = self
            .client
            .request(
                request_id.clone(),
                DesktopMessage::WriteFileRequest {
                    request_id,
                    path: path.to_string(),
                    data: goble_core::protocol::encode_attachment_bytes(bytes),
                },
                Duration::from_secs(10),
            )
            .map_err(|error| error.to_string())?;
        match reply {
            WorkerMessage::FileWritten { size, .. } => Ok(size),
            other => Err(format!("unexpected write reply: {other:?}")),
        }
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

#[cfg(test)]
pub(crate) mod test_support {
    //! A small in-process WebSocket worker stand-in used by the desktop tests
    //! to exercise the remote backend and the SSH-window wiring without a real
    //! `goblin` process.

    use std::net::SocketAddr;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use futures::{SinkExt, StreamExt};
    use goble_core::protocol::{
        encode_attachment_bytes, encode_pty_bytes, DesktopMessage, WorkerMessage,
        MAX_FILE_READ_BYTES, PROTOCOL_VERSION,
    };
    use goble_core::worker::WorkerId;
    use tokio_tungstenite::tungstenite::Message;

    pub const PNG_1X1_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";

    pub struct MockWorker {
        pub addr: SocketAddr,
        pub frames: Arc<Mutex<Vec<DesktopMessage>>>,
        pub connection_count: Arc<AtomicUsize>,
        stop: Arc<AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl MockWorker {
        pub fn start(close_first_connection: bool) -> Self {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind mock ws");
            listener.set_nonblocking(true).unwrap();
            let addr = listener.local_addr().unwrap();
            let frames = Arc::new(Mutex::new(Vec::new()));
            let connection_count = Arc::new(AtomicUsize::new(0));
            let stop = Arc::new(AtomicBool::new(false));
            let frames_thread = Arc::clone(&frames);
            let count_thread = Arc::clone(&connection_count);
            let stop_thread = Arc::clone(&stop);
            let thread = std::thread::Builder::new()
                .name("goble-mock-ws".to_string())
                .spawn(move || {
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .unwrap();
                    runtime.block_on(async move {
                        let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                        while !stop_thread.load(Ordering::SeqCst) {
                            match tokio::time::timeout(
                                Duration::from_millis(30),
                                listener.accept(),
                            )
                            .await
                            {
                                Ok(Ok((stream, _))) => {
                                    let connection =
                                        count_thread.fetch_add(1, Ordering::SeqCst);
                                    let frames = Arc::clone(&frames_thread);
                                    let stop = Arc::clone(&stop_thread);
                                    tokio::spawn(async move {
                                        let Ok(ws) = tokio_tungstenite::accept_async(stream).await
                                        else {
                                            return;
                                        };
                                        let (mut write, mut read) = ws.split();
                                        let close_first = close_first_connection && connection == 0;
                                        while let Some(message) = read.next().await {
                                            if stop.load(Ordering::SeqCst) {
                                                break;
                                            }
                                            let message = match message {
                                                Ok(message) => message,
                                                Err(_) => break,
                                            };
                                            let Message::Text(text) = message else {
                                                continue;
                                            };
                                            let Ok(msg) = serde_json::from_str::<DesktopMessage>(&text)
                                            else {
                                                continue;
                                            };
                                            let reply = reply_for(&msg, frames.as_ref());
                                            frames.lock().unwrap().push(msg.clone());
                                            let close_after_this = close_first
                                                && matches!(
                                                    msg,
                                                    DesktopMessage::SnapshotRequest { .. }
                                                );
                                            if let Some(reply) = reply {
                                                let json = serde_json::to_string(&reply).unwrap();
                                                if write
                                                    .send(Message::Text(json.into()))
                                                    .await
                                                    .is_err()
                                                {
                                                    break;
                                                }
                                            }
                                            if let DesktopMessage::RunAgentForThreadReply {
                                                trace_id,
                                                thread_id,
                                                ..
                                            } = &msg
                                            {
                                                let replies = [
                                                    WorkerMessage::AgentStarted {
                                                        trace_id: trace_id.clone(),
                                                        agent_id: goble_core::agent::AgentId(
                                                            "goble-desktop".into(),
                                                        ),
                                                    },
                                                    WorkerMessage::ThreadAgentReply {
                                                        trace_id: trace_id.clone(),
                                                        thread_id: thread_id.clone(),
                                                        content: "remote ok".to_string(),
                                                    },
                                                    WorkerMessage::AgentFinished {
                                                        trace_id: trace_id.clone(),
                                                        status: goble_core::execution::ExecutionStatus::Success,
                                                    },
                                                ];
                                                for reply in replies {
                                                    let json = serde_json::to_string(&reply).unwrap();
                                                    let _ = write
                                                        .send(Message::Text(json.into()))
                                                        .await;
                                                }
                                            }
                                            if close_after_this {
                                                let _ = write.send(Message::Close(None)).await;
                                                break;
                                            }
                                        }
                                    });
                                }
                                Ok(Err(_)) => break,
                                Err(_) => {}
                            }
                        }
                    });
                })
                .expect("spawn mock ws thread");
            Self {
                addr,
                frames,
                connection_count,
                stop,
                thread: Some(thread),
            }
        }

        pub fn ws_url(&self) -> String {
            format!("ws://{}/ws", self.addr)
        }

        pub fn endpoint(&self) -> String {
            self.addr.to_string()
        }

        pub fn captured(&self) -> Vec<DesktopMessage> {
            self.frames.lock().unwrap().clone()
        }

        pub fn wait_for_frame(
            &self,
            timeout: Duration,
            mut matches: impl FnMut(&DesktopMessage) -> bool,
        ) -> Option<DesktopMessage> {
            let deadline = std::time::Instant::now() + timeout;
            loop {
                if let Some(frame) = self.frames.lock().unwrap().iter().find(|m| matches(m)) {
                    return Some(frame.clone());
                }
                if std::time::Instant::now() >= deadline {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }

    impl Drop for MockWorker {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    fn png_bytes() -> Vec<u8> {
        goble_core::protocol::decode_attachment_bytes(PNG_1X1_B64).unwrap()
    }

    fn reply_for(
        msg: &DesktopMessage,
        frames: &Mutex<Vec<DesktopMessage>>,
    ) -> Option<WorkerMessage> {
        match msg {
            DesktopMessage::Hello { .. } => Some(WorkerMessage::HelloAck {
                worker_id: WorkerId("mock-worker".into()),
                version: "0.4.0-mock".into(),
                protocol_version: PROTOCOL_VERSION,
                capabilities: goble_core::protocol::worker_capabilities(),
            }),
            DesktopMessage::PairRequest { .. } => Some(WorkerMessage::Paired),
            DesktopMessage::SnapshotRequest { request_id } => Some(WorkerMessage::Snapshot {
                request_id: request_id.clone(),
                snapshot: serde_json::json!({
                    "worker_id": "mock-worker",
                    "version": "0.4.0-mock",
                    "protocol_version": PROTOCOL_VERSION,
                    "capabilities": goble_core::protocol::worker_capabilities(),
                    "workspace_root": "/srv/mock/workspace",
                    "llm_provider": "mock",
                    "llm_model": "mock-model",
                    "settings": { "ui.theme": "dark" },
                    "projects": [
                        { "project_id": "/srv/mock/workspace", "name": "workspace", "directory": "/srv/mock/workspace" }
                    ],
                    "chats": [
                        {
                            "id": "remote-chat",
                            "title": "Remote chat",
                            "created_at": "2025-01-01T00:00:00Z",
                            "updated_at": "2025-01-01T00:00:01Z",
                            "working_dir": "/srv/mock/workspace",
                            "messages": [
                                { "id": "m1", "role": "user", "content": "hello from remote", "created_at": "2025-01-01T00:00:00Z" },
                                { "id": "m2", "role": "assistant", "content": "remote reply", "created_at": "2025-01-01T00:00:01Z" }
                            ]
                        }
                    ]
                }),
            }),
            DesktopMessage::SettingsRequest { request_id } => {
                Some(WorkerMessage::SettingsSnapshot {
                    request_id: request_id.clone(),
                    settings: serde_json::json!({
                        "worker_id": "mock-worker",
                        "workspace_root": "/srv/mock/workspace",
                        "settings": { "ui.theme": "dark" }
                    }),
                })
            }
            DesktopMessage::SetSettingRequest {
                request_id,
                key,
                value,
            } => Some(WorkerMessage::SettingUpdated {
                request_id: request_id.clone(),
                key: key.clone(),
                value: value.clone(),
                error: None,
            }),
            DesktopMessage::ReadFileRequest {
                request_id,
                path,
                offset,
                max_bytes,
            } => {
                let bytes: Vec<u8> = if path.ends_with("missing") {
                    return Some(WorkerMessage::OperationError {
                        request_id: Some(request_id.clone()),
                        code: "not_found".into(),
                        message: format!("{path} does not exist"),
                    });
                } else if path.ends_with("big.bin") {
                    return Some(WorkerMessage::OperationError {
                        request_id: Some(request_id.clone()),
                        code: "too_large".into(),
                        message: "file is too large".into(),
                    });
                } else if path.ends_with(".png") {
                    png_bytes()
                } else {
                    b"hello remote".to_vec()
                };
                let total = bytes.len() as u64;
                let offset = offset.unwrap_or(0) as usize;
                if offset > bytes.len() {
                    return Some(WorkerMessage::OperationError {
                        request_id: Some(request_id.clone()),
                        code: "invalid_range".into(),
                        message: "offset past end".into(),
                    });
                }
                let limit = max_bytes
                    .map(|v| v as usize)
                    .unwrap_or(MAX_FILE_READ_BYTES)
                    .min(bytes.len().saturating_sub(offset));
                let chunk = &bytes[offset..(offset + limit).min(bytes.len())];
                Some(WorkerMessage::FileChunk {
                    request_id: request_id.clone(),
                    path: path.clone(),
                    offset: offset as u64,
                    total_size: total,
                    mime: if path.ends_with(".png") {
                        "image/png".into()
                    } else {
                        "text/plain".into()
                    },
                    data: encode_attachment_bytes(chunk),
                    eof: offset + chunk.len() >= bytes.len(),
                })
            }
            DesktopMessage::ReadMediaRequest {
                request_id,
                path,
                offset,
                max_bytes,
            } => {
                if path.contains("missing") {
                    return Some(WorkerMessage::OperationError {
                        request_id: Some(request_id.clone()),
                        code: "not_found".into(),
                        message: format!("{path} does not exist"),
                    });
                }
                let bytes = png_bytes();
                let total = bytes.len() as u64;
                let offset = offset.unwrap_or(0) as usize;
                let limit = max_bytes.map(|v| v as usize).unwrap_or(bytes.len());
                let end = (offset + limit).min(bytes.len());
                let chunk = &bytes[offset.min(bytes.len())..end];
                Some(WorkerMessage::MediaChunk {
                    request_id: request_id.clone(),
                    path: path.clone(),
                    offset: offset as u64,
                    total_size: total,
                    mime: "image/png".into(),
                    data: encode_attachment_bytes(chunk),
                    eof: end >= bytes.len(),
                })
            }
            DesktopMessage::ListDirRequest { request_id, path } => {
                Some(WorkerMessage::DirListing {
                    request_id: request_id.clone(),
                    path: path.clone(),
                    entries: vec![
                        serde_json::json!({ "name": "sub", "path": format!("{path}/sub"), "is_dir": true, "is_symlink": false, "size": 0 }),
                        serde_json::json!({ "name": "hello.txt", "path": format!("{path}/hello.txt"), "is_dir": false, "is_symlink": false, "size": 12 }),
                    ],
                })
            }
            DesktopMessage::ChangedFilesRequest { request_id, .. } => {
                Some(WorkerMessage::ChangedFiles {
                    request_id: request_id.clone(),
                    root: "/srv/mock/workspace".into(),
                    branch: "main".into(),
                    files: vec![serde_json::json!({
                        "path": "hello.txt",
                        "absolute_path": "/srv/mock/workspace/hello.txt",
                        "added": 1,
                        "removed": 0,
                        "staged": false,
                        "unstaged": true,
                        "binary": false,
                        "truncated": false
                    })],
                })
            }
            DesktopMessage::DiffRequest { request_id, .. } => Some(WorkerMessage::Diff {
                request_id: request_id.clone(),
                diff: serde_json::json!({
                    "root": "/srv/mock/workspace",
                    "branch": "main",
                    "files": [{
                        "path": "hello.txt",
                        "absolute_path": "/srv/mock/workspace/hello.txt",
                        "added": 1,
                        "removed": 0,
                        "staged": false,
                        "unstaged": true,
                        "binary": false,
                        "truncated": false,
                        "diff": "--- /dev/null\n+++ b/hello.txt\n@@ -0,0 +1,1 @@\n+hello remote\n"
                    }]
                }),
            }),
            DesktopMessage::OpenPty {
                pane_id,
                cols,
                rows,
                ..
            } => {
                frames.lock().unwrap().push(DesktopMessage::PtyResize {
                    pane_id: pane_id.clone(),
                    cols: *cols,
                    rows: *rows,
                });
                Some(WorkerMessage::PtyOutput {
                    pane_id: pane_id.clone(),
                    data: encode_pty_bytes(b"remote-shell-ready\r\n"),
                })
            }
            DesktopMessage::PtyInput { pane_id, data } => Some(WorkerMessage::PtyOutput {
                pane_id: pane_id.clone(),
                data: data.clone(),
            }),
            DesktopMessage::ClosePty { pane_id } => Some(WorkerMessage::PtyExit {
                pane_id: pane_id.clone(),
                code: Some(0),
            }),
            DesktopMessage::WriteFileRequest {
                request_id, data, ..
            } => {
                let bytes = goble_core::protocol::decode_attachment_bytes(data).unwrap_or_default();
                Some(WorkerMessage::FileWritten {
                    request_id: request_id.clone(),
                    path: "/srv/mock/workspace/written.txt".into(),
                    size: bytes.len() as u64,
                })
            }
            DesktopMessage::QueryEntities { entity_type, .. } => {
                Some(WorkerMessage::EntityList {
                    entity_type: entity_type.clone(),
                    items: vec![serde_json::json!({ "id": "remote-chat", "title": "Remote chat" })],
                })
            }
            DesktopMessage::Ping => Some(WorkerMessage::Pong),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::MockWorker;
    use super::*;
    use crate::state::{PreviewKind, PreviewTabEntry};
    use goble_daemon_client::RemoteConfig;

    fn connected_backend(server: &MockWorker) -> Arc<RemoteBackend> {
        let config = RemoteConfig::new(server.ws_url())
            .with_token(Some("test-token".to_string()))
            .with_timeouts(Duration::from_secs(2), Duration::from_secs(5))
            .with_backoff(goble_daemon_client::BackoffConfig {
                initial: Duration::from_millis(20),
                max: Duration::from_millis(40),
                multiplier: 2.0,
                max_attempts: Some(5),
            });
        let client = RemoteClient::connect_blocking(config).expect("connect mock worker");
        RemoteBackend::from_client(client, &server.endpoint())
    }

    fn pump_until(backend: &Arc<RemoteBackend>, timeout: Duration, mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + timeout;
        loop {
            backend.pump();
            if done() {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timed out pumping remote backend (phase {:?})",
                backend.phase()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn remote_backend_snapshots_and_reads_files_media_dirs_git() {
        let server = MockWorker::start(false);
        let backend = connected_backend(&server);
        backend.pump();
        pump_until(&backend, Duration::from_secs(5), || {
            backend.snapshot().is_some()
        });
        let snapshot = backend.snapshot().unwrap();
        assert_eq!(snapshot["workspace_root"], "/srv/mock/workspace");
        assert_eq!(snapshot["chats"][0]["id"], "remote-chat");
        assert!(backend.take_snapshot_dirty());
        assert_eq!(
            backend.connected_info().unwrap().worker_id,
            "mock-worker"
        );

        let hello_path = "/srv/mock/workspace/hello.txt";
        assert!(matches!(backend.file_state(hello_path), FileSlot::Loading));
        pump_until(&backend, Duration::from_secs(5), || {
            matches!(backend.file_state(hello_path), FileSlot::Ready { .. })
        });
        match backend.file_state(hello_path) {
            FileSlot::Ready {
                bytes,
                total_size,
                mime,
            } => {
                assert_eq!(bytes.as_slice(), b"hello remote");
                assert_eq!(total_size, 12);
                assert_eq!(mime, "text/plain");
            }
            other => panic!("file not ready: {other:?}"),
        }

        let missing = "/srv/mock/workspace/missing";
        let _ = backend.file_state(missing);
        pump_until(&backend, Duration::from_secs(5), || {
            matches!(backend.file_state(missing), FileSlot::Error(_))
        });
        match backend.file_state(missing) {
            FileSlot::Error(message) => assert!(message.contains("not_found"), "{message}"),
            other => panic!("missing file: {other:?}"),
        }

        let media_path = "/srv/mock/workspace/photo.png";
        assert!(matches!(backend.media_state(media_path), MediaSlot::Loading));
        pump_until(&backend, Duration::from_secs(5), || {
            matches!(backend.media_state(media_path), MediaSlot::Ready { .. })
        });
        match backend.media_state(media_path) {
            MediaSlot::Ready { bytes, mime, .. } => {
                assert_eq!(bytes.as_slice(), decode_attachment_bytes(super::test_support::PNG_1X1_B64).unwrap());
                assert_eq!(mime, "image/png");
            }
            other => panic!("media not ready: {other:?}"),
        }

        let dir = "/srv/mock/workspace";
        let _ = backend.dir_state(dir);
        pump_until(&backend, Duration::from_secs(5), || {
            matches!(backend.dir_state(dir), DirSlot::Ready(_))
        });
        match backend.dir_state(dir) {
            DirSlot::Ready(entries) => {
                assert_eq!(entries.len(), 2);
                assert!(entries[0].is_dir);
                assert_eq!(entries[1].name, "hello.txt");
            }
            other => panic!("dir not ready: {other:?}"),
        }

        let _ = backend.changed_state(dir);
        pump_until(&backend, Duration::from_secs(5), || {
            matches!(backend.changed_state(dir), DiffSlot::Ready(_))
        });
        match backend.changed_state(dir) {
            DiffSlot::Ready(json) => {
                assert_eq!(json["branch"], "main");
                assert_eq!(json["files"][0]["path"], "hello.txt");
            }
            other => panic!("changed files not ready: {other:?}"),
        }

        let _ = backend.diff_state(dir, None);
        pump_until(&backend, Duration::from_secs(5), || {
            matches!(backend.diff_state(dir, None), DiffSlot::Ready(_))
        });
        match backend.diff_state(dir, None) {
            DiffSlot::Ready(json) => {
                let detail = crate::ui::pickers::diff_detail_from_remote(&json, None).unwrap();
                assert_eq!(detail.branch, "main");
                assert_eq!(detail.files.len(), 1);
                assert!(!detail.files[0].hunks.is_empty());
            }
            other => panic!("diff not ready: {other:?}"),
        }

        // The blocking helpers use the same transport for tests/tooling.
        assert_eq!(
            backend.read_file_blocking(hello_path).unwrap(),
            b"hello remote"
        );
        let (media, mime) = backend.media_blocking(media_path).unwrap();
        assert_eq!(mime, "image/png");
        assert!(!media.is_empty());

        // Settings refresh is available over the same protocol.
        backend.request_settings_async().unwrap();
        pump_until(&backend, Duration::from_secs(5), || {
            backend.settings().is_some()
        });
        assert_eq!(
            backend.settings().unwrap()["settings"]["ui.theme"],
            "dark"
        );

        let entities = backend.entity_list_blocking("chats", None);
        // The mock ignores QueryEntities, so allow either a reply or a timeout
        // error; this call primarily exercises that the frame is sent.
        let _ = entities;
        assert!(server
            .wait_for_frame(Duration::from_secs(2), |msg| matches!(
                msg,
                DesktopMessage::QueryEntities { entity_type, .. } if entity_type == "chats"
            ))
            .is_some());

        // Composer/chat/settings/attachment and approval/cancel frames are all
        // available through the same UI-facing backend.
        backend.create_chat_async("chat-2", "New remote chat").unwrap();
        backend
            .append_chat_message_async("chat-2", "user", "hello there")
            .unwrap();
        backend.delete_chat_async("chat-2").unwrap();
        backend.set_setting_blocking("ui.theme", "light").unwrap();
        assert_eq!(backend.write_file_blocking("written.txt", b"abc").unwrap(), 3);
        backend.subscribe(&["chats", "settings"]).unwrap();
        backend
            .run_agent_turn(
                "trace-1".into(),
                "thread-1".into(),
                goble_core::agent::AgentId("goble-desktop".into()),
                "do work".into(),
                AgentSpec::new("goble-desktop", "test"),
                Vec::new(),
            )
            .unwrap();
        backend.answer_user("trace-1", "yes").unwrap();
        backend
            .answer_command(
                "trace-1",
                goble_core::harness::CommandDecision::Approve("ls".into()),
            )
            .unwrap();
        backend.cancel_run("trace-1").unwrap();
        let expected = [
            "create_chat_request",
            "append_chat_message_request",
            "delete_chat_request",
            "set_setting_request",
            "write_file_request",
            "subscribe",
            "run_agent_for_thread_reply",
            "answer_user",
            "answer_command",
            "cancel_run",
        ];
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            backend.pump();
            let kinds = server
                .captured()
                .iter()
                .map(|m| {
                    serde_json::to_value(m).unwrap()["kind"]
                        .as_str()
                        .unwrap_or("")
                        .to_string()
                })
                .collect::<Vec<_>>();
            if expected.iter().all(|want| kinds.iter().any(|kind| kind == want)) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "backend frames missing: expected {expected:?}, got {kinds:?}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        backend.shutdown(Duration::from_secs(1));
    }

    #[test]
    fn remote_backend_reconnects_and_refreshes_snapshot() {
        let server = MockWorker::start(true);
        let backend = connected_backend(&server);
        // The first connection closes after the initial snapshot request; the
        // backend must surface the reconnect and reconnect on the same
        // endpoint, refreshing its snapshot.
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut saw_reconnecting = false;
        loop {
            backend.pump();
            let notices = backend.take_notices();
            if notices
                .iter()
                .any(|note| note.code.as_deref() == Some("reconnecting"))
            {
                saw_reconnecting = true;
            }
            if saw_reconnecting
                && backend.phase().is_connected()
                && backend.snapshot().is_some()
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for reconnect + snapshot (phase {:?}, saw_reconnecting={saw_reconnecting})",
                backend.phase()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(saw_reconnecting, "reconnect notice is surfaced");
        assert!(server.connection_count.load(std::sync::atomic::Ordering::SeqCst) >= 2);
        assert_eq!(
            backend.snapshot().unwrap()["workspace_root"],
            "/srv/mock/workspace"
        );
        backend.shutdown(Duration::from_secs(1));
    }

    #[test]
    fn remote_terminal_registry_opens_inputs_resizes_and_closes_worker_pty() {
        let server = MockWorker::start(false);
        let backend = connected_backend(&server);
        let mut registry = crate::terminal::TerminalRegistry::default();
        registry.set_remote_backend(Some(Arc::clone(&backend)));
        registry.ensure_session(1, "/srv/mock/workspace");
        assert!(
            registry.sessions.get(&1).is_some_and(|session| !session
                .snapshot(5)
                .lines
                .iter()
                .any(|line| line.contains("terminal error"))),
            "remote pane starts without a local error screen"
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            backend.pump();
            registry.pump_sessions();
            let ready = registry
                .sessions
                .get(&1)
                .map(|session| {
                    session
                        .snapshot(10)
                        .lines
                        .iter()
                        .any(|line| line.contains("remote-shell-ready"))
                })
                .unwrap_or(false);
            if ready {
                break;
            }
            assert!(Instant::now() < deadline, "remote shell output never rendered");
            std::thread::sleep(Duration::from_millis(10));
        }
        {
            let session = registry.sessions.get_mut(&1).unwrap();
            session.write(b"echo remote\n");
            session.set_size(30, 100, 0, 0);
        }
        assert!(
            server
                .wait_for_frame(Duration::from_secs(2), |msg| matches!(
                    msg,
                    DesktopMessage::PtyInput { data, .. }
                        if decode_pty_bytes(data).unwrap() == b"echo remote\n"
                ))
                .is_some(),
            "input reached the remote worker as PtyInput"
        );
        assert!(
            server
                .wait_for_frame(Duration::from_secs(2), |msg| matches!(
                    msg,
                    DesktopMessage::PtyResize { cols: 100, rows: 30, .. }
                ))
                .is_some(),
            "resize reached the remote worker as PtyResize"
        );
        registry.kill_pane(1);
        assert!(
            server
                .wait_for_frame(Duration::from_secs(2), |msg| matches!(
                    msg,
                    DesktopMessage::ClosePty { pane_id } if pane_id == "pane-1"
                ))
                .is_some(),
            "closing the pane sent ClosePty for the durable remote pane"
        );
        backend.shutdown(Duration::from_secs(1));
    }

    #[test]
    fn remote_preview_decodes_fetched_media_and_reports_errors() {
        let server = MockWorker::start(false);
        let backend = connected_backend(&server);
        let mut tab = PreviewTabEntry::open_remote(
            1,
            "/srv/mock/workspace/photo.png".to_string(),
            PreviewKind::Image,
            Arc::clone(&backend),
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            backend.pump();
            tab.poll();
            if tab.data.borrow().image.is_some() {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "remote preview never decoded: remote_error={:?} image_error={:?}",
                tab.data.borrow().remote_error,
                tab.data.borrow().image_error
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        {
            let data = tab.data.borrow();
            let image = data.image.as_ref().unwrap();
            assert_eq!((image.width, image.height), (1, 1));
            assert!(data.remote_error.is_none());
        }

        let mut missing = PreviewTabEntry::open_remote(
            2,
            "/srv/mock/workspace/missing.png".to_string(),
            PreviewKind::Image,
            Arc::clone(&backend),
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            backend.pump();
            missing.poll();
            if missing.data.borrow().remote_error.is_some() {
                break;
            }
            assert!(Instant::now() < deadline, "missing media never reported an error");
            std::thread::sleep(Duration::from_millis(10));
        }
        let message = missing.data.borrow().remote_error.clone().unwrap();
        assert!(message.contains("not_found"), "honest error text: {message}");
        backend.shutdown(Duration::from_secs(1));
    }
}
