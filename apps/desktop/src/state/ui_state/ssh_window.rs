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

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use goble_core::hosts::HostEntry;

use super::*;
use crate::ssh_remote::{SshConnectionState, SshRemoteReady, SshRemoteSession};

/// The live state one SSH window holds for its remote host.
pub struct SshWindowSession {
    pub host: HostEntry,
    /// The operator-facing host label (`SSH: <host>`, `Connected to <host>`).
    pub label: String,
    state: Arc<Mutex<SshConnectionState>>,
    ready: Arc<Mutex<Option<SshRemoteReady>>>,
    remote: Arc<dyn SshRemoteSession>,
    cancelled: Arc<AtomicBool>,
    /// True for the running app (connect on a worker thread); false for the
    /// synchronous test/preview fixtures that settle immediately.
    spawn: bool,
    /// Set by `Stop SSH Server...`: once the remote server has stopped, the
    /// remote window closes itself while the local window stays open.
    close_after_stop: Arc<AtomicBool>,
    /// Optional status-file channel writable by the launched remote window
    /// process so the local window's SSH overlay can show the current phase.
    status_file: Option<std::path::PathBuf>,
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
    ) -> Self {
        Self {
            host,
            label,
            state: Arc::new(Mutex::new(SshConnectionState::Connecting)),
            ready: Arc::new(Mutex::new(None)),
            remote,
            cancelled: Arc::new(AtomicBool::new(false)),
            spawn,
            close_after_stop: Arc::new(AtomicBool::new(false)),
            status_file: std::env::var_os("GOBLE_SSH_STATUS_FILE").map(std::path::PathBuf::from),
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

    /// Whether this remote window should close now (Stop SSH Server finished).
    pub fn should_close_window(&self) -> bool {
        self.close_after_stop.load(Ordering::SeqCst) && self.state().is_stopped()
    }

    /// Whether the remote server/tunnel stop has been requested.
    pub fn stopped(&self) -> bool {
        self.state().is_stopped()
    }

    /// Retry a failed (or interrupted) connection from scratch in this same
    /// remote window: fresh probe/install/start/tunnel attempt.
    pub fn retry(&self) {
        self.cancelled.store(false, Ordering::SeqCst);
        if let Ok(mut slot) = self.ready.lock() {
            *slot = None;
        }
        self.set_state(SshConnectionState::Connecting);
        if self.spawn {
            self.start();
        } else {
            self.connect_inline();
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
        let state = Arc::clone(&self.state);
        let ready = Arc::clone(&self.ready);
        let cancelled = Arc::clone(&self.cancelled);
        let status_file = self.status_file.clone();
        let report = move |next: SshConnectionState| {
            if cancelled.load(Ordering::SeqCst) {
                return;
            }
            if let Some(path) = &status_file {
                crate::ssh_remote::write_ssh_connection_status(path, &next);
            }
            let mut slot = state.lock().expect("ssh state");
            if !matches!(
                *slot,
                SshConnectionState::Stopping
                    | SshConnectionState::Stopped
                    | SshConnectionState::Failed(_)
            ) {
                *slot = next;
            }
        };
        match self.remote.prepare_and_connect(&self.host, &report) {
            Ok(prepared) => {
                if let Ok(mut slot) = ready.lock() {
                    *slot = Some(prepared);
                }
                self.set_state(SshConnectionState::Connected);
                self.publish_status(&SshConnectionState::Connected);
            }
            Err(error) => {
                self.set_state(SshConnectionState::Failed(error.clone()));
                self.publish_status(&SshConnectionState::Failed(error));
            }
        }
    }

    /// Prepare/start the remote harness on a worker thread so the window's
    /// first frame paints at once and shows the connection state live.
    fn start(&self) {
        let host = self.host.clone();
        let remote = Arc::clone(&self.remote);
        let state = Arc::clone(&self.state);
        let ready = Arc::clone(&self.ready);
        let cancelled = Arc::clone(&self.cancelled);
        let cancel_report = Arc::clone(&cancelled);
        let report_state = Arc::clone(&state);
        let report_status_file = self.status_file.clone();
        let report = move |next: SshConnectionState| {
            if cancel_report.load(Ordering::SeqCst) {
                return;
            }
            if let Some(path) = &report_status_file {
                crate::ssh_remote::write_ssh_connection_status(path, &next);
            }
            let mut slot = report_state.lock().expect("ssh state");
            if !matches!(
                *slot,
                SshConnectionState::Stopping
                    | SshConnectionState::Stopped
                    | SshConnectionState::Failed(_)
            ) {
                *slot = next;
            }
        };
        let worker_status_file = self.status_file.clone();
        std::thread::spawn(move || {
            match remote.prepare_and_connect(&host, &report) {
                Ok(prepared) => {
                    if cancelled.load(Ordering::SeqCst) {
                        // The user switched away or stopped while the server
                        // was coming up: do not leave it running.
                        let _ = remote.stop_server(&host, &prepared);
                        if let Ok(mut slot) = state.lock() {
                            *slot = SshConnectionState::Stopped;
                        }
                        if let Some(path) = &worker_status_file {
                            crate::ssh_remote::write_ssh_connection_status(
                                path,
                                &SshConnectionState::Stopped,
                            );
                        }
                    } else {
                        if let Ok(mut slot) = ready.lock() {
                            *slot = Some(prepared);
                        }
                        if let Ok(mut slot) = state.lock() {
                            *slot = SshConnectionState::Connected;
                        }
                        if let Some(path) = &worker_status_file {
                            crate::ssh_remote::write_ssh_connection_status(
                                path,
                                &SshConnectionState::Connected,
                            );
                        }
                    }
                }
                Err(error) => {
                    if !cancelled.load(Ordering::SeqCst) {
                        if let Ok(mut slot) = state.lock() {
                            *slot = SshConnectionState::Failed(error.clone());
                        }
                        if let Some(path) = &worker_status_file {
                            crate::ssh_remote::write_ssh_connection_status(
                                path,
                                &SshConnectionState::Failed(error),
                            );
                        }
                    }
                }
            }
        });
    }

    /// Stop the remote server, asynchronously when there is a process to wait
    /// on. A connection still preparing is cancelled so its completion stops
    /// the server it may have started.
    fn stop(&self, close_window: bool) {
        if close_window {
            self.close_after_stop.store(true, Ordering::SeqCst);
        }
        self.cancelled.store(true, Ordering::SeqCst);
        let prepared = self.ready.lock().ok().and_then(|mut slot| slot.take());
        let Some(prepared) = prepared else {
            if let Ok(mut slot) = self.state.lock() {
                if !matches!(*slot, SshConnectionState::Stopped) {
                    *slot = SshConnectionState::Stopped;
                }
            }
            return;
        };
        if let Ok(mut slot) = self.state.lock() {
            *slot = SshConnectionState::Stopping;
        }
        let host = self.host.clone();
        let remote = Arc::clone(&self.remote);
        let state = Arc::clone(&self.state);
        std::thread::spawn(move || match remote.stop_server(&host, &prepared) {
            Ok(()) => {
                if let Ok(mut slot) = state.lock() {
                    *slot = SshConnectionState::Stopped;
                }
            }
            Err(error) => {
                if let Ok(mut slot) = state.lock() {
                    *slot = SshConnectionState::Failed(error);
                }
            }
        });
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
        self.reset_to_ssh_layout(&host, &label);
        let session = SshWindowSession::new(host, label, remote, spawn);
        if spawn {
            session.start();
        } else {
            session.connect_inline();
        }
        self.ssh_window = Some(session);
        *self.ssh_selector_menu_open.borrow_mut() = false;
    }

    /// Enter the SSH-window session with the production SSH transport.
    pub fn enter_ssh_window(&mut self, host: HostEntry, label: String) {
        let remote: Arc<dyn SshRemoteSession> =
            Arc::new(crate::ssh_remote::RealSshRemote::new());
        self.enter_ssh_window_with_remote(host, label, remote, true);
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
    /// launcher set one up for this connection.
    pub fn refresh_ssh_connect_progress(&mut self) {
        let Some(path) = self.ssh_connect_status_file.clone() else {
            return;
        };
        if let Some(next) = crate::ssh_remote::read_ssh_connection_status(&path) {
            self.ssh_connect_progress = Some(next);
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
