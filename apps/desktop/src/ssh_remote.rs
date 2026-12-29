//! The remote side of an SSH workspace window.
//!
//! Connecting a workspace over SSH opens a separate Goble window whose state
//! belongs to that host. This module owns the remote half of that session: it
//! probes the host, picks the right runtime (the newer LOCAL development build
//! via SCP when appropriate, otherwise a release/installed runtime), installs
//! it, starts the remote Goble server behind an SSH tunnel, and stops only that
//! server process again from the workspace selector's "Stop SSH Server..."
//! action.
//!
//! The transport is the machine's own `ssh`/`scp` executables. Every remote
//! operation is a single remote shell script passed as one argument, so the
//! command argv is pure data that tests can assert without touching a network.
//! [`SshRunner`] and [`SshTunnelOpener`] are the seams: production uses
//! [`SystemSshRunner`] / [`SystemSshTunnelOpener`], tests feed recording
//! runners and fake tunnels.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use goble_core::hosts::HostEntry;
use goble_core::process_guard::{
    run_command_with_input_cancellable, run_command_with_timeout, ProcessGroupChild,
};

/// The remote install directory for the Goble harness and its server pid/log.
pub const REMOTE_DIR: &str = "$HOME/.goble/remote";
/// The same install directory as a home-relative path usable with `scp`.
pub const REMOTE_SCP_DIR: &str = ".goble/remote";
/// The remote file `scp` uploads to before the install script replaces the
/// installed binary atomically.
pub const REMOTE_SCP_UPLOAD_PATH: &str = ".goble/remote/goblin.new";
/// The remote harness binary name.
pub const HARNESS_BINARY: &str = "goblin";
/// The address the remote server binds on the host.
pub const REMOTE_BIND: &str = "127.0.0.1:8787";

/// Marker the probe script prints when a harness binary is already present.
pub const HARNESS_READY_MARKER: &str = "GOBLE_HARNESS_READY";
/// Marker the probe script prints when the harness must be installed.
pub const HARNESS_MISSING_MARKER: &str = "GOBLE_HARNESS_MISSING";

/// The default release asset template for a remote Linux host, keyed by arch.
pub const RELEASE_BASE_URL: &str =
    "https://github.com/AdrianTuci1/goble/releases/latest/download";

/// Wall-clock bound for ordinary remote scripts (probe/prepare/start) and
/// local `goblin --version` probes.
const SSH_COMMAND_TIMEOUT: Duration = Duration::from_secs(30);
/// Wall-clock bound for the safe stop script.
const SSH_STOP_TIMEOUT: Duration = Duration::from_secs(15);
/// Wall-clock bound for the release/upload install scripts (the remote curl
/// download itself is bounded by `--max-time 180`).
const SSH_INSTALL_TIMEOUT: Duration = Duration::from_secs(210);
/// Wall-clock bound for one scp upload.
const SCP_COMMAND_TIMEOUT: Duration = Duration::from_secs(120);
/// Wall-clock bound for probing the local runtime binary's version.
const LOCAL_VERSION_TIMEOUT: Duration = Duration::from_secs(5);

/// The lifecycle of a remote SSH window's connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SshConnectionState {
    /// Opening the SSH connection and probing the host.
    Connecting,
    /// Uploading/installing the Goble runtime on the remote host.
    InstallingGoble,
    /// Starting the remote Goble server and opening the tunnel.
    StartingServer,
    /// The remote runtime is installed and its server is running.
    Connected,
    /// The remote daemon transport dropped after connecting; it is retrying
    /// with backoff. The message is the transport's last error.
    Reconnecting(String),
    /// The user asked to stop the remote server.
    Stopping,
    /// The remote server was stopped (the window closes or switches local).
    Stopped,
    /// The connection or preparation failed, with the reason.
    Failed(String),
}

impl SshConnectionState {
    /// Whether the remote server is connected and usable.
    pub fn is_connected(&self) -> bool {
        matches!(self, Self::Connected)
    }

    /// Whether the remote transport dropped and is retrying.
    pub fn is_reconnecting(&self) -> bool {
        matches!(self, Self::Reconnecting(_))
    }

    /// Whether the connection has stopped.
    pub fn is_stopped(&self) -> bool {
        matches!(self, Self::Stopped)
    }

    /// Whether the connection reached a state it will not move out of on its
    /// own. Polling the status file stops once one of these is observed.
    pub fn is_terminal(&self) -> bool {
        matches!(self, Self::Connected | Self::Stopped | Self::Failed(_))
    }

    /// Whether the connection is still moving toward connected and should show
    /// the connect surface instead of the workspace.
    pub fn is_in_progress(&self) -> bool {
        matches!(
            self,
            Self::Connecting
                | Self::InstallingGoble
                | Self::StartingServer
                | Self::Reconnecting(_)
        )
    }

    /// The one-line state a sidebar status row or popover title shows.
    pub fn label(&self) -> String {
        match self {
            Self::Connecting => "Connecting…".to_string(),
            Self::InstallingGoble => "Installing Goble to remote host…".to_string(),
            Self::StartingServer => "Starting Goble server on remote…".to_string(),
            Self::Connected => "Connected".to_string(),
            Self::Reconnecting(message) if message.trim().is_empty() => {
                "Reconnecting…".to_string()
            }
            Self::Reconnecting(message) => format!("Reconnecting… ({})", message.trim()),
            Self::Stopping => "Stopping SSH server…".to_string(),
            Self::Stopped => "SSH server stopped".to_string(),
            Self::Failed(message) if message.trim().is_empty() => "Connection failed".to_string(),
            Self::Failed(message) => format!("Connection failed: {}", message.trim()),
        }
    }
}

/// The one-line status message the main-window SSH overlay shows for `state`.
pub fn ssh_connect_status_message(state: &SshConnectionState) -> String {
    match state {
        SshConnectionState::Connecting => "Preparing SSH connection…".to_string(),
        SshConnectionState::InstallingGoble => "Installing Goble to remote host…".to_string(),
        SshConnectionState::StartingServer => "Starting Goble server on remote…".to_string(),
        SshConnectionState::Connected => "Connected".to_string(),
        SshConnectionState::Reconnecting(message) if message.trim().is_empty() => {
            "Reconnecting to remote worker…".to_string()
        }
        SshConnectionState::Reconnecting(message) => {
            format!("Reconnecting to remote worker… ({})", message.trim())
        }
        SshConnectionState::Stopping => "Stopping SSH server…".to_string(),
        SshConnectionState::Stopped => "SSH server stopped".to_string(),
        SshConnectionState::Failed(message) if message.trim().is_empty() => {
            "Connection failed".to_string()
        }
        SshConnectionState::Failed(message) => format!("Connection failed: {}", message.trim()),
    }
}

/// A deterministic status file path shared by the local window that requested
/// an SSH connection and the remote window process it launched. The file is
/// the tiny IPC channel that lets the main-window overlay show the single
/// changing status line while the remote window prepares the host.
pub fn ssh_status_file_path(label: &str) -> PathBuf {
    let mut slug = String::new();
    for ch in label.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.') {
            slug.push(ch.to_ascii_lowercase());
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_matches('-');
    let name = if slug.is_empty() { "ssh" } else { slug };
    let root = goble_core::app_home::home_dir()
        .unwrap_or_else(|_| std::env::temp_dir().join("goble-home"));
    root.join("ssh-status").join(format!("{name}.status"))
}

/// Publish a connection state to the status file the local overlay polls.
pub fn write_ssh_connection_status(path: &Path, state: &SshConnectionState) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let text = match state {
        SshConnectionState::Connecting => "preparing".to_string(),
        SshConnectionState::InstallingGoble => "installing".to_string(),
        SshConnectionState::StartingServer => "starting".to_string(),
        SshConnectionState::Connected => "connected".to_string(),
        SshConnectionState::Reconnecting(message) => {
            format!("reconnecting\t{}", message.trim().replace(['\n', '\r'], " "))
        }
        SshConnectionState::Stopping => "stopping".to_string(),
        SshConnectionState::Stopped => "stopped".to_string(),
        SshConnectionState::Failed(message) => {
            format!("failed\t{}", message.trim().replace(['\n', '\r'], " "))
        }
    };
    let _ = std::fs::write(path, text);
}

/// Read the latest connection state published by the remote window process.
pub fn read_ssh_connection_status(path: &Path) -> Option<SshConnectionState> {
    let text = std::fs::read_to_string(path).ok()?;
    let text = text.trim();
    if let Some(message) = text.strip_prefix("failed\t") {
        return Some(SshConnectionState::Failed(message.to_string()));
    }
    if let Some(message) = text.strip_prefix("reconnecting\t") {
        return Some(SshConnectionState::Reconnecting(message.to_string()));
    }
    if text == "reconnecting" {
        return Some(SshConnectionState::Reconnecting(String::new()));
    }
    match text {
        "preparing" => Some(SshConnectionState::Connecting),
        "installing" => Some(SshConnectionState::InstallingGoble),
        "starting" => Some(SshConnectionState::StartingServer),
        "connected" => Some(SshConnectionState::Connected),
        "stopping" => Some(SshConnectionState::Stopping),
        "stopped" => Some(SshConnectionState::Stopped),
        _ => None,
    }
}

/// What the remote session produced once the runtime is prepared and running.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshRemoteReady {
    /// The absolute remote install directory on the host.
    pub install_dir: String,
    /// The binary that was found/installed and started.
    pub harness: String,
    /// The remote pid file the stop action removes.
    pub pid_file: String,
    /// Which runtime was chosen (`local`, `bundled`, `release`, `remote-installed`).
    pub runtime_source: String,
    /// Why that runtime was chosen, including versions/timestamps.
    pub runtime_reason: String,
    /// The local end of the SSH tunnel (`127.0.0.1:<port>`), when opened.
    pub tunnel_local_addr: Option<String>,
}

/// The remote operations an SSH window needs from its host.
///
/// `report` is called from the connection's worker thread as the connection
/// moves through its states; the final `Connected`/`Failed` transition belongs
/// to the caller (`UiState`) once this method returns.
pub trait SshRemoteSession: Send + Sync {
    /// Probe the host, choose and install/verify the runtime, and start the
    /// remote server and tunnel.
    fn prepare_and_connect(
        &self,
        host: &HostEntry,
        report: &(dyn Fn(SshConnectionState) + Send + Sync),
    ) -> Result<SshRemoteReady, String>;

    /// Stop the remote Goble server started by [`Self::prepare_and_connect`]
    /// and close the SSH tunnel.
    fn stop_server(&self, host: &HostEntry, ready: &SshRemoteReady) -> Result<(), String>;

    /// Abort any ssh/scp child currently in flight for this session. Called
    /// when an SSH window closes or retries so an in-progress connection cannot
    /// keep running after its window is gone.
    fn cancel(&self) {}
}

/// Builds the remote daemon transport for a prepared SSH session.
///
/// Production uses [`TunnelRemoteConnector`], which pairs and connects to the
/// tunnel's local endpoint. Tests inject a connector (or leave it unset in the
/// legacy SSH-window fixtures) to prove the window wiring without a real host.
pub trait RemoteTransportConnector: Send + Sync {
    fn connect(&self, ready: &SshRemoteReady) -> Result<Arc<crate::remote_backend::RemoteBackend>, String>;
}

/// Production connector: pair with the worker through the SSH tunnel's local
/// endpoint and open the authenticated WebSocket transport there.
#[derive(Clone, Debug)]
pub struct TunnelRemoteConnector {
    pub timeout: Duration,
}

impl Default for TunnelRemoteConnector {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(10),
        }
    }
}

impl RemoteTransportConnector for TunnelRemoteConnector {
    fn connect(
        &self,
        ready: &SshRemoteReady,
    ) -> Result<Arc<crate::remote_backend::RemoteBackend>, String> {
        let Some(addr) = ready.tunnel_local_addr.as_deref() else {
            return Err(
                "the SSH tunnel did not expose a local endpoint for the remote daemon".to_string(),
            );
        };
        let addr = addr.trim();
        if addr.is_empty() {
            return Err("the SSH tunnel endpoint is empty".to_string());
        }
        let (backend, _pairing) =
            crate::remote_backend::connect_over_tunnel(addr, self.timeout)?;
        Ok(backend)
    }
}

/// One remote shell command execution.
pub trait SshRunner: Send + Sync {
    /// Run `script` on `host` through ssh and return its stdout. A non-zero
    /// exit or a spawn failure is an error with ssh's own words in it.
    fn run(&self, host: &HostEntry, script: &str) -> Result<String, String>;

    /// Copy a local runtime binary to `remote_path` on `host` with `scp`.
    fn copy(&self, host: &HostEntry, local: &Path, remote: &str) -> Result<(), String> {
        let _ = (host, local, remote);
        Err("this ssh transport does not support scp".to_string())
    }

    /// Abort every child this runner currently has in flight.
    fn cancel(&self) {}
}

/// Runs remote scripts with the local `ssh`/`scp` executables, each in its own
/// process group with a wall-clock timeout and a cancellation hook.
#[derive(Clone, Debug, Default)]
pub struct SystemSshRunner {
    active_cancellations: Arc<Mutex<Vec<Arc<AtomicBool>>>>,
}

impl SystemSshRunner {
    pub fn new() -> Self {
        Self::default()
    }

    fn timeout_for_script(script: &str) -> Duration {
        if script == STOP_SCRIPT {
            SSH_STOP_TIMEOUT
        } else if script == INSTALL_SCRIPT
            || script.contains("GOBLE_RUNTIME_INSTALLED:")
            || script.contains("GOBLE_HARNESS_INSTALLED")
        {
            SSH_INSTALL_TIMEOUT
        } else {
            SSH_COMMAND_TIMEOUT
        }
    }

    fn track_cancellation(&self) -> Arc<AtomicBool> {
        let flag = Arc::new(AtomicBool::new(false));
        self.active_cancellations
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(Arc::clone(&flag));
        flag
    }

    fn untrack_cancellation(&self, flag: &Arc<AtomicBool>) {
        self.active_cancellations
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .retain(|active| !Arc::ptr_eq(active, flag));
    }

    fn run_tool(
        &self,
        program: &str,
        argv: &[String],
        label: &str,
        timeout: Duration,
    ) -> Result<Output, String> {
        let cancel = self.track_cancellation();
        let mut cmd = Command::new(program);
        cmd.args(argv).stdin(Stdio::null());
        let result = run_command_with_input_cancellable(
            cmd,
            None,
            timeout,
            label,
            Some(cancel.as_ref()),
        );
        self.untrack_cancellation(&cancel);
        result.map_err(|error| format!("{label}: {error}"))
    }
}

impl SshRunner for SystemSshRunner {
    fn run(&self, host: &HostEntry, script: &str) -> Result<String, String> {
        let output = self.run_tool(
            "ssh",
            &ssh_argv(host, script),
            "ssh",
            Self::timeout_for_script(script),
        )?;
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&output.stderr);
        if output.status.success() {
            return Ok(stdout);
        }
        let message = stderr
            .lines()
            .chain(stdout.lines())
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("ssh exited non-zero");
        Err(message.to_string())
    }

    fn copy(&self, host: &HostEntry, local: &Path, remote: &str) -> Result<(), String> {
        let output = self.run_tool(
            "scp",
            &scp_argv(host, local, remote),
            "scp",
            SCP_COMMAND_TIMEOUT,
        )?;
        if output.status.success() {
            return Ok(());
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let message = stderr
            .lines()
            .chain(stdout.lines())
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("scp exited non-zero");
        Err(message.to_string())
    }

    fn cancel(&self) {
        for flag in self
            .active_cancellations
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .iter()
        {
            flag.store(true, AtomicOrdering::SeqCst);
        }
    }
}

/// Build the local `ssh` argv for `host` running `script` (batch mode, one
/// remote command argument). The entry's port, identity and account are
/// forwarded exactly as [`HostEntry::ssh_argv`] does for interactive panes,
/// without `-t`: the remote command is non-interactive.
pub fn ssh_argv(host: &HostEntry, script: &str) -> Vec<String> {
    let mut argv = vec![
        "-o".to_string(),
        "BatchMode=yes".to_string(),
        "-o".to_string(),
        "ConnectTimeout=10".to_string(),
    ];
    push_host_options(host, &mut argv);
    argv.push(host.host.clone());
    argv.push(script.to_string());
    argv
}

/// Build the local `scp` argv copying `local` to `remote` on `host`.
pub fn scp_argv(host: &HostEntry, local: &Path, remote: &str) -> Vec<String> {
    let mut argv = vec![
        "-o".to_string(),
        "BatchMode=yes".to_string(),
        "-o".to_string(),
        "ConnectTimeout=10".to_string(),
    ];
    if let Some(port) = host.port {
        argv.push("-P".to_string());
        argv.push(port.to_string());
    }
    if let Some(identity) = host
        .identity
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        argv.push("-i".to_string());
        argv.push(expand_tilde(identity));
    }
    argv.push(local.to_string_lossy().into_owned());
    let target = match host
        .user
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        Some(user) => format!("{user}@{}", host.host),
        None => host.host.clone(),
    };
    argv.push(format!("{target}:{remote}"));
    argv
}

fn push_host_options(host: &HostEntry, argv: &mut Vec<String>) {
    if let Some(port) = host.port {
        argv.push("-p".to_string());
        argv.push(port.to_string());
    }
    if let Some(identity) = host
        .identity
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        argv.push("-i".to_string());
        argv.push(expand_tilde(identity));
    }
    if let Some(user) = host
        .user
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        argv.push("-l".to_string());
        argv.push(user.to_string());
    }
}

/// Build the local `ssh` argv that keeps a tunnel forwarding
/// `local_port -> remote 127.0.0.1:8787` open for the lifetime of the window.
pub fn tunnel_ssh_argv(host: &HostEntry, local_port: u16) -> Vec<String> {
    let mut argv = vec![
        "-N".to_string(),
        "-o".to_string(),
        "BatchMode=yes".to_string(),
        "-o".to_string(),
        "ConnectTimeout=10".to_string(),
        "-o".to_string(),
        "ExitOnForwardFailure=yes".to_string(),
        "-o".to_string(),
        "ServerAliveInterval=15".to_string(),
        "-o".to_string(),
        "ServerAliveCountMax=3".to_string(),
    ];
    push_host_options(host, &mut argv);
    argv.push("-L".to_string());
    argv.push(format!("127.0.0.1:{local_port}:{REMOTE_BIND}"));
    argv.push(host.host.clone());
    argv
}

fn expand_tilde(value: &str) -> String {
    let Some(rest) = value.strip_prefix("~/") else {
        return value.to_string();
    };
    match std::env::var_os("HOME") {
        Some(home) => std::path::Path::new(&home)
            .join(rest)
            .to_string_lossy()
            .into_owned(),
        None => value.to_string(),
    }
}

// ---------------------------------------------------------------------------
// Runtime discovery, fingerprints and selection
// ---------------------------------------------------------------------------

/// Where a runtime binary came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeKind {
    /// A local development build (`target/{debug,release}/goblin` or override).
    Local,
    /// A release runtime bundled next to the installed app.
    Bundled,
    /// The published release downloaded on the remote host.
    ReleaseDownload,
    /// A runtime already installed on the remote host.
    RemoteInstalled,
}

impl RuntimeKind {
    pub fn source_label(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Bundled => "bundled",
            Self::ReleaseDownload => "release",
            Self::RemoteInstalled => "remote-installed",
        }
    }
}

/// One runtime candidate with the metadata used to compare it: version first,
/// then timestamp, then size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeCandidate {
    pub kind: RuntimeKind,
    /// Local path for a candidate this machine can upload with `scp`.
    pub path: Option<PathBuf>,
    /// Remote path reported by the probe for an installed runtime.
    pub remote_path: Option<String>,
    pub version: Option<String>,
    /// Build/source unix timestamp in seconds.
    pub modified: Option<u64>,
    pub size: Option<u64>,
    /// The sidecar's recorded origin (`local`, `release`, ...), when present.
    pub meta_source: Option<String>,
}

impl RuntimeCandidate {
    pub fn describe(&self) -> String {
        let location = self
            .path
            .as_ref()
            .map(|path| path.display().to_string())
            .or_else(|| self.remote_path.clone())
            .unwrap_or_else(|| self.kind.source_label().to_string());
        let version = self.version.as_deref().unwrap_or("unknown version");
        let modified = self
            .modified
            .map(|seconds| format!("mtime {seconds}"))
            .unwrap_or_else(|| "unknown mtime".to_string());
        format!(
            "{} runtime `{location}` ({version}, {modified}, {} bytes)",
            self.kind.source_label(),
            self.size.unwrap_or(0)
        )
    }
}

/// The fingerprint of an installed remote runtime, parsed from the probe.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemoteProbe {
    pub os: Option<String>,
    pub arch: Option<String>,
    pub installed: Option<RuntimeCandidate>,
}

impl RemoteProbe {
    /// Whether the remote host's OS/architecture matches this machine's local
    /// runtime binaries.
    pub fn compatible_with_local_host(&self) -> bool {
        let local_os = normalize_os(std::env::consts::OS);
        let local_arch = normalize_arch(std::env::consts::ARCH);
        let os_ok = self
            .os
            .as_deref()
            .map(|os| normalize_os(os) == local_os)
            .unwrap_or(true);
        let arch_ok = self
            .arch
            .as_deref()
            .map(|arch| normalize_arch(arch) == local_arch)
            .unwrap_or(true);
        os_ok && arch_ok
    }
}

fn normalize_os(value: &str) -> String {
    match value.trim().to_ascii_lowercase().as_str() {
        "darwin" | "macos" | "mac" => "macos".to_string(),
        other => other.to_string(),
    }
}

fn normalize_arch(value: &str) -> String {
    match value.trim().to_ascii_lowercase().as_str() {
        "x86_64" | "amd64" | "x64" => "x86_64".to_string(),
        "aarch64" | "arm64" | "armv8" => "aarch64".to_string(),
        other => other.to_string(),
    }
}

/// How the SSH session should obtain the remote runtime.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuntimeAction {
    /// Upload a local development runtime with SCP.
    Local(RuntimeCandidate),
    /// Upload the bundled release runtime with SCP.
    Bundled(RuntimeCandidate),
    /// Download the published release asset on the remote host.
    Release,
    /// Keep the runtime already installed on the remote host.
    KeepRemote(RuntimeCandidate),
}

/// The selected runtime plus the human-readable reason it was selected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeDecision {
    pub action: RuntimeAction,
    pub source_label: String,
    pub reason: String,
}

impl RuntimeDecision {
    fn new(action: RuntimeAction, reason: impl Into<String>) -> Self {
        let source_label = match &action {
            RuntimeAction::Local(_) => "local",
            RuntimeAction::Bundled(_) => "bundled",
            RuntimeAction::Release => "release",
            RuntimeAction::KeepRemote(_) => "remote-installed",
        };
        Self {
            action,
            source_label: source_label.to_string(),
            reason: reason.into(),
        }
    }

    /// The candidate path/source that will run remotely.
    pub fn describe(&self) -> String {
        match &self.action {
            RuntimeAction::Local(c) | RuntimeAction::Bundled(c) | RuntimeAction::KeepRemote(c) => {
                c.describe()
            }
            RuntimeAction::Release => "release download runtime".to_string(),
        }
    }
}

/// Where to look for local/bundled runtimes and how release metadata compares.
#[derive(Clone, Debug)]
pub struct RuntimeConfig {
    /// Local development runtime candidates (checked newest-first later).
    pub local_runtimes: Vec<PathBuf>,
    /// Bundled release runtime candidates next to the app.
    pub bundled_runtimes: Vec<PathBuf>,
    /// Whether this is a development build/checkout (local runtime wins).
    pub dev_build: bool,
    /// Optional published-release metadata for a "release is newer" comparison.
    pub release_version: Option<String>,
    pub release_modified: Option<u64>,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self::discover()
    }
}

impl RuntimeConfig {
    /// No local candidates: used by `RealSshRemote::with_runner` so tests keep
    /// exercising the transport scripts unless they explicitly set a runtime.
    pub fn disabled() -> Self {
        Self {
            local_runtimes: Vec::new(),
            bundled_runtimes: Vec::new(),
            dev_build: false,
            release_version: None,
            release_modified: None,
        }
    }

    /// A deterministic config for tests/previews: local/bundled candidates are
    /// explicit paths and no environment discovery happens.
    pub fn explicit(
        local_runtimes: Vec<PathBuf>,
        bundled_runtimes: Vec<PathBuf>,
        dev_build: bool,
    ) -> Self {
        Self {
            local_runtimes,
            bundled_runtimes,
            dev_build,
            release_version: None,
            release_modified: None,
        }
    }

    /// Discover local development and bundled release runtimes on this machine.
    pub fn discover() -> Self {
        let exe = std::env::current_exe().ok();
        let exe_in_target = exe
            .as_deref()
            .map(|path| path_is_cargo_target_build(path))
            .unwrap_or(false);
        let env_dev = matches!(
            std::env::var("GOBLE_DEV_RUNTIME").as_deref(),
            Ok("1") | Ok("true") | Ok("yes")
        );
        let dev_build = cfg!(debug_assertions) || exe_in_target || env_dev;

        let mut local: Vec<PathBuf> = Vec::new();
        if let Some(path) = env_path("GOBLE_LOCAL_RUNTIME") {
            local.push(path);
        }
        if let Some(target_dir) = std::env::var_os("CARGO_TARGET_DIR").filter(|value| !value.is_empty()) {
            let target = PathBuf::from(target_dir);
            local.push(target.join("debug").join(HARNESS_BINARY));
            local.push(target.join("release").join(HARNESS_BINARY));
        }
        if let Some(exe) = exe.as_deref() {
            if exe_in_target {
                if let Some(parent) = exe.parent() {
                    local.push(parent.join(HARNESS_BINARY));
                }
                if let Some(target_root) = cargo_target_root(exe) {
                    local.push(target_root.join("debug").join(HARNESS_BINARY));
                    local.push(target_root.join("release").join(HARNESS_BINARY));
                }
            }
        }
        // In a development build the compile-time workspace root still points
        // at the checkout, so target/{debug,release}/goblin are candidates even
        // when the current executable was moved out of target.
        if dev_build {
            let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
            if let Some(workspace) = manifest_dir.ancestors().nth(2) {
                local.push(workspace.join("target").join("debug").join(HARNESS_BINARY));
                local.push(workspace.join("target").join("release").join(HARNESS_BINARY));
            }
            if let Ok(cwd) = std::env::current_dir() {
                for dir in cwd.ancestors().take(4) {
                    if dir.join("Cargo.toml").is_file() {
                        local.push(dir.join("target").join("debug").join(HARNESS_BINARY));
                        local.push(dir.join("target").join("release").join(HARNESS_BINARY));
                        break;
                    }
                }
            }
        }

        let mut bundled: Vec<PathBuf> = Vec::new();
        if let Some(path) = env_path("GOBLE_BUNDLED_RUNTIME") {
            bundled.push(path);
        }
        if let Some(exe) = exe.as_deref() {
            if !exe_in_target {
                if let Some(parent) = exe.parent() {
                    bundled.push(parent.join(HARNESS_BINARY));
                    bundled.push(parent.join("goblin-worker"));
                }
            }
        }
        local = dedup_paths(local);
        bundled = dedup_paths(bundled);
        Self {
            local_runtimes: local,
            bundled_runtimes: bundled,
            dev_build,
            release_version: std::env::var("GOBLE_RELEASE_RUNTIME_VERSION")
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty()),
            release_modified: std::env::var("GOBLE_RELEASE_RUNTIME_MTIME")
                .ok()
                .and_then(|value| value.trim().parse::<u64>().ok()),
        }
    }
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn dedup_paths(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = std::collections::HashSet::new();
    paths
        .into_iter()
        .filter(|path| seen.insert(path.clone()))
        .collect()
}

fn path_is_cargo_target_build(path: &Path) -> bool {
    let mut components = path
        .components()
        .filter_map(|component| component.as_os_str().to_str())
        .collect::<Vec<_>>();
    let Some(last) = components.pop() else {
        return false;
    };
    let _ = last;
    let Some(parent) = components.last().copied() else {
        return false;
    };
    matches!(parent, "debug" | "release") && components.iter().any(|part| *part == "target")
}

fn cargo_target_root(path: &Path) -> Option<PathBuf> {
    let components = path.components().collect::<Vec<_>>();
    for (index, component) in components.iter().enumerate() {
        if component.as_os_str() == "target" {
            let mut root = PathBuf::new();
            for c in &components[..=index] {
                root.push(c.as_os_str());
            }
            return Some(root);
        }
    }
    None
}

/// Compare two runtime candidates: version first (semver-ish), then timestamp,
/// then size. Equal means caller tie-breaks by policy (dev prefers local).
pub fn compare_runtime(a: &RuntimeCandidate, b: &RuntimeCandidate) -> Ordering {
    if let (Some(va), Some(vb)) = (parse_version_key(a.version.as_deref()), parse_version_key(b.version.as_deref())) {
        match va.cmp(&vb) {
            Ordering::Equal => {}
            ord => return ord,
        }
    }
    if let (Some(ma), Some(mb)) = (a.modified, b.modified) {
        match ma.cmp(&mb) {
            Ordering::Equal => {}
            ord => return ord,
        }
    }
    if let (Some(sa), Some(sb)) = (a.size, b.size) {
        match sa.cmp(&sb) {
            Ordering::Equal => {}
            ord => return ord,
        }
    }
    Ordering::Equal
}

fn parse_version_key(version: Option<&str>) -> Option<Vec<u64>> {
    let text = version?.trim();
    let token = find_version_token(text)?;
    let mut parts = token
        .split('.')
        .map(|part| part.parse::<u64>().ok())
        .collect::<Option<Vec<_>>>()?;
    if parts.is_empty() {
        return None;
    }
    while parts.len() < 3 {
        parts.push(0);
    }
    Some(parts)
}

fn find_version_token(text: &str) -> Option<String> {
    for raw in text.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '(' | ')' | '[' | ']')) {
        let token = raw.trim().trim_start_matches(['v', 'V']);
        if token.is_empty() {
            continue;
        }
        let core = token.split(['+', '-']).next().unwrap_or("");
        if core.is_empty() {
            continue;
        }
        if !core
            .split('.')
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
        {
            continue;
        }
        if core.matches('.').count() >= 1 {
            return Some(core.to_string());
        }
    }
    None
}

/// Read a local runtime's fingerprint (size, mtime, version via `--version`).
pub fn inspect_local_runtime(path: &Path, kind: RuntimeKind) -> Option<RuntimeCandidate> {
    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_file() {
        return None;
    }
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs());
    let version = local_runtime_version(path);
    Some(RuntimeCandidate {
        kind,
        path: Some(path.to_path_buf()),
        remote_path: None,
        version,
        modified,
        size: Some(metadata.len()),
        meta_source: None,
    })
}

fn local_runtime_version(path: &Path) -> Option<String> {
    let mut cmd = Command::new(path);
    cmd.arg("--version").stdin(Stdio::null());
    let output =
        run_command_with_timeout(cmd, LOCAL_VERSION_TIMEOUT, "goblin --version").ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    find_version_token(&text).or_else(|| {
        let stderr = String::from_utf8_lossy(&output.stderr);
        find_version_token(&stderr)
    })
}

/// Pick the newest candidate from `paths` that is compatible with the remote
/// host's OS/architecture.
pub fn best_local_candidate(
    paths: &[PathBuf],
    kind: RuntimeKind,
    probe: &RemoteProbe,
    log_skips: bool,
) -> Option<RuntimeCandidate> {
    let mut best: Option<RuntimeCandidate> = None;
    for path in paths {
        let Some(candidate) = inspect_local_runtime(path, kind) else {
            continue;
        };
        if !probe.compatible_with_local_host() {
            if log_skips {
                log::info!(
                    target: "goble::ssh_remote",
                    "skipping {} runtime {}: local host platform does not match remote {} {}",
                    kind.source_label(),
                    path.display(),
                    probe.os.as_deref().unwrap_or("?"),
                    probe.arch.as_deref().unwrap_or("?")
                );
            }
            continue;
        }
        let replace = match &best {
            None => true,
            Some(current) => compare_runtime(&candidate, current) == Ordering::Greater,
        };
        if replace {
            best = Some(candidate);
        }
    }
    best
}

/// Choose which runtime to push/use. Pure so tests can cover every branch.
pub fn choose_runtime(
    remote: &RemoteProbe,
    local: Option<&RuntimeCandidate>,
    bundled: Option<&RuntimeCandidate>,
    dev_build: bool,
    release_meta: Option<&RuntimeCandidate>,
) -> RuntimeDecision {
    // The release side: whichever of the installed remote runtime and the
    // bundled release runtime is newer, plus an explicit release download
    // candidate if its metadata says it is newer still.
    let mut release_best: Option<RuntimeCandidate> = None;
    let mut release_note = "";
    match (&remote.installed, bundled) {
        (Some(installed), Some(bundled_candidate)) => {
            if compare_runtime(bundled_candidate, installed) == Ordering::Greater {
                release_best = Some(bundled_candidate.clone());
                release_note = "bundled release runtime is newer than the installed remote runtime";
            } else {
                release_best = Some(installed.clone());
                release_note = "installed remote runtime is newer than or equal to the bundled runtime";
            }
        }
        (Some(installed), None) => {
            release_best = Some(installed.clone());
            release_note = "installed remote runtime is the newest release runtime";
        }
        (None, Some(bundled_candidate)) => {
            release_best = Some(bundled_candidate.clone());
            release_note = "bundled release runtime is available";
        }
        (None, None) => {}
    }
    if let Some(meta) = release_meta {
        let replace = match &release_best {
            None => true,
            Some(current) => compare_runtime(meta, current) == Ordering::Greater,
        };
        if replace {
            release_best = Some(meta.clone());
            release_note = "published release metadata reports a newer runtime";
        }
    }

    if let Some(local_candidate) = local {
        // Reconnecting must not reinstall the runtime every time. Even in a
        // development build, a remote host that already holds the same (or a
        // newer) runtime version is kept and only its server is started; the
        // local runtime is uploaded only when it is genuinely newer or missing.
        if dev_build {
            if let Some(installed) = &remote.installed {
                if compare_runtime(local_candidate, installed) != Ordering::Greater {
                    let reason = format!(
                        "installed remote runtime is current ({}); skipping the local upload ({})",
                        installed.describe(),
                        local_candidate.describe()
                    );
                    return decision_for_release(installed, reason);
                }
            }
            let reason = match &release_best {
                Some(release_candidate) => format!(
                    "development build pushes the newer local runtime ({}; release side: {})",
                    local_candidate.describe(),
                    release_candidate.describe()
                ),
                None => format!(
                    "development build pushes the local runtime ({})",
                    local_candidate.describe()
                ),
            };
            return RuntimeDecision::new(RuntimeAction::Local(local_candidate.clone()), reason);
        }
        let prefer_local = match &release_best {
            None => true,
            Some(release_candidate) => {
                compare_runtime(local_candidate, release_candidate) == Ordering::Greater
            }
        };
        if prefer_local {
            let reason = format!(
                "local runtime is newer than the installed/release runtime ({} vs {})",
                local_candidate.describe(),
                release_best
                    .as_ref()
                    .map(RuntimeCandidate::describe)
                    .unwrap_or_else(|| "none".to_string())
            );
            return RuntimeDecision::new(RuntimeAction::Local(local_candidate.clone()), reason);
        }
        let release_candidate = release_best.expect("prefer_local is false only with release_best");
        let reason = format!(
            "installed/release runtime is newer than the local runtime ({} vs {})",
            release_candidate.describe(),
            local_candidate.describe()
        );
        return decision_for_release(&release_candidate, reason);
    }

    if let Some(release_candidate) = release_best {
        let reason = if let Some(source) = release_candidate.meta_source.as_deref() {
            format!("{release_note}; runtime was installed from {source} ({})", release_candidate.describe())
        } else {
            format!("{release_note} ({})", release_candidate.describe())
        };
        return decision_for_release(&release_candidate, reason);
    }

    RuntimeDecision::new(
        RuntimeAction::Release,
        "no compatible local runtime or installed runtime found; downloading the release runtime",
    )
}

fn decision_for_release(candidate: &RuntimeCandidate, reason: String) -> RuntimeDecision {
    let action = match candidate.kind {
        RuntimeKind::RemoteInstalled => RuntimeAction::KeepRemote(candidate.clone()),
        RuntimeKind::Bundled => RuntimeAction::Bundled(candidate.clone()),
        RuntimeKind::ReleaseDownload => RuntimeAction::Release,
        RuntimeKind::Local => RuntimeAction::Local(candidate.clone()),
    };
    RuntimeDecision::new(action, reason)
}

/// Parse the probe script's line-oriented output.
pub fn parse_remote_probe(output: &str) -> RemoteProbe {
    let mut values: BTreeMap<String, String> = BTreeMap::new();
    let ready = output.contains(HARNESS_READY_MARKER);
    let missing = output.contains(HARNESS_MISSING_MARKER);
    for line in output.lines() {
        if let Some((key, value)) = line.split_once('=') {
            values.insert(key.trim().to_string(), value.trim().to_string());
        }
    }
    let installed_flag = match values.get("GOBLE_INSTALLED").map(String::as_str) {
        Some("1") => true,
        Some("0") => false,
        _ => ready && !missing,
    };
    let installed = if installed_flag {
        let meta_version = values
            .get("GOBLE_INSTALLED_META_version")
            .filter(|value| !value.is_empty());
        let version = meta_version
            .and_then(|value| find_version_token(value))
            .or_else(|| {
                values
                    .get("GOBLE_INSTALLED_VERSION")
                    .and_then(|value| find_version_token(value))
            });
        let meta_modified = values
            .get("GOBLE_INSTALLED_META_modified")
            .and_then(|value| value.parse::<u64>().ok());
        let file_modified = values
            .get("GOBLE_INSTALLED_MTIME")
            .and_then(|value| value.parse::<u64>().ok());
        let meta_size = values
            .get("GOBLE_INSTALLED_META_size")
            .and_then(|value| value.parse::<u64>().ok());
        let file_size = values
            .get("GOBLE_INSTALLED_SIZE")
            .and_then(|value| value.parse::<u64>().ok());
        let meta_source = values
            .get("GOBLE_INSTALLED_META_source")
            .filter(|value| !value.is_empty())
            .cloned();
        Some(RuntimeCandidate {
            kind: RuntimeKind::RemoteInstalled,
            path: None,
            remote_path: values.get("GOBLE_INSTALLED_PATH").cloned().or_else(|| {
                Some(format!("{REMOTE_DIR}/{HARNESS_BINARY}"))
            }),
            version,
            modified: meta_modified.or(file_modified),
            size: meta_size.or(file_size),
            meta_source,
        })
    } else {
        None
    };
    RemoteProbe {
        os: values.get("GOBLE_PROBE_OS").cloned(),
        arch: values.get("GOBLE_PROBE_ARCH").cloned(),
        installed,
    }
}

/// Build the install script for a runtime uploaded with `scp` to
/// [`REMOTE_SCP_UPLOAD_PATH`]. It stops only our previously-started Goble
/// server (never sshd/host), replaces the binary atomically and records its
/// metadata for later comparison.
pub fn install_uploaded_script(candidate: &RuntimeCandidate, source: &str) -> String {
    let meta_modified = candidate.modified.unwrap_or(0);
    let meta_size = candidate.size.unwrap_or(0);
    let meta_version = candidate.version.clone().unwrap_or_default();
    format!(
        r##"set -e
dir="$HOME/.goble/remote"
mkdir -p "$dir" "$dir/workspaces"
if [ -f "$dir/goble-server.pid" ]; then
  pid=$(cat "$dir/goble-server.pid" 2>/dev/null || true)
  if [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null; then
    exe=$(readlink "/proc/$pid/exe" 2>/dev/null || true)
    base=$(basename "$exe" 2>/dev/null || true)
    cmd=$(tr '\0' ' ' < "/proc/$pid/cmdline" 2>/dev/null || true)
    case "$base" in
      sshd|sshd-session|ssh) ;;
      goblin|goblin-worker)
        kill "$pid" 2>/dev/null || true
        n=0
        while kill -0 "$pid" 2>/dev/null && [ "$n" -lt 50 ]; do sleep 0.1; n=$((n+1)); done
        kill -9 "$pid" 2>/dev/null || true
        ;;
      *)
        case "$cmd" in
          *sshd*|*"ssh "*) ;;
          *goblin*|*goble*)
            kill "$pid" 2>/dev/null || true
            n=0
            while kill -0 "$pid" 2>/dev/null && [ "$n" -lt 50 ]; do sleep 0.1; n=$((n+1)); done
            kill -9 "$pid" 2>/dev/null || true
            ;;
        esac
        ;;
    esac
  fi
  rm -f "$dir/goble-server.pid"
fi
if [ ! -f "$dir/goblin.new" ]; then
  echo "uploaded runtime is missing at $dir/goblin.new" >&2
  exit 1
fi
chmod +x "$dir/goblin.new"
mv -f "$dir/goblin.new" "$dir/goblin"
cat > "$dir/runtime.meta" <<'GOBLE_META'
source={source}
version={version}
modified={modified}
size={size}
GOBLE_META
echo "GOBLE_RUNTIME_INSTALLED:{source}"
"##,
        source = source,
        version = meta_version,
        modified = meta_modified,
        size = meta_size,
    )
}

/// Resolve the default release asset name for a remote `uname -m` value.
pub fn release_asset_for_arch(arch: &str) -> Option<&'static str> {
    match normalize_arch(arch).as_str() {
        "x86_64" => Some("goblin-worker-x86_64_unknown_linux_gnu.tar.gz"),
        "aarch64" => Some("goblin-worker-aarch64_unknown_linux_gnu.tar.gz"),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Remote shell scripts
// ---------------------------------------------------------------------------

/// The probe script: report remote OS/arch and whether a runtime is installed,
/// with its version/timestamp/sidecar metadata, without changing the host.
pub const PROBE_SCRIPT: &str = r##"set -e
dir="$HOME/.goble/remote"
bin="$dir/goblin"
os=$(uname -s 2>/dev/null || echo unknown)
arch=$(uname -m 2>/dev/null || echo unknown)
echo "GOBLE_PROBE_OS=$os"
echo "GOBLE_PROBE_ARCH=$arch"
installed=""
if [ -x "$bin" ]; then
  installed="$bin"
elif command -v goblin >/dev/null 2>&1; then
  installed=$(command -v goblin)
fi
if [ -n "$installed" ]; then
  echo "GOBLE_HARNESS_READY"
  echo "GOBLE_INSTALLED=1"
  echo "GOBLE_INSTALLED_PATH=$installed"
  ver=$("$installed" --version 2>/dev/null | head -n 1 | tr -d '\r' || true)
  echo "GOBLE_INSTALLED_VERSION=$ver"
  file_mtime=$( (stat -c %Y "$installed" 2>/dev/null || stat -f %m "$installed" 2>/dev/null || true) )
  file_size=$( (stat -c %s "$installed" 2>/dev/null || stat -f %z "$installed" 2>/dev/null || true) )
  echo "GOBLE_INSTALLED_MTIME=$file_mtime"
  echo "GOBLE_INSTALLED_SIZE=$file_size"
  meta="$dir/runtime.meta"
  if [ -f "$meta" ]; then
    for key in source version modified size; do
      val=$(sed -n "s/^${key}=//p" "$meta" | head -n 1 | tr -d '\r' || true)
      echo "GOBLE_INSTALLED_META_${key}=$val"
    done
  fi
else
  echo "GOBLE_HARNESS_MISSING"
  echo "GOBLE_INSTALLED=0"
fi"##;

/// Ensure the remote install directory exists (run before SCP).
pub const PREPARE_DIR_SCRIPT: &str = r##"set -e
dir="$HOME/.goble/remote"
mkdir -p "$dir" "$dir/workspaces"
echo "GOBLE_REMOTE_DIR_READY""##;

/// The release install script: stop only our old Goble server process, fetch
/// the published `goblin` worker for the remote architecture (tar.gz asset or
/// a raw `GOBLE_REMOTE_HARNESS_URL` binary), install it under the remote dir
/// and record its sidecar metadata.
pub const INSTALL_SCRIPT: &str = r##"set -e
dir="$HOME/.goble/remote"
mkdir -p "$dir" "$dir/workspaces"
if [ -f "$dir/goble-server.pid" ]; then
  pid=$(cat "$dir/goble-server.pid" 2>/dev/null || true)
  if [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null; then
    exe=$(readlink "/proc/$pid/exe" 2>/dev/null || true)
    base=$(basename "$exe" 2>/dev/null || true)
    cmd=$(tr '\0' ' ' < "/proc/$pid/cmdline" 2>/dev/null || true)
    case "$base" in
      sshd|sshd-session|ssh) ;;
      goblin|goblin-worker)
        kill "$pid" 2>/dev/null || true
        n=0
        while kill -0 "$pid" 2>/dev/null && [ "$n" -lt 50 ]; do sleep 0.1; n=$((n+1)); done
        kill -9 "$pid" 2>/dev/null || true
        ;;
      *)
        case "$cmd" in
          *sshd*|*"ssh "*) ;;
          *goblin*|*goble*)
            kill "$pid" 2>/dev/null || true
            n=0
            while kill -0 "$pid" 2>/dev/null && [ "$n" -lt 50 ]; do sleep 0.1; n=$((n+1)); done
            kill -9 "$pid" 2>/dev/null || true
            ;;
        esac
        ;;
    esac
  fi
  rm -f "$dir/goble-server.pid"
fi
arch=$(uname -m 2>/dev/null || echo unknown)
case "$arch" in
  x86_64|amd64) asset="goblin-worker-x86_64_unknown_linux_gnu.tar.gz" ;;
  aarch64|arm64) asset="goblin-worker-aarch64_unknown_linux_gnu.tar.gz" ;;
  *)
    echo "unsupported remote architecture: $arch" >&2
    exit 1
    ;;
esac
url="${GOBLE_REMOTE_HARNESS_URL:-https://github.com/AdrianTuci1/goble/releases/latest/download/$asset}"
rm -f "$dir/goblin.new" "$dir/goblin.tar.gz"
case "$url" in
  *.tar.gz|*.tgz)
    curl -fsSL --connect-timeout 15 --max-time 180 "$url" -o "$dir/goblin.tar.gz"
    tar -xzf "$dir/goblin.tar.gz" -C "$dir" goblin
    rm -f "$dir/goblin.tar.gz"
    chmod +x "$dir/goblin"
    ;;
  *)
    curl -fsSL --connect-timeout 15 --max-time 180 "$url" -o "$dir/goblin.new"
    chmod +x "$dir/goblin.new"
    mv -f "$dir/goblin.new" "$dir/goblin"
    ;;
esac
ver=$("$dir/goblin" --version 2>/dev/null | head -n 1 | tr -d '\r' || true)
size=$( (stat -c %s "$dir/goblin" 2>/dev/null || stat -f %z "$dir/goblin" 2>/dev/null || true) )
modified=$(date +%s 2>/dev/null || echo 0)
cat > "$dir/runtime.meta" <<GOBLE_META
source=release
version=$ver
modified=$modified
size=$size
url=$url
GOBLE_META
echo "GOBLE_INSTALLED_VERSION=$ver"
echo "GOBLE_HARNESS_INSTALLED""##;

/// The start script: start the remote server in the background with its pid in
/// `$dir/goble-server.pid` and data under `$dir` (never `/var/goblin`), wait
/// for `/health`, and leave an already-running server alone.
pub const START_SCRIPT: &str = r##"set -e
dir="$HOME/.goble/remote"
mkdir -p "$dir" "$dir/workspaces"
pid_file="$dir/goble-server.pid"
bin="$dir/goblin"
if [ -f "$pid_file" ]; then
  pid=$(cat "$pid_file" 2>/dev/null || true)
  if [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null; then
    exe=$(readlink "/proc/$pid/exe" 2>/dev/null || true)
    base=$(basename "$exe" 2>/dev/null || true)
    cmd=$(tr '\0' ' ' < "/proc/$pid/cmdline" 2>/dev/null || true)
    case "$base $cmd" in
      *sshd*) ;;
      *goblin*|*goble*)
        echo "GOBLE_SERVER_RUNNING:$pid"
        exit 0
        ;;
    esac
  fi
  rm -f "$pid_file"
fi
if [ ! -x "$bin" ]; then
  if command -v goblin >/dev/null 2>&1; then
    bin=$(command -v goblin)
  elif command -v goble >/dev/null 2>&1; then
    bin=$(command -v goble)
  else
    echo "no remote harness binary found" >&2
    exit 1
  fi
fi
export GOBLIN_REQUIRE_AUTH=1
nohup "$bin" --mode=local --bind=127.0.0.1:8787 \
  --workspace-root "$dir/workspaces" \
  --task-store "$dir/tasks.db" \
  --vault-path "$dir/vault.json" \
  --pid-file "$dir/goblin.pid" \
  --log-file "$dir/goblin.log" \
  </dev/null > "$dir/goble-server.log" 2>&1 &
pid=$!
echo "$pid" > "$pid_file"
if command -v curl >/dev/null 2>&1; then
  n=0
  ok=0
  while [ "$n" -lt 50 ]; do
    if ! kill -0 "$pid" 2>/dev/null; then
      echo "GOBLE_SERVER_FAILED: process exited" >&2
      tail -n 25 "$dir/goble-server.log" >&2 || true
      rm -f "$pid_file"
      exit 1
    fi
    if curl -fsS --max-time 1 "http://127.0.0.1:8787/health" >/dev/null 2>&1; then
      ok=1
      break
    fi
    sleep 0.2
    n=$((n + 1))
  done
  if [ "$ok" -ne 1 ]; then
    echo "GOBLE_SERVER_TIMEOUT: server did not answer /health" >&2
    tail -n 25 "$dir/goble-server.log" >&2 || true
    exit 1
  fi
else
  sleep 1
  if ! kill -0 "$pid" 2>/dev/null; then
    echo "GOBLE_SERVER_FAILED: process exited" >&2
    tail -n 25 "$dir/goble-server.log" >&2 || true
    rm -f "$pid_file"
    exit 1
  fi
fi
echo "GOBLE_SERVER_STARTED:$pid""##;

/// The stop script: stop ONLY the remote Goble server process recorded in the
/// pid file (or the exact installed goblin server binary), never sshd, the SSH
/// tunnel or anything else on the host.
pub const STOP_SCRIPT: &str = r##"dir="$HOME/.goble/remote"
pid_file="$dir/goble-server.pid"
is_our_goblin() {
  p="$1"
  [ -n "$p" ] || return 1
  kill -0 "$p" 2>/dev/null || return 1
  exe=$(readlink "/proc/$p/exe" 2>/dev/null || true)
  base=$(basename "$exe" 2>/dev/null || true)
  case "$base" in
    sshd|sshd-session|ssh) return 1 ;;
    goblin|goblin-worker) return 0 ;;
  esac
  cmd=$(tr '\0' ' ' < "/proc/$p/cmdline" 2>/dev/null || true)
  case "$cmd" in
    *sshd*|*"ssh "*|*"ssh -"*) return 1 ;;
    *"$dir/goblin"*) return 0 ;;
    *"goblin --mode=local"*|*"goblin --bind"*) return 0 ;;
  esac
  comm=$(ps -p "$p" -o comm= 2>/dev/null | tr -d ' ' || true)
  comm_base=$(basename "$comm" 2>/dev/null || true)
  case "$comm_base" in
    sshd|sshd-session|ssh) return 1 ;;
    goblin|goblin-worker) return 0 ;;
  esac
  return 1
}
if [ -f "$pid_file" ]; then
  pid=$(cat "$pid_file" 2>/dev/null || true)
  if is_our_goblin "$pid"; then
    kill "$pid" 2>/dev/null || true
    n=0
    while kill -0 "$pid" 2>/dev/null && [ "$n" -lt 50 ]; do sleep 0.1; n=$((n+1)); done
    if kill -0 "$pid" 2>/dev/null; then kill -9 "$pid" 2>/dev/null || true; fi
  fi
  rm -f "$pid_file"
fi
if command -v ps >/dev/null 2>&1; then
  ps -eo pid=,args= 2>/dev/null | while read -r p args; do
    case "$args" in
      "$dir/goblin "*|"$dir/goblin")
        if is_our_goblin "$p"; then kill "$p" 2>/dev/null || true; fi
        ;;
    esac
  done
fi
echo "GOBLE_SERVER_STOPPED""##;

// ---------------------------------------------------------------------------
// SSH tunnel
// ---------------------------------------------------------------------------

/// A live SSH tunnel that must be closed when the remote window is dismissed.
pub trait SshTunnel: Send + Sync {
    fn close(&self);
    fn is_open(&self) -> bool;
    fn local_addr(&self) -> Option<String>;
}

/// A no-op tunnel for transport tests/previews that do not run a real ssh.
pub struct NullTunnel {
    open: AtomicBool,
    local_addr: Option<String>,
}

impl NullTunnel {
    pub fn new(local_addr: Option<String>) -> Self {
        Self {
            open: AtomicBool::new(true),
            local_addr,
        }
    }
}

impl SshTunnel for NullTunnel {
    fn close(&self) {
        self.open.store(false, AtomicOrdering::SeqCst);
    }

    fn is_open(&self) -> bool {
        self.open.load(AtomicOrdering::SeqCst)
    }

    fn local_addr(&self) -> Option<String> {
        self.local_addr.clone()
    }
}

impl Drop for NullTunnel {
    fn drop(&mut self) {
        self.close();
    }
}

/// Opens the persistent SSH tunnel for a remote session.
pub trait SshTunnelOpener: Send + Sync {
    fn open(&self, host: &HostEntry) -> Result<Arc<dyn SshTunnel>, String>;
}

/// Default opener used by `RealSshRemote::with_runner` tests: records nothing,
/// opens a local no-op tunnel.
#[derive(Default)]
pub struct NoopTunnelOpener;

impl SshTunnelOpener for NoopTunnelOpener {
    fn open(&self, _host: &HostEntry) -> Result<Arc<dyn SshTunnel>, String> {
        Ok(Arc::new(NullTunnel::new(None)))
    }
}

/// A real `ssh -N -L ...` tunnel child process.
pub struct SystemSshTunnel {
    child: Mutex<Option<ProcessGroupChild>>,
    open: AtomicBool,
    local_addr: String,
}

impl SshTunnel for SystemSshTunnel {
    fn close(&self) {
        if !self.open.swap(false, AtomicOrdering::SeqCst) {
            return;
        }
        let mut slot = self.child.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(mut child) = slot.take() {
            child.kill_and_reap();
        }
    }

    fn is_open(&self) -> bool {
        self.open.load(AtomicOrdering::SeqCst)
    }

    fn local_addr(&self) -> Option<String> {
        Some(self.local_addr.clone())
    }
}

impl Drop for SystemSshTunnel {
    fn drop(&mut self) {
        self.close();
    }
}

/// Opens real SSH port-forwarding tunnels with the local `ssh` executable.
#[derive(Default)]
pub struct SystemSshTunnelOpener;

impl SshTunnelOpener for SystemSshTunnelOpener {
    fn open(&self, host: &HostEntry) -> Result<Arc<dyn SshTunnel>, String> {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .map_err(|error| format!("allocate local tunnel port: {error}"))?;
        let local_port = listener
            .local_addr()
            .map_err(|error| format!("read local tunnel port: {error}"))?
            .port();
        drop(listener);
        let mut cmd = Command::new("ssh");
        cmd.args(tunnel_ssh_argv(host, local_port))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut child = ProcessGroupChild::spawn(&mut cmd)
            .map_err(|error| format!("spawn ssh tunnel: {error}"))?;
        // Catch an immediately-failing forward (bad key, port already taken).
        std::thread::sleep(Duration::from_millis(120));
        if let Ok(Some(status)) = child.try_wait() {
            return Err(format!("ssh tunnel exited early: {status}"));
        }
        Ok(Arc::new(SystemSshTunnel {
            child: Mutex::new(Some(child)),
            open: AtomicBool::new(true),
            local_addr: format!("127.0.0.1:{local_port}"),
        }))
    }
}

// ---------------------------------------------------------------------------
// Production session
// ---------------------------------------------------------------------------

/// What a successful install in this connection session put on the remote
/// host, so a retry/reconnect in the same session skips the upload/download.
#[derive(Clone, Debug)]
struct SessionInstall {
    source: String,
    version: Option<String>,
    modified: Option<u64>,
    size: Option<u64>,
}

fn host_session_key(host: &HostEntry) -> String {
    format!(
        "{}@{}:{}",
        host.user.as_deref().unwrap_or(""),
        host.host,
        host.port.map(|port| port.to_string()).unwrap_or_default()
    )
}

/// The production remote session: runs the scripts through `ssh`/`scp` and
/// keeps the SSH tunnel open until `stop_server` closes it.
pub struct RealSshRemote {
    runner: Arc<dyn SshRunner>,
    runtime: RuntimeConfig,
    tunnel_opener: Arc<dyn SshTunnelOpener>,
    tunnel: Arc<Mutex<Option<Arc<dyn SshTunnel>>>>,
    installed_session: Arc<Mutex<BTreeMap<String, SessionInstall>>>,
}

impl Clone for RealSshRemote {
    fn clone(&self) -> Self {
        Self {
            runner: Arc::clone(&self.runner),
            runtime: self.runtime.clone(),
            tunnel_opener: Arc::clone(&self.tunnel_opener),
            tunnel: Arc::clone(&self.tunnel),
            installed_session: Arc::clone(&self.installed_session),
        }
    }
}

impl Default for RealSshRemote {
    fn default() -> Self {
        Self::new()
    }
}

impl RealSshRemote {
    pub fn new() -> Self {
        Self {
            runner: Arc::new(SystemSshRunner::new()),
            runtime: RuntimeConfig::discover(),
            tunnel_opener: Arc::new(SystemSshTunnelOpener),
            tunnel: Arc::new(Mutex::new(None)),
            installed_session: Arc::new(Mutex::new(BTreeMap::new())),
        }
    }

    /// A session with a custom transport and no local runtime discovery, so
    /// script-flow tests are deterministic.
    pub fn with_runner(runner: Arc<dyn SshRunner>) -> Self {
        Self {
            runner,
            runtime: RuntimeConfig::disabled(),
            tunnel_opener: Arc::new(NoopTunnelOpener),
            tunnel: Arc::new(Mutex::new(None)),
            installed_session: Arc::new(Mutex::new(BTreeMap::new())),
        }
    }

    /// A session with an explicit transport and explicit runtime candidates.
    pub fn with_runner_and_runtime(
        runner: Arc<dyn SshRunner>,
        runtime: RuntimeConfig,
    ) -> Self {
        Self {
            runner,
            runtime,
            tunnel_opener: Arc::new(NoopTunnelOpener),
            tunnel: Arc::new(Mutex::new(None)),
            installed_session: Arc::new(Mutex::new(BTreeMap::new())),
        }
    }

    /// Override the tunnel opener (tests use a recording/fake tunnel).
    pub fn with_tunnel_opener(mut self, opener: Arc<dyn SshTunnelOpener>) -> Self {
        self.tunnel_opener = opener;
        self
    }

    pub fn runtime_config(&self) -> &RuntimeConfig {
        &self.runtime
    }

    fn close_tunnel(&self) {
        let taken = self
            .tunnel
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        if let Some(tunnel) = taken {
            tunnel.close();
        }
    }

    fn remember_session_install(&self, host_key: &str, install: SessionInstall) {
        self.installed_session
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(host_key.to_string(), install);
    }

    fn release_meta_candidate(&self) -> Option<RuntimeCandidate> {
        if self.runtime.release_version.is_none()
            && self.runtime.release_modified.is_none()
        {
            return None;
        }
        Some(RuntimeCandidate {
            kind: RuntimeKind::ReleaseDownload,
            path: None,
            remote_path: None,
            version: self.runtime.release_version.clone(),
            modified: self.runtime.release_modified,
            size: None,
            meta_source: Some("release".to_string()),
        })
    }
}

impl SshRemoteSession for RealSshRemote {
    fn prepare_and_connect(
        &self,
        host: &HostEntry,
        report: &(dyn Fn(SshConnectionState) + Send + Sync),
    ) -> Result<SshRemoteReady, String> {
        report(SshConnectionState::Connecting);
        let probe_output = self.runner.run(host, PROBE_SCRIPT)?;
        let probe = parse_remote_probe(&probe_output);
        let local = best_local_candidate(
            &self.runtime.local_runtimes,
            RuntimeKind::Local,
            &probe,
            true,
        );
        let bundled = best_local_candidate(
            &self.runtime.bundled_runtimes,
            RuntimeKind::Bundled,
            &probe,
            true,
        );
        let release_meta = self.release_meta_candidate();
        let mut decision = choose_runtime(
            &probe,
            local.as_ref(),
            bundled.as_ref(),
            self.runtime.dev_build,
            release_meta.as_ref(),
        );
        let session_key = host_session_key(host);
        let cached_install = self
            .installed_session
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&session_key)
            .cloned();
        let skip_install = match (&decision.action, &cached_install) {
            (RuntimeAction::Local(c) | RuntimeAction::Bundled(c), Some(cached)) => {
                cached.source == decision.source_label
                    && cached.version == c.version
                    && cached.modified == c.modified
                    && cached.size == c.size
            }
            (RuntimeAction::Release, Some(cached)) => cached.source == "release",
            _ => false,
        };
        if skip_install {
            if let Some(cached) = cached_install {
                let candidate = RuntimeCandidate {
                    kind: RuntimeKind::RemoteInstalled,
                    path: None,
                    remote_path: Some(format!("{REMOTE_DIR}/{HARNESS_BINARY}")),
                    version: cached.version.clone(),
                    modified: cached.modified,
                    size: cached.size,
                    meta_source: Some(cached.source.clone()),
                };
                let reason = format!(
                    "runtime was already installed in this session ({}); skipping install and starting the server",
                    decision.source_label
                );
                decision = RuntimeDecision::new(RuntimeAction::KeepRemote(candidate), reason);
            }
        }
        let log_line = format!(
            "SSH {} runtime chosen: {} — {} (local={}, bundled={}, remote={})",
            host.host,
            decision.source_label,
            decision.reason,
            local
                .as_ref()
                .map(RuntimeCandidate::describe)
                .unwrap_or_else(|| "none".to_string()),
            bundled
                .as_ref()
                .map(RuntimeCandidate::describe)
                .unwrap_or_else(|| "none".to_string()),
            probe
                .installed
                .as_ref()
                .map(RuntimeCandidate::describe)
                .unwrap_or_else(|| "none".to_string()),
        );
        log::info!(target: "goble::ssh_remote", "{log_line}");

        match &decision.action {
            RuntimeAction::Local(candidate) => {
                let path = candidate
                    .path
                    .as_ref()
                    .ok_or_else(|| "local runtime has no local path".to_string())?;
                report(SshConnectionState::InstallingGoble);
                self.runner.run(host, PREPARE_DIR_SCRIPT)?;
                self.runner.copy(host, path, REMOTE_SCP_UPLOAD_PATH)?;
                let script = install_uploaded_script(candidate, "local");
                self.runner.run(host, &script)?;
                self.remember_session_install(
                    &session_key,
                    SessionInstall {
                        source: "local".to_string(),
                        version: candidate.version.clone(),
                        modified: candidate.modified,
                        size: candidate.size,
                    },
                );
            }
            RuntimeAction::Bundled(candidate) => {
                let path = candidate
                    .path
                    .as_ref()
                    .ok_or_else(|| "bundled runtime has no local path".to_string())?;
                report(SshConnectionState::InstallingGoble);
                self.runner.run(host, PREPARE_DIR_SCRIPT)?;
                self.runner.copy(host, path, REMOTE_SCP_UPLOAD_PATH)?;
                let script = install_uploaded_script(candidate, "bundled");
                self.runner.run(host, &script)?;
                self.remember_session_install(
                    &session_key,
                    SessionInstall {
                        source: "bundled".to_string(),
                        version: candidate.version.clone(),
                        modified: candidate.modified,
                        size: candidate.size,
                    },
                );
            }
            RuntimeAction::Release => {
                report(SshConnectionState::InstallingGoble);
                self.runner.run(host, INSTALL_SCRIPT)?;
                self.remember_session_install(
                    &session_key,
                    SessionInstall {
                        source: "release".to_string(),
                        version: self.runtime.release_version.clone(),
                        modified: self.runtime.release_modified,
                        size: None,
                    },
                );
            }
            RuntimeAction::KeepRemote(_) => {
                // The remote already runs the right/newer runtime: keep it and
                // just make sure its server is started.
            }
        }

        report(SshConnectionState::StartingServer);
        let started = self.runner.run(host, START_SCRIPT)?;
        if !started.contains("GOBLE_SERVER_RUNNING") && !started.contains("GOBLE_SERVER_STARTED") {
            return Err(format!(
                "remote Goble server did not start: {}",
                started.trim()
            ));
        }
        let tunnel = match self.tunnel_opener.open(host) {
            Ok(tunnel) => tunnel,
            Err(error) => {
                // Do not leave a started remote server behind if the tunnel fails.
                let _ = self.runner.run(host, STOP_SCRIPT);
                return Err(format!("open SSH tunnel: {error}"));
            }
        };
        let tunnel_local_addr = tunnel.local_addr();
        *self
            .tunnel
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = Some(tunnel);
        Ok(SshRemoteReady {
            install_dir: "/home/$USER/.goble/remote".to_string(),
            harness: HARNESS_BINARY.to_string(),
            pid_file: "$HOME/.goble/remote/goble-server.pid".to_string(),
            runtime_source: decision.source_label.clone(),
            runtime_reason: decision.reason.clone(),
            tunnel_local_addr,
        })
    }

    fn stop_server(&self, host: &HostEntry, ready: &SshRemoteReady) -> Result<(), String> {
        // Close the local tunnel first: the connection between local and
        // remote must not outlive the remote server/window.
        self.close_tunnel();
        let output = self.runner.run(host, STOP_SCRIPT)?;
        if !output.contains("GOBLE_SERVER_STOPPED") && !output.trim().is_empty() {
            log::debug!(
                target: "goble::ssh_remote",
                "stop script for {} answered: {}", ready.harness, output.trim()
            );
        }
        Ok(())
    }

    fn cancel(&self) {
        self.runner.cancel();
    }
}

// ---------------------------------------------------------------------------
// Launch flags and window parsing (unchanged contract)
// ---------------------------------------------------------------------------

/// A connection request recorded when the local window asks to open a new
/// remote window, and the shape the new process parses on startup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshWindowLaunch {
    pub host: HostEntry,
    pub label: String,
}

/// The command-line flags the local window passes to the new remote Goble
/// process. Pure data so tests can inspect the launch without spawning.
pub fn ssh_window_args(host: &HostEntry, label: &str) -> Vec<String> {
    let mut args = vec![
        "--ssh-window".to_string(),
        "--ssh-host".to_string(),
        host.host.clone(),
        "--ssh-label".to_string(),
        label.to_string(),
    ];
    if let Some(user) = host.user.as_deref().filter(|value| !value.trim().is_empty()) {
        args.push("--ssh-user".to_string());
        args.push(user.to_string());
    }
    if let Some(port) = host.port {
        args.push("--ssh-port".to_string());
        args.push(port.to_string());
    }
    if let Some(identity) = host
        .identity
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        args.push("--ssh-identity".to_string());
        args.push(identity.to_string());
    }
    args
}

/// Parse the flags [`ssh_window_args`] writes. Returns `None` for a normal
/// local launch; a malformed `--ssh-window` is still `None` so a bad flag can
/// never open a remote window with a guessed host.
pub fn parse_ssh_window_args<I>(args: I) -> Option<SshWindowLaunch>
where
    I: IntoIterator<Item = String>,
{
    let mut args = args.into_iter();
    let mut is_ssh = false;
    let mut values: BTreeMap<String, String> = BTreeMap::new();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--ssh-window" => is_ssh = true,
            "--ssh-host" | "--ssh-user" | "--ssh-port" | "--ssh-identity" | "--ssh-label" => {
                if let Some(value) = args.next() {
                    values.insert(arg, value);
                }
            }
            other => {
                if let Some((key, value)) = other.split_once('=') {
                    if matches!(
                        key,
                        "--ssh-host" | "--ssh-user" | "--ssh-port" | "--ssh-identity" | "--ssh-label"
                    ) {
                        values.insert(key.to_string(), value.to_string());
                    }
                }
            }
        }
    }
    if !is_ssh {
        return None;
    }
    let host = values.get("--ssh-host")?.trim().to_string();
    if host.is_empty() {
        return None;
    }
    let label = values
        .get("--ssh-label")
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| host.clone());
    let port = match values.get("--ssh-port") {
        Some(value) => Some(value.trim().parse::<u16>().ok().filter(|port| *port != 0)?),
        None => None,
    };
    Some(SshWindowLaunch {
        host: HostEntry {
            name: label.clone(),
            host,
            user: values
                .get("--ssh-user")
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty()),
            port,
            identity: values
                .get("--ssh-identity")
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty()),
        },
        label,
    })
}

/// Spawn `cmd` and reap the child on a background thread so a closed SSH
/// window never leaves a zombie in the local process table. Returns the child
/// pid immediately.
fn spawn_reaped_command(mut cmd: Command) -> std::io::Result<u32> {
    let mut child = cmd.spawn()?;
    let pid = child.id();
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(pid)
}

/// Open a new Goble process for `host` with its own window/session. The new
/// process gets its own [`crate::root_view::RootView`] and `UiState`, so the
/// local window is never navigated or replaced.
pub fn spawn_ssh_window_process(host: &HostEntry, label: &str) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|error| format!("locate Goble: {error}"))?;
    let status_file = ssh_status_file_path(label);
    write_ssh_connection_status(&status_file, &SshConnectionState::Connecting);
    let mut cmd = Command::new(exe);
    cmd.args(ssh_window_args(host, label))
        .env("GOBLE_SSH_STATUS_FILE", &status_file);
    spawn_reaped_command(cmd)
        .map(|_| ())
        .map_err(|error| format!("open SSH window: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering as TestOrdering};
    use std::sync::Mutex;

    struct RecordingRunner {
        replies: Mutex<Vec<String>>,
        calls: Mutex<Vec<(String, String)>>,
        copies: Mutex<Vec<(String, PathBuf, String)>>,
    }

    impl RecordingRunner {
        fn new(replies: &[&str]) -> Arc<Self> {
            Arc::new(Self {
                replies: Mutex::new(replies.iter().rev().map(|r| r.to_string()).collect()),
                calls: Mutex::new(Vec::new()),
                copies: Mutex::new(Vec::new()),
            })
        }

        fn scripts(&self) -> Vec<String> {
            self.calls
                .lock()
                .unwrap()
                .iter()
                .map(|(_, script)| script.clone())
                .collect()
        }

        fn copies(&self) -> Vec<(String, PathBuf, String)> {
            self.copies.lock().unwrap().clone()
        }
    }

    impl SshRunner for RecordingRunner {
        fn run(&self, host: &HostEntry, script: &str) -> Result<String, String> {
            self.calls
                .lock()
                .unwrap()
                .push((host.host.clone(), script.to_string()));
            Ok(self.replies.lock().unwrap().pop().unwrap_or_default())
        }

        fn copy(&self, host: &HostEntry, local: &Path, remote: &str) -> Result<(), String> {
            self.copies
                .lock()
                .unwrap()
                .push((host.host.clone(), local.to_path_buf(), remote.to_string()));
            Ok(())
        }
    }

    struct RecordingTunnel {
        closed: Arc<AtomicBool>,
    }

    impl SshTunnel for RecordingTunnel {
        fn close(&self) {
            self.closed.store(true, TestOrdering::SeqCst);
        }
        fn is_open(&self) -> bool {
            !self.closed.load(TestOrdering::SeqCst)
        }
        fn local_addr(&self) -> Option<String> {
            Some("127.0.0.1:45678".to_string())
        }
    }

    struct RecordingTunnelOpener {
        closed: Arc<AtomicBool>,
        opens: Mutex<usize>,
    }

    impl SshTunnelOpener for RecordingTunnelOpener {
        fn open(&self, _host: &HostEntry) -> Result<Arc<dyn SshTunnel>, String> {
            *self.opens.lock().unwrap() += 1;
            Ok(Arc::new(RecordingTunnel {
                closed: Arc::clone(&self.closed),
            }))
        }
    }

    fn host() -> HostEntry {
        HostEntry {
            name: "worker2".to_string(),
            host: "worker2.internal".to_string(),
            user: Some("deploy".to_string()),
            port: Some(2222),
            identity: None,
        }
    }

    fn temp_runtime(dir: &tempfile::TempDir, name: &str, version: &str, mtime: u64) -> PathBuf {
        let path = dir.path().join(name);
        std::fs::write(&path, format!("#!/bin/sh\necho \"goblin {version}\"\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        // Set an exact mtime so version/timestamp comparisons are deterministic.
        let time = SystemTime::UNIX_EPOCH + Duration::from_secs(mtime);
        let _ = filetime_set(&path, time);
        path
    }

    fn filetime_set(path: &Path, time: SystemTime) -> std::io::Result<()> {
        let file = std::fs::OpenOptions::new().write(true).open(path)?;
        file.set_modified(time)
    }

    fn probe_installed(version: &str, mtime: u64) -> RemoteProbe {
        RemoteProbe {
            os: Some(std::env::consts::OS.to_string()),
            arch: Some(std::env::consts::ARCH.to_string()),
            installed: Some(RuntimeCandidate {
                kind: RuntimeKind::RemoteInstalled,
                path: None,
                remote_path: Some("/home/deploy/.goble/remote/goblin".to_string()),
                version: Some(version.to_string()),
                modified: Some(mtime),
                size: Some(100),
                meta_source: Some("release".to_string()),
            }),
        }
    }

    fn probe_missing() -> RemoteProbe {
        RemoteProbe {
            os: Some(std::env::consts::OS.to_string()),
            arch: Some(std::env::consts::ARCH.to_string()),
            installed: None,
        }
    }

    fn local_candidate(version: &str, mtime: u64) -> RuntimeCandidate {
        RuntimeCandidate {
            kind: RuntimeKind::Local,
            path: Some(PathBuf::from("/tmp/fake/goblin")),
            remote_path: None,
            version: Some(version.to_string()),
            modified: Some(mtime),
            size: Some(100),
            meta_source: None,
        }
    }

    #[test]
    fn missing_harness_downloads_release_then_starts_and_reports_phases() {
        let runner = RecordingRunner::new(&[
            "GOBLE_HARNESS_MISSING\nGOBLE_INSTALLED=0",
            "installed",
            "GOBLE_SERVER_STARTED:123",
        ]);
        let remote = RealSshRemote::with_runner(runner.clone());
        let states = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&states);
        let ready = remote
            .prepare_and_connect(&host(), &move |state| {
                seen.lock().unwrap().push(state);
            })
            .expect("connected");
        assert_eq!(ready.harness, HARNESS_BINARY);
        assert_eq!(ready.runtime_source, "release");
        let scripts = runner.scripts();
        assert_eq!(scripts.len(), 3, "probe + install + start: {scripts:?}");
        assert_eq!(scripts[0], PROBE_SCRIPT);
        assert_eq!(scripts[1], INSTALL_SCRIPT);
        assert_eq!(scripts[2], START_SCRIPT);
        let states = states.lock().unwrap().clone();
        assert!(states.contains(&SshConnectionState::Connecting));
        assert!(states.contains(&SshConnectionState::InstallingGoble));
        assert!(states.contains(&SshConnectionState::StartingServer));
    }

    #[test]
    fn an_existing_newer_runtime_skips_install_and_just_starts() {
        let probe = format!(
            "GOBLE_PROBE_OS={}\nGOBLE_PROBE_ARCH={}\nGOBLE_HARNESS_READY\nGOBLE_INSTALLED=1\nGOBLE_INSTALLED_VERSION=goblin 9.9.9\nGOBLE_INSTALLED_MTIME=200\nGOBLE_INSTALLED_SIZE=100",
            std::env::consts::OS,
            std::env::consts::ARCH
        );
        let runner = RecordingRunner::new(&[&probe, "GOBLE_SERVER_STARTED:123"]);
        let remote = RealSshRemote::with_runner(runner.clone());
        let ready = remote
            .prepare_and_connect(&host(), &|_| {})
            .expect("connected");
        assert_eq!(ready.runtime_source, "remote-installed");
        let scripts = runner.scripts();
        assert_eq!(scripts.len(), 2, "probe + start only: {scripts:?}");
        assert_eq!(scripts[0], PROBE_SCRIPT);
        assert_eq!(scripts[1], START_SCRIPT);
        assert!(!scripts.contains(&INSTALL_SCRIPT.to_string()));
        assert!(runner.copies().is_empty());
    }

    #[test]
    fn development_connect_scps_the_newer_local_runtime_instead_of_release() {
        let dir = tempfile::tempdir().unwrap();
        let old = temp_runtime(&dir, "goblin-debug", "0.1.0", 1_000);
        let new = temp_runtime(&dir, "goblin-release", "0.2.0", 900);
        let probe = format!(
            "GOBLE_PROBE_OS={}\nGOBLE_PROBE_ARCH={}\nGOBLE_HARNESS_READY\nGOBLE_INSTALLED=1\nGOBLE_INSTALLED_VERSION=goblin 0.1.0\nGOBLE_INSTALLED_META_modified=500\nGOBLE_INSTALLED_META_source=release",
            std::env::consts::OS,
            std::env::consts::ARCH
        );
        let runner = RecordingRunner::new(&[
            &probe,
            "GOBLE_REMOTE_DIR_READY",
            "GOBLE_RUNTIME_INSTALLED:local",
            "GOBLE_SERVER_STARTED:123",
        ]);
        let config = RuntimeConfig::explicit(vec![old.clone(), new.clone()], Vec::new(), true);
        let remote = RealSshRemote::with_runner_and_runtime(runner.clone(), config);
        let states = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&states);
        let ready = remote
            .prepare_and_connect(&host(), &move |state| {
                seen.lock().unwrap().push(state);
            })
            .expect("connected");
        assert_eq!(ready.runtime_source, "local");
        assert!(ready.runtime_reason.contains("development"), "{}", ready.runtime_reason);
        assert!(
            ready.runtime_reason.contains("0.2.0"),
            "local picked by version first: {}",
            ready.runtime_reason
        );
        let copies = runner.copies();
        assert_eq!(copies.len(), 1, "local runtime uploaded with scp: {copies:?}");
        assert_eq!(copies[0].1, new, "newer local runtime (0.2.0) chosen over 0.1.0");
        assert_eq!(copies[0].2, REMOTE_SCP_UPLOAD_PATH);
        let scripts = runner.scripts();
        assert_eq!(scripts.len(), 4, "probe + mkdir + install + start: {scripts:?}");
        assert!(scripts.iter().all(|script| !script.contains("curl -fsSL")), "no release download");
        assert!(scripts[2].contains("source=local"));
        assert!(scripts[2].contains("version=0.2.0"));
        let states = states.lock().unwrap().clone();
        assert!(states.contains(&SshConnectionState::InstallingGoble));
        assert!(states.contains(&SshConnectionState::StartingServer));
    }

    #[test]
    fn reconnecting_to_a_host_with_the_current_dev_runtime_skips_install() {
        let dir = tempfile::tempdir().unwrap();
        let local_bin = temp_runtime(&dir, "goblin-local", "0.2.0", 1_000);
        let probe = format!(
            "GOBLE_PROBE_OS={}\nGOBLE_PROBE_ARCH={}\nGOBLE_HARNESS_READY\nGOBLE_INSTALLED=1\nGOBLE_INSTALLED_VERSION=goblin 0.2.0\nGOBLE_INSTALLED_MTIME=1000\nGOBLE_INSTALLED_META_source=local\nGOBLE_INSTALLED_META_version=0.2.0\nGOBLE_INSTALLED_META_modified=1000",
            std::env::consts::OS,
            std::env::consts::ARCH
        );
        let runner = RecordingRunner::new(&[&probe, "GOBLE_SERVER_STARTED:321"]);
        let config = RuntimeConfig::explicit(vec![local_bin], Vec::new(), true);
        let remote = RealSshRemote::with_runner_and_runtime(runner.clone(), config);
        let states = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&states);
        let ready = remote
            .prepare_and_connect(&host(), &move |state| {
                seen.lock().unwrap().push(state);
            })
            .expect("connected");
        assert_eq!(ready.runtime_source, "remote-installed");
        let scripts = runner.scripts();
        assert_eq!(scripts.len(), 2, "probe + start only, no reinstall: {scripts:?}");
        assert_eq!(scripts[0], PROBE_SCRIPT);
        assert_eq!(scripts[1], START_SCRIPT);
        assert!(runner.copies().is_empty(), "no scp upload on reconnect");
        let states = states.lock().unwrap().clone();
        assert!(states.contains(&SshConnectionState::Connecting));
        assert!(states.contains(&SshConnectionState::StartingServer));
        assert!(
            !states.contains(&SshConnectionState::InstallingGoble),
            "reconnect never shows Installing when runtime is current: {states:?}"
        );
    }

    #[test]
    fn an_install_completed_this_session_is_not_repeated_on_reconnect() {
        let dir = tempfile::tempdir().unwrap();
        let local_bin = temp_runtime(&dir, "goblin-local", "0.2.0", 1_000);
        let missing = "GOBLE_HARNESS_MISSING\nGOBLE_INSTALLED=0";
        let runner = RecordingRunner::new(&[
            missing,
            "GOBLE_REMOTE_DIR_READY",
            "GOBLE_RUNTIME_INSTALLED:local",
            "GOBLE_SERVER_STARTED:111",
            missing,
            "GOBLE_SERVER_STARTED:222",
        ]);
        let config = RuntimeConfig::explicit(vec![local_bin], Vec::new(), true);
        let remote = RealSshRemote::with_runner_and_runtime(runner.clone(), config);
        let first = remote.prepare_and_connect(&host(), &|_| {}).expect("first connect");
        assert_eq!(first.runtime_source, "local");
        assert_eq!(runner.copies().len(), 1, "first connect uploads the runtime");

        let states = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&states);
        let second = remote
            .prepare_and_connect(&host(), &move |state| {
                seen.lock().unwrap().push(state);
            })
            .expect("reconnect");
        assert_eq!(second.runtime_source, "remote-installed");
        assert_eq!(runner.copies().len(), 1, "second connect in session skips scp");
        let states = states.lock().unwrap().clone();
        assert!(
            !states.contains(&SshConnectionState::InstallingGoble),
            "install completed in this session is not repeated: {states:?}"
        );
        assert!(states.contains(&SshConnectionState::StartingServer));
        assert_eq!(runner.scripts().len(), 6, "second connect is probe + start only");
    }

    #[test]
    fn non_dev_only_pushes_local_when_it_is_newer_than_release() {
        // Release 0.3.0 beats local 0.2.0 even though local has a later mtime.
        let local = local_candidate("0.2.0", 9_000);
        let remote = probe_installed("0.3.0", 1_000);
        let decision = choose_runtime(&remote, Some(&local), None, false, None);
        assert_eq!(decision.source_label, "remote-installed");
        assert!(matches!(decision.action, RuntimeAction::KeepRemote(_)));

        // Local 0.3.1 beats release 0.3.0 and is uploaded.
        let newer_local = local_candidate("0.3.1", 500);
        let decision = choose_runtime(&remote, Some(&newer_local), None, false, None);
        assert_eq!(decision.source_label, "local");
        assert!(decision.reason.contains("newer"));

        // Equal version: newer timestamp wins.
        let same_old = local_candidate("0.3.0", 500);
        let decision = choose_runtime(&remote, Some(&same_old), None, false, None);
        assert_eq!(decision.source_label, "remote-installed");
        let same_new = local_candidate("0.3.0", 5_000);
        let decision = choose_runtime(&remote, Some(&same_new), None, false, None);
        assert_eq!(decision.source_label, "local");
    }

    #[test]
    fn newer_bundled_release_beats_an_older_local_and_installed_runtime() {
        let local = local_candidate("0.1.0", 9_000);
        let bundled = RuntimeCandidate {
            kind: RuntimeKind::Bundled,
            path: Some(PathBuf::from("/Applications/Goble.app/Contents/MacOS/goblin")),
            remote_path: None,
            version: Some("0.4.0".to_string()),
            modified: Some(1_000),
            size: Some(100),
            meta_source: None,
        };
        let remote = probe_installed("0.2.0", 5_000);
        let decision = choose_runtime(&remote, Some(&local), Some(&bundled), false, None);
        assert_eq!(decision.source_label, "bundled");
        assert!(matches!(decision.action, RuntimeAction::Bundled(_)));
    }

    #[test]
    fn local_lookup_picks_newest_version_then_timestamp_and_honours_platform() {
        let dir = tempfile::tempdir().unwrap();
        let v1 = temp_runtime(&dir, "goblin-a", "0.1.0", 9_000);
        let v2 = temp_runtime(&dir, "goblin-b", "0.2.0", 1_000);
        let same_v2_old = temp_runtime(&dir, "goblin-c", "0.2.0", 500);
        let same_v2_new = temp_runtime(&dir, "goblin-d", "0.2.0", 5_000);
        let probe = RemoteProbe {
            os: Some(std::env::consts::OS.to_string()),
            arch: Some(std::env::consts::ARCH.to_string()),
            installed: None,
        };
        let chosen = best_local_candidate(
            &[v1.clone(), v2.clone(), same_v2_old, same_v2_new.clone()],
            RuntimeKind::Local,
            &probe,
            false,
        )
        .expect("candidate");
        assert_eq!(chosen.path.as_deref(), Some(same_v2_new.as_path()));
        assert_eq!(chosen.version.as_deref(), Some("0.2.0"));

        // Different remote architecture skips local upload candidates.
        let incompatible = RemoteProbe {
            os: Some("plan9".to_string()),
            arch: Some("mips".to_string()),
            installed: None,
        };
        assert!(best_local_candidate(
            &[v1],
            RuntimeKind::Local,
            &incompatible,
            false
        )
        .is_none());
    }

    #[test]
    fn release_metadata_is_used_only_when_it_is_newer() {
        let local = local_candidate("0.2.0", 2_000);
        let remote = probe_installed("0.2.0", 1_000);
        let meta_old = RuntimeCandidate {
            kind: RuntimeKind::ReleaseDownload,
            path: None,
            remote_path: None,
            version: Some("0.1.0".to_string()),
            modified: Some(99_000),
            size: None,
            meta_source: None,
        };
        let decision = choose_runtime(&remote, Some(&local), None, false, Some(&meta_old));
        assert_eq!(decision.source_label, "local");
        let meta_new = RuntimeCandidate {
            kind: RuntimeKind::ReleaseDownload,
            path: None,
            remote_path: None,
            version: Some("0.9.0".to_string()),
            modified: Some(1),
            size: None,
            meta_source: None,
        };
        let decision = choose_runtime(&remote, Some(&local), None, false, Some(&meta_new));
        assert_eq!(decision.source_label, "release");
        assert!(matches!(decision.action, RuntimeAction::Release));
    }

    #[test]
    fn probe_parsing_reads_versions_timestamps_and_sidecar() {
        let output = "GOBLE_PROBE_OS=Linux\nGOBLE_PROBE_ARCH=x86_64\nGOBLE_HARNESS_READY\nGOBLE_INSTALLED=1\nGOBLE_INSTALLED_PATH=/home/u/.goble/remote/goblin\nGOBLE_INSTALLED_VERSION=goblin 0.1.0\nGOBLE_INSTALLED_MTIME=123\nGOBLE_INSTALLED_SIZE=456\nGOBLE_INSTALLED_META_source=local\nGOBLE_INSTALLED_META_version=goblin 0.2.0\nGOBLE_INSTALLED_META_modified=99\nGOBLE_INSTALLED_META_size=789\n";
        let probe = parse_remote_probe(output);
        assert_eq!(probe.os.as_deref(), Some("Linux"));
        assert_eq!(probe.arch.as_deref(), Some("x86_64"));
        let installed = probe.installed.expect("installed");
        assert_eq!(installed.version.as_deref(), Some("0.2.0"));
        assert_eq!(installed.modified, Some(99));
        assert_eq!(installed.size, Some(789));
        assert_eq!(installed.meta_source.as_deref(), Some("local"));
    }

    #[test]
    fn stop_runs_the_remote_stop_script_and_closes_the_tunnel() {
        let probe = format!(
            "GOBLE_PROBE_OS={}\nGOBLE_PROBE_ARCH={}\nGOBLE_HARNESS_READY\nGOBLE_INSTALLED=1\nGOBLE_INSTALLED_VERSION=goblin 0.1.0\nGOBLE_INSTALLED_META_modified=500",
            std::env::consts::OS,
            std::env::consts::ARCH
        );
        let runner = RecordingRunner::new(&[&probe, "GOBLE_SERVER_STARTED:9", "GOBLE_SERVER_STOPPED"]);
        let closed = Arc::new(AtomicBool::new(false));
        let opener = Arc::new(RecordingTunnelOpener {
            closed: Arc::clone(&closed),
            opens: Mutex::new(0),
        });
        let remote = RealSshRemote::with_runner(runner.clone())
            .with_tunnel_opener(opener.clone());
        let ready = remote.prepare_and_connect(&host(), &|_| {}).expect("connected");
        assert_eq!(*opener.opens.lock().unwrap(), 1);
        assert_eq!(ready.tunnel_local_addr.as_deref(), Some("127.0.0.1:45678"));
        assert!(!closed.load(TestOrdering::SeqCst));
        remote.stop_server(&host(), &ready).expect("stopped");
        assert!(closed.load(TestOrdering::SeqCst), "SSH tunnel closed on stop");
        assert_eq!(runner.scripts().last().unwrap(), STOP_SCRIPT);
    }

    #[test]
    fn stop_script_kills_only_the_goblin_server_and_never_sshd() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let remote_dir = home.join(".goble/remote");
        std::fs::create_dir_all(&remote_dir).unwrap();
        // Copy a harmless sleep binary under the names goblin and sshd so the
        // process names exercise the safety guard without a real daemon.
        let goblin_bin = remote_dir.join("goblin");
        let sshd_bin = dir.path().join("sshd");
        std::fs::copy("/bin/sleep", &goblin_bin).unwrap();
        std::fs::copy("/bin/sleep", &sshd_bin).unwrap();
        let mut sshd = Command::new(&sshd_bin).arg("30").spawn().unwrap();
        // macOS refuses to execute a copied /bin/sleep (the copy loses its
        // signature and the kernel kills it), so the fake process cannot be
        // spawned there; Linux/remote hosts run the full process-name guard.
        std::thread::sleep(Duration::from_millis(120));
        if sshd.try_wait().unwrap().is_some() {
            eprintln!("copied sleep cannot run on this platform; skipping the STOP_SCRIPT name guard");
            return;
        }
        std::fs::write(
            remote_dir.join("goble-server.pid"),
            format!("{}\n", sshd.id()),
        )
        .unwrap();
        // A pid file pointing at sshd must never kill sshd.
        let status = Command::new("sh")
            .arg("-c")
            .arg(STOP_SCRIPT)
            .env("HOME", &home)
            .status()
            .unwrap();
        assert!(status.success());
        assert!(sshd.try_wait().unwrap().is_none(), "sshd was left alive");

        // The pid file pointing at our goblin server kills only that process.
        let mut goblin = Command::new(&goblin_bin).arg("30").spawn().unwrap();
        std::fs::write(
            remote_dir.join("goble-server.pid"),
            format!("{}\n", goblin.id()),
        )
        .unwrap();
        let status = Command::new("sh")
            .arg("-c")
            .arg(STOP_SCRIPT)
            .env("HOME", &home)
            .status()
            .unwrap();
        assert!(status.success());
        let exited = (0..50)
            .any(|_| {
                if goblin.try_wait().unwrap().is_some() {
                    true
                } else {
                    std::thread::sleep(Duration::from_millis(20));
                    false
                }
            });
        assert!(exited, "goblin server stopped");
        assert!(sshd.try_wait().unwrap().is_none(), "sshd still alive after stop");
        let _ = goblin.kill();
        let _ = sshd.kill();
        let _ = goblin.wait();
        let _ = sshd.wait();
    }

    #[test]
    fn failed_remote_command_surfaces_the_host_error() {
        struct Failing;
        impl SshRunner for Failing {
            fn run(&self, _host: &HostEntry, _script: &str) -> Result<String, String> {
                Err("ssh: connect to host worker2.internal port 2222: refused".to_string())
            }
        }
        let remote = RealSshRemote::with_runner(Arc::new(Failing));
        let error = remote
            .prepare_and_connect(&host(), &|_| {})
            .expect_err("the connection fails honestly");
        assert!(error.contains("refused"), "{error}");
    }

    #[test]
    fn ssh_and_scp_argv_forward_host_port_user_and_identity() {
        let mut h = host();
        h.identity = Some("~/.ssh/id_prod".to_string());
        let argv = ssh_argv(&h, "echo hi");
        assert!(!argv.contains(&"-t".to_string()));
        let joined = argv.join(" ");
        assert!(joined.contains("-o BatchMode=yes"), "{joined}");
        assert!(joined.contains("-p 2222"), "{joined}");
        assert!(joined.contains("-l deploy"), "{joined}");
        assert!(joined.contains("-i "), "{joined}");
        assert!(joined.ends_with("worker2.internal echo hi"), "{joined}");

        let scp = scp_argv(&h, Path::new("/tmp/local/goblin"), ".goble/remote/goblin.new");
        let joined = scp.join(" ");
        assert!(joined.contains("-P 2222"), "{joined}");
        assert!(joined.contains("-i "), "{joined}");
        assert!(joined.ends_with("deploy@worker2.internal:.goble/remote/goblin.new"), "{joined}");
        assert!(!joined.contains(" -p "), "scp takes -P for port: {joined}");
    }

    #[test]
    fn tunnel_argv_opens_a_local_forward_without_a_remote_command() {
        let argv = tunnel_ssh_argv(&host(), 45678);
        let joined = argv.join(" ");
        assert!(argv.contains(&"-N".to_string()), "{joined}");
        assert!(joined.contains("ExitOnForwardFailure=yes"), "{joined}");
        assert!(joined.contains("-L 127.0.0.1:45678:127.0.0.1:8787"), "{joined}");
        assert!(joined.contains("-p 2222"), "{joined}");
        assert!(joined.ends_with("worker2.internal"), "{joined}");
    }

    #[test]
    fn start_script_uses_remote_home_data_paths_and_waits_for_health() {
        assert!(START_SCRIPT.contains("--workspace-root \"$dir/workspaces\""));
        assert!(START_SCRIPT.contains("--task-store \"$dir/tasks.db\""));
        assert!(START_SCRIPT.contains("--vault-path \"$dir/vault.json\""));
        assert!(
            START_SCRIPT.contains("GOBLIN_REQUIRE_AUTH=1"),
            "SSH-launched workers require the /pair token on /ws immediately"
        );
        assert!(START_SCRIPT.contains("/health"));
        assert!(STOP_SCRIPT.contains("is_our_goblin"));
        assert!(!STOP_SCRIPT.contains("pkill -9 -f goblin"));
        assert!(STOP_SCRIPT.contains("sshd"));
    }

    #[test]
    fn status_file_round_trips_the_single_overlay_status_phases() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("worker2.status");
        for state in [
            SshConnectionState::Connecting,
            SshConnectionState::InstallingGoble,
            SshConnectionState::StartingServer,
            SshConnectionState::Connected,
            SshConnectionState::Failed("ssh: connection refused".to_string()),
        ] {
            write_ssh_connection_status(&path, &state);
            assert_eq!(read_ssh_connection_status(&path), Some(state));
        }
        assert_eq!(
            ssh_connect_status_message(&SshConnectionState::Connecting),
            "Preparing SSH connection…"
        );
        assert_eq!(
            ssh_connect_status_message(&SshConnectionState::InstallingGoble),
            "Installing Goble to remote host…"
        );
        assert_eq!(
            ssh_connect_status_message(&SshConnectionState::StartingServer),
            "Starting Goble server on remote…"
        );
        assert_eq!(
            ssh_connect_status_message(&SshConnectionState::Connected),
            "Connected"
        );
    }

    #[test]
    fn remote_install_script_bounds_the_download_and_runner_has_explicit_timeouts() {
        assert_eq!(
            INSTALL_SCRIPT.matches("--connect-timeout 15 --max-time 180").count(),
            2,
            "both archive and raw download branches are bounded"
        );
        assert!(!INSTALL_SCRIPT.contains("curl -fsSL \"$url\""));
        assert_eq!(
            SystemSshRunner::timeout_for_script(STOP_SCRIPT),
            SSH_STOP_TIMEOUT
        );
        assert_eq!(
            SystemSshRunner::timeout_for_script(INSTALL_SCRIPT),
            SSH_INSTALL_TIMEOUT
        );
        assert_eq!(
            SystemSshRunner::timeout_for_script(PROBE_SCRIPT),
            SSH_COMMAND_TIMEOUT
        );
    }

    #[test]
    fn system_ssh_runner_timeout_kills_the_whole_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("child.pid");
        let script = format!("sleep 30 & echo $! > '{}'; wait", pid_file.display());
        let runner = SystemSshRunner::new();
        let started = std::time::Instant::now();
        let error = runner
            .run_tool(
                "sh",
                &["-c".to_string(), script],
                "ssh",
                Duration::from_millis(250),
            )
            .expect_err("hung ssh/scp child is killed on timeout");
        assert!(error.contains("timed out"), "{error}");
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "timeout enforced promptly: {:?}",
            started.elapsed()
        );
        let child_pid: u32 = std::fs::read_to_string(&pid_file)
            .unwrap_or_default()
            .trim()
            .parse()
            .expect("child pid");
        assert!(
            wait_for_process_gone(child_pid),
            "descendant {child_pid} survived SystemSshRunner timeout"
        );
    }

    #[test]
    fn system_ssh_runner_cancel_aborts_in_flight_child_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("child.pid");
        let script = format!("sleep 30 & echo $! > '{}'; wait", pid_file.display());
        let runner = SystemSshRunner::new();
        let worker_runner = runner.clone();
        let handle = std::thread::spawn(move || {
            worker_runner.run_tool(
                "sh",
                &["-c".to_string(), script],
                "ssh",
                Duration::from_secs(30),
            )
        });
        let child_pid = wait_for_pid_file(&pid_file);
        runner.cancel();
        let error = handle
            .join()
            .expect("worker thread")
            .expect_err("cancelled ssh child aborts");
        assert!(error.contains("cancelled"), "{error}");
        assert!(
            wait_for_process_gone(child_pid),
            "descendant {child_pid} survived runner cancellation"
        );
    }

    #[test]
    fn spawned_ssh_window_child_is_reaped() {
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg("exit 0");
        let pid = spawn_reaped_command(cmd).expect("spawn short-lived child");
        assert!(
            wait_for_process_gone(pid),
            "closed SSH window child {pid} was left behind"
        );
    }

    fn wait_for_pid_file(path: &Path) -> u32 {
        for _ in 0..300 {
            if let Ok(text) = std::fs::read_to_string(path) {
                if let Ok(pid) = text.trim().parse::<u32>() {
                    return pid;
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("child did not write its pid to {}", path.display());
    }

    #[cfg(target_os = "linux")]
    fn wait_for_process_gone(pid: u32) -> bool {
        for _ in 0..300 {
            if !Path::new(&format!("/proc/{pid}")).exists() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    #[cfg(not(target_os = "linux"))]
    fn wait_for_process_gone(_pid: u32) -> bool {
        std::thread::sleep(Duration::from_millis(200));
        true
    }

    #[test]
    fn launch_args_round_trip_and_bad_flags_are_local() {
        let mut h = host();
        h.identity = Some("~/.ssh/id_prod".to_string());
        let mut args = vec!["goble".to_string()];
        args.extend(ssh_window_args(&h, "controlpanel"));
        let launch = parse_ssh_window_args(args).expect("parsed");
        assert_eq!(launch.label, "controlpanel");
        assert_eq!(launch.host.host, "worker2.internal");
        assert_eq!(launch.host.user.as_deref(), Some("deploy"));
        assert_eq!(launch.host.port, Some(2222));
        assert_eq!(launch.host.identity.as_deref(), Some("~/.ssh/id_prod"));

        assert!(parse_ssh_window_args(vec!["goble".to_string()]).is_none());
        assert!(parse_ssh_window_args(vec![
            "goble".to_string(),
            "--ssh-window".to_string()
        ])
        .is_none());
        assert!(parse_ssh_window_args(vec![
            "goble".to_string(),
            "--ssh-window".to_string(),
            "--ssh-host".to_string(),
        ])
        .is_none());
    }
}

#[cfg(test)]
mod live_tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    /// Live verification against a real SSH host when the environment supplies
    /// one (`GOBLE_SSH_E2E_HOST`, optional `_USER`, `_PORT`, `_IDENTITY`):
    /// connects, uploads the local runtime via SCP, checks the remote server
    /// answers `/health` through the SSH tunnel, stops only the Goble server
    /// and confirms SSH itself (sshd) is still alive. No-op otherwise.
    #[test]
    fn live_ssh_host_runs_local_runtime_through_scp_and_closes_only_goblin() {
        let Ok(host_name) = std::env::var("GOBLE_SSH_E2E_HOST") else {
            return;
        };
        let host = HostEntry {
            name: "e2e".to_string(),
            host: host_name,
            user: std::env::var("GOBLE_SSH_E2E_USER").ok(),
            port: std::env::var("GOBLE_SSH_E2E_PORT")
                .ok()
                .and_then(|value| value.parse::<u16>().ok()),
            identity: std::env::var("GOBLE_SSH_E2E_IDENTITY").ok(),
        };
        let local_runtime = std::env::var("GOBLE_SSH_E2E_LOCAL_RUNTIME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                let exe = std::env::current_exe().expect("test exe");
                cargo_target_root(&exe)
                    .map(|root| root.join("debug").join(HARNESS_BINARY))
                    .unwrap_or_else(|| PathBuf::from("/workspace/target/debug/goblin"))
            });
        assert!(
            local_runtime.is_file(),
            "build the local runtime before the live check: {}",
            local_runtime.display()
        );
        let local_size = std::fs::metadata(&local_runtime).unwrap().len();

        let remote = RealSshRemote::new();
        let states = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&states);
        let ready = remote
            .prepare_and_connect(&host, &move |state| {
                seen.lock().unwrap().push(state);
            })
            .expect("live remote connect");
        assert_eq!(
            ready.runtime_source, "local",
            "development connect uploads the local runtime: {}",
            ready.runtime_reason
        );
        let states = states.lock().unwrap().clone();
        assert!(states.contains(&SshConnectionState::Connecting));
        assert!(states.contains(&SshConnectionState::InstallingGoble));
        assert!(states.contains(&SshConnectionState::StartingServer));

        // Verify the remote binary is the local upload (size + version + meta).
        let remote_check = SystemSshRunner::new()
            .run(
                &host,
                r#"set -e
bin="$HOME/.goble/remote/goblin"
printf 'SIZE=%s\n' "$(stat -c %s "$bin" 2>/dev/null || stat -f %z "$bin")"
printf 'VERSION=%s\n' "$("$bin" --version 2>/dev/null | head -n 1)"
cat "$HOME/.goble/remote/runtime.meta"
"#,
            )
            .expect("inspect uploaded remote runtime");
        assert!(
            remote_check.contains(&format!("SIZE={local_size}")),
            "remote binary matches the uploaded local runtime size: {remote_check}"
        );
        assert!(
            remote_check.contains("source=local"),
            "remote metadata records the local runtime: {remote_check}"
        );
        assert!(
            remote_check.contains("VERSION=goblin "),
            "remote local runtime answers --version: {remote_check}"
        );

        // The SSH tunnel forwards the remote server's /health to localhost.
        let tunnel_addr = ready
            .tunnel_local_addr
            .clone()
            .expect("SSH tunnel local address");
        let mut health = String::new();
        let mut connected = false;
        for _ in 0..50 {
            if let Ok(mut stream) = TcpStream::connect(&tunnel_addr) {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let _ = stream.write_all(
                    b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
                );
                let _ = stream.read_to_string(&mut health);
                if health.contains("200 OK") && health.contains("Online") {
                    connected = true;
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(
            connected,
            "remote Goble server answered /health through the tunnel at {tunnel_addr}: {health}"
        );

        // Stop only the remote Goble server (and the tunnel), not sshd.
        remote.stop_server(&host, &ready).expect("stop remote Goble server");
        let still_sshd = SystemSshRunner::new()
            .run(&host, "printf SSHD_ALIVE")
            .expect("sshd still accepts SSH after stopping Goble");
        assert!(still_sshd.contains("SSHD_ALIVE"));
        let gone = SystemSshRunner::new()
            .run(
                &host,
                "if curl -fsS --max-time 1 http://127.0.0.1:8787/health >/dev/null 2>&1; then echo STILL_UP; else echo DOWN; fi",
            )
            .expect("probe stopped remote server");
        assert!(gone.contains("DOWN"), "remote Goble server stopped: {gone}");
        std::thread::sleep(Duration::from_millis(200));
        assert!(
            TcpStream::connect(&tunnel_addr).is_err(),
            "the SSH tunnel closed with the remote window/server stop"
        );
    }
}
