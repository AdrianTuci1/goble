//! The remote side of an SSH workspace window.
//!
//! Connecting a workspace over SSH opens a separate Goble window whose state
//! belongs to that host. This module owns the remote half of that session: it
//! probes the host, prepares/installs the Goble harness there when it is
//! missing, starts the remote server, and stops it again from the workspace
//! selector's "Stop SSH Server..." action.
//!
//! The transport is the machine's own `ssh` executable. Every operation is a
//! single remote shell script passed as one argument, so the command argv is
//! pure data that tests can assert without touching a network. [`SshRunner`]
//! is the seam: production uses [`SystemSshRunner`], tests feed a recording
//! runner.

use std::collections::BTreeMap;
use std::process::Command;
use std::sync::Arc;

use goble_core::hosts::HostEntry;

/// The remote install directory for the Goble harness and its server pid/log.
pub const REMOTE_DIR: &str = "$HOME/.goble/remote";
/// The remote harness binary name.
pub const HARNESS_BINARY: &str = "goblin";
/// The address the remote server binds on the host.
pub const REMOTE_BIND: &str = "127.0.0.1:8787";

/// Marker the probe script prints when a harness binary is already present.
pub const HARNESS_READY_MARKER: &str = "GOBLE_HARNESS_READY";
/// Marker the probe script prints when the harness must be installed.
pub const HARNESS_MISSING_MARKER: &str = "GOBLE_HARNESS_MISSING";

/// The lifecycle of a remote SSH window's connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SshConnectionState {
    /// Opening the SSH connection and probing the host.
    Connecting,
    /// Installing/preparing the harness on the remote host.
    PreparingHarness,
    /// The remote harness is installed and its server is running.
    Connected,
    /// The user asked to stop the remote server.
    Stopping,
    /// The remote server was stopped (the window can switch to This Computer).
    Stopped,
    /// The connection or preparation failed, with the reason.
    Failed(String),
}

impl SshConnectionState {
    /// Whether the remote server is connected and usable.
    pub fn is_connected(&self) -> bool {
        matches!(self, Self::Connected)
    }

    /// Whether the connection has stopped.
    pub fn is_stopped(&self) -> bool {
        matches!(self, Self::Stopped)
    }

    /// The one-line state a sidebar status row or popover title shows.
    pub fn label(&self) -> String {
        match self {
            Self::Connecting => "Connecting…".to_string(),
            Self::PreparingHarness => "Preparing harness…".to_string(),
            Self::Connected => "Connected".to_string(),
            Self::Stopping => "Stopping SSH server…".to_string(),
            Self::Stopped => "SSH server stopped".to_string(),
            Self::Failed(message) if message.trim().is_empty() => "Connection failed".to_string(),
            Self::Failed(message) => format!("Connection failed: {}", message.trim()),
        }
    }
}

/// What the remote session produced once the harness is prepared and running.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshRemoteReady {
    /// The absolute remote install directory on the host.
    pub install_dir: String,
    /// The binary that was found/installed and started.
    pub harness: String,
    /// The remote pid file the stop action removes.
    pub pid_file: String,
}

/// The remote operations an SSH window needs from its host.
///
/// `report` is called from the connection's worker thread as the connection
/// moves through its states; the final `Connected`/`Failed` transition belongs
/// to the caller (`UiState`) once this method returns.
pub trait SshRemoteSession: Send + Sync {
    /// Probe the host, install/prepare the harness if it is missing, and start
    /// the remote server.
    fn prepare_and_connect(
        &self,
        host: &HostEntry,
        report: &(dyn Fn(SshConnectionState) + Send + Sync),
    ) -> Result<SshRemoteReady, String>;

    /// Stop the remote server started by [`Self::prepare_and_connect`].
    fn stop_server(&self, host: &HostEntry, ready: &SshRemoteReady) -> Result<(), String>;
}

/// One remote shell command execution.
pub trait SshRunner: Send + Sync {
    /// Run `script` on `host` through ssh and return its stdout. A non-zero
    /// exit or a spawn failure is an error with ssh's own words in it.
    fn run(&self, host: &HostEntry, script: &str) -> Result<String, String>;
}

/// Runs remote scripts with the local `ssh` executable.
#[derive(Clone, Debug, Default)]
pub struct SystemSshRunner;

impl SshRunner for SystemSshRunner {
    fn run(&self, host: &HostEntry, script: &str) -> Result<String, String> {
        let output = Command::new("ssh")
            .args(ssh_argv(host, script))
            .output()
            .map_err(|error| format!("run ssh: {error}"))?;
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
    argv.push(host.host.clone());
    argv.push(script.to_string());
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

/// The probe script: report whether a harness binary is already present in the
/// install directory or on `PATH`, without changing the host.
pub const PROBE_SCRIPT: &str = r#"set -e
dir="$HOME/.goble/remote"
if [ -x "$dir/goblin" ] || command -v goblin >/dev/null 2>&1; then
  echo "GOBLE_HARNESS_READY"
elif [ -x "$dir/goble" ] || command -v goble >/dev/null 2>&1; then
  echo "GOBLE_HARNESS_READY"
else
  echo "GOBLE_HARNESS_MISSING"
fi"#;

/// The install/prepare script: create the install directory and, when no
/// harness binary exists, fetch the published `goblin` worker for the remote
/// architecture. `GOBLE_REMOTE_HARNESS_URL` can point at a mirror/fixture.
pub const INSTALL_SCRIPT: &str = r#"set -e
dir="$HOME/.goble/remote"
mkdir -p "$dir"
if [ -x "$dir/goblin" ] || command -v goblin >/dev/null 2>&1; then
  echo "GOBLE_HARNESS_READY"
  exit 0
fi
arch=$(uname -m)
case "$arch" in
  x86_64|amd64) asset="goblin-linux-amd64" ;;
  aarch64|arm64) asset="goblin-linux-arm64" ;;
  *)
    echo "unsupported remote architecture: $arch" >&2
    exit 1
    ;;
esac
url="${GOBLE_REMOTE_HARNESS_URL:-https://github.com/AdrianTuci1/goble/releases/latest/download/$asset}"
curl -fsSL "$url" -o "$dir/goblin"
chmod +x "$dir/goblin"
echo "GOBLE_HARNESS_INSTALLED""#;

/// The start script: start the remote server in the background with its pid in
/// `$dir/goble-server.pid`; an already-running server is left alone.
pub const START_SCRIPT: &str = r#"set -e
dir="$HOME/.goble/remote"
pid_file="$dir/goble-server.pid"
if [ -f "$pid_file" ]; then
  pid=$(cat "$pid_file" 2>/dev/null || true)
  if [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null; then
    echo "GOBLE_SERVER_RUNNING:$pid"
    exit 0
  fi
fi
bin="$dir/goblin"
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
nohup "$bin" --mode=local --bind=127.0.0.1:8787 > "$dir/goble-server.log" 2>&1 &
pid=$!
echo "$pid" > "$pid_file"
echo "GOBLE_SERVER_STARTED:$pid""#;

/// The stop script: terminate the pid recorded by the start script and remove
/// its pid file.
pub const STOP_SCRIPT: &str = r#"dir="$HOME/.goble/remote"
pid_file="$dir/goble-server.pid"
if [ -f "$pid_file" ]; then
  pid=$(cat "$pid_file" 2>/dev/null || true)
  if [ -n "$pid" ]; then
    kill "$pid" 2>/dev/null || true
    n=0
    while kill -0 "$pid" 2>/dev/null && [ "$n" -lt 50 ]; do
      sleep 0.1
      n=$((n + 1))
    done
    kill -9 "$pid" 2>/dev/null || true
  fi
  rm -f "$pid_file"
fi
echo "GOBLE_SERVER_STOPPED""#;

/// The production remote session: runs the scripts through `ssh`.
#[derive(Clone)]
pub struct RealSshRemote {
    runner: Arc<dyn SshRunner>,
}

impl Default for RealSshRemote {
    fn default() -> Self {
        Self::new()
    }
}

impl RealSshRemote {
    pub fn new() -> Self {
        Self {
            runner: Arc::new(SystemSshRunner),
        }
    }

    pub fn with_runner(runner: Arc<dyn SshRunner>) -> Self {
        Self { runner }
    }
}

impl SshRemoteSession for RealSshRemote {
    fn prepare_and_connect(
        &self,
        host: &HostEntry,
        report: &(dyn Fn(SshConnectionState) + Send + Sync),
    ) -> Result<SshRemoteReady, String> {
        report(SshConnectionState::Connecting);
        let probe = self.runner.run(host, PROBE_SCRIPT)?;
        if probe.contains(HARNESS_MISSING_MARKER) || !probe.contains(HARNESS_READY_MARKER) {
            report(SshConnectionState::PreparingHarness);
            self.runner.run(host, INSTALL_SCRIPT)?;
        }
        // Starting the server is still preparation work until it answers; the
        // state remains PreparingHarness while it comes up.
        report(SshConnectionState::PreparingHarness);
        self.runner.run(host, START_SCRIPT)?;
        Ok(SshRemoteReady {
            install_dir: "/home/$USER/.goble/remote".to_string(),
            harness: HARNESS_BINARY.to_string(),
            pid_file: "$HOME/.goble/remote/goble-server.pid".to_string(),
        })
    }

    fn stop_server(&self, host: &HostEntry, _ready: &SshRemoteReady) -> Result<(), String> {
        self.runner.run(host, STOP_SCRIPT).map(|_| ())
    }
}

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

/// Open a new Goble process for `host` with its own window/session. The new
/// process gets its own [`crate::root_view::RootView`] and `UiState`, so the
/// local window is never navigated or replaced.
pub fn spawn_ssh_window_process(host: &HostEntry, label: &str) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|error| format!("locate Goble: {error}"))?;
    Command::new(exe)
        .args(ssh_window_args(host, label))
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("open SSH window: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct RecordingRunner {
        replies: Mutex<Vec<String>>,
        calls: Mutex<Vec<(String, String)>>,
    }

    impl RecordingRunner {
        fn new(replies: &[&str]) -> Arc<Self> {
            Arc::new(Self {
                replies: Mutex::new(replies.iter().rev().map(|r| r.to_string()).collect()),
                calls: Mutex::new(Vec::new()),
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
    }

    impl SshRunner for RecordingRunner {
        fn run(&self, host: &HostEntry, script: &str) -> Result<String, String> {
            self.calls
                .lock()
                .unwrap()
                .push((host.host.clone(), script.to_string()));
            Ok(self.replies.lock().unwrap().pop().unwrap_or_default())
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

    #[test]
    fn missing_harness_is_installed_then_started_and_states_reported() {
        let runner = RecordingRunner::new(&["GOBLE_HARNESS_MISSING", "installed", "started"]);
        let remote = RealSshRemote::with_runner(runner.clone());
        let states = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&states);
        let ready = remote
            .prepare_and_connect(&host(), &move |state| {
                seen.lock().unwrap().push(state);
            })
            .expect("connected");
        assert_eq!(ready.harness, HARNESS_BINARY);
        let scripts = runner.scripts();
        assert_eq!(scripts.len(), 3, "probe + install + start: {scripts:?}");
        assert_eq!(scripts[0], PROBE_SCRIPT);
        assert_eq!(scripts[1], INSTALL_SCRIPT);
        assert_eq!(scripts[2], START_SCRIPT);
        let states = states.lock().unwrap().clone();
        assert!(states.contains(&SshConnectionState::Connecting));
        assert!(
            states.contains(&SshConnectionState::PreparingHarness),
            "the window reports preparing while the harness is installed/started: {states:?}"
        );
    }

    #[test]
    fn an_existing_harness_skips_the_install_step() {
        let runner = RecordingRunner::new(&["GOBLE_HARNESS_READY", "started"]);
        let remote = RealSshRemote::with_runner(runner.clone());
        remote
            .prepare_and_connect(&host(), &|_| {})
            .expect("connected");
        let scripts = runner.scripts();
        assert_eq!(scripts.len(), 2, "probe + start only: {scripts:?}");
        assert_eq!(scripts[0], PROBE_SCRIPT);
        assert_eq!(scripts[1], START_SCRIPT);
        assert!(!scripts.contains(&INSTALL_SCRIPT.to_string()));
    }

    #[test]
    fn stop_runs_the_remote_stop_script() {
        let runner = RecordingRunner::new(&["stopped"]);
        let remote = RealSshRemote::with_runner(runner.clone());
        let ready = SshRemoteReady {
            install_dir: "/home/u/.goble/remote".to_string(),
            harness: HARNESS_BINARY.to_string(),
            pid_file: "pid".to_string(),
        };
        remote.stop_server(&host(), &ready).expect("stopped");
        assert_eq!(runner.scripts(), vec![STOP_SCRIPT.to_string()]);
    }

    #[test]
    fn a_failed_remote_command_surfaces_the_host_error() {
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
    fn ssh_argv_forwards_the_entry_options_without_an_interactive_tty() {
        let argv = ssh_argv(&host(), "echo hi");
        assert!(!argv.contains(&"-t".to_string()));
        let joined = argv.join(" ");
        assert!(joined.contains("-o BatchMode=yes"), "{joined}");
        assert!(joined.contains("-p 2222"), "{joined}");
        assert!(joined.contains("-l deploy"), "{joined}");
        assert!(joined.ends_with("worker2.internal echo hi"), "{joined}");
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
