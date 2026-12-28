use std::time::Duration;

use super::*;
use crate::harness::*;

use crate::harness::runner::{
    shell_line, shell_line_with, split_command_line, split_command_line_with, QuoteStyle,
};
use futures::StreamExt;
use goble_sandbox::Sandbox;

struct FakePaneSession {
    output: String,
    lines: std::sync::Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl PaneSession for FakePaneSession {
    async fn run_in_pane(&self, line: &str) -> Result<String> {
        self.lines.lock().unwrap().push(line.to_string());
        Ok(self.output.clone())
    }
}

/// One `run_command` tool call, driven through a real turn.
async fn run_command_result(
    runner: Arc<dyn CommandRunner>,
    command: &str,
    args: serde_json::Value,
) -> std::result::Result<String, String> {
    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    let llm = Arc::new(MockProvider::new(
        "mock",
        CompletionResponse {
            content: String::new(),
            tool_calls: vec![LlmToolCall {
                id: "tc-pane".to_string(),
                name: "run_command".to_string(),
                arguments: serde_json::json!({ "command": command, "args": args }),
            }],
            usage: None,
        },
    ));
    // These tests exercise the runner's routing, not the approval gate.
    let harness = Harness::new(store)
        .with_llm(llm)
        .with_runner(runner)
        .with_auto_approve(true);
    let events: Vec<_> = harness
        .run_turn(&chat_id, "run it", "mock", "mock")
        .collect()
        .await;
    for event in &events {
        match event {
            HarnessEvent::ToolCallFinished { result, .. } => return Ok(result.clone()),
            HarnessEvent::ToolCallError { message, .. } => return Err(message.clone()),
            _ => {}
        }
    }
    panic!("the turn produced no tool outcome: {events:?}");
}

/// The agent's shell tool runs in the pane's session and returns the pane's
/// output — the whole point of agent + terminal mode.

#[tokio::test]
async fn a_pane_session_runs_the_agents_command_and_returns_its_output() {
    let pane = Arc::new(FakePaneSession {
        output: "total 0\nfile.txt".to_string(),
        lines: std::sync::Mutex::new(Vec::new()),
    });
    let runner = Arc::new(
        RoutedCommandRunner::new(Arc::new(SandboxedCommandRunner::default_tools()))
            .with_pane_session(Some(pane.clone())),
    );
    assert!(runner.runs_in_pane());

    let result = run_command_result(runner, "ls", serde_json::json!(["-la"]))
        .await
        .expect("the pane's command succeeds");
    assert_eq!(result, "total 0\nfile.txt");
    assert_eq!(
        pane.lines.lock().unwrap().as_slice(),
        ["ls -la"],
        "the pane ran the composed command line"
    );
}

#[tokio::test]
async fn a_pane_session_is_not_gated_by_the_sandbox_allow_list() {
    let pane = Arc::new(FakePaneSession {
        output: "ran in the pane".to_string(),
        lines: std::sync::Mutex::new(Vec::new()),
    });
    let runner = Arc::new(
        RoutedCommandRunner::new(Arc::new(SandboxedCommandRunner::default_tools()))
            .with_pane_session(Some(pane)),
    );
    let result = run_command_result(runner, "rm", serde_json::json!(["-rf", "/tmp/nothing"]))
        .await
        .expect("the pane's shell is not allow-listed");
    assert_eq!(result, "ran in the pane");
}

#[tokio::test]
async fn the_sandbox_runs_the_tool_when_the_pane_has_no_session() {
    let runner = RoutedCommandRunner::new(Arc::new(SandboxedCommandRunner::default_tools()));
    assert!(!runner.runs_in_pane());

    // Direct runner use (not a turn) is the unattended path: the static
    // allow-list still bounds it.
    let err = runner
        .run("definitely-not-in-the-allow-list", &[])
        .await
        .expect_err("the sandbox still refuses an unknown command");
    assert!(
        err.to_string().contains("not in the allowed list"),
        "the sandbox's allow-list is still enforced: {err}"
    );
}

#[test]
fn a_pane_line_composes_the_argv_and_quotes_what_the_shell_would_change() {
    assert_eq!(shell_line("ls", &[]).as_deref(), Some("ls"));
    assert_eq!(
        shell_line("git", &["status".to_string()]).as_deref(),
        Some("git status")
    );
    assert_eq!(
        shell_line("echo", &["a b".to_string()]).as_deref(),
        Some("echo 'a b'")
    );
    assert_eq!(
        shell_line("echo", &["it's".to_string()]).as_deref(),
        Some("echo 'it'\\''s'")
    );
    assert_eq!(shell_line("   ", &[]), None);
}

#[test]
fn windows_quoting_uses_powershell_single_quotes_and_preserves_paths() {
    assert_eq!(
        shell_line_with(
            "echo",
            &["a b".to_string(), "it's".to_string()],
            QuoteStyle::Windows
        )
        .as_deref(),
        Some("echo 'a b' 'it''s'")
    );
    assert_eq!(
        shell_line_with(
            "type",
            &[r"C:\Users\O'Brien\My Files\notes.txt".to_string()],
            QuoteStyle::Windows
        )
        .as_deref(),
        Some(r"type 'C:\Users\O''Brien\My Files\notes.txt'")
    );
    assert_eq!(
        shell_line_with("echo", &["a b".to_string()], QuoteStyle::Posix).as_deref(),
        Some("echo 'a b'")
    );
    assert_eq!(
        shell_line_with("echo", &["it's".to_string()], QuoteStyle::Posix).as_deref(),
        Some("echo 'it'\''s'")
    );
}

#[test]
fn windows_command_lines_split_powershell_quotes_and_backslash_paths() {
    assert_eq!(
        split_command_line_with("echo 'a b' 'it''s'", QuoteStyle::Windows),
        Some((
            "echo".to_string(),
            vec!["a b".to_string(), "it's".to_string()]
        ))
    );
    assert_eq!(
        split_command_line_with(
            "\"C:\\Program Files\\Goble\\goble.exe\" --flag \"D:\\a dir\\\\\"",
            QuoteStyle::Windows
        ),
        Some((
            "C:\\Program Files\\Goble\\goble.exe".to_string(),
            vec!["--flag".to_string(), "D:\\a dir\\".to_string()]
        ))
    );
    assert_eq!(split_command_line_with("   ", QuoteStyle::Windows), None);
}

#[test]
fn windows_shell_line_round_trips_through_the_windows_splitter() {
    let command = "powershell";
    let args = vec![
        "-NoProfile".to_string(),
        "-Command".to_string(),
        "Write-Output 'hello world'".to_string(),
    ];
    let line = shell_line_with(command, &args, QuoteStyle::Windows).expect("compose");
    let (program, parsed) = split_command_line_with(&line, QuoteStyle::Windows).expect("split");
    assert_eq!(program, command);
    assert_eq!(parsed, args);
}

/// Windows `run_command` reaches both direct programs (`cmd /C`,
/// `powershell -Command`) and approved shell-wrapper lines; this test is
/// compile-checked by the Windows cross-target check and runs on a Windows
/// host.
#[cfg(windows)]
#[tokio::test]
async fn run_command_executes_programs_and_shell_wrappers_on_windows() {
    let dir = tempfile::tempdir().expect("temp dir");
    let runner = SandboxedCommandRunner::new(["cmd", "powershell"], 30, dir.path().to_path_buf());
    let out = runner
        .run("cmd", &["/C".to_string(), "echo hello-cmd".to_string()])
        .await
        .expect("cmd /C runs");
    assert!(out.contains("hello-cmd"), "{out}");

    let out = runner
        .run_line("cmd /C 'echo hello-line'")
        .await
        .expect("an approved cmd line runs");
    assert!(out.contains("hello-line"), "{out}");

    let out = runner
        .run(
            "powershell",
            &[
                "-NoProfile".to_string(),
                "-Command".to_string(),
                "Write-Output hello-ps".to_string(),
            ],
        )
        .await
        .expect("powershell -Command runs");
    assert!(out.contains("hello-ps"), "{out}");
}

#[test]
fn a_composed_line_splits_back_into_the_same_argv() {
    assert_eq!(
        split_command_line("git status"),
        Some(("git".to_string(), vec!["status".to_string()]))
    );
    assert_eq!(
        split_command_line("echo 'a b'"),
        Some(("echo".to_string(), vec!["a b".to_string()]))
    );
    assert_eq!(
        split_command_line("echo 'it'\\''s'"),
        Some(("echo".to_string(), vec!["it's".to_string()]))
    );
    assert_eq!(split_command_line("   "), None);
}

/// The approval card carries a full line. Approving it in a sandboxed pane must
/// run the command with its arguments, not fail because `"ls -la"` is not a
/// literal allow-list entry.
#[tokio::test]
async fn an_approved_line_runs_with_its_arguments_in_the_sandbox() {
    let runner = SandboxedCommandRunner::default_tools();
    let out = runner
        .run_line("echo 'hello world'")
        .await
        .expect("an allowed command with arguments runs");
    assert_eq!(out, "hello world");
}

/// The user saw this exact line and ran it, so the static allow-list must not
/// overrule that decision. The unattended path keeps the gate.
#[tokio::test]
async fn an_approved_line_is_authorized_even_outside_the_allow_list() {
    let runner = SandboxedCommandRunner::default_tools();
    let out = runner
        .run_line("printf approved")
        .await
        .expect("the approved command runs");
    assert_eq!(out, "approved");

    let err = runner
        .run("printf", &["approved".to_string()])
        .await
        .expect_err("an unapproved command keeps the allow-list gate");
    assert!(err.to_string().contains("not in the allowed list"), "{err}");
}

#[tokio::test]
async fn a_pane_receives_the_approved_line_verbatim() {
    let pane = Arc::new(FakePaneSession {
        output: "ran in the pane".to_string(),
        lines: std::sync::Mutex::new(Vec::new()),
    });
    let runner = RoutedCommandRunner::new(Arc::new(SandboxedCommandRunner::default_tools()))
        .with_pane_session(Some(pane.clone()));
    let out = runner
        .run_line("ls -la | head -5")
        .await
        .expect("the pane's shell runs the line");
    assert_eq!(out, "ran in the pane");
    assert_eq!(pane.lines.lock().unwrap().as_slice(), ["ls -la | head -5"]);
}

/// Full access is the mode whose copy promises unrestricted commands: the
/// selected mode, not the runner's static list, is the gate.
#[tokio::test]
async fn full_access_runs_a_command_outside_the_static_allow_list() {
    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    let llm = Arc::new(MockProvider::new(
        "mock",
        CompletionResponse {
            content: String::new(),
            tool_calls: vec![LlmToolCall {
                id: "tc13".to_string(),
                name: "run_command".to_string(),
                arguments: serde_json::json!({"command": "printf", "args": ["%s", "full-access"]}),
            }],
            usage: None,
        },
    ));
    let runner = Arc::new(SandboxedCommandRunner::default_tools());
    let harness = Harness::new(store)
        .with_llm(llm)
        .with_runner(runner)
        .with_permission_mode(PermissionMode::AlwaysApprove);
    let events: Vec<_> = harness
        .run_turn(&chat_id, "run it", "mock", "mock")
        .collect()
        .await;
    assert!(events.iter().any(|e| matches!(
        e,
        HarnessEvent::ToolCallFinished { result, .. } if result.contains("full-access")
    )));
}

/// A confined `bash` must reach `/dev/null` and its own descriptors. A shell
/// redirection, and `git status` opening `/dev/null` read-write, failed with
/// "Operation not permitted" inside the sandbox before the seatbelt device
/// allowances, though the same line worked outside it.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_sandboxed_bash_reaches_the_standard_devices() {
    let sandbox = harness_sandbox().expect("the seatbelt backend is available on macOS");
    let runner = SandboxedCommandRunner::default_tools().with_sandbox(Some(sandbox));
    let out = runner
        .run_line("bash -c 'echo hi > /dev/null && git --version > /dev/null && echo ok'")
        .await
        .expect("the confined shell reaches its standard devices");
    assert_eq!(out.trim(), "ok");
}

#[tokio::test]
async fn sandboxed_runner_without_sandbox_runs_directly() {
    let runner = SandboxedCommandRunner::default_tools();
    let out = runner
        .run("echo", &["fallthrough".to_string()])
        .await
        .unwrap();
    assert!(out.contains("fallthrough"));
}

#[tokio::test]
async fn sandboxed_runner_with_sandbox_none_is_noop() {
    let runner = SandboxedCommandRunner::default_tools().with_sandbox(None);
    let out = runner.run("echo", &["noop".to_string()]).await.unwrap();
    assert!(out.contains("noop"));
}

#[tokio::test]
async fn sandboxed_runner_degrades_when_backend_unavailable() {
    let profile = goble_sandbox::SandboxProfile::hardened("prod");
    let sb: Box<dyn Sandbox> = Box::new(goble_sandbox::NoopSandbox::new(profile));
    let runner = SandboxedCommandRunner::default_tools().with_sandbox(Some(sb));
    let out = runner.run("echo", &["degraded".to_string()]).await.unwrap();
    assert!(out.contains("degraded"));
}

/// IV: Plugins → Shell applies its timeout to the command it starts.
#[tokio::test]
async fn shell_limits_stop_a_command_at_the_configured_timeout() {
    let runner = SandboxedCommandRunner::new(["sh"], 60, std::env::temp_dir()).with_shell_limits(
        ShellLimits {
            command_timeout_ms: 30,
            output_cap_bytes: DEFAULT_SHELL_OUTPUT_CAP_BYTES,
        },
    );
    assert_eq!(runner.timeout_ms(), 30);
    let error = runner
        .run("sh", &["-c".to_string(), "sleep 5".to_string()])
        .await
        .expect_err("the command is terminated at the bound");
    assert!(
        error.to_string().contains("timed out after 30 ms"),
        "the error names the configured bound: {error}"
    );
}

/// IV: each stream keeps its own budget, so a flood on stdout does not hide
/// the stderr that explains a failure; the cut is named.
#[tokio::test]
async fn shell_limits_cap_each_output_stream_separately() {
    let runner = SandboxedCommandRunner::new(["sh"], 60, std::env::temp_dir()).with_shell_limits(
        ShellLimits {
            command_timeout_ms: DEFAULT_SHELL_TIMEOUT_MS,
            output_cap_bytes: 10,
        },
    );
    assert_eq!(runner.output_cap_bytes(), 10);
    let output = runner
        .run(
            "sh",
            &[
                "-c".to_string(),
                "printf 'AAAAAAAAAAAAAAAAAAAA'; printf 'BBBBBBBBBBBBBBBBBBBB' >&2; exit 1"
                    .to_string(),
            ],
        )
        .await
        .expect_err("exit 1 is a failed command");
    assert!(
        output.to_string().matches('A').count() <= 10,
        "stdout is capped: {output}"
    );
    assert!(
        output.to_string().matches('B').count() <= 10,
        "stderr keeps its own budget: {output}"
    );
    assert!(
        output.to_string().matches("bytes cut").count() >= 2,
        "both streams name their cut: {output}"
    );
}

/// A tool that printed a whole tree, or a read of a generated file, is cut
/// before its row is written: that row is replayed in every request after it,
/// and a body past the provider's own limit is refused with 413 whatever the
/// token window allows.
#[test]
fn a_tool_output_past_its_cap_keeps_its_head_and_tail() {
    let mut output = String::from("head ");
    output.push_str(&"x".repeat(MAX_TOOL_OUTPUT_BYTES));
    output.push_str(" tail");
    let capped = ToolOutcome::text(output.clone()).capped();
    assert!(capped.output.len() <= MAX_TOOL_OUTPUT_BYTES + 96);
    assert!(capped.output.starts_with("head "));
    assert!(capped.output.ends_with(" tail"));
    assert!(
        capped.output.contains("bytes cut"),
        "the cut names what it dropped"
    );

    // A multi-byte character straddling the cut is not split: the text stays
    // valid UTF-8 and the note still lands.
    let wide = "ă".repeat(MAX_TOOL_OUTPUT_BYTES);
    let capped = ToolOutcome::text(wide).capped();
    assert!(capped.output.len() <= MAX_TOOL_OUTPUT_BYTES + 96);
    assert!(capped.output.contains("bytes cut"));

    // Under the cap an output is untouched.
    let small = ToolOutcome::text("a small result");
    assert_eq!(small.capped().output, "a small result");
}

/// Whether `pid` is still present (including as a zombie). Unix only.
#[cfg(unix)]
fn process_alive(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// Parse a pid file once the shell has written it.
#[cfg(unix)]
fn read_pid(path: &std::path::Path) -> Option<u32> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| text.trim().parse::<u32>().ok())
}

/// Wait for a command script to write both its own pid and its child's pid.
#[cfg(unix)]
async fn wait_for_pid_files(
    parent_file: &std::path::Path,
    child_file: &std::path::Path,
) -> (u32, u32) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let (Some(parent), Some(child)) = (read_pid(parent_file), read_pid(child_file)) {
            return (parent, child);
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the shell did not write its pid files in time"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Assert a process is gone, polling briefly so reaping can finish.
#[cfg(unix)]
async fn assert_pid_gone(pid: u32) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while process_alive(pid) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "process {pid} outlived the killed command"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[cfg(unix)]
fn pid_script(parent_file: &std::path::Path, child_file: &std::path::Path) -> String {
    format!(
        "sleep 300 & echo $! > '{}'; echo $$ > '{}'; wait",
        child_file.display(),
        parent_file.display()
    )
}

/// H1: a shell command that times out kills its descendants too, and the error
/// says the process group was cleaned up.
#[cfg(unix)]
#[tokio::test]
async fn a_timeout_kills_the_shell_and_its_child() {
    let dir = tempfile::tempdir().unwrap();
    let parent_file = dir.path().join("parent.pid");
    let child_file = dir.path().join("child.pid");
    let script = pid_script(&parent_file, &child_file);
    let runner = SandboxedCommandRunner::new(["sh"], 60, dir.path().to_path_buf())
        .with_shell_limits(ShellLimits {
            command_timeout_ms: 1200,
            output_cap_bytes: DEFAULT_SHELL_OUTPUT_CAP_BYTES,
        });

    let error = runner
        .run("sh", &["-c".to_string(), script])
        .await
        .expect_err("the command is terminated at the bound")
        .to_string();
    assert!(
        error.contains("timed out after 1200 ms"),
        "the error names the configured bound: {error}"
    );
    assert!(
        error.contains("process group"),
        "the timeout message says the process group was cleaned up: {error}"
    );

    let parent = read_pid(&parent_file).expect("the shell wrote its pid");
    let child = read_pid(&child_file).expect("the shell wrote its child pid");
    assert_pid_gone(parent).await;
    assert_pid_gone(child).await;
}

/// H1: the sandbox-guard async path runs the same whole-group timeout cleanup.
#[cfg(unix)]
#[tokio::test]
async fn a_timeout_through_the_sandbox_guard_kills_the_shell_and_its_child() {
    use goble_sandbox::{NoopSandbox, SandboxProfile};

    let dir = tempfile::tempdir().unwrap();
    let parent_file = dir.path().join("parent.pid");
    let child_file = dir.path().join("child.pid");
    let script = pid_script(&parent_file, &child_file);
    let sandbox = Box::new(NoopSandbox::new(SandboxProfile::none("free")));
    let runner = SandboxedCommandRunner::new(["sh"], 60, dir.path().to_path_buf())
        .with_sandbox(Some(sandbox))
        .with_shell_limits(ShellLimits {
            command_timeout_ms: 1200,
            output_cap_bytes: DEFAULT_SHELL_OUTPUT_CAP_BYTES,
        });

    let error = runner
        .run("sh", &["-c".to_string(), script])
        .await
        .expect_err("the sandboxed command is terminated at the bound")
        .to_string();
    assert!(error.contains("timed out after 1200 ms"), "{error}");
    assert!(error.contains("process group"), "{error}");

    let parent = read_pid(&parent_file).expect("the shell wrote its pid");
    let child = read_pid(&child_file).expect("the shell wrote its child pid");
    assert_pid_gone(parent).await;
    assert_pid_gone(child).await;
}

/// H1: dropping an in-flight command (a cancelled turn) kills the whole process
/// group, not just the direct child.
#[cfg(unix)]
#[tokio::test]
async fn cancelling_a_running_command_kills_the_shell_and_its_child() {
    let dir = tempfile::tempdir().unwrap();
    let parent_file = dir.path().join("parent.pid");
    let child_file = dir.path().join("child.pid");
    let script = pid_script(&parent_file, &child_file);
    let runner = Arc::new(SandboxedCommandRunner::new(
        ["sh"],
        60,
        dir.path().to_path_buf(),
    ));
    let task = {
        let runner = Arc::clone(&runner);
        tokio::spawn(async move {
            runner
                .run("sh", &["-c".to_string(), script])
                .await
                .expect_err("the cancelled command does not complete")
        })
    };

    let (parent, child) = wait_for_pid_files(&parent_file, &child_file).await;
    task.abort();
    let _ = task.await;
    assert_pid_gone(parent).await;
    assert_pid_gone(child).await;
}

/// H1: `Harness::cancel` propagates into an active shell command, killing the
/// shell and its child instead of waiting for the 60 s command timeout.
#[cfg(unix)]
#[tokio::test]
async fn cancelling_a_turn_kills_its_running_shell() {
    let dir = tempfile::tempdir().unwrap();
    let parent_file = dir.path().join("parent.pid");
    let child_file = dir.path().join("child.pid");
    let script = pid_script(&parent_file, &child_file);
    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    let llm = Arc::new(MockProvider::new(
        "mock",
        CompletionResponse {
            content: String::new(),
            tool_calls: vec![LlmToolCall {
                id: "tc-cancel".to_string(),
                name: "run_command".to_string(),
                arguments: serde_json::json!({
                    "command": "sh",
                    "args": ["-c", script],
                }),
            }],
            usage: None,
        },
    ));
    let runner = Arc::new(SandboxedCommandRunner::new(
        ["sh"],
        60,
        dir.path().to_path_buf(),
    ));
    let harness = Harness::new(store)
        .with_llm(llm)
        .with_runner(runner)
        .with_auto_approve(true);
    let mut stream = harness.run_turn(&chat_id, "run it", "mock", "mock");
    let task = tokio::spawn(async move {
        let mut events = Vec::new();
        while let Some(event) = stream.next().await {
            events.push(event);
        }
        events
    });

    let (parent, child) = wait_for_pid_files(&parent_file, &child_file).await;
    harness.cancel();
    let events = tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("the cancelled turn settles promptly")
        .expect("the turn task joins");
    assert!(
        events
            .iter()
            .any(|event| matches!(event, HarnessEvent::Error(message) if message == "cancelled")),
        "the turn reports cancellation: {events:?}"
    );
    assert_pid_gone(parent).await;
    assert_pid_gone(child).await;
}
