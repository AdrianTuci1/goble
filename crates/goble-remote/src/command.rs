use std::collections::BTreeMap;
use std::process::Stdio;
use std::time::Duration;

use async_trait::async_trait;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, Command};

use crate::error::SandboxError;

/// Environment variable naming the wall-clock timeout for local provider
/// commands, in whole seconds. A missing, blank, unparseable or zero value
/// uses [`DEFAULT_COMMAND_TIMEOUT_SECS`].
pub const COMMAND_TIMEOUT_ENV: &str = "GOBLE_REMOTE_COMMAND_TIMEOUT_SECS";

/// The default wall-clock timeout for a local provider command.
pub const DEFAULT_COMMAND_TIMEOUT_SECS: u64 = 120;

/// The timeout a provider command gets when the environment does not say
/// otherwise.
pub fn command_timeout_from_values(value: Option<&str>) -> Duration {
    value
        .map(str::trim)
        .and_then(|raw| raw.parse::<u64>().ok())
        .filter(|secs| *secs > 0)
        .map(Duration::from_secs)
        .unwrap_or_else(|| Duration::from_secs(DEFAULT_COMMAND_TIMEOUT_SECS))
}

/// The configured provider-command timeout.
pub fn command_timeout() -> Duration {
    command_timeout_from_values(std::env::var(COMMAND_TIMEOUT_ENV).ok().as_deref())
}

/// The observable result of running a local program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    /// The exit code; `None` when a signal terminated the process.
    pub status: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl CommandOutput {
    /// Whether the program exited with status zero.
    pub fn success(&self) -> bool {
        self.status == Some(0)
    }

    /// What an error message should show: stderr when the program wrote one,
    /// otherwise the exit status.
    pub fn failure_message(&self) -> String {
        let stderr = self.stderr.trim();
        if stderr.is_empty() {
            format!("exit status {:?}", self.status)
        } else {
            stderr.to_string()
        }
    }
}

/// The seam that lets adapters be tested without the real program.
///
/// `env` is added to the inherited environment rather than replacing it, so a
/// provider can pass its token without having to reconstruct `PATH`.
#[async_trait]
pub trait CommandRunner: Send + Sync {
    async fn run(
        &self,
        program: &str,
        args: &[String],
        stdin: Option<&str>,
        env: &BTreeMap<String, String>,
    ) -> Result<CommandOutput, SandboxError>;
}

/// Runs the program on this machine.
///
/// Every child gets its own process group on Unix and is killed with the
/// group on timeout, error, or if its runner future is dropped, so a stuck
/// provider CLI (docker, ssh, the Modal bridge, …) cannot leave descendants
/// behind.
#[derive(Debug, Default, Clone, Copy)]
pub struct ProcessCommandRunner;

impl ProcessCommandRunner {
    /// Run with an explicit timeout, so the timeout/group-kill path can be
    /// exercised deterministically by tests.
    pub async fn run_with_timeout(
        &self,
        program: &str,
        args: &[String],
        stdin: Option<&str>,
        env: &BTreeMap<String, String>,
        timeout: Duration,
    ) -> Result<CommandOutput, SandboxError> {
        let mut command = Command::new(program);
        command
            .args(args)
            .envs(env)
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(unix)]
        command.process_group(0);

        let mut child = command
            .spawn()
            .map_err(|error| command_error(program, error))?;
        let pid = child.id();
        // Covers the whole outer future: if the caller drops this run (a
        // canceled deploy, a closed app), the process group goes with it.
        let mut guard = ProcessGroupGuard { pid, armed: true };

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let stdin_pipe = if stdin.is_some() {
            child.stdin.take()
        } else {
            None
        };

        let collected = tokio::time::timeout(timeout, async {
            match (stdin, stdin_pipe) {
                (Some(input), Some(mut pipe)) => {
                    pipe.write_all(input.as_bytes()).await?;
                    pipe.shutdown().await?;
                }
                (Some(_), None) => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::Other,
                        "stdin was not piped",
                    ));
                }
                _ => {}
            }
            let mut stdout_buf = Vec::new();
            let mut stderr_buf = Vec::new();
            let (status, _, _) = tokio::try_join!(
                child.wait(),
                read_pipe(stdout, &mut stdout_buf),
                read_pipe(stderr, &mut stderr_buf),
            )?;
            Ok::<CommandOutput, std::io::Error>(CommandOutput {
                status: status.code(),
                stdout: String::from_utf8_lossy(&stdout_buf).into_owned(),
                stderr: String::from_utf8_lossy(&stderr_buf).into_owned(),
            })
        })
        .await;

        match collected {
            Ok(Ok(output)) => {
                // The child was waited and its pid is gone; disarm before any
                // pid reuse could make the group kill hit another process.
                guard.disarm();
                Ok(output)
            }
            Ok(Err(error)) => {
                terminate(&mut child, pid).await;
                guard.disarm();
                Err(command_error(program, error))
            }
            Err(_) => {
                terminate(&mut child, pid).await;
                guard.disarm();
                Err(SandboxError::Command {
                    command: program.to_string(),
                    message: format!(
                        "timed out after {timeout:?} and its process group was terminated"
                    ),
                })
            }
        }
    }
}

#[async_trait]
impl CommandRunner for ProcessCommandRunner {
    async fn run(
        &self,
        program: &str,
        args: &[String],
        stdin: Option<&str>,
        env: &BTreeMap<String, String>,
    ) -> Result<CommandOutput, SandboxError> {
        self.run_with_timeout(program, args, stdin, env, command_timeout())
            .await
    }
}

async fn read_pipe<R: AsyncRead + Unpin>(
    pipe: Option<R>,
    buf: &mut Vec<u8>,
) -> std::io::Result<()> {
    if let Some(mut pipe) = pipe {
        pipe.read_to_end(buf).await?;
    }
    Ok(())
}

/// Kill the child's whole process group and reap the direct child, bounded so
/// a stuck pipe cannot hang the terminate path either.
async fn terminate(child: &mut Child, pid: Option<u32>) {
    #[cfg(unix)]
    if let Some(pid) = pid {
        kill_process_group(pid);
    }
    #[cfg(not(unix))]
    let _ = pid;
    let _ = child.start_kill();
    let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
}

struct ProcessGroupGuard {
    pid: Option<u32>,
    armed: bool,
}

impl ProcessGroupGuard {
    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for ProcessGroupGuard {
    fn drop(&mut self) {
        if self.armed {
            if let Some(pid) = self.pid {
                kill_process_group(pid);
            }
        }
    }
}

#[cfg(unix)]
fn kill_process_group(pid: u32) {
    use nix::sys::signal::{kill, Signal};
    use nix::unistd::Pid;
    // Negative pid = the whole group; the child leads it because it was
    // spawned with `process_group(0)`.
    let _ = kill(Pid::from_raw(-(pid as i32)), Signal::SIGKILL);
    let _ = kill(Pid::from_raw(pid as i32), Signal::SIGKILL);
}

#[cfg(not(unix))]
fn kill_process_group(_pid: u32) {}

fn command_error(program: &str, error: impl std::fmt::Display) -> SandboxError {
    SandboxError::Command {
        command: program.to_string(),
        message: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    #[tokio::test]
    async fn a_command_returns_its_output() {
        let output = ProcessCommandRunner
            .run_with_timeout(
                "sh",
                &args(&["-c", "printf hello; printf oops >&2; exit 3"]),
                None,
                &BTreeMap::new(),
                Duration::from_secs(5),
            )
            .await
            .expect("the command finishes");
        assert_eq!(output.status, Some(3));
        assert_eq!(output.stdout, "hello");
        assert_eq!(output.stderr, "oops");
        assert!(!output.success());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_timed_out_command_kills_the_whole_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("child.pid");
        let script = format!(
            "sleep 30 & echo $! > {}; wait",
            shell_word(&pid_file.to_string_lossy())
        );
        let started = std::time::Instant::now();
        let error = ProcessCommandRunner
            .run_with_timeout(
                "sh",
                &args(&["-c", &script]),
                None,
                &BTreeMap::new(),
                Duration::from_millis(400),
            )
            .await
            .expect_err("sleeping past the timeout is an error");
        assert!(error.to_string().contains("timed out"), "{error}");
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "the timeout returns promptly"
        );
        let child = read_pid(&pid_file).expect("the script recorded its child");
        assert_process_gone(child).await;

        // The timeout message names the command and says it was terminated.
        assert!(error.to_string().contains("sh"), "{error}");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn dropping_a_run_kills_the_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("child.pid");
        let script = format!(
            "sleep 30 & echo $! > {}; wait",
            shell_word(&pid_file.to_string_lossy())
        );
        let runner = ProcessCommandRunner;
        let args = args(&["-c", &script]);
        let result = tokio::time::timeout(
            Duration::from_millis(400),
            runner.run_with_timeout(
                "sh",
                &args,
                None,
                &BTreeMap::new(),
                Duration::from_secs(30),
            ),
        )
        .await;
        assert!(result.is_err(), "the outer timeout drops the run future");
        let child = read_pid(&pid_file).expect("the script recorded its child");
        assert_process_gone(child).await;
    }

    fn shell_word(value: &str) -> String {
        format!("'{}'", value.replace('\'', "'\\''"))
    }

    fn read_pid(path: &std::path::Path) -> Option<i32> {
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            if let Ok(text) = std::fs::read_to_string(path) {
                if let Ok(pid) = text.trim().parse::<i32>() {
                    return Some(pid);
                }
            }
            if std::time::Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[cfg(unix)]
    async fn assert_process_gone(pid: i32) {
        use nix::sys::signal::kill;
        use nix::unistd::Pid;
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            if kill(Pid::from_raw(pid), None).is_err() {
                return;
            }
            // On Linux a zombie still answers signal 0; wait() reaps the direct
            // child, and the group kill lets init reap the grandchild. Accept a
            // zombie as gone too.
            if let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) {
                if stat
                    .rsplit_once(')')
                    .and_then(|(_, tail)| tail.split_whitespace().next())
                    == Some("Z")
                {
                    return;
                }
            }
            assert!(
                std::time::Instant::now() < deadline,
                "process {pid} survived the process-group kill"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[test]
    fn the_command_timeout_env_parsing_has_a_safe_default() {
        assert_eq!(
            command_timeout_from_values(Some("5")),
            Duration::from_secs(5)
        );
        assert_eq!(
            command_timeout_from_values(None),
            Duration::from_secs(DEFAULT_COMMAND_TIMEOUT_SECS)
        );
        assert_eq!(
            command_timeout_from_values(Some("0")),
            Duration::from_secs(DEFAULT_COMMAND_TIMEOUT_SECS)
        );
        assert_eq!(
            command_timeout_from_values(Some("soon")),
            Duration::from_secs(DEFAULT_COMMAND_TIMEOUT_SECS)
        );
    }
}
