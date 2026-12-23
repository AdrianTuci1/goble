//! Async command execution with whole-process-group cleanup.
//!
//! A shell command can fork descendants that keep running after the direct
//! child is gone. The harness spawns each command in its own process group,
//! keeps `kill_on_drop(true)` as a last line of defense, and on timeout or
//! cancellation sends `SIGKILL` to the whole group before waiting (bounded) for
//! the child to be reaped. Dropping the future (a cancelled turn) runs the same
//! cleanup synchronously in [`ManagedChild::drop`], bounded by [`KILL_WAIT`].

use std::fmt;
use std::io;
use std::process::{ExitStatus, Output, Stdio};
use std::time::{Duration, Instant};

use tokio::io::AsyncReadExt;
use tokio::process::{Child, ChildStderr, ChildStdout};

use crate::PreparedCommand;

/// Upper bound on waiting for a killed process group / child to disappear.
pub const KILL_WAIT: Duration = Duration::from_secs(2);

/// What the timeout cleanup managed to confirm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CleanupReport {
    /// The direct child was waited for (and therefore reaped) after the kill.
    pub child_reaped: bool,
    /// No process remained in the command's process group before the bound.
    pub group_cleared: bool,
    /// How long the cleanup wait actually took.
    pub waited_ms: u64,
}

/// Failure of an async prepared-command run.
#[derive(Debug)]
pub enum CommandRunError {
    /// The command could not be spawned or waited for.
    Io(io::Error),
    /// The command exceeded its timeout; cleanup already ran and is described
    /// honestly by `cleanup`.
    TimedOut {
        timeout_ms: u64,
        cleanup: CleanupReport,
    },
}

impl fmt::Display for CommandRunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "failed to run command: {error}"),
            Self::TimedOut {
                timeout_ms,
                cleanup,
            } => {
                write!(f, "command timed out after {timeout_ms} ms; ")?;
                match (cleanup.child_reaped, cleanup.group_cleared) {
                    (true, true) => write!(
                        f,
                        "its process group was killed and the child was reaped"
                    ),
                    (true, false) => write!(
                        f,
                        "its process group was sent SIGKILL and the child was reaped, but the group was still present after {} ms",
                        cleanup.waited_ms
                    ),
                    (false, true) => write!(
                        f,
                        "its process group was killed, but the child could not be confirmed reaped within {} ms",
                        cleanup.waited_ms
                    ),
                    (false, false) => write!(
                        f,
                        "SIGKILL was sent to its process group, but cleanup was not confirmed within {} ms",
                        cleanup.waited_ms
                    ),
                }
            }
        }
    }
}

impl std::error::Error for CommandRunError {}

impl From<io::Error> for CommandRunError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Run a prepared command asynchronously, optionally bounded by `timeout`.
///
/// The command is spawned in its own process group (`process_group(0)` on
/// Unix, a new process group on Windows) with `kill_on_drop(true)`. If the
/// timeout expires — or if the returned future is dropped, as when a turn is
/// cancelled — the entire group receives `SIGKILL`, and cleanup waits for the
/// child (and the group) to disappear, bounded by [`KILL_WAIT`].
pub async fn run_command_async(
    command: &PreparedCommand,
    timeout: Option<Duration>,
) -> Result<Output, CommandRunError> {
    let mut cmd = command.to_tokio_command();
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let child = cmd.spawn()?;
    let mut managed = ManagedChild::new(child);
    let stdout = managed.take_stdout();
    let stderr = managed.take_stderr();

    let result = match timeout {
        Some(limit) => {
            match tokio::time::timeout(limit, managed.wait_and_read(stdout, stderr)).await {
                Ok(result) => result,
                Err(_) => {
                    let cleanup = managed.terminate(KILL_WAIT).await;
                    return Err(CommandRunError::TimedOut {
                        timeout_ms: duration_ms(limit),
                        cleanup,
                    });
                }
            }
        }
        None => managed.wait_and_read(stdout, stderr).await,
    };

    match result {
        Ok((status, stdout, stderr)) => {
            managed.disarm();
            Ok(Output {
                status,
                stdout,
                stderr,
            })
        }
        Err(error) => {
            let _ = managed.terminate(KILL_WAIT).await;
            Err(CommandRunError::Io(error))
        }
    }
}

fn duration_ms(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// Owns the spawned child and guards the whole process group until disarmed.
struct ManagedChild {
    child: Option<Child>,
    pid: Option<u32>,
    armed: bool,
}

impl ManagedChild {
    fn new(child: Child) -> Self {
        let pid = child.id();
        Self {
            child: Some(child),
            pid,
            armed: true,
        }
    }

    fn take_stdout(&mut self) -> Option<ChildStdout> {
        self.child.as_mut().and_then(|child| child.stdout.take())
    }

    fn take_stderr(&mut self) -> Option<ChildStderr> {
        self.child.as_mut().and_then(|child| child.stderr.take())
    }

    fn disarm(&mut self) {
        self.armed = false;
    }

    /// Wait for the child and drain both output pipes concurrently. If this
    /// future is dropped (timeout or cancellation), `self` still owns the child
    /// and the drop guard kills its process group.
    async fn wait_and_read(
        &mut self,
        mut stdout: Option<ChildStdout>,
        mut stderr: Option<ChildStderr>,
    ) -> io::Result<(ExitStatus, Vec<u8>, Vec<u8>)> {
        let child = self
            .child
            .as_mut()
            .ok_or_else(|| io::Error::other("child handle is no longer available"))?;

        let read_stdout = async {
            let mut buffer = Vec::new();
            if let Some(out) = stdout.as_mut() {
                out.read_to_end(&mut buffer).await?;
            }
            Ok::<_, io::Error>(buffer)
        };
        let read_stderr = async {
            let mut buffer = Vec::new();
            if let Some(err) = stderr.as_mut() {
                err.read_to_end(&mut buffer).await?;
            }
            Ok::<_, io::Error>(buffer)
        };

        let (status, stdout, stderr) = tokio::try_join!(child.wait(), read_stdout, read_stderr)?;
        Ok((status, stdout, stderr))
    }

    /// SIGKILL the child's process group (and the direct child) now.
    fn kill_tree(&mut self) {
        if let Some(pid) = self.pid {
            kill_process_group(pid);
        }
        if let Some(child) = self.child.as_mut() {
            let _ = child.start_kill();
        }
    }

    /// Kill the group, wait (bounded) for the child to be reaped, and check
    /// that the group is gone. Used on timeout and I/O error; the future waits
    /// for this so the timeout report is honest.
    async fn terminate(&mut self, wait: Duration) -> CleanupReport {
        let started = Instant::now();
        let deadline = started + wait;
        self.kill_tree();

        let mut child_reaped = false;
        if let Some(child) = self.child.as_mut() {
            let remaining = deadline.saturating_duration_since(Instant::now());
            match tokio::time::timeout(remaining, child.wait()).await {
                Ok(Ok(_)) => child_reaped = true,
                Ok(Err(_)) => {}
                Err(_) => {
                    // One last non-blocking check in case it exited right at
                    // the bound.
                    child_reaped = matches!(child.try_wait(), Ok(Some(_)));
                }
            }
        } else {
            child_reaped = true;
        }
        if child_reaped {
            self.child = None;
        }

        let group_cleared = self.wait_group_gone(deadline).await;
        self.armed = false;
        CleanupReport {
            child_reaped,
            group_cleared,
            waited_ms: duration_ms(started.elapsed()),
        }
    }

    async fn wait_group_gone(&self, deadline: Instant) -> bool {
        let Some(pid) = self.pid else {
            return true;
        };
        loop {
            if process_group_gone(pid) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

impl Drop for ManagedChild {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        // A dropped future means cancellation/timeout via the caller. Kill the
        // group immediately, then wait for the child and group synchronously,
        // bounded by KILL_WAIT, so no shell or descendant is left behind.
        let started = Instant::now();
        let deadline = started + KILL_WAIT;
        self.kill_tree();

        if let Some(child) = self.child.as_mut() {
            loop {
                match child.try_wait() {
                    Ok(Some(_)) | Err(_) => break,
                    Ok(None) => {}
                }
                if Instant::now() >= deadline {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        if let Some(pid) = self.pid {
            while !process_group_gone(pid) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        self.armed = false;
    }
}

#[cfg(unix)]
fn kill_process_group(pid: u32) {
    use nix::sys::signal::{kill, Signal};
    use nix::unistd::Pid;

    if pid == 0 {
        return;
    }
    let Ok(raw) = i32::try_from(pid) else {
        return;
    };
    // Negative pid = the whole process group; the child is the group leader
    // because it was spawned with `process_group(0)`.
    let _ = kill(Pid::from_raw(-raw), Signal::SIGKILL);
    let _ = kill(Pid::from_raw(raw), Signal::SIGKILL);
}

#[cfg(unix)]
fn process_group_gone(pid: u32) -> bool {
    use nix::errno::Errno;
    use nix::sys::signal::kill;
    use nix::unistd::Pid;

    if pid == 0 {
        return true;
    }
    let Ok(raw) = i32::try_from(pid) else {
        return true;
    };
    match kill(Pid::from_raw(-raw), None) {
        Ok(()) => false,
        Err(Errno::ESRCH) => true,
        Err(_) => false,
    }
}

#[cfg(windows)]
fn kill_process_group(pid: u32) {
    use std::process::{Command, Stdio};

    if pid == 0 {
        return;
    }
    // `taskkill /T /F` walks the child tree and terminates every ancestorless
    // descendant, the closest Windows equivalent of a process-group SIGKILL.
    let _ = Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(windows)]
fn process_group_gone(_pid: u32) -> bool {
    true
}

#[cfg(not(any(unix, windows)))]
fn kill_process_group(_pid: u32) {}

#[cfg(not(any(unix, windows)))]
fn process_group_gone(_pid: u32) -> bool {
    true
}
