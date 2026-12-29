//! Real remote transport between the UI and a `goblin` worker daemon.
//!
//! One background thread owns a `tokio-tungstenite` WebSocket connection (the
//! SSH window connects to the tunnel's local address, a browser build to the
//! gateway/worker `/ws`). The [`RemoteClient`] handle is a thread-safe,
//! cloneable facade the UI can use without an async runtime:
//!
//! * **auth / handshake** — the token obtained from `/pair` rides the URL and
//!   `Authorization` header; an optional `Origin` header is sent for browser
//!   builds; `Hello`/`HelloAck` negotiates the protocol version and
//!   capabilities.
//! * **connect / reconnect / backoff** — a dropped socket is reported
//!   immediately and reconnected with bounded exponential backoff until
//!   shutdown or a fatal handshake/auth rejection.
//! * **correlation / cancellation** — request-correlated RPCs register a
//!   pending waiter keyed by `request_id`; `cancel_request` removes the waiter
//!   and sends `CancelRequest`.
//! * **streams / multiplexing / backpressure** — PTY outputs are demultiplexed
//!   per pane id; the outgoing command queue is bounded and rejects with
//!   [`RemoteError::Backpressure`] instead of growing without bound.
//! * **safe shutdown** — `close_pty`/`CancelRun` are normal frames; shutdown
//!   sends a Close frame, aborts the connection loop, fails pending waiters
//!   and joins the transport thread within a bounded wait where possible.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc as std_mpsc, Arc, Condvar, Mutex, MutexGuard};
use std::task::{Context, Poll};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use futures::{SinkExt, StreamExt};
use goble_core::protocol::{
    decode_pty_bytes, encode_pty_bytes, DesktopMessage, WorkerMessage, PROTOCOL_VERSION,
};
use goble_core::worker::WorkerId;
use tokio::sync::{broadcast, Notify};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::{HeaderValue, Request};
use tokio_tungstenite::tungstenite::Message;

/// Why a remote operation could not be completed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteError {
    /// The bounded outgoing queue is full. The caller decides whether to retry,
    /// coalesce or show a busy state; nothing is silently buffered.
    Backpressure,
    /// No live connection and the client is not accepting work.
    NotConnected(String),
    /// The connection dropped or the request timed out waiting for an answer.
    Disconnected(String),
    /// The worker answered with an explicit operation error.
    Rejected { code: String, message: String },
    /// The worker's handshake/auth/origin check failed permanently.
    ConnectionFailed(String),
    /// A malformed frame or unsupported protocol.
    Protocol(String),
    /// The transport was shut down.
    Shutdown,
    /// A bounded wait elapsed.
    Timeout,
}

impl std::fmt::Display for RemoteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Backpressure => write!(f, "remote transport queue is full"),
            Self::NotConnected(reason) => write!(f, "not connected: {reason}"),
            Self::Disconnected(reason) => write!(f, "disconnected: {reason}"),
            Self::Rejected { code, message } => write!(f, "{code}: {message}"),
            Self::ConnectionFailed(reason) => write!(f, "connection failed: {reason}"),
            Self::Protocol(reason) => write!(f, "protocol error: {reason}"),
            Self::Shutdown => write!(f, "remote transport is shut down"),
            Self::Timeout => write!(f, "remote request timed out"),
        }
    }
}

impl std::error::Error for RemoteError {}

/// Exponential reconnect schedule, deterministic so tests can pin its delays.
#[derive(Clone, Debug, PartialEq)]
pub struct BackoffConfig {
    pub initial: Duration,
    pub max: Duration,
    pub multiplier: f64,
    /// How many reconnect attempts to make after the first connection fails.
    /// `None` retries for the lifetime of the client.
    pub max_attempts: Option<u32>,
}

impl Default for BackoffConfig {
    fn default() -> Self {
        Self {
            initial: Duration::from_millis(200),
            max: Duration::from_secs(10),
            multiplier: 2.0,
            max_attempts: None,
        }
    }
}

impl BackoffConfig {
    pub fn fixed(delay: Duration, max_attempts: Option<u32>) -> Self {
        Self {
            initial: delay,
            max: delay,
            multiplier: 1.0,
            max_attempts,
        }
    }

    /// Delay before reconnect attempt `attempt` (1-based: attempt 1 waits
    /// `initial`, attempt 2 `initial * multiplier`, clamped to `max`).
    pub fn delay_for(&self, attempt: u32) -> Duration {
        let exponent = attempt.saturating_sub(1).min(32) as i32;
        let factor = self.multiplier.max(1.0).powi(exponent);
        let millis = (self.initial.as_secs_f64() * 1000.0 * factor).max(0.0);
        if !millis.is_finite() || millis >= self.max.as_secs_f64() * 1000.0 {
            self.max
        } else {
            Duration::from_millis(millis.round() as u64).min(self.max)
        }
    }
}

/// Pairing credentials carried on the WebSocket after the handshake.
#[derive(Clone, Debug, Default)]
pub struct PairingConfig {
    /// The worker id to claim. `None` uses the id from `HelloAck`.
    pub worker_id: Option<WorkerId>,
    pub pairing_code_hash: Option<String>,
    pub link_id: Option<String>,
}

/// Everything needed to open a remote transport.
#[derive(Clone, Debug)]
pub struct RemoteConfig {
    /// Full WebSocket URL, e.g. `ws://127.0.0.1:8787/ws`.
    pub url: String,
    /// Session token from `/pair`; sent as `Authorization: Bearer` and `?token=`.
    pub token: Option<String>,
    pub client_id: String,
    /// Value for the `Origin` header (browser builds); `None` for native SSH.
    pub origin: Option<String>,
    /// Send `Hello` and require `HelloAck` before reporting connected.
    pub handshake: bool,
    /// When set, send `PairRequest` and require `Paired`.
    pub pairing: Option<PairingConfig>,
    pub connect_timeout: Duration,
    pub handshake_timeout: Duration,
    pub request_timeout: Duration,
    pub backoff: BackoffConfig,
    /// Bounded outgoing queue capacity.
    pub queue_capacity: usize,
    /// Broadcast backlog for events; a slow subscriber sees `Lagged`.
    pub event_capacity: usize,
}

impl RemoteConfig {
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            token: None,
            client_id: format!("goble-ui-{}", uuid::Uuid::new_v4().simple()),
            origin: None,
            handshake: true,
            pairing: None,
            connect_timeout: Duration::from_secs(5),
            handshake_timeout: Duration::from_secs(5),
            request_timeout: Duration::from_secs(10),
            backoff: BackoffConfig::default(),
            queue_capacity: 256,
            event_capacity: 2048,
        }
    }

    /// A native SSH-window config connecting to the tunnel's local address.
    pub fn for_tunnel(addr: &str) -> Self {
        Self::new(format!("ws://{addr}/ws"))
    }

    pub fn with_token(mut self, token: Option<String>) -> Self {
        self.token = token;
        self
    }

    pub fn with_origin(mut self, origin: Option<String>) -> Self {
        self.origin = origin;
        self
    }

    pub fn with_pairing(mut self, pairing: PairingConfig) -> Self {
        self.pairing = Some(pairing);
        self
    }

    pub fn with_handshake(mut self, handshake: bool) -> Self {
        self.handshake = handshake;
        self
    }

    pub fn with_timeouts(mut self, connect: Duration, request: Duration) -> Self {
        self.connect_timeout = connect;
        self.handshake_timeout = connect;
        self.request_timeout = request;
        self
    }

    pub fn with_backoff(mut self, backoff: BackoffConfig) -> Self {
        self.backoff = backoff;
        self
    }

    pub fn with_queue_capacity(mut self, capacity: usize) -> Self {
        self.queue_capacity = capacity.max(1);
        self
    }

    /// The URL with the token query parameter appended when one is configured.
    pub fn request_url(&self) -> String {
        match &self.token {
            Some(token) if !token.is_empty() => {
                let sep = if self.url.contains('?') { '&' } else { '?' };
                format!("{}{}token={}", self.url, sep, urlencoding::encode(token))
            }
            _ => self.url.clone(),
        }
    }
}

/// The transport's live connection phase.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConnectionPhase {
    Connecting,
    Connected {
        worker_id: String,
        version: String,
        protocol_version: u32,
        capabilities: Vec<String>,
    },
    Reconnecting {
        attempt: u32,
        delay_ms: u64,
        last_error: String,
    },
    Failed(String),
    Stopped,
}

impl ConnectionPhase {
    pub fn is_connected(&self) -> bool {
        matches!(self, Self::Connected { .. })
    }

    pub fn is_terminal(&self) -> bool {
        matches!(self, Self::Failed(_) | Self::Stopped)
    }

    pub fn reconnect_delay(&self) -> Duration {
        match self {
            Self::Reconnecting { delay_ms, .. } => Duration::from_millis(*delay_ms),
            _ => Duration::ZERO,
        }
    }
}

/// Per-pane PTY stream events demultiplexed from the worker event stream.
#[derive(Clone, Debug)]
pub enum PtyEvent {
    Opened,
    Output(Vec<u8>),
    Exit(Option<i32>),
    Error(String),
}

/// Everything the transport publishes to a subscriber.
#[derive(Clone, Debug)]
pub enum RemoteEvent {
    State(ConnectionPhase),
    /// A protocol frame not consumed by a pending request/PTY-open waiter.
    Worker(WorkerMessage),
    /// One pane's stream event.
    Pty { pane_id: String, event: PtyEvent },
}

/// One outgoing transport command.
#[derive(Debug)]
enum Command {
    Send(DesktopMessage),
    Shutdown,
}

/// A bounded FIFO the UI thread can enqueue into and the async loop drains.
///
/// It uses a plain mutex/condvar rather than tokio's channel so the UI thread
/// (which may itself be inside an entered runtime) can never panic by nesting a
/// `block_on`.
struct CommandQueue {
    inner: Mutex<VecDeque<Command>>,
    space: Condvar,
    data: Notify,
    capacity: usize,
    closed: AtomicBool,
}

impl CommandQueue {
    fn new(capacity: usize) -> Self {
        Self {
            inner: Mutex::new(VecDeque::new()),
            space: Condvar::new(),
            data: Notify::new(),
            capacity: capacity.max(1),
            closed: AtomicBool::new(false),
        }
    }

    fn lock(&self) -> MutexGuard<'_, VecDeque<Command>> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn try_send(&self, cmd: Command) -> Result<(), RemoteError> {
        let mut queue = self.lock();
        if self.closed.load(Ordering::SeqCst) {
            return Err(RemoteError::Shutdown);
        }
        if queue.len() >= self.capacity {
            return Err(RemoteError::Backpressure);
        }
        queue.push_back(cmd);
        drop(queue);
        self.data.notify_one();
        Ok(())
    }

    fn send_timeout(&self, cmd: Command, timeout: Duration) -> Result<(), RemoteError> {
        let deadline = Instant::now() + timeout;
        let mut queue = self.lock();
        loop {
            if self.closed.load(Ordering::SeqCst) {
                return Err(RemoteError::Shutdown);
            }
            if queue.len() < self.capacity {
                queue.push_back(cmd);
                drop(queue);
                self.data.notify_one();
                return Ok(());
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(RemoteError::Backpressure);
            }
            let (guard, result) = self
                .space
                .wait_timeout(queue, remaining)
                .unwrap_or_else(|p| p.into_inner());
            queue = guard;
            if result.timed_out() && queue.len() >= self.capacity {
                return Err(RemoteError::Backpressure);
            }
        }
    }

    fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.space.notify_all();
        self.data.notify_one();
    }

    fn pop_async<'a>(&'a self, shutdown: &'a AtomicBool) -> PopFuture<'a> {
        PopFuture {
            queue: self,
            shutdown,
            notified: None,
        }
    }
}

/// Cancellation-safe future that awaits one command (or `None` once closed).
struct PopFuture<'a> {
    queue: &'a CommandQueue,
    shutdown: &'a AtomicBool,
    notified: Option<Pin<Box<tokio::sync::futures::Notified<'a>>>>,
}

impl Future for PopFuture<'_> {
    type Output = Option<Command>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        loop {
            {
                let mut queue = self.queue.lock();
                if let Some(cmd) = queue.pop_front() {
                    self.queue.space.notify_one();
                    return Poll::Ready(Some(cmd));
                }
                if self.queue.closed.load(Ordering::SeqCst)
                    || self.shutdown.load(Ordering::SeqCst)
                {
                    return Poll::Ready(None);
                }
            }
            if self.notified.is_none() {
                // Safety: the future is owned by this struct and not moved out;
                // it is recreated if the queue was not ready.
                let notified = self.queue.data.notified();
                self.notified = Some(Box::pin(notified));
            }
            let notified = self.notified.as_mut().expect("notified future");
            match notified.as_mut().poll(cx) {
                Poll::Ready(()) => {
                    self.notified = None;
                }
                Poll::Pending => return Poll::Pending,
            }
        }
    }
}

type ResponseSlot = std_mpsc::Sender<WorkerMessage>;

struct Inner {
    config: RemoteConfig,
    queue: CommandQueue,
    events: broadcast::Sender<RemoteEvent>,
    phase: Mutex<ConnectionPhase>,
    phase_cv: Condvar,
    pending: Mutex<HashMap<String, ResponseSlot>>,
    pending_pty: Mutex<HashMap<String, ResponseSlot>>,
    shutdown: AtomicBool,
    shutdown_notify: Notify,
    done_tx: Mutex<Option<std_mpsc::Sender<()>>>,
    done_rx: Mutex<Option<std_mpsc::Receiver<()>>>,
    thread: Mutex<Option<JoinHandle<()>>>,
    thread_id: Mutex<Option<std::thread::ThreadId>>,
    worker_info: Mutex<Option<ConnectedInfo>>,
}

/// The negotiated worker identity/capabilities from `HelloAck`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectedInfo {
    pub worker_id: String,
    pub version: String,
    pub protocol_version: u32,
    pub capabilities: Vec<String>,
}

impl ConnectedInfo {
    pub fn supports(&self, capability: &str) -> bool {
        self.capabilities.iter().any(|cap| cap == capability)
    }
}

/// Cloneable handle to the remote transport.
#[derive(Clone)]
pub struct RemoteClient {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for RemoteClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteClient")
            .field("url", &self.inner.config.url)
            .field("phase", &self.phase())
            .finish()
    }
}

impl RemoteClient {
    /// Start the transport background thread. The connection proceeds
    /// asynchronously; use [`Self::wait_connected`] to wait for the handshake.
    pub fn connect(config: RemoteConfig) -> Result<Self, RemoteError> {
        if !config.url.starts_with("ws://") && !config.url.starts_with("wss://") {
            return Err(RemoteError::ConnectionFailed(format!(
                "remote worker URL must be ws:// or wss://, got {}",
                config.url
            )));
        }
        let (events, _) = broadcast::channel(config.event_capacity.max(16));
        let (done_tx, done_rx) = std_mpsc::channel();
        let inner = Arc::new(Inner {
            queue: CommandQueue::new(config.queue_capacity),
            config,
            events,
            phase: Mutex::new(ConnectionPhase::Connecting),
            phase_cv: Condvar::new(),
            pending: Mutex::new(HashMap::new()),
            pending_pty: Mutex::new(HashMap::new()),
            shutdown: AtomicBool::new(false),
            shutdown_notify: Notify::new(),
            done_tx: Mutex::new(Some(done_tx)),
            done_rx: Mutex::new(Some(done_rx)),
            thread: Mutex::new(None),
            thread_id: Mutex::new(None),
            worker_info: Mutex::new(None),
        });
        let thread_inner = Arc::clone(&inner);
        let handle = std::thread::Builder::new()
            .name("goble-remote-ws".to_string())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build();
                match runtime {
                    Ok(runtime) => runtime.block_on(connection_loop(thread_inner)),
                    Err(error) => {
                        set_phase(
                            &thread_inner,
                            ConnectionPhase::Failed(format!(
                                "could not start the transport runtime: {error}"
                            )),
                        );
                        finish_transport(&thread_inner);
                    }
                }
            })
            .map_err(|error| {
                RemoteError::ConnectionFailed(format!("spawn remote transport thread: {error}"))
            })?;
        *lock(&inner.thread_id) = Some(handle.thread().id());
        *lock(&inner.thread) = Some(handle);
        Ok(Self { inner })
    }

    /// Connect and wait until the handshake completes, or fail with the
    /// worker's/connection's own error.
    pub fn connect_blocking(config: RemoteConfig) -> Result<Self, RemoteError> {
        let timeout = config
            .connect_timeout
            .saturating_add(config.handshake_timeout)
            .max(Duration::from_millis(100));
        let client = Self::connect(config)?;
        match client.wait_connected(timeout) {
            Ok(phase) => {
                if phase.is_connected() {
                    Ok(client)
                } else if let ConnectionPhase::Failed(reason) = phase {
                    client.shutdown_blocking(Duration::from_millis(200));
                    Err(RemoteError::ConnectionFailed(reason))
                } else {
                    client.shutdown_blocking(Duration::from_millis(200));
                    Err(RemoteError::Disconnected(format!(
                        "transport settled in {phase:?}"
                    )))
                }
            }
            Err(error) => {
                client.shutdown_blocking(Duration::from_millis(200));
                Err(error)
            }
        }
    }

    pub fn config(&self) -> &RemoteConfig {
        &self.inner.config
    }

    /// Current connection phase.
    pub fn phase(&self) -> ConnectionPhase {
        lock(&self.inner.phase).clone()
    }

    pub fn is_connected(&self) -> bool {
        self.phase().is_connected()
    }

    /// The negotiated worker info, once connected.
    pub fn connected_info(&self) -> Option<ConnectedInfo> {
        lock(&self.inner.worker_info).clone()
    }

    /// Wait until the transport reaches `Connected` or a terminal phase.
    pub fn wait_connected(&self, timeout: Duration) -> Result<ConnectionPhase, RemoteError> {
        let deadline = Instant::now() + timeout;
        let mut phase = lock(&self.inner.phase);
        loop {
            match &*phase {
                ConnectionPhase::Connected { .. } => return Ok(phase.clone()),
                ConnectionPhase::Failed(reason) => {
                    return Err(RemoteError::ConnectionFailed(reason.clone()))
                }
                ConnectionPhase::Stopped => {
                    return Err(RemoteError::Disconnected("transport stopped".to_string()))
                }
                ConnectionPhase::Connecting | ConnectionPhase::Reconnecting { .. } => {}
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(RemoteError::Timeout);
            }
            let (guard, result) = self
                .inner
                .phase_cv
                .wait_timeout(phase, remaining)
                .unwrap_or_else(|p| p.into_inner());
            phase = guard;
            if result.timed_out() && !matches!(
                &*phase,
                ConnectionPhase::Connected { .. }
                    | ConnectionPhase::Failed(_)
                    | ConnectionPhase::Stopped
            ) {
                return Err(RemoteError::Timeout);
            }
        }
    }

    /// Wait for any phase change up to `timeout`; returns the newest phase.
    pub fn wait_phase_change(&self, timeout: Duration) -> ConnectionPhase {
        let mut phase = lock(&self.inner.phase);
        let (guard, _) = self
            .inner
            .phase_cv
            .wait_timeout(phase, timeout)
            .unwrap_or_else(|p| p.into_inner());
        phase = guard;
        phase.clone()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<RemoteEvent> {
        self.inner.events.subscribe()
    }

    /// Enqueue a fire-and-forget frame. Returns [`RemoteError::Backpressure`]
    /// when the bounded queue is full; never blocks the UI thread.
    pub fn send_message(&self, msg: DesktopMessage) -> Result<(), RemoteError> {
        self.inner.queue.try_send(Command::Send(msg))
    }

    /// Enqueue a frame, waiting up to `timeout` for queue capacity.
    pub fn send_message_timeout(
        &self,
        msg: DesktopMessage,
        timeout: Duration,
    ) -> Result<(), RemoteError> {
        self.inner
            .queue
            .send_timeout(Command::Send(msg), timeout)
    }

    /// Send a request-correlated frame and block up to `timeout` for its reply.
    pub fn request(
        &self,
        request_id: impl Into<String>,
        msg: DesktopMessage,
        timeout: Duration,
    ) -> Result<WorkerMessage, RemoteError> {
        let request_id = request_id.into();
        let phase = self.phase();
        if phase.is_terminal() {
            return Err(RemoteError::NotConnected(phase_label(&phase)));
        }
        let (tx, rx) = std_mpsc::channel();
        {
            let mut pending = lock(&self.inner.pending);
            if pending.contains_key(&request_id) {
                return Err(RemoteError::Protocol(format!(
                    "request id {request_id} is already in flight"
                )));
            }
            pending.insert(request_id.clone(), tx);
        }
        if let Err(error) = self.inner.queue.send_timeout(
            Command::Send(msg),
            timeout.min(self.inner.config.request_timeout),
        ) {
            lock(&self.inner.pending).remove(&request_id);
            return Err(error);
        }
        match rx.recv_timeout(timeout) {
            Ok(WorkerMessage::OperationError {
                request_id: _,
                code,
                message,
            }) => {
                if code == "cancelled" {
                    Err(RemoteError::Timeout)
                } else if code == "disconnected" {
                    Err(RemoteError::Disconnected(message))
                } else {
                    Err(RemoteError::Rejected { code, message })
                }
            }
            Ok(msg) => Ok(msg),
            Err(std_mpsc::RecvTimeoutError::Timeout) => {
                self.cancel_request(&request_id);
                Err(RemoteError::Timeout)
            }
            Err(std_mpsc::RecvTimeoutError::Disconnected) => {
                Err(RemoteError::Disconnected("transport stopped".to_string()))
            }
        }
    }

    /// Send a request-correlated frame whose answer is read from the event
    /// stream (matching `request_id`), without blocking the caller.
    pub fn send_request_async(
        &self,
        request_id: impl Into<String>,
        msg: DesktopMessage,
    ) -> Result<(), RemoteError> {
        let _ = request_id.into();
        self.send_message(msg)
    }

    /// Cancel an in-flight request: the local waiter fails immediately and the
    /// worker is told to stop the operation.
    pub fn cancel_request(&self, request_id: &str) {
        if let Some(slot) = lock(&self.inner.pending).remove(request_id) {
            let _ = slot.send(WorkerMessage::OperationError {
                request_id: Some(request_id.to_string()),
                code: "cancelled".to_string(),
                message: "request cancelled".to_string(),
            });
        }
        let _ = self.send_message(DesktopMessage::CancelRequest {
            request_id: request_id.to_string(),
        });
    }

    /// Open a PTY and wait for `PtyOpened`/`PtyError`.
    pub fn open_pty_sync(
        &self,
        pane_id: &str,
        cwd: &str,
        cols: u16,
        rows: u16,
        timeout: Duration,
    ) -> Result<(), RemoteError> {
        let msg = DesktopMessage::OpenPty {
            pane_id: pane_id.to_string(),
            cwd: cwd.to_string(),
            cols,
            rows,
        };
        self.pty_open_request(pane_id, msg, timeout)
    }

    /// Attach to a durable PTY after reconnect, waiting for the answer.
    pub fn attach_pty_sync(
        &self,
        pane_id: &str,
        cols: u16,
        rows: u16,
        timeout: Duration,
    ) -> Result<(), RemoteError> {
        let msg = DesktopMessage::AttachPty {
            pane_id: pane_id.to_string(),
            cols,
            rows,
        };
        self.pty_open_request(pane_id, msg, timeout)
    }

    fn pty_open_request(
        &self,
        pane_id: &str,
        msg: DesktopMessage,
        timeout: Duration,
    ) -> Result<(), RemoteError> {
        let phase = self.phase();
        if phase.is_terminal() {
            return Err(RemoteError::NotConnected(phase_label(&phase)));
        }
        let (tx, rx) = std_mpsc::channel();
        lock(&self.inner.pending_pty).insert(pane_id.to_string(), tx);
        if let Err(error) = self
            .inner
            .queue
            .send_timeout(Command::Send(msg), timeout)
        {
            lock(&self.inner.pending_pty).remove(pane_id);
            return Err(error);
        }
        match rx.recv_timeout(timeout) {
            Ok(WorkerMessage::PtyOpened { .. }) => Ok(()),
            Ok(WorkerMessage::PtyError { message, .. }) => {
                Err(RemoteError::Rejected {
                    code: "pty_error".to_string(),
                    message,
                })
            }
            Ok(WorkerMessage::OperationError { code, message, .. }) => {
                Err(RemoteError::Rejected { code, message })
            }
            Ok(_) => Err(RemoteError::Protocol("unexpected PTY open reply".to_string())),
            Err(std_mpsc::RecvTimeoutError::Timeout) => {
                lock(&self.inner.pending_pty).remove(pane_id);
                Err(RemoteError::Timeout)
            }
            Err(std_mpsc::RecvTimeoutError::Disconnected) => {
                Err(RemoteError::Disconnected("transport stopped".to_string()))
            }
        }
    }

    /// Open a PTY without waiting for the reply (the reply/stream arrives on
    /// the event subscription).
    pub fn open_pty(&self, pane_id: &str, cwd: &str, cols: u16, rows: u16) -> Result<(), RemoteError> {
        self.send_message(DesktopMessage::OpenPty {
            pane_id: pane_id.to_string(),
            cwd: cwd.to_string(),
            cols,
            rows,
        })
    }

    pub fn attach_pty(&self, pane_id: &str, cols: u16, rows: u16) -> Result<(), RemoteError> {
        self.send_message(DesktopMessage::AttachPty {
            pane_id: pane_id.to_string(),
            cols,
            rows,
        })
    }

    pub fn pty_input(&self, pane_id: &str, bytes: &[u8]) -> Result<(), RemoteError> {
        self.send_message(DesktopMessage::PtyInput {
            pane_id: pane_id.to_string(),
            data: encode_pty_bytes(bytes),
        })
    }

    pub fn pty_resize(&self, pane_id: &str, cols: u16, rows: u16) -> Result<(), RemoteError> {
        self.send_message(DesktopMessage::PtyResize {
            pane_id: pane_id.to_string(),
            cols,
            rows,
        })
    }

    pub fn close_pty(&self, pane_id: &str) -> Result<(), RemoteError> {
        self.send_message(DesktopMessage::ClosePty {
            pane_id: pane_id.to_string(),
        })
    }

    /// Ask the transport to shut down; returns immediately.
    pub fn shutdown(&self) {
        self.inner.shutdown.store(true, Ordering::SeqCst);
        self.inner.shutdown_notify.notify_waiters();
        self.inner.shutdown_notify.notify_one();
        let _ = self.inner.queue.try_send(Command::Shutdown);
        self.inner.queue.data.notify_one();
    }

    /// Shut down and wait up to `timeout` for the background thread to finish.
    pub fn shutdown_blocking(&self, timeout: Duration) {
        self.shutdown();
        let deadline = Instant::now() + timeout;
        let rx = lock(&self.inner.done_rx).take();
        if let Some(rx) = rx {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let _ = rx.recv_timeout(remaining);
        }
        if let Ok(mut slot) = self.inner.thread.try_lock() {
            if let Some(handle) = slot.take() {
                let _ = handle.join();
            }
        }
        self.inner.queue.close();
    }

    /// Whether the background transport thread has ended.
    pub fn is_stopped(&self) -> bool {
        matches!(self.phase(), ConnectionPhase::Stopped)
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        self.shutdown_notify.notify_waiters();
        self.queue.close();
        // Never join the transport thread from inside itself (the last Arc may
        // drop on the transport thread when its loop ends).
        let current = std::thread::current().id();
        if lock(&self.thread_id).as_ref() == Some(&current) {
            return;
        }
        if let Ok(mut slot) = self.thread.try_lock() {
            if let Some(handle) = slot.take() {
                let _ = handle.join();
            }
        }
    }
}

fn phase_label(phase: &ConnectionPhase) -> String {
    match phase {
        ConnectionPhase::Connecting => "connecting".to_string(),
        ConnectionPhase::Connected { worker_id, .. } => format!("connected to {worker_id}"),
        ConnectionPhase::Reconnecting {
            attempt,
            last_error,
            ..
        } => format!("reconnecting (attempt {attempt}): {last_error}"),
        ConnectionPhase::Failed(reason) => format!("failed: {reason}"),
        ConnectionPhase::Stopped => "stopped".to_string(),
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

fn set_phase(inner: &Inner, phase: ConnectionPhase) {
    {
        let mut slot = lock(&inner.phase);
        *slot = phase.clone();
    }
    inner.phase_cv.notify_all();
    let _ = inner.events.send(RemoteEvent::State(phase));
}

fn finish_transport(inner: &Inner) {
    inner.queue.close();
    inner.shutdown_notify.notify_waiters();
    if let Some(done) = lock(&inner.done_tx).take() {
        let _ = done.send(());
    }
}

fn worker_response_request_id(msg: &WorkerMessage) -> Option<&str> {
    match msg {
        WorkerMessage::Snapshot { request_id, .. }
        | WorkerMessage::SettingsSnapshot { request_id, .. }
        | WorkerMessage::SettingUpdated { request_id, .. }
        | WorkerMessage::Projects { request_id, .. }
        | WorkerMessage::Chats { request_id, .. }
        | WorkerMessage::Chat { request_id, .. }
        | WorkerMessage::MessageStored { request_id, .. }
        | WorkerMessage::ChatDeleted { request_id, .. }
        | WorkerMessage::DirListing { request_id, .. }
        | WorkerMessage::FileChunk { request_id, .. }
        | WorkerMessage::MediaChunk { request_id, .. }
        | WorkerMessage::FileWritten { request_id, .. }
        | WorkerMessage::ChangedFiles { request_id, .. }
        | WorkerMessage::Diff { request_id, .. }
        | WorkerMessage::RequestCancelled { request_id }
        | WorkerMessage::Subscribed { request_id, .. } => Some(request_id),
        _ => None,
    }
}

fn dispatch_worker_message(inner: &Inner, msg: WorkerMessage) {
    // Request-correlated replies go to their waiter first; if none is waiting
    // (async UI requests), they stay on the event stream.
    if let Some(request_id) = worker_response_request_id(&msg).map(str::to_string) {
        let waiter = lock(&inner.pending).remove(&request_id);
        if let Some(waiter) = waiter {
            let _ = waiter.send(msg);
            return;
        }
    }
    if let WorkerMessage::OperationError {
        request_id: Some(request_id),
        ..
    } = &msg
    {
        if let Some(waiter) = lock(&inner.pending).remove(request_id) {
            let _ = waiter.send(msg);
            return;
        }
    }
    match &msg {
        WorkerMessage::PtyOpened { pane_id } => {
            if let Some(waiter) = lock(&inner.pending_pty).remove(pane_id) {
                let _ = waiter.send(msg.clone());
            }
            let _ = inner.events.send(RemoteEvent::Pty {
                pane_id: pane_id.clone(),
                event: PtyEvent::Opened,
            });
            return;
        }
        WorkerMessage::PtyError { pane_id, message } => {
            if let Some(waiter) = lock(&inner.pending_pty).remove(pane_id) {
                let _ = waiter.send(msg.clone());
            }
            let _ = inner.events.send(RemoteEvent::Pty {
                pane_id: pane_id.clone(),
                event: PtyEvent::Error(message.clone()),
            });
            return;
        }
        WorkerMessage::PtyOutput { pane_id, data } => {
            let bytes = decode_pty_bytes(data).unwrap_or_default();
            let _ = inner.events.send(RemoteEvent::Pty {
                pane_id: pane_id.clone(),
                event: PtyEvent::Output(bytes),
            });
            return;
        }
        WorkerMessage::PtyExit { pane_id, code } => {
            let _ = inner.events.send(RemoteEvent::Pty {
                pane_id: pane_id.clone(),
                event: PtyEvent::Exit(*code),
            });
            return;
        }
        _ => {}
    }
    let _ = inner.events.send(RemoteEvent::Worker(msg));
}

fn fail_pending(inner: &Inner, reason: &str) {
    let pending = {
        let mut map = lock(&inner.pending);
        map.drain().collect::<Vec<_>>()
    };
    for (request_id, waiter) in pending {
        let _ = waiter.send(WorkerMessage::OperationError {
            request_id: Some(request_id),
            code: "disconnected".to_string(),
            message: reason.to_string(),
        });
    }
    let pending_pty = {
        let mut map = lock(&inner.pending_pty);
        map.drain().collect::<Vec<_>>()
    };
    for (pane_id, waiter) in pending_pty {
        let _ = waiter.send(WorkerMessage::PtyError {
            pane_id,
            message: reason.to_string(),
        });
    }
}

enum SessionOutcome {
    Shutdown,
    Fatal(String),
    Disconnected(String),
}

fn header_request(config: &RemoteConfig) -> Result<Request<()>, RemoteError> {
    let url = config.request_url();
    let mut request = url
        .as_str()
        .into_client_request()
        .map_err(|error| RemoteError::Protocol(format!("bad worker URL: {error}")))?;
    if let Some(origin) = &config.origin {
        let value = HeaderValue::from_str(origin)
            .map_err(|error| RemoteError::Protocol(format!("bad origin header: {error}")))?;
        request.headers_mut().insert("Origin", value);
    }
    if let Some(token) = &config.token {
        let value = HeaderValue::from_str(&format!("Bearer {token}"))
            .map_err(|error| RemoteError::Protocol(format!("bad auth header: {error}")))?;
        request.headers_mut().insert("Authorization", value);
    }
    Ok(request)
}

async fn next_ws_message<S>(
    read: &mut S,
    timeout: Duration,
) -> Result<Option<Message>, String>
where
    S: futures::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    match tokio::time::timeout(timeout, read.next()).await {
        Ok(Some(Ok(message))) => Ok(Some(message)),
        Ok(Some(Err(error))) => Err(error.to_string()),
        Ok(None) => Ok(None),
        Err(_) => Err("timed out waiting for the worker handshake".to_string()),
    }
}

async fn send_frame<S>(
    write: &mut S,
    msg: &DesktopMessage,
) -> Result<(), String>
where
    S: futures::Sink<Message, Error = tokio_tungstenite::tungstenite::Error> + Unpin,
{
    let json = serde_json::to_string(msg).map_err(|error| error.to_string())?;
    write
        .send(Message::Text(json.into()))
        .await
        .map_err(|error| error.to_string())
}

async fn connection_loop(inner: Arc<Inner>) {
    let mut attempt: u32 = 0;
    let mut last_error = String::new();
    let mut pending_delay: Option<Duration> = None;
    loop {
        if inner.shutdown.load(Ordering::SeqCst) {
            break;
        }
        if let Some(delay) = pending_delay.take() {
            attempt += 1;
            if let Some(max) = inner.config.backoff.max_attempts {
                if attempt > max {
                    let retries = attempt.saturating_sub(1);
                    set_phase(
                        &inner,
                        ConnectionPhase::Failed(format!(
                            "gave up after {retries} reconnect attempt(s): {last_error}"
                        )),
                    );
                    break;
                }
            }
            let delay = delay.min(inner.config.backoff.max);
            set_phase(
                &inner,
                ConnectionPhase::Reconnecting {
                    attempt,
                    delay_ms: delay.as_millis() as u64,
                    last_error: last_error.clone(),
                },
            );
            let sleep = tokio::time::sleep(delay);
            tokio::pin!(sleep);
            loop {
                if inner.shutdown.load(Ordering::SeqCst) {
                    break;
                }
                tokio::select! {
                    _ = &mut sleep => break,
                    _ = inner.shutdown_notify.notified() => {
                        if inner.shutdown.load(Ordering::SeqCst) { break; }
                    }
                }
            }
            if inner.shutdown.load(Ordering::SeqCst) {
                break;
            }
        } else {
            set_phase(&inner, ConnectionPhase::Connecting);
        }
        match connect_session(&inner).await {
            SessionOutcome::Shutdown => break,
            SessionOutcome::Fatal(error) => {
                last_error = error;
                fail_pending(&inner, &last_error);
                set_phase(&inner, ConnectionPhase::Failed(last_error.clone()));
                wait_for_shutdown(&inner).await;
                break;
            }
            SessionOutcome::Disconnected(error) => {
                last_error = error;
                fail_pending(&inner, &last_error);
                pending_delay = Some(inner.config.backoff.delay_for(attempt + 1));
            }
        }
    }
    fail_pending(&inner, "transport shut down");
    if inner.shutdown.load(Ordering::SeqCst) {
        set_phase(&inner, ConnectionPhase::Stopped);
    } else if !matches!(&*lock(&inner.phase), ConnectionPhase::Failed(_)) {
        set_phase(&inner, ConnectionPhase::Stopped);
    }
    finish_transport(&inner);
}

async fn wait_for_shutdown(inner: &Inner) {
    if inner.shutdown.load(Ordering::SeqCst) {
        return;
    }
    inner.shutdown_notify.notified().await;
}

async fn connect_session(inner: &Inner) -> SessionOutcome {
    let config = &inner.config;
    let request = match header_request(config) {
        Ok(request) => request,
        Err(error) => return SessionOutcome::Fatal(error.to_string()),
    };
    let stream = match tokio::time::timeout(
        config.connect_timeout,
        tokio_tungstenite::connect_async(request),
    )
    .await
    {
        Ok(Ok((stream, _))) => stream,
        Ok(Err(error)) => {
            let message = error.to_string();
            if message.contains("401") || message.contains("403") {
                return SessionOutcome::Fatal(format!("worker rejected the connection: {message}"));
            }
            return SessionOutcome::Disconnected(message);
        }
        Err(_) => {
            return SessionOutcome::Disconnected(format!(
                "connecting to {} timed out",
                config.url
            ))
        }
    };
    let (mut write, mut read) = stream.split();

    // --- Hello / capabilities handshake ---
    let mut worker_id_from_ack: Option<String> = None;
    if config.handshake {
        let hello = DesktopMessage::Hello {
            protocol_version: PROTOCOL_VERSION,
            client_id: config.client_id.clone(),
            token: config.token.clone(),
            capabilities: vec!["pty".into(), "files".into(), "media".into(), "ui_state".into()],
            origin: config.origin.clone(),
        };
        if let Err(error) = send_frame(&mut write, &hello).await {
            return SessionOutcome::Disconnected(error);
        }
        let deadline = Instant::now() + config.handshake_timeout;
        let info = loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return SessionOutcome::Fatal("worker did not answer Hello in time".to_string());
            }
            match next_ws_message(&mut read, remaining).await {
                Ok(Some(Message::Text(text))) => {
                    match serde_json::from_str::<WorkerMessage>(&text) {
                        Ok(WorkerMessage::HelloAck {
                            worker_id,
                            version,
                            protocol_version,
                            capabilities,
                        }) => {
                            if protocol_version > PROTOCOL_VERSION {
                                return SessionOutcome::Fatal(format!(
                                    "worker protocol {protocol_version} is newer than this client's {PROTOCOL_VERSION}"
                                ));
                            }
                            worker_id_from_ack = Some(worker_id.to_string());
                            break ConnectedInfo {
                                worker_id: worker_id.to_string(),
                                version,
                                protocol_version,
                                capabilities,
                            };
                        }
                        Ok(WorkerMessage::OperationError { code, message, .. })
                            if code == "auth_rejected" || code == "origin_rejected" =>
                        {
                            return SessionOutcome::Fatal(format!("{code}: {message}"));
                        }
                        Ok(_) => continue,
                        Err(error) => {
                            if goble_core::protocol::is_unknown_kind(&error) {
                                continue;
                            }
                            return SessionOutcome::Fatal(format!(
                                "invalid worker handshake frame: {error}"
                            ));
                        }
                    }
                }
                Ok(Some(Message::Close(_))) | Ok(None) => {
                    return SessionOutcome::Disconnected(
                        "worker closed the connection during handshake".to_string(),
                    )
                }
                Ok(Some(_)) => continue,
                Err(error) => return SessionOutcome::Disconnected(error),
            }
        };
        *lock(&inner.worker_info) = Some(info);
    }

    // --- pairing handshake ---
    if let Some(pairing) = config.pairing.clone() {
        let worker_id = pairing
            .worker_id
            .clone()
            .or_else(|| worker_id_from_ack.clone().map(WorkerId))
            .unwrap_or_else(|| WorkerId(config.client_id.clone()));
        let pair = DesktopMessage::PairRequest {
            worker_id,
            pairing_code_hash: pairing.pairing_code_hash.clone(),
            link_id: pairing.link_id.clone(),
        };
        if let Err(error) = send_frame(&mut write, &pair).await {
            return SessionOutcome::Disconnected(error);
        }
        let deadline = Instant::now() + config.handshake_timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return SessionOutcome::Fatal("worker did not confirm pairing in time".to_string());
            }
            match next_ws_message(&mut read, remaining).await {
                Ok(Some(Message::Text(text))) => {
                    match serde_json::from_str::<WorkerMessage>(&text) {
                        Ok(WorkerMessage::Paired) => break,
                        Ok(WorkerMessage::OperationError { code, message, .. }) => {
                            return SessionOutcome::Fatal(format!("pairing rejected ({code}): {message}"));
                        }
                        Ok(_) => continue,
                        Err(error) => {
                            if goble_core::protocol::is_unknown_kind(&error) {
                                continue;
                            }
                            return SessionOutcome::Fatal(format!(
                                "invalid worker pairing frame: {error}"
                            ));
                        }
                    }
                }
                Ok(Some(Message::Close(_))) | Ok(None) => {
                    return SessionOutcome::Disconnected(
                        "worker closed the connection during pairing".to_string(),
                    )
                }
                Ok(Some(_)) => continue,
                Err(error) => return SessionOutcome::Disconnected(error),
            }
        }
    }

    let phase = match lock(&inner.worker_info).clone() {
        Some(info) => ConnectionPhase::Connected {
            worker_id: info.worker_id,
            version: info.version,
            protocol_version: info.protocol_version,
            capabilities: info.capabilities,
        },
        None => ConnectionPhase::Connected {
            worker_id: "worker".to_string(),
            version: String::new(),
            protocol_version: PROTOCOL_VERSION,
            capabilities: Vec::new(),
        },
    };
    set_phase(inner, phase);

    // --- connected multiplex loop ---
    loop {
        let pop = inner.queue.pop_async(&inner.shutdown);
        tokio::select! {
            biased;
            _ = inner.shutdown_notify.notified() => {
                if inner.shutdown.load(Ordering::SeqCst) {
                    let _ = write.send(Message::Close(None)).await;
                    let _ = write.flush().await;
                    return SessionOutcome::Shutdown;
                }
            }
            cmd = pop => {
                match cmd {
                    None | Some(Command::Shutdown) => {
                        let _ = write.send(Message::Close(None)).await;
                        let _ = write.flush().await;
                        return SessionOutcome::Shutdown;
                    }
                    Some(Command::Send(msg)) => {
                        if let Err(error) = send_frame(&mut write, &msg).await {
                            return SessionOutcome::Disconnected(error);
                        }
                    }
                }
            }
            incoming = read.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        match serde_json::from_str::<WorkerMessage>(&text) {
                            Ok(msg) => dispatch_worker_message(inner, msg),
                            Err(error) => {
                                if !goble_core::protocol::is_unknown_kind(&error) {
                                    eprintln!("ignoring invalid worker frame: {error}");
                                }
                            }
                        }
                    }
                    Some(Ok(Message::Binary(_))) => {}
                    Some(Ok(Message::Ping(payload))) => {
                        let _ = write.send(Message::Pong(payload)).await;
                    }
                    Some(Ok(Message::Pong(_))) => {}
                    Some(Ok(Message::Close(_))) | Some(Ok(Message::Frame(_))) => {
                        return SessionOutcome::Disconnected("worker closed the connection".to_string());
                    }
                    Some(Err(error)) => {
                        return SessionOutcome::Disconnected(error.to_string());
                    }
                    None => {
                        return SessionOutcome::Disconnected("worker closed the connection".to_string());
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_delays_grow_and_clamp() {
        let backoff = BackoffConfig {
            initial: Duration::from_millis(100),
            max: Duration::from_millis(350),
            multiplier: 2.0,
            max_attempts: Some(5),
        };
        assert_eq!(backoff.delay_for(1), Duration::from_millis(100));
        assert_eq!(backoff.delay_for(2), Duration::from_millis(200));
        assert_eq!(backoff.delay_for(3), Duration::from_millis(350));
        assert_eq!(backoff.delay_for(30), Duration::from_millis(350));
    }

    #[test]
    fn request_url_appends_encoded_token() {
        let config = RemoteConfig::new("ws://127.0.0.1:8787/ws")
            .with_token(Some("a b&c".to_string()));
        assert_eq!(
            config.request_url(),
            "ws://127.0.0.1:8787/ws?token=a%20b%26c"
        );
        let config = RemoteConfig::new("ws://127.0.0.1:8787/ws?x=1")
            .with_token(Some("tok".to_string()));
        assert_eq!(config.request_url(), "ws://127.0.0.1:8787/ws?x=1&token=tok");
    }

    #[test]
    fn bounded_queue_rejects_backpressure_and_drains_in_order() {
        let queue = CommandQueue::new(2);
        queue
            .try_send(Command::Send(DesktopMessage::Ping))
            .unwrap();
        queue
            .try_send(Command::Send(DesktopMessage::Ping))
            .unwrap();
        assert_eq!(
            queue.try_send(Command::Send(DesktopMessage::Ping)),
            Err(RemoteError::Backpressure)
        );
        let mut taken = 0;
        let shutdown = AtomicBool::new(false);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        runtime.block_on(async {
            for _ in 0..2 {
                let cmd = queue.pop_async(&shutdown).await;
                assert!(matches!(cmd, Some(Command::Send(DesktopMessage::Ping))));
                taken += 1;
            }
        });
        assert_eq!(taken, 2);
        queue.close();
        let mut taken_after = 0;
        runtime.block_on(async {
            if queue.pop_async(&shutdown).await.is_none() {
                taken_after += 1;
            }
        });
        assert_eq!(taken_after, 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn reconnects_with_backoff_after_the_server_drops() {
        use tokio_tungstenite::accept_async;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            for connection in 0..2 {
                let (stream, _) = listener.accept().await.unwrap();
                let mut ws = accept_async(stream).await.unwrap();
                loop {
                    let Some(Ok(Message::Text(text))) = ws.next().await else {
                        break;
                    };
                    if let Ok(DesktopMessage::Hello { .. }) =
                        serde_json::from_str::<DesktopMessage>(&text)
                    {
                        let ack = WorkerMessage::HelloAck {
                            worker_id: WorkerId("worker-backoff".into()),
                            version: "test".into(),
                            protocol_version: PROTOCOL_VERSION,
                            capabilities: goble_core::protocol::worker_capabilities(),
                        };
                        let _ = ws
                            .send(Message::Text(serde_json::to_string(&ack).unwrap().into()))
                            .await;
                        break;
                    }
                }
                if connection == 0 {
                    let _ = ws.close(None).await;
                    continue;
                }
                // Keep the second connection open until the client drops it.
                while ws.next().await.is_some() {}
            }
        });
        let config = RemoteConfig::new(format!("ws://127.0.0.1:{port}/ws"))
            .with_backoff(BackoffConfig {
                initial: Duration::from_millis(40),
                max: Duration::from_millis(80),
                multiplier: 2.0,
                max_attempts: Some(3),
            });
        let client = RemoteClient::connect(config).unwrap();
        let first = client.wait_connected(Duration::from_secs(3)).unwrap();
        assert!(first.is_connected());
        // The server closes the first socket; the client reports a reconnect
        // phase with the first backoff delay (40ms), then reconnects.
        let mut saw_reconnecting = false;
        for _ in 0..100 {
            match client.phase() {
                ConnectionPhase::Reconnecting {
                    attempt,
                    delay_ms,
                    last_error,
                } => {
                    assert_eq!(attempt, 1);
                    assert_eq!(delay_ms, 40);
                    assert!(!last_error.is_empty());
                    saw_reconnecting = true;
                    break;
                }
                ConnectionPhase::Connected { .. } => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                _ => std::thread::sleep(Duration::from_millis(5)),
            }
        }
        assert!(
            saw_reconnecting || client.phase().is_connected(),
            "client should either show reconnecting or already be back: {:?}",
            client.phase()
        );
        let second = client.wait_connected(Duration::from_secs(3)).unwrap();
        assert!(second.is_connected());
        assert_eq!(
            client.connected_info().unwrap().worker_id,
            "worker-backoff"
        );
        client.shutdown_blocking(Duration::from_secs(2));
        server.abort();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn gives_up_after_max_backoff_attempts_with_an_honest_error() {
        // Reserve a port then drop the listener so connects are refused.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let config = RemoteConfig::new(format!("ws://127.0.0.1:{port}/ws"))
            .with_timeouts(Duration::from_millis(200), Duration::from_millis(200))
            .with_backoff(BackoffConfig {
                initial: Duration::from_millis(10),
                max: Duration::from_millis(20),
                multiplier: 2.0,
                max_attempts: Some(2),
            });
        let client = RemoteClient::connect(config).unwrap();
        let error = client.wait_connected(Duration::from_secs(5)).unwrap_err();
        let message = error.to_string();
        assert!(
            message.contains("gave up") && message.contains("reconnect"),
            "honest failure after bounded retries: {message}"
        );
        client.shutdown_blocking(Duration::from_millis(500));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_request_timeout_cancels_the_waiter_and_notifies_the_worker() {
        use tokio_tungstenite::accept_async;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (seen_tx, mut seen_rx) = tokio::sync::mpsc::channel::<DesktopMessage>(8);
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(stream).await.unwrap();
            while let Some(Ok(Message::Text(text))) = ws.next().await {
                if let Ok(msg) = serde_json::from_str::<DesktopMessage>(&text) {
                    let _ = seen_tx.send(msg).await;
                }
            }
        });
        let config = RemoteConfig::new(format!("ws://127.0.0.1:{port}/ws"))
            .with_handshake(false)
            .with_timeouts(Duration::from_secs(2), Duration::from_millis(120));
        let client = RemoteClient::connect_blocking(config).unwrap();
        let error = client
            .request(
                "slow-1",
                DesktopMessage::ReadFileRequest {
                    request_id: "slow-1".into(),
                    path: "missing".into(),
                    offset: None,
                    max_bytes: None,
                },
                Duration::from_millis(80),
            )
            .unwrap_err();
        assert_eq!(error, RemoteError::Timeout);
        // The cancellation frame reaches the worker after the timeout.
        let mut saw_cancel = false;
        for _ in 0..50 {
            if let Ok(Some(msg)) =
                tokio::time::timeout(Duration::from_millis(50), seen_rx.recv()).await
            {
                if matches!(msg, DesktopMessage::CancelRequest { request_id } if request_id == "slow-1")
                {
                    saw_cancel = true;
                    break;
                }
            }
        }
        assert!(saw_cancel, "timeout sends CancelRequest for the request id");
        client.shutdown_blocking(Duration::from_secs(1));
        server.abort();
    }
}
