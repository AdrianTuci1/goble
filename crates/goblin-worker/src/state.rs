use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use goble_daemon::{DaemonPort, DaemonState};
use goble_daemon_client::{BroadcastSink, DaemonClient, InProcessClient};
use goble_daemon_protocol::DaemonEvent;
use goble_harness_runtime::HarnessRegistry;
use parking_lot::Mutex;
use tokio::sync::{broadcast, watch};

use crate::dsh_runner::DshRuns;
use crate::file_vault::FileVault;
use crate::leader::LeaderState;
use crate::pty::PtyManager;
use crate::scheduler::Scheduler;
use goble_core::agent::{AgentId, AgentSpec, McpServer};
use goble_core::cluster_key::ClusterKey;
use goble_core::execution::ExecutionTrace;
use goble_core::identity::Identity;
use goble_core::mcp_manager::McpManager;
use goble_core::protocol::WorkerMessage;
use goble_core::provision::WorkerBundle;
use goble_core::secret::Secret;
use goble_core::snapshot::SnapshotProvider;
use goble_core::store::Store;
use goble_core::worker::WorkerId;

/// Store setting holding the telemetry link id from the last pairing.
const LINK_ID_SETTING: &str = "telemetry_link_id";

/// Shared application state for the Goblin worker.
pub struct AppState {
    pub worker_id: WorkerId,
    pub pairing_hash: Mutex<Option<String>>,
    /// Session token issued by `/pair` and required on `/ws` once issued. A
    /// freshly started worker that has never been paired through `/pair` still
    /// accepts the legacy WebSocket `PairRequest` flow unless
    /// `GOBLIN_REQUIRE_AUTH=1` is set (the SSH start script sets it, so a
    /// server launched for a remote window rejects unauthenticated `/ws` from
    /// the moment it starts), so the token is an additive hardening of the
    /// tunnel trust boundary, not a replacement for pairing.
    auth_token: Mutex<Option<String>>,
    /// When true, `/ws` requires the `/pair` token even before a token has been
    /// issued (production SSH-launched servers never expose unauthenticated WS).
    require_auth: bool,
    /// The pseudonymous link id the pairing desktop shared. Persisted in the
    /// worker's store, so a restart keeps it. This is the adoption seam for a
    /// worker that runs telemetry: it starts `goble_telemetry` with
    /// `role = worker` and calls `Telemetry::link_with` with this value.
    link_id: Mutex<Option<String>>,
    pub worker_bundle: Mutex<Option<WorkerBundle>>,
    pub desktop_identity: Mutex<Option<Identity>>,
    pub agents: Mutex<std::collections::HashMap<AgentId, AgentSpec>>,
    pub mcp_servers: Mutex<std::collections::HashMap<String, McpServer>>,
    pub secrets: Mutex<std::collections::HashMap<String, Secret>>,
    pub file_vault: Mutex<FileVault>,
    pub traces: Mutex<std::collections::HashMap<String, ExecutionTrace>>,
    /// The conversation each trace belongs to, for the traces that have one.
    /// A run that pauses on a question is answered by trace id alone, and the
    /// continuation has to land back in the conversation it came from.
    pub threads_by_trace: Mutex<std::collections::HashMap<String, String>>,
    pub event_tx: broadcast::Sender<WorkerMessage>,
    /// The child shells behind the WebSocket's `OpenPty` panes.
    pub pty: Arc<PtyManager>,
    pub scheduler: Mutex<Option<Arc<Scheduler>>>,
    pub config: Mutex<WorkerConfig>,
    pub store: Mutex<Option<Store>>,
    pub store_path: Mutex<Option<PathBuf>>,
    pub cluster_key: Mutex<Option<ClusterKey>>,
    pub snapshot_provider: Mutex<Option<Arc<dyn SnapshotProvider>>>,
    pub cluster_mode: Mutex<bool>,
    pub leader_state: Mutex<Option<LeaderState>>,
    /// The embedded daemon (composition root) that agent runs are routed through.
    /// Lazily built on first use so `config.workspace_root` is known.
    pub daemon_state: Mutex<Option<Arc<DaemonState>>>,
    /// GUI/worker-side facade for the daemon, used to drive `run`/`resume`.
    pub daemon_client: Mutex<Option<Arc<dyn DaemonClient>>>,
    /// Guards the single daemon-event -> `WorkerMessage` translator task so it
    /// is spawned exactly once per `AppState`.
    daemon_translator_spawned: std::sync::Arc<AtomicBool>,
    /// The live remote-DSH runs, keyed by trace id, so a `cancel_run` frame
    /// can stop the harness process group behind a turn. Empty (and unused)
    /// on a worker that runs the native harness.
    pub dsh_runs: Arc<DshRuns>,
    /// Shared MCP manager for agent runs, so clients are reused across runs
    /// and can be stopped together on shutdown.
    mcp_manager: McpManager,
    /// Latched shutdown broadcast: SIGTERM/SIGINT flips it so the accept loop,
    /// scheduler, gateway and open connections stop starting new work and the
    /// cleanup path cancels/kills everything still running.
    shutdown_tx: watch::Sender<bool>,
}

#[derive(Debug, Clone)]
pub struct WorkerConfig {
    pub workspace_root: std::path::PathBuf,
    pub llm_provider: Option<String>,
    pub llm_model: Option<String>,
    pub llm_base_url: Option<String>,
}

impl Default for WorkerConfig {
    fn default() -> Self {
        Self {
            workspace_root: std::path::PathBuf::from("/var/goblin/workspaces"),
            llm_provider: std::env::var("LLM_PROVIDER").ok(),
            llm_model: std::env::var("LLM_MODEL").ok(),
            llm_base_url: std::env::var("LLM_BASE_URL").ok(),
        }
    }
}

impl AppState {
    pub fn new(worker_id: WorkerId) -> Arc<Self> {
        let (event_tx, _rx) = broadcast::channel(1024);
        let (shutdown_tx, _shutdown_rx) = watch::channel(false);
        let pty = PtyManager::new(event_tx.clone());
        Arc::new(Self {
            worker_id,
            pairing_hash: Mutex::new(None),
            auth_token: Mutex::new(None),
            require_auth: std::env::var("GOBLIN_REQUIRE_AUTH")
                .map(|value| {
                    matches!(
                        value.trim().to_ascii_lowercase().as_str(),
                        "1" | "true" | "yes" | "on"
                    )
                })
                .unwrap_or(false),
            link_id: Mutex::new(None),
            worker_bundle: Mutex::new(None),
            desktop_identity: Mutex::new(None),
            agents: Mutex::new(std::collections::HashMap::new()),
            mcp_servers: Mutex::new(std::collections::HashMap::new()),
            secrets: Mutex::new(std::collections::HashMap::new()),
            file_vault: Mutex::new(FileVault::new(PathBuf::from("/var/goblin/vault.json"))),
            traces: Mutex::new(std::collections::HashMap::new()),
            threads_by_trace: Mutex::new(std::collections::HashMap::new()),
            event_tx,
            pty,
            scheduler: Mutex::new(None),
            config: Mutex::new(WorkerConfig::default()),
            store: Mutex::new(None),
            store_path: Mutex::new(None),
            cluster_key: Mutex::new(None),
            snapshot_provider: Mutex::new(None),
            cluster_mode: Mutex::new(false),
            leader_state: Mutex::new(None),
            daemon_state: Mutex::new(None),
            daemon_client: Mutex::new(None),
            daemon_translator_spawned: Arc::new(AtomicBool::new(false)),
            dsh_runs: DshRuns::new(),
            mcp_manager: McpManager::new(),
            shutdown_tx,
        })
    }

    pub fn set_cluster_mode(&self, cluster_mode: bool) {
        *self.cluster_mode.lock() = cluster_mode;
    }

    /// The shared MCP manager agent runs use; clone it to share its clients.
    pub fn mcp_manager(&self) -> McpManager {
        self.mcp_manager.clone()
    }

    /// Stop and reap every live MCP stdio child. Called by
    /// [`Self::graceful_shutdown`] before the worker exits.
    pub fn shutdown(&self) {
        self.mcp_manager.shutdown();
    }

    /// Request shutdown of background loops and open connections. Idempotent;
    /// wakes [`Self::wait_for_shutdown`] waiters and every loop that holds a
    /// [`Self::shutdown_receiver`].
    pub fn request_shutdown(&self) {
        self.shutdown_tx.send_replace(true);
    }

    /// Whether shutdown has been requested.
    pub fn shutdown_requested(&self) -> bool {
        *self.shutdown_tx.borrow()
    }

    /// A receiver for the shutdown latch. The current value is delivered first,
    /// so a loop that starts after the request sees it immediately.
    pub fn shutdown_receiver(&self) -> watch::Receiver<bool> {
        self.shutdown_tx.subscribe()
    }

    /// Wait until shutdown has been requested.
    pub async fn wait_for_shutdown(&self) {
        let mut rx = self.shutdown_tx.subscribe();
        loop {
            if *rx.borrow_and_update() {
                return;
            }
            if rx.changed().await.is_err() {
                return;
            }
        }
    }

    /// Ask every live run to stop: embedded native harness sessions through the
    /// daemon's cancel bit, and remote DSH runs through their process-group
    /// stop channels. Returns how many live runs were signalled.
    pub fn cancel_active_runs(&self) -> usize {
        let daemon = self.daemon_state.lock().clone();
        let daemon_cancelled = if let Some(daemon) = daemon {
            let sessions = daemon.snapshot();
            let count = sessions.len();
            for session in sessions {
                let _ = daemon.cancel(&session.session_id);
            }
            count
        } else {
            0
        };
        daemon_cancelled + self.dsh_runs.cancel_all()
    }

    /// Wait (bounded) until cancelled daemon/DSH/scheduler runs have settled.
    pub async fn wait_for_active_runs_idle(&self, timeout: std::time::Duration) -> bool {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let daemon_live = self
                .daemon_state
                .lock()
                .as_ref()
                .map(|daemon| daemon.snapshot().len())
                .unwrap_or(0);
            let dsh_live = self.dsh_runs.active_count();
            let scheduler_live = self
                .scheduler()
                .map(|scheduler| scheduler.active_run_count())
                .unwrap_or(0);
            if daemon_live == 0 && dsh_live == 0 && scheduler_live == 0 {
                return true;
            }
            let now = tokio::time::Instant::now();
            if now >= deadline {
                return false;
            }
            let remaining = (deadline - now).min(std::time::Duration::from_millis(10));
            tokio::time::sleep(remaining).await;
        }
    }

    /// The worker's signal-driven graceful shutdown sequence:
    ///
    /// 1. latch shutdown so the accept loop, scheduler, gateway and connections
    ///    stop producing work;
    /// 2. close every PTY pane (killing the pty session/process tree) and wait
    ///    bounded for the child processes to be reaped;
    /// 3. cancel scheduler/native-harness runs and remote DSH process groups,
    ///    then wait bounded for them to settle;
    /// 4. stop and reap MCP/CUA child processes (`AppState::shutdown`).
    ///
    /// Every wait is bounded so a wedged child cannot keep the worker alive
    /// forever; whatever remains is torn down when the process exits.
    pub async fn graceful_shutdown(&self, grace: std::time::Duration) {
        self.request_shutdown();
        let deadline = tokio::time::Instant::now() + grace;

        // Kill the PTY session trees first so interactive shells do not keep
        // running while runs are being cancelled, and reap the direct children
        // before spending the rest of the grace period on runs.
        for event in self.pty.close_all_now() {
            if let WorkerMessage::PtyError { message, .. } = event {
                tracing::warn!("PTY shutdown error: {message}");
            }
        }
        let pty_grace = deadline
            .saturating_duration_since(tokio::time::Instant::now())
            .min(std::time::Duration::from_secs(2));
        if !self.pty.wait_reaped_async(pty_grace).await {
            tracing::warn!("timed out waiting for PTY children to be reaped");
        }

        let mut cancelled_total = 0;
        loop {
            let cancelled = self.cancel_active_runs();
            if cancelled > cancelled_total {
                cancelled_total = cancelled;
            }
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                break;
            }
            if self
                .wait_for_active_runs_idle(remaining.min(std::time::Duration::from_millis(50)))
                .await
            {
                break;
            }
        }
        if cancelled_total > 0 {
            tracing::info!(runs = cancelled_total, "cancelling active worker runs");
        }

        if !self
            .wait_for_active_runs_idle(std::time::Duration::from_millis(0))
            .await
        {
            tracing::warn!("timed out waiting for active runs to settle");
        }

        // Stop MCP/CUA children last: runs may still have been using them while
        // cancellation propagated.
        self.shutdown();
    }

    pub fn cluster_mode(&self) -> bool {
        *self.cluster_mode.lock()
    }

    pub fn set_leader_state(&self, leader_state: LeaderState) {
        *self.leader_state.lock() = Some(leader_state);
    }

    pub fn leader_state(&self) -> Option<LeaderState> {
        self.leader_state.lock().clone()
    }

    pub fn is_scheduler_leader(&self) -> bool {
        self.leader_state().map(|l| l.is_leader()).unwrap_or(true)
    }

    pub fn set_scheduler(&self, scheduler: Arc<Scheduler>) {
        *self.scheduler.lock() = Some(scheduler);
    }

    pub fn scheduler(&self) -> Option<Arc<Scheduler>> {
        self.scheduler.lock().clone()
    }

    /// Issue and store a fresh session token for the `/pair` answer.
    pub fn issue_auth_token(&self) -> String {
        let token = format!("gbl_{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
        *self.auth_token.lock() = Some(token.clone());
        token
    }

    /// The current session token, if `/pair` has issued one.
    pub fn auth_token(&self) -> Option<String> {
        self.auth_token.lock().clone()
    }

    /// Whether `candidate` authenticates a `/ws` connection. When no token has
    /// been issued yet the legacy pairing handshake authenticates the client;
    /// once `/pair` has issued one, a matching token is required.
    pub fn accepts_auth_token(&self, candidate: Option<&str>) -> bool {
        match self.auth_token.lock().as_deref() {
            None => !self.require_auth,
            Some(expected) => candidate.is_some_and(|value| value == expected),
        }
    }

    /// Whether `origin` is allowed to open a browser WebSocket to this worker.
    ///
    /// No origin (native SSH-window client, gateway tunnel, tests) is allowed:
    /// browsers always send `Origin`, and a browser page from another site must
    /// not be able to reach a localhost worker port. Localhost/loopback origins
    /// and any explicitly configured `GOBLIN_ALLOWED_ORIGINS` are permitted.
    pub fn origin_allowed(origin: Option<&str>) -> bool {
        let Some(origin) = origin.map(str::trim).filter(|value| !value.is_empty()) else {
            return true;
        };
        if let Ok(list) = std::env::var("GOBLIN_ALLOWED_ORIGINS") {
            if list.split(',').map(str::trim).any(|allowed| allowed == origin) {
                return true;
            }
        }
        let rest = origin
            .strip_prefix("http://")
            .or_else(|| origin.strip_prefix("https://"))
            .or_else(|| origin.strip_prefix("ws://"))
            .or_else(|| origin.strip_prefix("wss://"));
        let Some(authority) = rest else {
            return false;
        };
        let host = if let Some(bracketed) = authority.strip_prefix('[') {
            bracketed.split(']').next().unwrap_or("")
        } else {
            authority
                .split('/')
                .next()
                .unwrap_or("")
                .rsplit_once(':')
                .map(|(host, _)| host)
                .unwrap_or_else(|| authority.split('/').next().unwrap_or(""))
        };
        matches!(host, "localhost" | "127.0.0.1" | "::1")
    }

    pub fn set_pairing_hash(&self, hash: String) {
        *self.pairing_hash.lock() = Some(hash);
    }

    /// Remember the telemetry link id a pairing desktop shared.
    ///
    /// The worker does not report telemetry yet, so this value is kept rather
    /// than used: it is what a future worker-side telemetry start adopts, and
    /// persisting it means the adoption does not wait for another pairing.
    /// Empty values are ignored.
    pub fn adopt_link_id(&self, link_id: &str) {
        let link_id = link_id.trim();
        if link_id.is_empty() {
            return;
        }
        *self.link_id.lock() = Some(link_id.to_owned());
        if let Ok(store) = self.store() {
            if let Err(error) = store.set_setting(LINK_ID_SETTING, link_id) {
                tracing::warn!("could not persist the telemetry link id: {error}");
            }
        }
    }

    /// The link id this worker was paired with, if any. Reads the persisted
    /// value on first use, so a restart answers the same.
    pub fn link_id(&self) -> Option<String> {
        if let Some(link_id) = self.link_id.lock().clone() {
            return Some(link_id);
        }
        let stored = self
            .store()
            .ok()
            .and_then(|store| store.get_setting(LINK_ID_SETTING).ok().flatten())?;
        *self.link_id.lock() = Some(stored.clone());
        Some(stored)
    }

    pub fn set_worker_bundle(&self, bundle: WorkerBundle) {
        *self.worker_bundle.lock() = Some(bundle);
    }

    pub fn worker_bundle(&self) -> Option<WorkerBundle> {
        self.worker_bundle.lock().clone()
    }

    pub fn set_desktop_identity(&self, identity: Identity) {
        *self.desktop_identity.lock() = Some(identity);
    }

    pub fn requires_pairing_hash(&self) -> bool {
        self.worker_bundle.lock().is_none()
    }

    pub fn is_paired(&self, hash: &str) -> bool {
        if self.worker_bundle.lock().is_some() {
            return true;
        }
        self.pairing_hash.lock().as_ref() == Some(&hash.to_string())
    }

    pub fn is_mtls_active(&self) -> bool {
        self.worker_bundle.lock().is_some()
    }

    pub fn store_agent(&self, spec: AgentSpec) {
        self.agents.lock().insert(spec.id.clone(), spec);
    }

    pub fn store_mcp(&self, server: McpServer) {
        self.mcp_servers.lock().insert(server.id.clone(), server);
    }

    pub fn store_secret(&self, secret: Secret) {
        self.secrets.lock().insert(secret.id.clone(), secret);
    }

    /// Whether this workspace already holds a secret under `name`: in the file
    /// vault (what `goble secret set` writes and what survives a restart) or in
    /// the in-memory map the provider factory resolves from.
    ///
    /// A pushed secret is a seed for a vault that lacks the name, never a
    /// rewrite of one that has it: the vault is authoritative for this
    /// workspace, so a client whose local key differs does not silently change
    /// what the remote workspace authenticates with.
    pub fn holds_secret(&self, name: &str) -> bool {
        let in_memory = self.secrets.lock().values().any(|s| s.name == name);
        in_memory || self.file_vault.lock().keys().iter().any(|k| k == name)
    }

    pub fn set_vault_path(&self, path: std::path::PathBuf) {
        let mut vault = self.file_vault.lock();
        vault.set_path(path);
    }

    pub fn load_vault(&self, passphrase: &[u8]) -> anyhow::Result<()> {
        self.file_vault.lock().load(passphrase)
    }

    pub fn save_vault(&self, passphrase: &[u8]) -> anyhow::Result<()> {
        self.file_vault.lock().save(passphrase)
    }

    pub fn set_store_path(&self, path: std::path::PathBuf) -> anyhow::Result<()> {
        *self.store_path.lock() = Some(path);
        Ok(())
    }

    pub fn store_path(&self) -> Option<PathBuf> {
        self.store_path.lock().clone()
    }

    pub fn store(&self) -> anyhow::Result<Store> {
        let mut store = self.store.lock();
        if store.is_none() {
            if let Some(path) = self.store_path() {
                *store = Some(Store::open(path)?);
            }
        }
        store
            .clone()
            .ok_or_else(|| anyhow::anyhow!("worker store not initialized"))
    }

    pub fn set_cluster_key(&self, key: ClusterKey) {
        *self.cluster_key.lock() = Some(key);
    }

    pub fn set_snapshot_provider(&self, provider: Arc<dyn SnapshotProvider>) {
        *self.snapshot_provider.lock() = Some(provider);
    }

    pub fn snapshot_provider(&self) -> Option<Arc<dyn SnapshotProvider>> {
        self.snapshot_provider.lock().clone()
    }

    pub fn cluster_key(&self) -> Option<ClusterKey> {
        self.cluster_key.lock().clone()
    }

    pub fn store_trace(&self, trace: ExecutionTrace) {
        self.traces.lock().insert(trace.id.clone(), trace);
    }

    #[allow(dead_code)]
    pub fn get_trace(&self, id: &str) -> Option<ExecutionTrace> {
        self.traces.lock().get(id).cloned()
    }

    pub fn update_trace<F>(&self, id: &str, f: F)
    where
        F: FnOnce(&mut ExecutionTrace),
    {
        let mut traces = self.traces.lock();
        if let Some(trace) = traces.get_mut(id) {
            f(trace);
        }
    }

    pub fn emit(&self, msg: WorkerMessage) {
        let _ = self.event_tx.send(msg);
    }

    /// The GUI/worker-side daemon facade. Builds the embedded daemon on first
    /// use and returns the client used to drive run/resume/cancel.
    pub fn daemon(self: &Arc<Self>) -> Arc<dyn DaemonClient> {
        self.ensure_daemon();
        self.spawn_daemon_translator();
        self.daemon_client
            .lock()
            .clone()
            .expect("daemon client initialized with daemon_state")
    }

    /// The [`DaemonState`] the composition root seeds with harnesses.
    pub fn daemon_state(self: &Arc<Self>) -> Arc<DaemonState> {
        self.ensure_daemon()
    }

    /// Lazily build the embedded daemon: a [`DaemonState`] over the worker's
    /// store address, a [`BroadcastSink`] fanning events to a broadcast channel,
    /// and an [`InProcessClient`] offering the same [`DaemonClient`] surface the
    /// GUI uses. `config.workspace_root` is read at build time so each session's
    /// harness run gets a per-session agent workspace under `<root>/harness/`.
    fn ensure_daemon(self: &Arc<Self>) -> Arc<DaemonState> {
        let mut daemon_state = self.daemon_state.lock();
        if let Some(daemon) = daemon_state.as_ref() {
            return Arc::clone(daemon);
        }
        let (tx, _) = broadcast::channel(256);
        let sink: Arc<dyn goble_daemon::DaemonEventSink> = Arc::new(BroadcastSink::new(tx.clone()));
        let workspace_root = self.config.lock().workspace_root.clone();
        let daemon =
            DaemonState::new(HarnessRegistry::new(), sink).with_workspace_root(workspace_root);
        let client: Arc<dyn DaemonClient> = Arc::new(InProcessClient::new(daemon.clone(), tx));
        *daemon_state = Some(daemon.clone());
        *self.daemon_client.lock() = Some(client);
        daemon
    }

    /// Spawn the single daemon-event -> [`WorkerMessage`] translator task, once.
    ///
    /// Subscribes to the daemon's broadcast (via the client) and forwards each
    /// streamed event as a [`WorkerMessage`] on the worker's own event channel,
    /// so the WebSocket / desktop observer sees the same live events the daemon
    /// emits. Relay/lifecycle frames (`Done`, `TraceStarted`, `TraceFinished`)
    /// are dropped: they do not map to worker messages and the runner emits its
    /// own `AgentStarted`/`AgentFinished`.
    fn spawn_daemon_translator(self: &Arc<Self>) {
        if self.daemon_translator_spawned.swap(true, Ordering::SeqCst) {
            return;
        }
        let client = self
            .daemon_client
            .lock()
            .clone()
            .expect("daemon client initialized with daemon_state");
        let mut rx = client.subscribe();
        let this = Arc::clone(self);
        if tokio::runtime::Handle::try_current().is_ok() {
            tokio::spawn(async move {
                while let Ok(event) = rx.recv().await {
                    if let Some(msg) = map_daemon_event(event) {
                        this.emit(msg);
                    }
                }
            });
        } else {
            // No tokio runtime is current; daemon runs always happen inside a
            // runtime, so defer the spawn until the next access and reset the
            // flag so it is retried.
            self.daemon_translator_spawned
                .store(false, Ordering::SeqCst);
        }
    }
}

/// Map one daemon [`DaemonEvent`] into the `WorkerMessage` shape the worker's
/// event channel carries. The relay/lifecycle frames (`Done`, `TraceStarted`,
/// `TraceFinished`) do not correspond to worker messages — the runner emits its
/// own `AgentStarted`/`AgentFinished` — so they are dropped.
pub(crate) fn map_daemon_event(event: DaemonEvent) -> Option<WorkerMessage> {
    use goble_daemon_protocol::DaemonEvent as DE;
    match event {
        DE::AssistantDelta { session_id, delta } => Some(WorkerMessage::AssistantDelta {
            trace_id: session_id.0,
            delta,
        }),
        DE::ToolCallStarted {
            session_id,
            id,
            name,
            arguments,
            auto_approved_sensitive,
        } => Some(WorkerMessage::ToolCallStarted {
            trace_id: session_id.0,
            id,
            name,
            arguments,
            auto_approved_sensitive,
        }),
        DE::ToolCallFinished {
            session_id,
            id,
            result,
        } => Some(WorkerMessage::ToolCallFinished {
            trace_id: session_id.0,
            id,
            result,
        }),
        DE::ToolCallError {
            session_id,
            id,
            message,
        } => Some(WorkerMessage::ToolCallError {
            trace_id: session_id.0,
            id,
            message,
        }),
        DE::AskUser {
            session_id,
            question,
            quick_replies,
        } => Some(WorkerMessage::AskUser {
            trace_id: session_id.0,
            question,
            quick_replies,
        }),
        // A command proposal is the harness suspending before it runs
        // something. The client decides it with `AnswerCommand`; without this
        // frame a phone turn would wait on a run that is waiting on it.
        DE::CommandProposed {
            session_id,
            id,
            candidates,
            cwd,
        } => Some(WorkerMessage::CommandProposed {
            trace_id: session_id.0,
            id,
            candidates,
            cwd,
        }),
        DE::MissionUpdated {
            session_id,
            mission_id,
            status,
        } => Some(WorkerMessage::MissionUpdated {
            trace_id: session_id.0,
            mission_id,
            status,
        }),
        DE::Error { session_id, message } => Some(WorkerMessage::AgentLog {
            trace_id: session_id.0,
            step_id: "harness".to_string(),
            level: goble_core::execution::LogLevel::Error,
            message,
        }),
        DE::Done { .. }
        | DE::TraceStarted { .. }
        | DE::TraceFinished { .. }
        | DE::ReasoningStarted { .. }
        | DE::ReasoningDelta { .. }
        | DE::ReasoningDone { .. }
        | DE::SubAgentSpawned { .. }
        | DE::SubAgentProgress { .. }
        | DE::SubAgentFinished { .. }
        // The worker's channel has no usage frame; the daemon's own accounting
        // still carries the call, this side just does not forward it. A context
        // compaction is reported the same way the other harness-only notes are:
        // the desktop subscribes to the daemon's own stream, so nothing here
        // needs to repeat it.
        | DE::TokenUsage { .. }
        | DE::ContextCompaction { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_state_pairing() {
        let state = AppState::new(WorkerId::generate());
        assert!(!state.is_paired("abc"));
        state.set_pairing_hash("abc".to_string());
        assert!(state.is_paired("abc"));
    }

    #[test]
    fn a_link_id_from_pairing_is_remembered_and_cannot_be_blank() {
        let state = AppState::new(WorkerId::generate());
        // No store on this state, so nothing is persisted; the in-memory value
        // is what a worker without telemetry keeps.
        assert_eq!(state.link_id(), None);

        state.adopt_link_id("link-from-desktop");
        assert_eq!(state.link_id().as_deref(), Some("link-from-desktop"));

        state.adopt_link_id("   ");
        assert_eq!(state.link_id().as_deref(), Some("link-from-desktop"));
    }

    #[test]
    fn test_state_agent_storage() {
        let state = AppState::new(WorkerId::generate());
        let spec = AgentSpec::new("demo", "do nothing");
        let id = spec.id.clone();
        state.store_agent(spec.clone());
        let stored = state.agents.lock().get(&id).cloned();
        assert_eq!(stored, Some(spec));
    }

    #[test]
    fn test_map_daemon_event_assistant_delta() {
        let ev = DaemonEvent::AssistantDelta {
            session_id: goble_harness_types::SessionId::new("trace-1"),
            delta: "hello".to_string(),
        };
        let msg = map_daemon_event(ev).unwrap();
        assert!(matches!(
            msg,
            WorkerMessage::AssistantDelta { trace_id, delta } if trace_id == "trace-1" && delta == "hello"
        ));
    }

    #[test]
    fn test_map_daemon_event_drops_lifecycle_frames() {
        let sid = goble_harness_types::SessionId::new("trace-1");
        assert!(map_daemon_event(DaemonEvent::Done {
            session_id: sid.clone()
        })
        .is_none());
        assert!(map_daemon_event(DaemonEvent::TraceStarted {
            session_id: sid.clone(),
            trace_id: "t".to_string(),
            project_id: goble_harness_types::ProjectId::new("p"),
            medium_id: goble_harness_types::MediumId::new("m"),
        })
        .is_none());
        assert!(map_daemon_event(DaemonEvent::TraceFinished {
            session_id: sid,
            trace_id: "t".to_string(),
            status: "success".to_string(),
            project_id: goble_harness_types::ProjectId::new("p"),
            medium_id: goble_harness_types::MediumId::new("m"),
        })
        .is_none());
    }

    #[test]
    fn test_daemon_composition_builds_without_runtime() {
        let state = AppState::new(WorkerId::generate());
        let daemon_state = state.daemon_state();
        let _client = state.daemon();
        // Both accessors expose the same daemon instance.
        assert!(Arc::ptr_eq(&daemon_state, &state.daemon_state()));
    }

    #[tokio::test]
    async fn shutdown_latch_wakes_waiters_and_is_idempotent() {
        let state = AppState::new(WorkerId::generate());
        assert!(!state.shutdown_requested());
        let waiter_state = Arc::clone(&state);
        let waiter = tokio::spawn(async move {
            waiter_state.wait_for_shutdown().await;
        });
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        state.request_shutdown();
        state.request_shutdown();
        assert!(state.shutdown_requested());
        tokio::time::timeout(std::time::Duration::from_secs(1), waiter)
            .await
            .expect("wait_for_shutdown wakes on the latch")
            .expect("waiter task");
    }

    #[tokio::test]
    async fn graceful_shutdown_cancels_live_harness_sessions() {
        use goble_harness_protocol::HarnessServerEvent;
        use goble_harness_runtime::{HarnessRun, HarnessRuntime};
        use goble_harness_types::{HarnessCapabilities, HarnessId, HarnessTurn, SessionId};
        use tokio::sync::Notify;

        struct BlockingHarness {
            id: HarnessId,
            cancel_notify: Arc<Notify>,
            cancelled: Arc<AtomicBool>,
        }

        impl HarnessRuntime for BlockingHarness {
            fn id(&self) -> HarnessId {
                self.id.clone()
            }

            fn capabilities(&self) -> HarnessCapabilities {
                HarnessCapabilities::internal()
            }

            fn run(&self, turn: HarnessTurn, _cancel: Arc<AtomicBool>) -> HarnessRun {
                let session_id = turn.session_id;
                let notify = Arc::clone(&self.cancel_notify);
                let events = futures::stream::unfold(0u8, move |state| {
                    let session_id = session_id.clone();
                    let notify = Arc::clone(&notify);
                    async move {
                        match state {
                            0 => {
                                notify.notified().await;
                                Some((
                                    HarnessServerEvent::Error {
                                        session_id,
                                        message: "cancelled".to_string(),
                                    },
                                    1,
                                ))
                            }
                            _ => None,
                        }
                    }
                });
                HarnessRun {
                    events: Box::pin(events),
                }
            }

            fn cancel(&self) {
                self.cancelled.store(true, Ordering::SeqCst);
                self.cancel_notify.notify_one();
            }
        }

        let state = AppState::new(WorkerId::generate());
        let tmp = tempfile::tempdir().unwrap();
        state.config.lock().workspace_root = tmp.path().join("workspaces");
        let cancelled = Arc::new(AtomicBool::new(false));
        let harness = Arc::new(BlockingHarness {
            id: HarnessId::new("blocking"),
            cancel_notify: Arc::new(Notify::new()),
            cancelled: Arc::clone(&cancelled),
        });
        let daemon = state.daemon_state();
        daemon.register(harness);
        daemon
            .run(HarnessTurn::new(
                HarnessId::new("blocking"),
                SessionId::new("live-session"),
                "wait",
            ))
            .unwrap();
        assert_eq!(daemon.snapshot().len(), 1, "the session is live");

        tokio::time::timeout(
            std::time::Duration::from_secs(2),
            state.graceful_shutdown(std::time::Duration::from_secs(2)),
        )
        .await
        .expect("graceful shutdown is bounded");
        assert!(
            cancelled.load(Ordering::SeqCst),
            "harness.cancel was called"
        );
        assert_eq!(daemon.snapshot().len(), 0, "the live session settled");
    }
}
