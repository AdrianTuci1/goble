//! Bounded git/gh execution and cancellation for desktop git jobs.
//!
//! Every git or `gh` command runs with terminal prompts disabled, in its own
//! process group, under an explicit wall-clock timeout. A job's cancellation
//! flag is tied to the pane that started it (cancelled when the pane closes)
//! and to the window (cancelled on app shutdown); cancellation kills the whole
//! process group so no git child can be left behind.

use std::io;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use goble_core::process_guard::run_command_with_input_cancellable;

/// Environment variable overriding the git command timeout, in whole seconds.
pub const GIT_TIMEOUT_ENV: &str = "GOBLE_GIT_TIMEOUT_SECS";
/// Default wall-clock bound for mutating/network git jobs.
const DEFAULT_GIT_TIMEOUT_SECS: u64 = 30;
/// Default wall-clock bound for local read-only git commands.
const DEFAULT_GIT_READ_TIMEOUT_SECS: u64 = 10;

fn timeout_from_env(default_secs: u64) -> Duration {
    std::env::var(GIT_TIMEOUT_ENV)
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .filter(|seconds| *seconds > 0)
        .map(Duration::from_secs)
        .unwrap_or_else(|| Duration::from_secs(default_secs))
}

/// Wall-clock timeout for a mutating or network git job (push, PR, commit,
/// revert, worktree add).
pub fn git_timeout() -> Duration {
    timeout_from_env(DEFAULT_GIT_TIMEOUT_SECS)
}

/// Wall-clock timeout for a local read-only git command (rev-parse, branch,
/// diff, ls-files).
pub fn git_read_timeout() -> Duration {
    timeout_from_env(DEFAULT_GIT_READ_TIMEOUT_SECS)
}

fn disable_prompts(cmd: &mut Command) {
    cmd.env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .env("GIT_PAGER", "cat")
        .env("PAGER", "cat")
        .env("GIT_EDITOR", "true");
    // A configured askpass/credential helper must not pop a UI prompt either.
    // Point askpass at `true`, which answers nothing and lets git fail fast.
    if let Some(true_path) = ["/usr/bin/true", "/bin/true"]
        .into_iter()
        .find(|path| std::path::Path::new(path).exists())
    {
        cmd.env("GIT_ASKPASS", true_path)
            .env("SSH_ASKPASS", true_path);
    }
}

/// A `git --no-optional-locks -C cwd ...` command with prompts disabled.
pub fn git_command(cwd: &str, args: &[&str]) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("--no-optional-locks")
        .arg("-C")
        .arg(cwd)
        .args(args);
    disable_prompts(&mut cmd);
    cmd
}

/// A `gh ...` command in `cwd` with interactive prompts disabled.
pub fn gh_command(cwd: &str, args: &[&str]) -> Command {
    let mut cmd = Command::new("gh");
    cmd.current_dir(cwd).args(args);
    disable_prompts(&mut cmd);
    cmd.env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("NO_COLOR", "1");
    cmd
}

fn tool_error(label: &str, error: io::Error) -> String {
    match error.kind() {
        io::ErrorKind::TimedOut => format!("{label} {error}"),
        io::ErrorKind::Interrupted => format!("{label} was cancelled"),
        _ => format!("{label} is not available: {error}"),
    }
}

/// Run a prepared command with closed stdin, process-group kill on
/// timeout/cancel/drop, and a provider error string.
pub fn run_tool_command(
    mut command: Command,
    timeout: Duration,
    label: &str,
    cancel: Option<&AtomicBool>,
) -> Result<Output, String> {
    command.stdin(std::process::Stdio::null());
    run_command_with_input_cancellable(command, None, timeout, label, cancel)
        .map_err(|error| tool_error(label, error))
}

/// Run git in `cwd` with the job timeout and optional cancellation.
pub fn run_git(
    cwd: &str,
    args: &[&str],
    cancel: Option<&AtomicBool>,
) -> Result<Output, String> {
    run_tool_command(git_command(cwd, args), git_timeout(), "git", cancel)
}

/// Run a local read-only git command with the shorter read timeout.
pub fn run_git_read(
    cwd: &str,
    args: &[&str],
    cancel: Option<&AtomicBool>,
) -> Result<Output, String> {
    run_tool_command(git_command(cwd, args), git_read_timeout(), "git", cancel)
}

/// Run git and return its output only when it succeeded (the shape read-only
/// picker/diff callers use). Errors and timeouts become `None`.
pub fn git_output_read(
    cwd: &str,
    args: &[&str],
    cancel: Option<&AtomicBool>,
) -> Option<Output> {
    run_git_read(cwd, args, cancel)
        .ok()
        .filter(|output| output.status.success())
}

/// Run `gh` in `cwd` with prompts disabled, bounded and cancellable.
pub fn run_gh(
    cwd: &str,
    args: &[&str],
    cancel: Option<&AtomicBool>,
) -> Result<Output, String> {
    run_tool_command(gh_command(cwd, args), git_timeout(), "gh", cancel)
}

/// A running git job's cancellation token and completion flag.
#[derive(Clone)]
pub struct GitJobHandle {
    cancel: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
}

impl GitJobHandle {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    pub fn finish(&self) {
        self.done.store(true, Ordering::SeqCst);
    }

    pub fn is_done(&self) -> bool {
        self.done.load(Ordering::SeqCst)
    }

    /// The raw flag passed into the process runner.
    pub fn flag(&self) -> &AtomicBool {
        self.cancel.as_ref()
    }

    /// A shareable handle for the worker thread.
    pub fn shared_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.cancel)
    }
}

struct ActiveGitJob {
    pane_id: Option<u64>,
    handle: GitJobHandle,
}

/// Every in-flight git job, keyed to the pane that started it and to the
/// window. Closing a pane or quitting cancels the matching process groups.
#[derive(Default)]
pub struct GitJobRegistry {
    next_id: u64,
    active: Vec<ActiveGitJob>,
    window_cancel: Arc<AtomicBool>,
}

impl GitJobRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, pane_id: Option<u64>) -> GitJobHandle {
        self.prune();
        self.next_id = self.next_id.wrapping_add(1);
        let handle = GitJobHandle {
            cancel: Arc::new(AtomicBool::new(false)),
            done: Arc::new(AtomicBool::new(false)),
        };
        self.active.push(ActiveGitJob {
            pane_id,
            handle: handle.clone(),
        });
        handle
    }

    pub fn window_cancel(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.window_cancel)
    }

    pub fn cancel_pane(&mut self, pane_id: u64) {
        self.prune();
        for job in &self.active {
            if job.pane_id == Some(pane_id) {
                job.handle.cancel();
            }
        }
    }

    pub fn cancel_all(&mut self) {
        self.window_cancel.store(true, Ordering::SeqCst);
        self.prune();
        for job in &self.active {
            job.handle.cancel();
        }
    }

    pub fn prune(&mut self) {
        self.active.retain(|job| !job.handle.is_done());
    }

    pub fn active_count(&self) -> usize {
        self.active.len()
    }
}

/// Marks a job finished even if its worker panics.
pub struct GitJobFinishGuard(pub GitJobHandle);

impl Drop for GitJobFinishGuard {
    fn drop(&mut self) {
        self.0.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::atomic::AtomicBool;

    fn wait_for_pid(path: &Path) -> u32 {
        for _ in 0..300 {
            if let Ok(text) = std::fs::read_to_string(path) {
                if let Ok(pid) = text.trim().parse::<u32>() {
                    return pid;
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("child did not write its pid");
    }

    fn wait_gone(pid: u32) -> bool {
        for _ in 0..300 {
            if !Path::new(&format!("/proc/{pid}")).exists() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    #[cfg(unix)]
    #[test]
    fn a_timed_out_git_command_kills_its_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("git.pid");
        let script = format!("sleep 30 & echo $! > '{}'; wait", pid_file.display());
        let mut cmd = Command::new("sh");
        cmd.args(["-c", &script]);
        let started = std::time::Instant::now();
        let error = run_tool_command(
            cmd,
            Duration::from_millis(250),
            "git",
            None,
        )
        .expect_err("the hung git command times out");
        assert!(error.contains("timed out"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(3));
        let child = wait_for_pid(&pid_file);
        assert!(wait_gone(child), "git descendant {child} survived");
    }

    #[cfg(unix)]
    #[test]
    fn cancelling_a_git_command_kills_its_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("git.pid");
        let script = format!("sleep 30 & echo $! > '{}'; wait", pid_file.display());
        let cancel = Arc::new(AtomicBool::new(false));
        let thread_cancel = Arc::clone(&cancel);
        let handle = std::thread::spawn(move || {
            let mut cmd = Command::new("sh");
            cmd.args(["-c", &script]);
            run_tool_command(cmd, Duration::from_secs(30), "git", Some(&thread_cancel))
        });
        let child = wait_for_pid(&pid_file);
        cancel.store(true, Ordering::SeqCst);
        let error = handle.join().expect("thread").expect_err("cancelled");
        assert!(error.contains("cancelled"), "{error}");
        assert!(wait_gone(child), "git descendant {child} survived cancel");
    }

    #[cfg(unix)]
    #[test]
    fn git_commands_disable_prompts_and_are_bounded() {
        let mut cmd = git_command("/tmp", &["status"]);
        let envs: Vec<_> = cmd
            .get_envs()
            .filter_map(|(key, value)| {
                Some((
                    key.to_string_lossy().to_string(),
                    value?.to_string_lossy().to_string(),
                ))
            })
            .collect();
        assert!(
            envs.iter()
                .any(|(key, value)| key == "GIT_TERMINAL_PROMPT" && value == "0"),
            "GIT_TERMINAL_PROMPT=0 is set: {envs:?}"
        );
        assert!(
            envs.iter()
                .any(|(key, value)| key == "GCM_INTERACTIVE" && value == "never"),
            "credential UI prompt is disabled: {envs:?}"
        );
        let gh = gh_command("/tmp", &["pr", "create", "--fill"]);
        let envs: Vec<_> = gh
            .get_envs()
            .filter_map(|(key, value)| {
                Some((
                    key.to_string_lossy().to_string(),
                    value?.to_string_lossy().to_string(),
                ))
            })
            .collect();
        assert!(
            envs.iter()
                .any(|(key, value)| key == "GH_PROMPT_DISABLED" && value == "1"),
            "gh prompts are disabled: {envs:?}"
        );
        assert_eq!(git_read_timeout() <= git_timeout(), true);
    }

    #[test]
    fn closing_a_pane_cancels_its_job_and_cancelling_window_cancels_all() {
        let mut registry = GitJobRegistry::new();
        let pane_one = registry.register(Some(1));
        let pane_two = registry.register(Some(2));
        let window_only = registry.register(None);
        registry.cancel_pane(1);
        assert!(pane_one.flag().load(Ordering::SeqCst));
        assert!(!pane_two.flag().load(Ordering::SeqCst));
        assert!(!window_only.flag().load(Ordering::SeqCst));
        registry.cancel_all();
        assert!(pane_two.flag().load(Ordering::SeqCst));
        assert!(window_only.flag().load(Ordering::SeqCst));
        assert!(registry.window_cancel().load(Ordering::SeqCst));
        assert_eq!(registry.active_count(), 3);
        pane_one.finish();
        pane_two.finish();
        window_only.finish();
        registry.prune();
        assert_eq!(registry.active_count(), 0);
    }
}
