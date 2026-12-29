use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long the HTTP/WebSocket server may take to drain live connections after
/// a shutdown signal before we abort it.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(10);
/// Bound for the post-accept cleanup (PTY reap, run cancellation, MCP reap).
const CLEANUP_GRACE: Duration = Duration::from_secs(5);

use anyhow::Context;
use axum::extract::State;
use axum::routing::{get, post};
use axum::Router;
use axum_server::tls_rustls::RustlsConfig;
use clap::Parser;
use goble_core::cluster_key::ClusterKey;
use goble_core::provision::WorkerBundle;
use goble_core::snapshot::LocalSnapshotProvider;
use goble_core::worker::{WorkerId, WorkerStatus};
use serde::Serialize;
use tracing_subscriber::EnvFilter;

pub mod agent_memory;
pub mod agent_runtime;
pub mod dsh_runner;
pub mod file_vault;
pub mod gateway_client;
pub mod leader;
pub mod llm_factory;
pub mod mcp;
pub mod pairing;
pub mod pty;
pub mod remote_ops;
pub mod runner;
pub mod scheduler;
pub mod snapshot_runner;
pub mod state;
pub mod task_store;
pub mod transcribe;
pub mod websocket;

#[derive(Parser, Debug)]
#[command(name = "goblin", version)]
struct Args {
    #[arg(long, default_value = "0.0.0.0:8787")]
    bind: String,
    #[arg(
        long,
        env = "GOBLIN_WORKSPACE_ROOT",
        default_value = "/tmp/goblin/workspaces"
    )]
    workspace_root: std::path::PathBuf,
    #[arg(long, env = "GOBLIN_WORKER_ID")]
    worker_id: Option<String>,
    #[arg(long, env = "GOBLIN_TLS_BUNDLE")]
    tls_bundle: Option<PathBuf>,
    #[arg(
        long,
        env = "GOBLIN_TASK_STORE",
        default_value = "/var/goblin/tasks.db"
    )]
    task_store: std::path::PathBuf,
    #[arg(
        long,
        env = "GOBLIN_VAULT_PATH",
        default_value = "/var/goblin/vault.json"
    )]
    vault_path: std::path::PathBuf,
    #[arg(long, env = "GOBLIN_DAEMON")]
    daemon: bool,
    #[arg(long, env = "GOBLIN_PID_FILE", default_value = "/var/run/goblin.pid")]
    pid_file: PathBuf,
    #[arg(long, env = "GOBLIN_LOG_FILE", default_value = "/var/log/goblin.log")]
    log_file: PathBuf,
    #[arg(long, env = "GOBLIN_CLUSTER_KEY")]
    cluster_key: Option<String>,
    #[arg(long, env = "GOBLIN_SNAPSHOT_DIR")]
    snapshot_dir: Option<std::path::PathBuf>,
    #[arg(long, env = "GOBLIN_MODE", default_value = "local")]
    mode: String,
    #[arg(long, env = "GOBLIN_PVC_ROOT", default_value = "/var/goblin")]
    pvc_root: std::path::PathBuf,
    #[arg(long, env = "GOBLIN_LEASE_NAME", default_value = "goblin-scheduler")]
    lease_name: String,
    #[arg(long, env = "GOBLIN_SNAPSHOT_INTERVAL_SECONDS", default_value = "300")]
    snapshot_interval_seconds: u64,
    /// Internal: set by the `--daemon` launcher after detaching the child.
    #[arg(long, hide = true)]
    daemon_child: bool,
}

static START_TIME: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

#[derive(Debug, Serialize, Clone)]
struct HealthReport {
    worker_id: String,
    status: WorkerStatus,
    paired: bool,
    uptime_seconds: u64,
    load: u8,
    active_traces: usize,
    scheduled_tasks: usize,
    version: &'static str,
}

#[derive(Debug, Serialize, Clone)]
struct PlatformInfo {
    os: String,
    arch: String,
    family: String,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _ = rustls::crypto::ring::default_provider().install_default();

    START_TIME.set(Instant::now()).ok();

    let args = Args::parse();

    if args.daemon && !args.daemon_child {
        daemonize::spawn_detached(&args)?;
        return Ok(());
    }

    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env())
        .init();

    // A detached daemon writes its own pidfile once it owns the process, and
    // removes it on a clean exit (including a shutdown signal).
    let _pid_guard = if args.daemon_child {
        Some(daemonize::PidFileGuard::write(args.pid_file.clone())?)
    } else {
        None
    };

    let worker_id = match args.worker_id {
        Some(id) => WorkerId(id),
        None => WorkerId::generate(),
    };

    let workspace_root = args.workspace_root.clone();
    let state = state::AppState::new(worker_id.clone());
    {
        let mut config = state.config.lock();
        config.workspace_root = args.workspace_root.clone();
        config.llm_provider = std::env::var("LLM_PROVIDER").ok();
        config.llm_model = std::env::var("LLM_MODEL").ok();
        config.llm_base_url = std::env::var("LLM_BASE_URL").ok();
    }

    let cluster_mode = args.mode == "cluster";
    state.set_cluster_mode(cluster_mode);

    let pvc_root = args.pvc_root.clone();
    let task_store_path = if cluster_mode && !args.task_store.is_absolute() {
        pvc_root.join("tasks.db")
    } else {
        args.task_store.clone()
    };
    let vault_path = if cluster_mode && !args.vault_path.is_absolute() {
        pvc_root.join("vault.json")
    } else {
        args.vault_path.clone()
    };
    let store_path = if cluster_mode {
        pvc_root.join("worker.db")
    } else {
        workspace_root.join("worker.db")
    };
    let snapshot_dir = if cluster_mode && args.snapshot_dir.is_none() {
        Some(pvc_root.join("snapshots"))
    } else {
        args.snapshot_dir.clone()
    };

    state.file_vault.lock().set_path(vault_path.clone());
    // Best-effort vault load with empty passphrase; client can unlock later.
    let _ = state.load_vault(b"");
    std::fs::create_dir_all(&workspace_root)?;
    std::fs::create_dir_all(store_path.parent().unwrap_or(&pvc_root))?;
    state.set_store_path(store_path)?;

    let leader_state = if cluster_mode {
        let leader_state = leader::LeaderState::new(false);
        if leader::in_cluster() {
            match leader::KubeLeaderElector::from_in_cluster(&args.lease_name)? {
                Some(elector) => {
                    let elector = std::sync::Arc::new(elector);
                    if let Ok(true) = elector.acquire_or_renew().await {
                        leader_state.set_leader(true);
                    }
                    elector.start();
                }
                None => leader_state.set_leader(true),
            }
        } else {
            leader_state.set_leader(true);
        }
        leader_state
    } else {
        leader::LeaderState::new(true)
    };
    state.set_leader_state(leader_state.clone());

    if let Some(key_str) = args.cluster_key {
        let cluster_key: ClusterKey = key_str.parse().context("invalid cluster key")?;
        state.set_cluster_key(cluster_key.clone());
        if let Some(snapshot_dir) = snapshot_dir {
            std::fs::create_dir_all(&snapshot_dir)?;
            let provider = Arc::new(LocalSnapshotProvider::new(snapshot_dir));
            state.set_snapshot_provider(provider.clone());
            let runner = snapshot_runner::SnapshotRunner::new(
                state.clone(),
                provider,
                cluster_key,
                Duration::from_secs(args.snapshot_interval_seconds),
                cluster_mode,
            );
            if runner.restore_if_empty()? {
                tracing::info!("restored worker state from snapshot");
            }
            runner.start();
        }
    }

    // Install signal handling early: SIGTERM/SIGINT latches the shutdown flag,
    // stops accepting, closes open connections and lets the cleanup below cancel
    // scheduler/harness runs and terminate their descendants.
    {
        let signal_state = Arc::clone(&state);
        tokio::spawn(async move {
            let signal = shutdown_signal().await;
            if !signal_state.shutdown_requested() {
                tracing::info!(signal, "shutdown signal received; stopping worker");
            }
            signal_state.request_shutdown();
        });
    }

    let task_store = task_store::TaskStore::open(task_store_path)?;
    let scheduler = Arc::new(scheduler::Scheduler::new_with_default_runner(
        state.clone(),
        task_store,
    ));
    let scheduler_for_state = Arc::clone(&scheduler);
    scheduler.start_loop(Duration::from_secs(5), leader_state);
    state.set_scheduler(scheduler_for_state);

    // A sandbox behind NAT has no inbound address, so it dials the gateway. A
    // broken gateway environment fails startup; a dropped connection only
    // reconnects and never stops the local endpoint.
    match gateway_client::GatewaySettings::from_env_with_worker_id(&state.worker_id.0) {
        Ok(Some(settings)) => {
            tracing::info!(
                url = %settings.url,
                worker_id = %settings.worker_id,
                "connecting out to goble-gateway"
            );
            let gateway_state = Arc::clone(&state);
            tokio::spawn(gateway_client::run(gateway_state, settings));
        }
        Ok(None) => {}
        Err(error) => return Err(anyhow::anyhow!(error)),
    }

    let app = Router::new()
        .route("/", get(root_handler))
        .route("/health", get(health_handler))
        .route("/platform", get(platform_handler))
        .route("/mcp", get(mcp::list_mcp_handler))
        .route("/pair", post(pairing::pair_handler))
        .route("/status", get(pairing::status_handler))
        .route("/ws", get(websocket::ws_handler))
        .with_state(state.clone());

    let serve_result: anyhow::Result<()> = if let Some(bundle_path) = args.tls_bundle {
        let bundle_json = tokio::fs::read_to_string(&bundle_path).await?;
        let bundle: WorkerBundle = serde_json::from_str(&bundle_json)?;
        let rustls_config = RustlsConfig::from_config(Arc::new(bundle.server_config()?));
        state.set_worker_bundle(bundle);
        let addr: std::net::SocketAddr = args.bind.parse()?;

        let handle = axum_server::Handle::new();
        let listening_handle = handle.clone();
        let shutdown_state = Arc::clone(&state);
        let shutdown_handle = handle.clone();
        tokio::spawn(async move {
            shutdown_state.wait_for_shutdown().await;
            shutdown_handle.graceful_shutdown(Some(SHUTDOWN_GRACE));
        });
        let mut server = tokio::spawn(async move {
            axum_server::bind_rustls(addr, rustls_config)
                .handle(handle)
                .serve(app.into_make_service())
                .await
        });

        // The TLS server binds inside `serve`; only report startup ready once
        // the listener is actually accepting (or the server exited early).
        let early = tokio::select! {
            biased;
            result = &mut server => Some(flatten_server_result(result)),
            addr = listening_handle.listening() => {
                if addr.is_some() {
                    tracing::info!("goblin listening with mTLS on {}", args.bind);
                    if let Err(error) = daemonize::notify_ready() {
                        server.abort();
                        let _ = (&mut server).await;
                        state.graceful_shutdown(CLEANUP_GRACE).await;
                        return Err(error);
                    }
                }
                None
            }
        };
        match early {
            Some(result) => result,
            None => await_server(&state, &mut server, SHUTDOWN_GRACE).await,
        }
    } else {
        let listener = tokio::net::TcpListener::bind(&args.bind).await?;
        tracing::info!("goblin listening on {}", args.bind);
        if let Err(error) = daemonize::notify_ready() {
            state.graceful_shutdown(CLEANUP_GRACE).await;
            return Err(error);
        }
        let shutdown_state = Arc::clone(&state);
        let mut server = tokio::spawn(async move {
            axum::serve(listener, app)
                .with_graceful_shutdown(async move {
                    shutdown_state.wait_for_shutdown().await;
                })
                .await
        });
        await_server(&state, &mut server, SHUTDOWN_GRACE).await
    };
    // Stop accepting already happened; now cancel runs, kill process groups and
    // PTY sessions, reap failed/closed PTY children and stop MCP/CUA children.
    state.graceful_shutdown(CLEANUP_GRACE).await;
    serve_result?;

    Ok(())
}

/// Wait for SIGTERM or SIGINT (Ctrl-C on non-Unix).
async fn shutdown_signal() -> &'static str {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut terminate = match signal(SignalKind::terminate()) {
            Ok(signal) => signal,
            Err(error) => {
                tracing::warn!("could not register SIGTERM handler: {error}");
                let _ = tokio::signal::ctrl_c().await;
                return "SIGINT";
            }
        };
        let mut interrupt = match signal(SignalKind::interrupt()) {
            Ok(signal) => signal,
            Err(error) => {
                tracing::warn!("could not register SIGINT handler: {error}");
                let _ = tokio::signal::ctrl_c().await;
                return "SIGINT";
            }
        };
        tokio::select! {
            _ = terminate.recv() => "SIGTERM",
            _ = interrupt.recv() => "SIGINT",
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
        "Ctrl-C"
    }
}

/// Wait for the spawned server to finish, aborting it if it exceeds `grace`
/// after shutdown has been requested.
async fn await_server(
    state: &Arc<state::AppState>,
    server: &mut tokio::task::JoinHandle<std::io::Result<()>>,
    grace: Duration,
) -> anyhow::Result<()> {
    if state.shutdown_requested() {
        return finish_server(server, grace).await;
    }
    tokio::select! {
        biased;
        result = &mut *server => flatten_server_result(result),
        _ = state.wait_for_shutdown() => finish_server(server, grace).await,
    }
}

async fn finish_server(
    server: &mut tokio::task::JoinHandle<std::io::Result<()>>,
    grace: Duration,
) -> anyhow::Result<()> {
    match tokio::time::timeout(grace, &mut *server).await {
        Ok(result) => flatten_server_result(result),
        Err(_) => {
            tracing::warn!("server did not drain within {grace:?}; aborting it");
            server.abort();
            let _ = (&mut *server).await;
            Ok(())
        }
    }
}

fn flatten_server_result(
    result: Result<std::io::Result<()>, tokio::task::JoinError>,
) -> anyhow::Result<()> {
    match result {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) => Err(error.into()),
        Err(error) if error.is_cancelled() => Ok(()),
        Err(error) => Err(anyhow::anyhow!("server task failed: {error}")),
    }
}

async fn root_handler() -> &'static str {
    "Goblin Worker"
}

async fn platform_handler() -> axum::Json<PlatformInfo> {
    axum::Json(PlatformInfo {
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        family: std::env::consts::FAMILY.to_string(),
    })
}

async fn health_handler(State(state): State<Arc<state::AppState>>) -> axum::Json<HealthReport> {
    let uptime_seconds = START_TIME.get().map(|t| t.elapsed().as_secs()).unwrap_or(0);
    let scheduled_tasks = state
        .scheduler()
        .map(|s: Arc<scheduler::Scheduler>| s.list_tasks().unwrap_or_default().len())
        .unwrap_or(0);
    axum::Json(HealthReport {
        worker_id: state.worker_id.to_string(),
        status: WorkerStatus::Online,
        paired: state.is_mtls_active() || state.pairing_hash.lock().is_some(),
        uptime_seconds,
        load: 0,
        active_traces: state.traces.lock().len(),
        scheduled_tasks,
        version: env!("CARGO_PKG_VERSION"),
    })
}

mod daemonize {
    use std::fs::OpenOptions;
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant, SystemTime};

    use anyhow::{bail, Context};

    /// Environment variable carrying the readiness file path to the detached
    /// child. The parent polls it; the child writes it only after its listener
    /// is bound (or the TLS server is listening), so a failed bind is reported
    /// as a failed startup instead of a silently dead daemon.
    const READY_ENV: &str = "GOBLIN_DAEMON_READY_FILE";
    const STARTUP_TIMEOUT: Duration = Duration::from_secs(15);
    const POLL: Duration = Duration::from_millis(25);

    /// Spawn a detached child with `setsid`, stdio redirected to the log file,
    /// and wait (bounded) for it to report readiness. The child itself writes
    /// its pidfile and removes it on exit.
    pub fn spawn_detached(args: &super::Args) -> anyhow::Result<()> {
        let pid_file = &args.pid_file;
        let log_file = &args.log_file;
        if let Some(parent) = pid_file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if let Ok(text) = std::fs::read_to_string(pid_file) {
            if let Ok(pid) = text.trim().parse::<u32>() {
                if pid_alive(pid) {
                    bail!(
                        "goblin daemon already running (pid {pid}, pidfile {})",
                        pid_file.display()
                    );
                }
            }
            // Stale pidfile from a crashed daemon: remove before the child
            // writes its own pid.
            let _ = std::fs::remove_file(pid_file);
        }
        if let Some(parent) = log_file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_file)
            .with_context(|| format!("open log file {}", log_file.display()))?;
        let log_err = log
            .try_clone()
            .with_context(|| format!("clone log file {}", log_file.display()))?;

        let ready_path = unique_ready_path();
        let _ = std::fs::remove_file(&ready_path);

        let current_exe = std::env::current_exe()?;
        // Forward the original arguments minus `--daemon` / any stale
        // `--daemon-child`; keep `--pid-file` and `--log-file` (and their
        // values) so the child knows where to write its own state.
        let forwarded: Vec<String> = std::env::args()
            .skip(1)
            .filter(|arg| {
                arg != "--daemon"
                    && !arg.starts_with("--daemon=")
                    && arg != "--daemon-child"
                    && !arg.starts_with("--daemon-child=")
            })
            .collect();

        // Prefer the `setsid` helper to start a new session (detaching from the
        // launching terminal) without `unsafe`; fall back to a plain new
        // process group when util-linux's helper is unavailable.
        let (program, mut cmd) = match find_in_path("setsid") {
            Some(setsid) => {
                let mut cmd = Command::new(setsid);
                cmd.arg(&current_exe);
                (format!("setsid {}", current_exe.display()), cmd)
            }
            None => {
                let cmd = Command::new(&current_exe);
                #[cfg(unix)]
                let cmd = {
                    use std::os::unix::process::CommandExt;
                    let mut cmd = cmd;
                    cmd.process_group(0);
                    cmd
                };
                #[cfg(not(unix))]
                let cmd = cmd;
                (current_exe.display().to_string(), cmd)
            }
        };
        cmd.args(forwarded)
            .arg("--daemon-child")
            .env(READY_ENV, &ready_path)
            .stdin(Stdio::null())
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(log_err));

        let mut child = cmd
            .spawn()
            .with_context(|| format!("spawn daemonized {program}"))?;
        let child_pid = child.id();
        let deadline = Instant::now() + STARTUP_TIMEOUT;
        loop {
            if let Ok(contents) = std::fs::read_to_string(&ready_path) {
                if contents.trim() == "ready" {
                    let _ = std::fs::remove_file(&ready_path);
                    let _ = std::env::remove_var(READY_ENV);
                    return Ok(());
                }
            }
            match child.try_wait() {
                Ok(Some(status)) => {
                    let _ = std::fs::remove_file(&ready_path);
                    let tail = log_tail(log_file);
                    bail!(
                        "goblin daemon exited before becoming ready (status {status}); see {}{tail}",
                        log_file.display()
                    );
                }
                Ok(None) => {}
                Err(error) => {
                    let _ = std::fs::remove_file(&ready_path);
                    bail!("could not check daemon startup: {error}");
                }
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                let _ = std::fs::remove_file(&ready_path);
                bail!(
                    "goblin daemon (pid {child_pid}) did not become ready within {}s; see {}",
                    STARTUP_TIMEOUT.as_secs(),
                    log_file.display()
                );
            }
            std::thread::sleep(POLL);
        }
    }

    #[cfg(target_os = "linux")]
    fn pid_alive(pid: u32) -> bool {
        if pid == 0 {
            return false;
        }
        match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            Ok(stat) => {
                let state = stat
                    .rfind(')')
                    .and_then(|close| stat[close + 1..].split_whitespace().next());
                state != Some("Z")
            }
            Err(_) => false,
        }
    }

    #[cfg(all(unix, not(target_os = "linux")))]
    fn pid_alive(pid: u32) -> bool {
        pid > 0 && nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid as i32), None).is_ok()
    }

    #[cfg(not(unix))]
    fn pid_alive(_pid: u32) -> bool {
        false
    }

    fn find_in_path(name: &str) -> Option<PathBuf> {
        let path = std::env::var_os("PATH")?;
        std::env::split_paths(&path)
            .map(|dir| dir.join(name))
            .find(|candidate| candidate.is_file())
    }

    fn unique_ready_path() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!("goblin-ready-{}-{nanos}.tmp", std::process::id()))
    }

    fn log_tail(log_file: &Path) -> String {
        let Ok(text) = std::fs::read_to_string(log_file) else {
            return String::new();
        };
        let lines: Vec<&str> = text.lines().rev().take(3).collect();
        if lines.is_empty() {
            return String::new();
        }
        let tail: Vec<&str> = lines.into_iter().rev().collect();
        format!("\n{}", tail.join("\n"))
    }

    /// Report startup readiness to the launcher, if this is a detached child.
    pub fn notify_ready() -> anyhow::Result<()> {
        let Ok(path) = std::env::var(READY_ENV) else {
            return Ok(());
        };
        let tmp = PathBuf::from(format!("{path}.tmp"));
        std::fs::write(&tmp, b"ready\n")
            .with_context(|| format!("write readiness file {}", tmp.display()))?;
        std::fs::rename(&tmp, &path).with_context(|| format!("publish readiness file {path}"))?;
        let _ = std::env::remove_var(READY_ENV);
        Ok(())
    }

    /// Owns the daemon child's pidfile: written at startup, removed on clean
    /// exit when it still names this process.
    pub struct PidFileGuard {
        path: PathBuf,
        pid: u32,
    }

    impl PidFileGuard {
        pub fn write(path: PathBuf) -> anyhow::Result<Self> {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let pid = std::process::id();
            {
                let mut file = OpenOptions::new()
                    .create(true)
                    .write(true)
                    .truncate(true)
                    .open(&path)
                    .with_context(|| format!("write pidfile {}", path.display()))?;
                writeln!(file, "{pid}")?;
            }
            Ok(Self { path, pid })
        }
    }

    impl Drop for PidFileGuard {
        fn drop(&mut self) {
            if let Ok(text) = std::fs::read_to_string(&self.path) {
                if text.trim() == self.pid.to_string() {
                    let _ = std::fs::remove_file(&self.path);
                }
            }
        }
    }
}
