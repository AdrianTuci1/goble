//! Bounded child-process execution with process-group cleanup.
//!
//! SSH, SCP, provisioning and installer helpers must never leave a hung or
//! orphaned child behind. Every intercepted command runs in its own process
//! group on Unix, has its stdin closed (or fed explicitly), and is killed as a
//! whole group when its wall-clock timeout expires, when it is cancelled by a
//! caller, or when the owning guard is dropped before the child is reaped.

use std::io::{self, Read, Write};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const POLL_INTERVAL: Duration = Duration::from_millis(10);
const KILL_REAP_TIMEOUT: Duration = Duration::from_secs(2);

pub(crate) fn configure_process_group(cmd: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(not(unix))]
    {
        let _ = cmd;
    }
}

pub(crate) fn kill_process_group(pid: u32) {
    #[cfg(unix)]
    {
        use nix::sys::signal::{killpg, Signal};
        use nix::unistd::Pid;
        let _ = killpg(Pid::from_raw(pid as i32), Signal::SIGKILL);
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
    }
}

/// A child placed in its own process group. Dropping it before it has been
/// reaped kills the group and waits, so an error path cannot leak descendants.
pub struct ProcessGroupChild {
    child: Option<Child>,
    pid: u32,
    reaped: bool,
}

impl ProcessGroupChild {
    /// Spawn `cmd` in a fresh process group (Unix) and return the guarded child.
    pub fn spawn(cmd: &mut Command) -> io::Result<Self> {
        configure_process_group(cmd);
        let child = cmd.spawn()?;
        let pid = child.id();
        Ok(Self {
            child: Some(child),
            pid,
            reaped: false,
        })
    }

    /// The direct child's process id (which is also its process-group id).
    pub fn id(&self) -> u32 {
        self.pid
    }

    /// Non-blocking reap check. Returns `Ok(Some(status))` once the direct
    /// child has exited and been reaped.
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        let Some(child) = self.child.as_mut() else {
            return Ok(None);
        };
        match child.try_wait()? {
            Some(status) => {
                self.reaped = true;
                self.child = None;
                Ok(Some(status))
            }
            None => Ok(None),
        }
    }

    /// Kill the whole process group and wait for the direct child, bounded but
    /// escalating to a final wait after SIGKILL so no zombie is left behind.
    pub fn kill_and_reap(&mut self) {
        if self.reaped {
            return;
        }
        kill_process_group(self.pid);
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
        }
        let deadline = Instant::now() + KILL_REAP_TIMEOUT;
        loop {
            let Some(child) = self.child.as_mut() else {
                break;
            };
            match child.try_wait() {
                Ok(Some(_)) => {
                    self.reaped = true;
                    self.child = None;
                    return;
                }
                Ok(None) if Instant::now() < deadline => {
                    kill_process_group(self.pid);
                    thread::sleep(POLL_INTERVAL);
                }
                _ => break,
            }
        }
        if let Some(mut child) = self.child.take() {
            kill_process_group(self.pid);
            let _ = child.kill();
            let _ = child.wait();
            self.reaped = true;
        }
    }
}

impl Drop for ProcessGroupChild {
    fn drop(&mut self) {
        if !self.reaped {
            self.kill_and_reap();
        }
    }
}

/// Run `cmd` with explicit stdin, stdout/stderr capture, a wall-clock timeout,
/// an optional cancellation flag, and process-group kill on timeout/cancel/drop.
///
/// `stdin` is closed (`Stdio::null()`) when `input` is `None`; when `input` is
/// `Some`, the bytes are written and the pipe is closed before waiting.
pub fn run_command_with_input_cancellable(
    cmd: Command,
    input: Option<&[u8]>,
    timeout: Duration,
    label: &str,
    cancel: Option<&AtomicBool>,
) -> io::Result<Output> {
    run_command_with_cancel(cmd, input, timeout, label, || {
        cancel
            .map(|flag| flag.load(Ordering::SeqCst))
            .unwrap_or(false)
    })
}

/// Run `cmd` with explicit stdin, stdout/stderr capture, a wall-clock timeout,
/// a caller-supplied cancellation predicate, and process-group kill on
/// timeout/cancel/drop.
pub fn run_command_with_cancel<F>(
    mut cmd: Command,
    input: Option<&[u8]>,
    timeout: Duration,
    label: &str,
    cancelled: F,
) -> io::Result<Output>
where
    F: Fn() -> bool,
{
    cmd.stdin(if input.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());

    let mut child = ProcessGroupChild::spawn(&mut cmd)?;
    let child_ref = child.child.as_mut().expect("spawned child is present");
    let stdin_writer = match (input, child_ref.stdin.take()) {
        (Some(data), Some(mut stdin)) => {
            let data = data.to_vec();
            Some(thread::spawn(move || {
                let _ = stdin.write_all(&data);
            }))
        }
        _ => None,
    };
    let stdout_reader = spawn_reader(child_ref.stdout.take());
    let stderr_reader = spawn_reader(child_ref.stderr.take());

    let started = Instant::now();
    let mut timed_out = false;
    let mut was_cancelled = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if cancelled() {
                    was_cancelled = true;
                    child.kill_and_reap();
                    break None;
                }
                let elapsed = started.elapsed();
                if elapsed >= timeout {
                    timed_out = true;
                    child.kill_and_reap();
                    break None;
                }
                let remaining = timeout.saturating_sub(elapsed);
                thread::sleep(POLL_INTERVAL.min(remaining));
            }
            Err(error) => {
                child.kill_and_reap();
                let _ = join_reader(stdout_reader);
                let _ = join_reader(stderr_reader);
                if let Some(writer) = stdin_writer {
                    let _ = writer.join();
                }
                return Err(error);
            }
        }
    };

    if let Some(writer) = stdin_writer {
        let _ = writer.join();
    }
    let stdout = join_reader(stdout_reader).unwrap_or_default();
    let stderr = join_reader(stderr_reader).unwrap_or_default();

    if timed_out {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            format!("{label} timed out after {timeout:?}"),
        ));
    }
    if was_cancelled {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            format!("{label} cancelled"),
        ));
    }
    let status = status.expect("loop breaks with a status when not timed out or cancelled");
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

/// Run `cmd` with closed stdin, captured output, and a wall-clock timeout.
pub fn run_command_with_timeout(
    cmd: Command,
    timeout: Duration,
    label: &str,
) -> io::Result<Output> {
    run_command_with_input_cancellable(cmd, None, timeout, label, None)
}

/// Run `cmd`, writing optional `input` to its stdin, with captured output and
/// a wall-clock timeout.
pub fn run_command_with_input(
    cmd: Command,
    input: Option<&[u8]>,
    timeout: Duration,
    label: &str,
) -> io::Result<Output> {
    run_command_with_input_cancellable(cmd, input, timeout, label, None)
}

fn spawn_reader<R: Read + Send + 'static>(pipe: Option<R>) -> Option<JoinHandle<Vec<u8>>> {
    pipe.map(|mut pipe| {
        thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = pipe.read_to_end(&mut bytes);
            bytes
        })
    })
}

fn join_reader(handle: Option<JoinHandle<Vec<u8>>>) -> Option<Vec<u8>> {
    handle.and_then(|handle| handle.join().ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn wait_for_pid_file(path: &Path) -> u32 {
        for _ in 0..200 {
            if let Ok(text) = std::fs::read_to_string(path) {
                if let Ok(pid) = text.trim().parse::<u32>() {
                    return pid;
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("child did not write its pid to {}", path.display());
    }

    fn wait_until_gone(pid: u32) -> bool {
        for _ in 0..300 {
            if !Path::new(&format!("/proc/{pid}")).exists() {
                return true;
            }
            thread::sleep(Duration::from_millis(10));
        }
        false
    }

    #[test]
    fn timeout_kills_the_whole_process_group_and_returns_quickly() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("child.pid");
        let script = format!("sleep 30 & echo $! > '{}'; wait", pid_file.display());
        let started = Instant::now();
        let error = run_command_with_timeout(
            {
                let mut cmd = Command::new("sh");
                cmd.args(["-c", &script]);
                cmd
            },
            Duration::from_millis(250),
            "test command",
        )
        .expect_err("command must time out");
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(error.to_string().contains("timed out"), "{error}");
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "timeout returned promptly: {:?}",
            started.elapsed()
        );
        let child_pid = wait_for_pid_file(&pid_file);
        assert!(
            wait_until_gone(child_pid),
            "grandchild slept on after the timeout"
        );
    }

    #[test]
    fn cancellation_kills_the_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("child.pid");
        let script = format!("sleep 30 & echo $! > '{}'; wait", pid_file.display());
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let cancel_for_thread = std::sync::Arc::clone(&cancel);
        let mut cmd = Command::new("sh");
        cmd.args(["-c", &script]);
        let handle = thread::spawn(move || {
            run_command_with_input_cancellable(
                cmd,
                None,
                Duration::from_secs(30),
                "cancel command",
                Some(cancel_for_thread.as_ref()),
            )
        });
        let child_pid = wait_for_pid_file(&pid_file);
        cancel.store(true, Ordering::SeqCst);
        let error = handle
            .join()
            .expect("thread")
            .expect_err("command must be cancelled");
        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
        assert!(error.to_string().contains("cancelled"), "{error}");
        assert!(wait_until_gone(child_pid), "grandchild survived cancellation");
    }

    #[test]
    fn dropping_a_process_group_child_kills_it_and_descendants() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("child.pid");
        let script = format!("sleep 30 & echo $! > '{}'; wait", pid_file.display());
        let mut cmd = Command::new("sh");
        cmd.args(["-c", &script]);
        let child = ProcessGroupChild::spawn(&mut cmd).expect("spawn");
        let child_pid = wait_for_pid_file(&pid_file);
        drop(child);
        assert!(wait_until_gone(child_pid), "grandchild survived drop");
    }
}
