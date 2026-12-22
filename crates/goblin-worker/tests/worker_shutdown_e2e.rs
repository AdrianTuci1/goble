//! H5 verification: the real `goblin` worker dies cleanly on SIGTERM, kills
//! PTY and harness descendants, and its `--daemon` launcher detaches a child
//! only after real startup readiness.

use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use goble_core::agent::{AgentId, AgentSpec};
use goble_core::protocol::{encode_pty_bytes, DesktopMessage, WorkerMessage};
use tokio::io::{AsyncBufReadExt, BufReader};

const GOBLIN_BIN: &str = env!("CARGO_BIN_EXE_goblin");
const TEST_TIMEOUT: Duration = Duration::from_secs(20);
const WAIT: Duration = Duration::from_secs(15);

fn find_free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    listener.local_addr().unwrap().port()
}

fn pid_alive(pid: u32) -> bool {
    #[cfg(target_os = "linux")]
    {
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
    {
        nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid as i32), None).is_ok()
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        false
    }
}

async fn wait_pid_gone(pid: u32) -> bool {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        if !pid_alive(pid) {
            return true;
        }
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

async fn wait_pid_file(path: &Path) -> u32 {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        if let Ok(text) = std::fs::read_to_string(path) {
            if let Ok(pid) = text.trim().parse::<u32>() {
                return pid;
            }
        }
        if tokio::time::Instant::now() >= deadline {
            panic!("pid file {} never appeared", path.display());
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

struct WorkerProcess(tokio::process::Child);

impl WorkerProcess {
    fn pid(&self) -> u32 {
        self.0.id().expect("worker pid")
    }
}

impl Drop for WorkerProcess {
    fn drop(&mut self) {
        let _ = self.0.start_kill();
    }
}

async fn drain_logs<R>(reader: R)
where
    R: tokio::io::AsyncRead + Unpin,
{
    let mut lines = BufReader::new(reader).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        eprintln!("worker log: {line}");
    }
}

fn spawn_worker(dir: &Path, port: u16, extra_env: &[(&str, String)]) -> WorkerProcess {
    assert!(
        Path::new(GOBLIN_BIN).exists(),
        "cargo did not build the `goblin` binary at {GOBLIN_BIN}"
    );
    let mut command = tokio::process::Command::new(GOBLIN_BIN);
    command
        .args([
            "--bind",
            &format!("127.0.0.1:{port}"),
            "--workspace-root",
            &dir.join("workspace").display().to_string(),
            "--task-store",
            &dir.join("tasks.db").display().to_string(),
            "--vault-path",
            &dir.join("vault.json").display().to_string(),
        ])
        .env("RUST_LOG", "info")
        .env("LLM_PROVIDER", "mock")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for (key, value) in extra_env {
        command.env(key, value);
    }
    let mut child = command.spawn().expect("spawn goblin-worker");
    if let Some(stderr) = child.stderr.take() {
        tokio::spawn(drain_logs(stderr));
    }
    if let Some(stdout) = child.stdout.take() {
        tokio::spawn(drain_logs(stdout));
    }
    WorkerProcess(child)
}

async fn wait_healthy(port: u16) {
    let url = format!("http://127.0.0.1:{port}/health");
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        if let Ok(response) = reqwest::get(&url).await {
            if response.status().is_success() {
                if let Ok(report) = response.json::<serde_json::Value>().await {
                    if report["status"] == "Online" {
                        return;
                    }
                }
            }
        }
        if tokio::time::Instant::now() >= deadline {
            panic!("worker health endpoint never became ready on port {port}");
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn write_fake_dsh(dir: &Path, dsh_pid: &Path, dsh_child_pid: &Path) -> PathBuf {
    let path = dir.join("fake-dsh.sh");
    std::fs::write(
        &path,
        format!(
            r#"#!/bin/sh
cat >/dev/null
printf '%s\n' "$$" > '{}'
sleep 300 &
printf '%s\n' "$!" > '{}'
printf '%s\n' '{{"type":"session","sessionId":"shutdown-session"}}'
printf '%s\n' '{{"type":"status","phase":"turn_start","turn":1}}'
wait
"#,
            dsh_pid.display(),
            dsh_child_pid.display()
        ),
    )
    .expect("write fake dsh");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .expect("chmod fake dsh");
    }
    path
}

fn thread_reply(trace_id: &str) -> DesktopMessage {
    let now = chrono::Utc::now().to_rfc3339();
    let spec = AgentSpec {
        id: AgentId("agent-shutdown".to_string()),
        name: "Shutdown session".to_string(),
        description: String::new(),
        prompt: "You are a coding agent.".to_string(),
        tools: Vec::new(),
        triggers: Vec::new(),
        mcp_ids: Vec::new(),
        created_at: now.clone(),
        updated_at: now,
    };
    DesktopMessage::RunAgentForThreadReply {
        trace_id: trace_id.to_string(),
        thread_id: format!("thread-{trace_id}"),
        agent_id: AgentId("agent-shutdown".to_string()),
        prompt: "wait forever".to_string(),
        spec,
        mcp_servers: Vec::new(),
    }
}

/// SIGTERM to the foreground worker stops it, kills both a PTY session (shell
/// plus descendant) and a running DSH harness process group (script plus
/// descendant), and exits with status 0 within the test timeout.
#[tokio::test]
async fn sigterm_kills_pty_and_harness_descendants_and_exits_cleanly() {
    let dir = tempfile::tempdir().expect("tempdir");
    let port = find_free_port();
    let dsh_pid_file = dir.path().join("dsh.pid");
    let dsh_child_pid_file = dir.path().join("dsh-child.pid");
    let script = write_fake_dsh(dir.path(), &dsh_pid_file, &dsh_child_pid_file);
    let home = dir.path().join("dsh-home");
    let workspace = dir.path().join("dsh-workspace");
    let harness = dir.path().join("harness.yml");
    std::fs::create_dir_all(&workspace).unwrap();
    std::fs::write(&harness, "# fixture\n").unwrap();

    let mut worker = spawn_worker(
        dir.path(),
        port,
        &[
            ("GOBLE_HARNESS", "dsh".to_string()),
            ("GOBLE_DSH_BIN", script.display().to_string()),
            ("GOBLE_DSH_HARNESS", harness.display().to_string()),
            ("GOBLE_DSH_HOME", home.display().to_string()),
            ("GOBLE_DSH_WORKSPACE", workspace.display().to_string()),
            ("GOBLE_DSH_TIMEOUT_SECONDS", "60".to_string()),
        ],
    );
    let worker_pid = worker.pid();
    wait_healthy(port).await;

    let (ws_stream, _) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/ws"))
        .await
        .expect("connect ws");
    let (mut write, mut read) = ws_stream.split();

    // Start a remote-DSH harness run and wait for its process tree.
    let frame = thread_reply("trace-shutdown");
    write
        .send(tokio_tungstenite::tungstenite::Message::Text(
            serde_json::to_string(&frame).unwrap().into(),
        ))
        .await
        .expect("send run frame");
    let dsh_pid = wait_pid_file(&dsh_pid_file).await;
    let dsh_child_pid = wait_pid_file(&dsh_child_pid_file).await;
    assert!(pid_alive(dsh_pid), "dsh harness should be running");
    assert!(pid_alive(dsh_child_pid), "dsh descendant should be running");

    // Open a PTY and start a shell with a long-lived descendant.
    let pty_frame = DesktopMessage::OpenPty {
        pane_id: "pane-shutdown".to_string(),
        cwd: dir.path().display().to_string(),
        cols: 80,
        rows: 24,
    };
    write
        .send(tokio_tungstenite::tungstenite::Message::Text(
            serde_json::to_string(&pty_frame).unwrap().into(),
        ))
        .await
        .expect("send open pty");
    tokio::time::timeout(WAIT, async {
        loop {
            let Some(Ok(tokio_tungstenite::tungstenite::Message::Text(text))) = read.next().await
            else {
                continue;
            };
            if let Ok(message) = serde_json::from_str::<WorkerMessage>(&text) {
                if matches!(message, WorkerMessage::PtyOpened { .. }) {
                    break;
                }
            }
        }
    })
    .await
    .expect("pty opened frame");

    let shell_pid_file = dir.path().join("pty-shell.pid");
    let pty_child_pid_file = dir.path().join("pty-child.pid");
    let command = format!(
        "echo $$ > '{}'; sleep 300 & echo $! > '{}'\n",
        shell_pid_file.display(),
        pty_child_pid_file.display()
    );
    let input = DesktopMessage::PtyInput {
        pane_id: "pane-shutdown".to_string(),
        data: encode_pty_bytes(command.as_bytes()),
    };
    write
        .send(tokio_tungstenite::tungstenite::Message::Text(
            serde_json::to_string(&input).unwrap().into(),
        ))
        .await
        .expect("send pty input");
    let shell_pid = wait_pid_file(&shell_pid_file).await;
    let pty_child_pid = wait_pid_file(&pty_child_pid_file).await;
    assert!(pid_alive(shell_pid), "pty shell should be running");
    assert!(pid_alive(pty_child_pid), "pty descendant should be running");

    // Graceful shutdown signal.
    nix::sys::signal::kill(
        nix::unistd::Pid::from_raw(worker_pid as i32),
        nix::sys::signal::Signal::SIGTERM,
    )
    .expect("send SIGTERM to worker");

    let status = tokio::time::timeout(WAIT, worker.0.wait())
        .await
        .expect("worker exits after SIGTERM")
        .expect("wait worker");
    assert!(
        status.success(),
        "graceful shutdown exits cleanly: {status}"
    );

    for (label, pid) in [
        ("pty shell", shell_pid),
        ("pty descendant", pty_child_pid),
        ("dsh harness", dsh_pid),
        ("dsh descendant", dsh_child_pid),
    ] {
        assert!(
            wait_pid_gone(pid).await,
            "{label} (pid {pid}) survived worker SIGTERM"
        );
    }

    // Port is no longer accepting after the worker stopped.
    assert!(
        reqwest::get(format!("http://127.0.0.1:{port}/health"))
            .await
            .is_err(),
        "the worker stopped accepting connections"
    );
}

/// Kill a daemon child left behind if an assertion fails.
struct DaemonChildGuard(u32);

impl Drop for DaemonChildGuard {
    fn drop(&mut self) {
        if self.0 > 0 && pid_alive(self.0) {
            let _ = nix::sys::signal::kill(
                nix::unistd::Pid::from_raw(self.0 as i32),
                nix::sys::signal::Signal::SIGKILL,
            );
        }
    }
}

#[tokio::test]
async fn daemon_flag_verifies_startup_and_cleans_up_its_own_pidfile() {
    let dir = tempfile::tempdir().expect("tempdir");
    let port = find_free_port();
    let pid_file = dir.path().join("goblin.pid");
    let log_file = dir.path().join("goblin.log");
    let status = tokio::time::timeout(
        TEST_TIMEOUT,
        tokio::process::Command::new(GOBLIN_BIN)
            .args([
                "--daemon",
                "--bind",
                &format!("127.0.0.1:{port}"),
                "--workspace-root",
                &dir.path().join("workspace").display().to_string(),
                "--task-store",
                &dir.path().join("tasks.db").display().to_string(),
                "--vault-path",
                &dir.path().join("vault.json").display().to_string(),
                "--pid-file",
                &pid_file.display().to_string(),
                "--log-file",
                &log_file.display().to_string(),
            ])
            .env("LLM_PROVIDER", "mock")
            .status(),
    )
    .await
    .expect("daemon launcher returns promptly")
    .expect("run daemon launcher");
    if !status.success() {
        let log = std::fs::read_to_string(&log_file).unwrap_or_default();
        panic!("daemon launcher failed ({status}); log:\n{log}");
    }

    let child_pid = wait_pid_file(&pid_file).await;
    let _guard = DaemonChildGuard(child_pid);
    assert!(pid_alive(child_pid), "daemon child should be running");
    wait_healthy(port).await;

    nix::sys::signal::kill(
        nix::unistd::Pid::from_raw(child_pid as i32),
        nix::sys::signal::Signal::SIGTERM,
    )
    .expect("send SIGTERM to daemon child");
    assert!(
        wait_pid_gone(child_pid).await,
        "daemon child exits on SIGTERM"
    );
    let deadline = tokio::time::Instant::now() + WAIT;
    while pid_file.exists() && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(!pid_file.exists(), "daemon child removes its pidfile");
}

#[tokio::test]
async fn daemon_launcher_reports_a_failed_startup() {
    let dir = tempfile::tempdir().expect("tempdir");
    // Hold the port so the child's bind fails.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind occupied port");
    let port = listener.local_addr().unwrap().port();
    let pid_file = dir.path().join("goblin.pid");
    let log_file = dir.path().join("goblin.log");
    let output = tokio::time::timeout(
        TEST_TIMEOUT,
        tokio::process::Command::new(GOBLIN_BIN)
            .args([
                "--daemon",
                "--bind",
                &format!("127.0.0.1:{port}"),
                "--workspace-root",
                &dir.path().join("workspace").display().to_string(),
                "--task-store",
                &dir.path().join("tasks.db").display().to_string(),
                "--vault-path",
                &dir.path().join("vault.json").display().to_string(),
                "--pid-file",
                &pid_file.display().to_string(),
                "--log-file",
                &log_file.display().to_string(),
            ])
            .env("LLM_PROVIDER", "mock")
            .output(),
    )
    .await
    .expect("daemon launcher returns promptly on failure")
    .expect("run daemon launcher");
    assert!(
        !output.status.success(),
        "launcher must fail when the daemon cannot bind"
    );
    drop(listener);
    assert!(
        !pid_file.exists(),
        "a failed daemon startup must not leave a stale pidfile"
    );
}
