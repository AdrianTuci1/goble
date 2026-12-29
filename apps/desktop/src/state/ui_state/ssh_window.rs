//! The remote SSH window's own session state.
//!
//! An SSH workspace is not a local pane: opening it starts a Goble window of
//! its own (`main.rs --ssh-window ...`) whose connection has a lifecycle. This
//! module owns that lifecycle on the window's `UiState`: the host, the live
//! [`SshConnectionState`], the prepared remote harness handle, and the actions
//! the sidebar selector sends (switch to This Computer, stop the server).
//!
//! The local window never enters this state: requesting an SSH workspace only
//! records a launch request and hands it to the installed launcher, leaving
//! the local window's panes, active space and This Computer environment alone.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use goble_core::hosts::HostEntry;

use super::*;
use crate::remote_backend::RemoteBackend;
use crate::ssh_remote::{
    RemoteTransportConnector, SshConnectionState, SshRemoteReady, SshRemoteSession,
    TunnelRemoteConnector, HARNESS_BINARY, REMOTE_DIR,
};
use goble_daemon_client::ConnectionPhase;

/// How often the main-window SSH overlay polls the remote window's status
/// file while a connection is in progress.
const SSH_STATUS_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(150);

fn synthetic_stop_ready() -> SshRemoteReady {
    SshRemoteReady {
        install_dir: REMOTE_DIR.to_string(),
        harness: HARNESS_BINARY.to_string(),
        pid_file: "$HOME/.goble/remote/goble-server.pid".to_string(),
        runtime_source: String::new(),
        runtime_reason: String::new(),
        tunnel_local_addr: None,
    }
}

/// One connection attempt's shared state. Every retry creates a fresh token
/// and generation, so an old worker can never publish over the new attempt and
/// still cleans up any remote server it managed to start.
struct Attempt {
    generation: u64,
    token: Arc<AtomicBool>,
    host: HostEntry,
    remote: Arc<dyn SshRemoteSession>,
    state: Arc<Mutex<SshConnectionState>>,
    ready: Arc<Mutex<Option<SshRemoteReady>>>,
    status_file: Option<std::path::PathBuf>,
    generation_counter: Arc<AtomicU64>,
    server_may_be_running: Arc<AtomicBool>,
    transport: Option<Arc<dyn RemoteTransportConnector>>,
    backend: Arc<Mutex<Option<Arc<RemoteBackend>>>>,
    monitor_stop: Arc<AtomicBool>,
    monitor: Arc<Mutex<Option<JoinHandle<()>>>>,
}

impl Attempt {
    fn is_current(&self) -> bool {
        !self.token.load(Ordering::SeqCst)
            && self.generation_counter.load(Ordering::SeqCst) == self.generation
    }

    fn inactive(&self) -> bool {
        !self.is_current()
    }

    fn report(&self, next: &SshConnectionState) {
        if self.inactive() {
            return;
        }
        if matches!(
            next,
            SshConnectionState::StartingServer | SshConnectionState::Connected
        ) {
            self.server_may_be_running.store(true, Ordering::SeqCst);
        }
        if let Some(path) = &self.status_file {
            crate::ssh_remote::write_ssh_connection_status(path, next);
        }
        if let Ok(mut slot) = self.state.lock() {
            if !matches!(
                *slot,
                SshConnectionState::Stopping
                    | SshConnectionState::Stopped
                    | SshConnectionState::Failed(_)
            ) {
                *slot = next.clone();
            }
        }
    }

    fn publish(&self, next: &SshConnectionState) {
        if self.inactive() {
            return;
        }
        if let Some(path) = &self.status_file {
            crate::ssh_remote::write_ssh_connection_status(path, next);
        }
    }

    /// Stop a server/tunnel left by the previous attempt before this attempt
    /// connects (retry / reconnect). Safe to call when there is nothing to stop.
    fn stop_stale(&self) {
        let prepared = self
            .ready
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(prepared) = prepared {
            let _ = self.remote.stop_server(&self.host, &prepared);
            self.server_may_be_running.store(false, Ordering::SeqCst);
        } else if self.server_may_be_running.load(Ordering::SeqCst) {
            let _ = self
                .remote
                .stop_server(&self.host, &synthetic_stop_ready());
            self.server_may_be_running.store(false, Ordering::SeqCst);
        }
    }

    fn drain_and_stop(&self) {
        let prepared = self
            .ready
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(prepared) = prepared {
            let _ = self.remote.stop_server(&self.host, &prepared);
            self.server_may_be_running.store(false, Ordering::SeqCst);
        } else if self.server_may_be_running.load(Ordering::SeqCst) {
            let _ = self
                .remote
                .stop_server(&self.host, &synthetic_stop_ready());
            self.server_may_be_running.store(false, Ordering::SeqCst);
        }
    }

    fn fail(&self, error: String) {
        if self.inactive() {
            return;
        }
        let mut applied = false;
        if let Ok(mut slot) = self.state.lock() {
            if !matches!(
                *slot,
                SshConnectionState::Stopping
                    | SshConnectionState::Stopped
                    | SshConnectionState::Failed(_)
            ) {
                *slot = SshConnectionState::Failed(error.clone());
                applied = true;
            }
        }
        if applied {
            if let Some(path) = &self.status_file {
                crate::ssh_remote::write_ssh_connection_status(
                    path,
                    &SshConnectionState::Failed(error),
                );
            }
        }
    }

    fn start_transport_monitor(&self, backend: Arc<RemoteBackend>) {
        let stop = Arc::clone(&self.monitor_stop);
        stop.store(false, Ordering::SeqCst);
        let state = Arc::clone(&self.state);
        let token = Arc::clone(&self.token);
        let generation_counter = Arc::clone(&self.generation_counter);
        let generation = self.generation;
        let status_file = self.status_file.clone();
        let handle = std::thread::spawn(move || {
            let mut last: Option<SshConnectionState> = None;
            while !stop.load(Ordering::SeqCst) {
                let phase = backend.client().wait_phase_change(std::time::Duration::from_millis(100));
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                let next = match phase {
                    ConnectionPhase::Connected { .. } => SshConnectionState::Connected,
                    ConnectionPhase::Reconnecting { last_error, .. } => {
                        SshConnectionState::Reconnecting(last_error)
                    }
                    ConnectionPhase::Failed(error) => SshConnectionState::Failed(error),
                    ConnectionPhase::Stopped => break,
                    ConnectionPhase::Connecting => continue,
                };
                if last.as_ref() != Some(&next) {
                    last = Some(next.clone());
                    if token.load(Ordering::SeqCst)
                        || generation_counter.load(Ordering::SeqCst) != generation
                    {
                        break;
                    }
                    let mut changed = false;
                    if let Ok(mut slot) = state.lock() {
                        if !matches!(
                            *slot,
                            SshConnectionState::Stopping | SshConnectionState::Stopped
                        ) && *slot != next
                        {
                            *slot = next.clone();
                            changed = true;
                        }
                    }
                    if changed {
                        if let Some(path) = &status_file {
                            crate::ssh_remote::write_ssh_connection_status(path, &next);
                        }
                    }
                    if matches!(next, SshConnectionState::Failed(_)) {
                        break;
                    }
                }
            }
        });
        *self
            .monitor
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(handle);
    }

    fn shutdown_remote_transport(&self) {
        self.monitor_stop.store(true, Ordering::SeqCst);
        let handle = self
            .monitor
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(handle) = handle {
            let _ = handle.join();
        }
        let backend = self
            .backend
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(backend) = backend {
            backend.client().shutdown();
        }
    }

    fn run(&self) {
        let prepared = match self
            .remote
            .prepare_and_connect(&self.host, &|next| self.report(&next))
        {
            Ok(prepared) => prepared,
            Err(error) => {
                if self.inactive() {
                    return;
                }
                if let Ok(mut slot) = self.state.lock() {
                    if !self.inactive() {
                        *slot = SshConnectionState::Failed(error.clone());
                    }
                }
                if !self.inactive() {
                    if let Some(path) = &self.status_file {
                        crate::ssh_remote::write_ssh_connection_status(
                            path,
                            &SshConnectionState::Failed(error),
                        );
                    }
                }
                return;
            }
        };

        if self.inactive() {
            let _ = self.remote.stop_server(&self.host, &prepared);
            self.server_may_be_running.store(false, Ordering::SeqCst);
            return;
        }

        {
            let mut slot = self
                .ready
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if self.inactive() {
                drop(slot);
                let _ = self.remote.stop_server(&self.host, &prepared);
                self.server_may_be_running.store(false, Ordering::SeqCst);
                return;
            }
            *slot = Some(prepared.clone());
        }

        if self.inactive() {
            self.drain_and_stop();
            return;
        }

        if let Some(transport) = &self.transport {
            match transport.connect(&prepared) {
                Ok(backend) => {
                    if self.inactive() {
                        backend.client().shutdown();
                        self.drain_and_stop();
                        return;
                    }
                    *self
                        .backend
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Arc::clone(&backend));
                    self.start_transport_monitor(backend);
                }
                Err(error) => {
                    self.fail(error);
                    return;
                }
            }
        }

        {
            let mut state_slot = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if self.inactive() {
                drop(state_slot);
                self.drain_and_stop();
                return;
            }
            if !matches!(
                *state_slot,
                SshConnectionState::Stopping
                    | SshConnectionState::Stopped
                    | SshConnectionState::Failed(_)
            ) {
                *state_slot = SshConnectionState::Connected;
            }
        }

        if self.inactive() {
            self.drain_and_stop();
            return;
        }
        self.publish(&SshConnectionState::Connected);
    }
}

/// The live state one SSH window holds for its remote host.
pub struct SshWindowSession {
    pub host: HostEntry,
    /// The operator-facing host label (`SSH: <host>`, `Connected to <host>`).
    pub label: String,
    state: Arc<Mutex<SshConnectionState>>,
    ready: Arc<Mutex<Option<SshRemoteReady>>>,
    remote: Arc<dyn SshRemoteSession>,
    /// Per-attempt cancellation token (replaced on retry).
    cancel: Arc<Mutex<Option<Arc<AtomicBool>>>>,
    /// Monotonic attempt generation; stale workers never publish over a newer
    /// attempt.
    generation: Arc<AtomicU64>,
    /// Worker handle for the current spawned attempt.
    worker: Arc<Mutex<Option<JoinHandle<()>>>>,
    /// Worker handle for an asynchronous remote stop, joined on close/quit.
    stop_worker: Arc<Mutex<Option<JoinHandle<()>>>>,
    /// Guards against duplicate stop requests (Stop action + Drop).
    stop_requested: Arc<AtomicBool>,
    /// True once a remote server may have been started, until the safe stop
    /// succeeds. Lets close/quit stop only when there is something to stop.
    server_may_be_running: Arc<AtomicBool>,
    /// True for the running app (connect on a worker thread); false for the
    /// synchronous test/preview fixtures that settle immediately.
    spawn: bool,
    /// Set by `Stop SSH Server...`: once the remote server has stopped, the
    /// remote window closes itself while the local window stays open.
    close_after_stop: Arc<AtomicBool>,
    /// Optional status-file channel writable by the launched remote window
    /// process so the local window's SSH overlay can show the current phase.
    status_file: Option<std::path::PathBuf>,
    /// Builds the remote daemon transport once the SSH tunnel is up. `None` in
    /// the legacy SSH-window fixtures that only exercise the SSH lifecycle.
    transport: Option<Arc<dyn RemoteTransportConnector>>,
    /// The live remote UI backend, once the tunnel endpoint answered.
    backend: Arc<Mutex<Option<Arc<RemoteBackend>>>>,
    /// Stops/joins the phase-monitor thread.
    monitor_stop: Arc<AtomicBool>,
    monitor: Arc<Mutex<Option<JoinHandle<()>>>>,
}

impl std::fmt::Debug for SshWindowSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SshWindowSession")
            .field("host", &self.host)
            .field("label", &self.label)
            .field("state", &self.state())
            .finish()
    }
}

impl SshWindowSession {
    fn new(
        host: HostEntry,
        label: String,
        remote: Arc<dyn SshRemoteSession>,
        spawn: bool,
        transport: Option<Arc<dyn RemoteTransportConnector>>,
    ) -> Self {
        Self {
            host,
            label,
            state: Arc::new(Mutex::new(SshConnectionState::Connecting)),
            ready: Arc::new(Mutex::new(None)),
            remote,
            cancel: Arc::new(Mutex::new(None)),
            generation: Arc::new(AtomicU64::new(0)),
            worker: Arc::new(Mutex::new(None)),
            stop_worker: Arc::new(Mutex::new(None)),
            stop_requested: Arc::new(AtomicBool::new(false)),
            server_may_be_running: Arc::new(AtomicBool::new(false)),
            spawn,
            close_after_stop: Arc::new(AtomicBool::new(false)),
            status_file: std::env::var_os("GOBLE_SSH_STATUS_FILE").map(std::path::PathBuf::from),
            transport,
            backend: Arc::new(Mutex::new(None)),
            monitor_stop: Arc::new(AtomicBool::new(false)),
            monitor: Arc::new(Mutex::new(None)),
        }
    }

    /// The key this remote window's isolated project list is stored under.
    pub fn scope_key(&self) -> String {
        let label = self.label.trim();
        if label.is_empty() {
            self.host.target()
        } else {
            label.to_string()
        }
    }

    fn publish_status(&self, next: &SshConnectionState) {
        if let Some(path) = &self.status_file {
            crate::ssh_remote::write_ssh_connection_status(path, next);
        }
    }

    fn begin_attempt(&self) -> (u64, Arc<AtomicBool>) {
        let token = Arc::new(AtomicBool::new(false));
        let previous = self
            .cancel
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .replace(Arc::clone(&token));
        if let Some(previous) = previous {
            previous.store(true, Ordering::SeqCst);
        }
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        (generation, token)
    }

    fn cancel_current(&self) -> Option<JoinHandle<()>> {
        if let Some(previous) = self
            .cancel
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
        {
            previous.store(true, Ordering::SeqCst);
        }
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.remote.cancel();
        self.stop_remote_transport();
        self.worker
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
    }

    fn stop_remote_transport(&self) {
        self.monitor_stop.store(true, Ordering::SeqCst);
        let handle = self
            .monitor
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(handle) = handle {
            let _ = handle.join();
        }
        if let Some(backend) = self
            .backend
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
        {
            backend.client().shutdown();
        }
    }

    /// The live remote daemon backend for this SSH window, when it connected.
    pub fn remote_backend(&self) -> Option<Arc<RemoteBackend>> {
        self.backend
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn attempt(&self, generation: u64, token: Arc<AtomicBool>) -> Attempt {
        Attempt {
            generation,
            token,
            host: self.host.clone(),
            remote: Arc::clone(&self.remote),
            state: Arc::clone(&self.state),
            ready: Arc::clone(&self.ready),
            status_file: self.status_file.clone(),
            generation_counter: Arc::clone(&self.generation),
            server_may_be_running: Arc::clone(&self.server_may_be_running),
            transport: self.transport.clone(),
            backend: Arc::clone(&self.backend),
            monitor_stop: Arc::clone(&self.monitor_stop),
            monitor: Arc::clone(&self.monitor),
        }
    }

    fn spawn_attempt(
        &self,
        generation: u64,
        token: Arc<AtomicBool>,
        previous: Option<JoinHandle<()>>,
    ) {
        let attempt = self.attempt(generation, token);
        let handle = std::thread::spawn(move || {
            if let Some(previous) = previous {
                let _ = previous.join();
            }
            attempt.stop_stale();
            if attempt.inactive() {
                return;
            }
            attempt.run();
        });
        *self
            .worker
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(handle);
    }

    /// Whether this remote window should close now (Stop SSH Server finished).
    pub fn should_close_window(&self) -> bool {
        self.close_after_stop.load(Ordering::SeqCst) && self.state().is_stopped()
    }

    /// Whether the remote server/tunnel stop has been requested.
    pub fn stopped(&self) -> bool {
        self.state().is_stopped()
    }

    /// Retry a failed (or interrupted) connection from scratch in this same
    /// remote window: cancel any in-flight attempt, stop the prior server/
    /// tunnel it may have prepared, and start a fresh probe/install/start/
    /// tunnel attempt.
    pub fn retry(&self) {
        let previous = self.cancel_current();
        self.stop_requested.store(false, Ordering::SeqCst);
        self.close_after_stop.store(false, Ordering::SeqCst);
        let (generation, token) = self.begin_attempt();
        self.set_state(SshConnectionState::Connecting);
        self.publish_status(&SshConnectionState::Connecting);
        if self.spawn {
            self.spawn_attempt(generation, token, previous);
        } else {
            if let Some(previous) = previous {
                let _ = previous.join();
            }
            let attempt = self.attempt(generation, token);
            attempt.stop_stale();
            if !attempt.inactive() {
                attempt.run();
            }
        }
    }

    /// The connection's current state.
    pub fn state(&self) -> SshConnectionState {
        self.state.lock().map(|s| s.clone()).unwrap_or(SshConnectionState::Stopped)
    }

    /// Update the live state (used by the worker thread and the preview/test
    /// fixtures that show a particular connection state).
    pub fn set_state(&self, next: SshConnectionState) {
        if let Ok(mut slot) = self.state.lock() {
            *slot = next;
        }
    }

    /// Whether the remote host answered and its harness is ready.
    pub fn connected(&self) -> bool {
        self.state().is_connected()
    }

    /// Prepare/start the remote harness on the current thread (tests/previews)
    /// and settle into `Connected` or `Failed`.
    pub fn connect_inline(&self) {
        let (generation, token) = self.begin_attempt();
        let attempt = self.attempt(generation, token);
        attempt.run();
    }

    /// Prepare/start the remote harness on a worker thread so the window's
    /// first frame paints at once and shows the connection state live.
    fn start(&self) {
        let (generation, token) = self.begin_attempt();
        self.spawn_attempt(generation, token, None);
    }

    /// Stop the remote server, asynchronously when there is a process to wait
    /// on. A connection still preparing is cancelled so its completion stops
    /// the server it may have started.
    fn stop(&self, close_window: bool) {
        if close_window {
            self.close_after_stop.store(true, Ordering::SeqCst);
        }
        if self.stop_requested.swap(true, Ordering::SeqCst) {
            return;
        }
        let worker = self.cancel_current();
        let prepared_now = self
            .ready
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        let has_running = prepared_now.is_some()
            || self.server_may_be_running.load(Ordering::SeqCst);
        if !has_running && worker.is_none() {
            if let Ok(mut slot) = self.state.lock() {
                if !matches!(*slot, SshConnectionState::Stopped) {
                    *slot = SshConnectionState::Stopped;
                }
            }
            return;
        }
        if let Ok(mut slot) = self.state.lock() {
            *slot = SshConnectionState::Stopping;
        }
        let host = self.host.clone();
        let remote = Arc::clone(&self.remote);
        let state = Arc::clone(&self.state);
        let ready = Arc::clone(&self.ready);
        let server_may_be_running = Arc::clone(&self.server_may_be_running);
        let handle = std::thread::spawn(move || {
            if let Some(worker) = worker {
                let _ = worker.join();
            }
            let mut prepared = prepared_now;
            if prepared.is_none() {
                prepared = ready
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .take();
            }
            let result = if let Some(prepared) = prepared {
                remote.stop_server(&host, &prepared)
            } else if server_may_be_running.load(Ordering::SeqCst) {
                remote.stop_server(&host, &synthetic_stop_ready())
            } else {
                Ok(())
            };
            let next = match result {
                Ok(()) => {
                    server_may_be_running.store(false, Ordering::SeqCst);
                    SshConnectionState::Stopped
                }
                Err(error) => SshConnectionState::Failed(error),
            };
            if let Ok(mut slot) = state.lock() {
                *slot = next;
            }
        });
        *self
            .stop_worker
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(handle);
    }

    /// Synchronously stop the remote Goble server and join any in-flight
    /// connection/stop worker. Used when the SSH window closes or the app
    /// quits, so the remote server never outlives its window. All child
    /// commands are bounded/killed by [`SystemSshRunner`] timeouts.
    pub fn shutdown_blocking(&self) {
        self.close_after_stop.store(true, Ordering::SeqCst);
        self.stop_requested.store(true, Ordering::SeqCst);
        // Let an explicit stop that is already running finish first; only then
        // cancel any still-prepare worker so we never interrupt a STOP_SCRIPT
        // we are waiting on.
        let stop_handle = self
            .stop_worker
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(handle) = stop_handle {
            let _ = handle.join();
        }
        let worker = self.cancel_current();
        if let Some(handle) = worker {
            let _ = handle.join();
        }
        let prepared = self
            .ready
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(prepared) = prepared {
            if self.remote.stop_server(&self.host, &prepared).is_ok() {
                self.server_may_be_running.store(false, Ordering::SeqCst);
            }
        } else if self.server_may_be_running.load(Ordering::SeqCst)
            && self
                .remote
                .stop_server(&self.host, &synthetic_stop_ready())
                .is_ok()
        {
            self.server_may_be_running.store(false, Ordering::SeqCst);
        }
        self.stop_remote_transport();
        if let Some(backend) = self.remote_backend() {
            backend.close_all_pty();
            backend.shutdown(std::time::Duration::from_millis(500));
        }
        if !self.state().is_stopped() {
            self.set_state(SshConnectionState::Stopped);
            self.publish_status(&SshConnectionState::Stopped);
        }
    }
}

impl Drop for SshWindowSession {
    fn drop(&mut self) {
        // Safety net for windows dropped without the explicit app-exit hook:
        // request the same safe remote stop as Stop SSH Server (idempotent).
        self.stop(false);
    }
}

impl UiState {
    /// Reset the window's pane/sidebar state to a fresh remote workspace for
    /// `label`, without touching any other window (the local window owns its
    /// own `UiState`).
    fn reset_to_ssh_layout(&mut self, host: &HostEntry, label: &str) {
        self.current_tab = AppTab::Chat;
        self.conversations.clear();
        self.selected_id = None;
        self.chat_messages.clear();
        self.pending_ask = None;
        self.spaces = default_spaces();
        self.active_space = 0;
        self.next_pane_id = 2;
        self.active_pane_id = 1;
        let path = home_workspace_path();
        self.composer_path = path.clone();
        self.pane_hover = HashMap::from([(1u64, Rc::new(RefCell::new(false)))]);
        self.pane_sessions = HashMap::from([(
            1u64,
            PaneSession {
                conversation_id: String::new(),
                draft: String::new(),
                path,
                daemon_session_id: String::new(),
            },
        )]);
        self.pane_runtime.clear();
        self.pane_workers.clear();
        self.pane_ssh.clear();
        self.pane_controls.clear();
        self.ensure_pane_controls();
        if self.side_tabs.contains(&SideTabKind::Browser) {
            self.browser_close_requested.set(true);
        }
        self.side_tabs.clear();
        self.active_side_tab = 0;
        // A remote window is ONE pane: clear every local split/maximize/
        // side-panel layout leftover so no stale second pane or split can
        // survive into the connecting surface or the connected workspace.
        self.maximized_pane = None;
        self.pane_drag = None;
        self.dragging_pane_id = None;
        self.floating_drag.borrow_mut().take();
        self.side_panel_maximized = false;
        self.side_split_dragging = false;
        self.side_split_ratio = 0.5;
        self.agent_dashboard.open = false;
        self.side_rail_open = false;
        self.right_sidebar_open = false;
        self.side_panel_anim = None;
        // The SSH connection itself never injects a project row: the remote
        // window's Projects come only from its own isolated store (and may be
        // empty). The `label`/`host` parameters stay so the caller signature
        // keeps describing which host this window belongs to.
        let _ = (host, label);
        self.sidebar_workspaces.clear();
        self.sidebar_visible = true;
        if self.sidebar_width <= 0.0 {
            self.sidebar_width = SIDEBAR_WIDTH;
        }
        self.show_workspace_choice = false;
        self.show_llm_key_banner = false;
        self.show_onboarding_tip = false;
        self.onboarding_open = false;
        self.settings_overlay_open = false;
        self.crons_open = false;
        self.automations_open = false;
        self.customizations_open = false;
        self.refresh_space_labels();
        self.sync_active_view();
    }

    /// Enter the SSH-window session for `host`. `spawn` is true in the running
    /// app (connect on a worker thread) and false in synchronous test/preview
    /// fixtures that need the final state immediately.
    pub fn enter_ssh_window_with_remote(
        &mut self,
        host: HostEntry,
        label: String,
        remote: Arc<dyn SshRemoteSession>,
        spawn: bool,
    ) {
        self.enter_ssh_window_with_transport(host, label, remote, None, spawn);
    }

    /// Enter the SSH-window session with an explicit remote daemon transport
    /// connector (tests/previews inject a fake; production uses the tunnel).
    pub fn enter_ssh_window_with_transport(
        &mut self,
        host: HostEntry,
        label: String,
        remote: Arc<dyn SshRemoteSession>,
        transport: Option<Arc<dyn RemoteTransportConnector>>,
        spawn: bool,
    ) {
        self.reset_to_ssh_layout(&host, &label);
        let session = SshWindowSession::new(host, label, remote, spawn, transport);
        if spawn {
            session.start();
        } else {
            session.connect_inline();
        }
        self.ssh_window = Some(session);
        *self.ssh_selector_menu_open.borrow_mut() = false;
    }

    /// Enter the SSH-window session with the production SSH transport and
    /// the production tunnel remote-daemon transport.
    pub fn enter_ssh_window(&mut self, host: HostEntry, label: String) {
        let remote: Arc<dyn SshRemoteSession> =
            Arc::new(crate::ssh_remote::RealSshRemote::new());
        let transport: Arc<dyn RemoteTransportConnector> =
            Arc::new(TunnelRemoteConnector::default());
        self.enter_ssh_window_with_transport(host, label, remote, Some(transport), true);
    }

    /// The live remote daemon backend for this window, when it connected.
    pub fn remote_backend(&self) -> Option<Arc<RemoteBackend>> {
        self.ssh_window
            .as_ref()
            .and_then(SshWindowSession::remote_backend)
    }

    /// The SSH connection state of this window, when it is a remote window.
    pub fn ssh_window_state(&self) -> Option<SshConnectionState> {
        self.ssh_window.as_ref().map(SshWindowSession::state)
    }

    /// Record and launch a new SSH window request from the local window.
    /// Returns the launch result from the installed launcher (`Ok(())` when
    /// no native launcher is installed in a test/preview build).
    pub fn request_ssh_window(&mut self, host: HostEntry, label: String) -> Result<(), String> {
        self.ssh_window_launch_requests
            .push((host.clone(), label.clone()));
        self.ssh_connect_progress = Some(SshConnectionState::Connecting);
        let Some(launcher) = self.ssh_window_launcher.clone() else {
            return Ok(());
        };
        let status_file = crate::ssh_remote::ssh_status_file_path(&label);
        crate::ssh_remote::write_ssh_connection_status(
            &status_file,
            &SshConnectionState::Connecting,
        );
        self.ssh_connect_status_file = Some(status_file);
        self.ssh_connect_status_checked = None;
        let result = (launcher.borrow_mut())(&host, &label);
        result
    }

    /// Drive the main-window SSH overlay's one-line status (tests/previews).
    pub fn set_ssh_connect_progress(
        &mut self,
        next: Option<SshConnectionState>,
    ) {
        self.ssh_connect_progress = next;
    }

    /// Poll the status file published by the remote window process, if a real
    /// launcher set one up for this connection. A terminal phase stops the
    /// poll, and while a connection is in progress the file is read at most
    /// once per `SSH_STATUS_POLL_INTERVAL`.
    pub fn refresh_ssh_connect_progress(&mut self) {
        self.refresh_ssh_connect_progress_at(std::time::Instant::now());
    }

    /// The clock-driven form of [`Self::refresh_ssh_connect_progress`], so the
    /// throttle and the terminal stop are testable without sleeping.
    pub fn refresh_ssh_connect_progress_at(&mut self, now: std::time::Instant) {
        let Some(path) = self.ssh_connect_status_file.clone() else {
            return;
        };
        if self
            .ssh_connect_progress
            .as_ref()
            .is_some_and(SshConnectionState::is_terminal)
        {
            self.ssh_connect_status_file = None;
            self.ssh_connect_status_checked = None;
            return;
        }
        if let Some(checked) = self.ssh_connect_status_checked {
            if now.saturating_duration_since(checked) < SSH_STATUS_POLL_INTERVAL {
                return;
            }
        }
        self.ssh_connect_status_checked = Some(now);
        if let Some(next) = crate::ssh_remote::read_ssh_connection_status(&path) {
            let terminal = next.is_terminal();
            self.ssh_connect_progress = Some(next);
            if terminal {
                self.ssh_connect_status_file = None;
                self.ssh_connect_status_checked = None;
            }
        }
    }

    /// The selector's "This Computer": turn this window back into a local
    /// window and stop the remote server. The local window is unaffected.
    pub fn switch_ssh_to_this_computer(&mut self, desktop: Option<&DesktopState>) {
        *self.ssh_selector_menu_open.borrow_mut() = false;
        let Some(session) = self.ssh_window.take() else {
            return;
        };
        session.stop(false);
        if let Some(desktop) = desktop {
            self.refresh_from_desktop(desktop);
            self.restore_panes(desktop);
            self.ensure_pane_sessions(Some(desktop));
            self.refresh_messages(desktop);
            self.sync_active_view();
        } else {
            self.conversations.clear();
            self.selected_id = None;
            self.sidebar_workspaces.clear();
            self.spaces = default_spaces();
            self.active_space = 0;
            self.next_pane_id = 2;
            self.active_pane_id = 1;
            let path = home_workspace_path();
            self.composer_path = path.clone();
            self.pane_hover = HashMap::from([(1u64, Rc::new(RefCell::new(false)))]);
            self.pane_sessions = HashMap::from([(
                1u64,
                PaneSession {
                    conversation_id: String::new(),
                    draft: String::new(),
                    path,
                    daemon_session_id: String::new(),
                },
            )]);
            self.pane_runtime.clear();
            self.pane_workers.clear();
            self.pane_ssh.clear();
            self.pane_controls.clear();
            self.ensure_pane_controls();
            self.sync_active_view();
        }
    }

    /// The selector's "Stop SSH Server...": stop ONLY the remote Goble server
    /// process and close the SSH tunnel, then close this remote window. The
    /// local window (a separate process/UiState) stays open.
    pub fn stop_ssh_server(&mut self) {
        *self.ssh_selector_menu_open.borrow_mut() = false;
        if let Some(session) = &self.ssh_window {
            session.stop(true);
        }
    }

    /// Stop the remote server and join any in-flight SSH worker when the
    /// window closes or the app quits. A no-op for a local window.
    pub fn shutdown_ssh_window(&self) {
        if let Some(session) = &self.ssh_window {
            session.shutdown_blocking();
        }
    }

    /// Retry a failed remote connection in this window (overlay Retry button).
    pub fn retry_ssh_connection(&mut self) {
        *self.ssh_selector_menu_open.borrow_mut() = false;
        if let Some(session) = &self.ssh_window {
            session.retry();
        }
    }

    /// Whether this window's Stop SSH Server request has completed and the
    /// window should close itself.
    pub fn ssh_window_should_close(&self) -> bool {
        self.ssh_window
            .as_ref()
            .map(SshWindowSession::should_close_window)
            .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_status_poll_is_throttled_and_stops_at_a_terminal_phase() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("worker2.status");
        crate::ssh_remote::write_ssh_connection_status(
            &path,
            &SshConnectionState::Connecting,
        );
        let mut state = UiState::mock();
        state.ssh_connect_progress = Some(SshConnectionState::Connecting);
        state.ssh_connect_status_file = Some(path.clone());
        let start = std::time::Instant::now();
        state.refresh_ssh_connect_progress_at(start);
        assert_eq!(
            state.ssh_connect_progress,
            Some(SshConnectionState::Connecting)
        );

        // A newer phase written right after the last read is not picked up
        // before the throttle interval elapses.
        crate::ssh_remote::write_ssh_connection_status(
            &path,
            &SshConnectionState::InstallingGoble,
        );
        state.refresh_ssh_connect_progress_at(
            start + SSH_STATUS_POLL_INTERVAL / 2,
        );
        assert_eq!(
            state.ssh_connect_progress,
            Some(SshConnectionState::Connecting),
            "the poll is throttled within the interval"
        );
        state.refresh_ssh_connect_progress_at(
            start + SSH_STATUS_POLL_INTERVAL + std::time::Duration::from_millis(1),
        );
        assert_eq!(
            state.ssh_connect_progress,
            Some(SshConnectionState::InstallingGoble),
            "the next interval reads the new phase"
        );

        // A terminal phase stops polling entirely, even if the file changes
        // later while the overlay is still open.
        crate::ssh_remote::write_ssh_connection_status(
            &path,
            &SshConnectionState::Failed("refused".to_string()),
        );
        let at = start
            + SSH_STATUS_POLL_INTERVAL * 2
            + std::time::Duration::from_millis(2);
        state.refresh_ssh_connect_progress_at(at);
        assert_eq!(
            state.ssh_connect_progress,
            Some(SshConnectionState::Failed("refused".to_string()))
        );
        assert!(state.ssh_connect_status_file.is_none(), "polling stopped");
        crate::ssh_remote::write_ssh_connection_status(
            &path,
            &SshConnectionState::Connected,
        );
        state.refresh_ssh_connect_progress_at(
            at + SSH_STATUS_POLL_INTERVAL * 4,
        );
        assert_eq!(
            state.ssh_connect_progress,
            Some(SshConnectionState::Failed("refused".to_string())),
            "a terminal state is not overwritten by later file edits"
        );
    }
}
