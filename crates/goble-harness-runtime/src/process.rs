//! Process-group lifecycle helpers shared by external harness adapters.
//!
//! Every external harness CLI is spawned in its own process group so that
//! cancel, error, stop, timeout and dropped-stream cleanup terminate the CLI
//! together with the tool/MCP descendants it started. Waits after a kill are
//! bounded, so a stuck child cannot turn cleanup into a hang.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use goble_harness_protocol::HarnessServerEvent;
use futures::Stream;
use tokio::process::{Child, Command};

/// Sane default wall-clock limit for one external-harness turn.
pub const DEFAULT_TURN_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// Sane default bound for reaping a killed child/process group.
pub const DEFAULT_KILL_TIMEOUT: Duration = Duration::from_secs(2);
const POLL_INTERVAL: Duration = Duration::from_millis(10);

/// Configure a command for managed spawn: own process group and kill-on-drop.
pub fn configure_command(command: &mut Command) {
    command.kill_on_drop(true);
    #[cfg(unix)]
    {
        // The child becomes the leader of a new process group whose id is its
        // pid, so a negative-pid kill reaches every descendant it spawns.
        command.process_group(0);
    }
}

/// SIGKILL the process group led by `pid` (and the direct child).
pub fn kill_process_group(pid: u32) {
    #[cfg(unix)]
    {
        use nix::sys::signal::{kill, Signal};
        use nix::unistd::Pid;

        if pid == 0 {
            return;
        }
        let Ok(raw) = i32::try_from(pid) else {
            return;
        };
        // Negative pid = the whole group; the child leads it because it was
        // spawned with `process_group(0)`.
        let _ = kill(Pid::from_raw(-raw), Signal::SIGKILL);
        let _ = kill(Pid::from_raw(raw), Signal::SIGKILL);
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
    }
}

/// True when the process group still has a live (non-zombie) member.
fn process_group_alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        use nix::errno::Errno;
        use nix::sys::signal::kill;
        use nix::unistd::Pid;

        if pid == 0 {
            return false;
        }
        let Ok(raw) = i32::try_from(pid) else {
            return false;
        };
        match kill(Pid::from_raw(-raw), None) {
            Err(Errno::ESRCH) => return false,
            Err(_) => return true,
            Ok(()) => {}
        }

        #[cfg(target_os = "linux")]
        {
            use std::fs;

            let Ok(entries) = fs::read_dir("/proc") else {
                return true;
            };
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    continue;
                };
                if !name.chars().all(|ch| ch.is_ascii_digit()) {
                    continue;
                }
                let Ok(stat) = fs::read_to_string(entry.path().join("stat")) else {
                    continue;
                };
                let Some(close) = stat.rfind(')') else {
                    continue;
                };
                let fields: Vec<&str> = stat[close + 1..].split_whitespace().collect();
                // Fields after the comm: state, ppid, pgrp.
                if fields.len() < 3 {
                    continue;
                }
                let state = fields[0];
                if matches!(state, "Z" | "X" | "x") {
                    continue;
                }
                if fields[2]
                    .parse::<i32>()
                    .is_ok_and(|pgrp| pgrp == raw)
                {
                    return true;
                }
            }
            false
        }
        #[cfg(not(target_os = "linux"))]
        {
            true
        }
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        false
    }
}

fn wait_group_gone_sync(pid: u32, deadline: Instant) {
    while process_group_alive(pid) {
        if Instant::now() >= deadline {
            return;
        }
        std::thread::sleep(POLL_INTERVAL);
    }
}

async fn wait_group_gone(pid: u32, deadline: Instant) {
    while process_group_alive(pid) {
        if Instant::now() >= deadline {
            return;
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

/// A spawned child that leads its own process group.
///
/// On drop it kills the group and performs a bounded synchronous reap, so an
/// early return, a `?` error path, or a dropped stream still cleans up the
/// whole process tree. Async callers should prefer [`Self::terminate`] so the
/// wait happens on the runtime rather than blocking the worker thread.
pub struct ProcessGroupChild {
    child: Child,
    pid: Option<u32>,
    reaped: bool,
}

impl ProcessGroupChild {
    /// Spawn `command` in its own process group.
    pub fn spawn(command: &mut Command) -> std::io::Result<Self> {
        configure_command(command);
        let child = command.spawn()?;
        let pid = child.id();
        Ok(Self {
            child,
            pid,
            reaped: false,
        })
    }

    /// The direct child's pid (also its process-group id).
    pub fn id(&self) -> Option<u32> {
        self.pid
    }

    /// Access the underlying child (for taking its stdio pipes).
    pub fn child_mut(&mut self) -> &mut Child {
        &mut self.child
    }

    /// Kill the process group without waiting.
    pub fn kill_group(&self) {
        if let Some(pid) = self.pid {
            kill_process_group(pid);
        }
    }

    fn signal(&mut self) {
        self.kill_group();
        let _ = self.child.start_kill();
    }

    /// Kill the whole process group, wait (bounded) for the direct child to be
    /// reaped, then wait (within the same bound) for the group to disappear.
    pub async fn terminate(&mut self, wait: Duration) {
        if self.reaped {
            return;
        }
        self.signal();
        let deadline = Instant::now() + wait;
        match tokio::time::timeout(wait, self.child.wait()).await {
            Ok(Ok(_)) | Ok(Err(_)) => self.reaped = true,
            Err(_) => {
                if matches!(self.child.try_wait(), Ok(Some(_))) {
                    self.reaped = true;
                }
            }
        }
        if let Some(pid) = self.pid {
            wait_group_gone(pid, deadline).await;
        }
        if !self.reaped {
            // One last group kill; the Drop guard retries the reap.
            self.kill_group();
        }
    }

    /// Synchronous bounded variant used by `Drop`, `cancel()` and pre-stream
    /// spawn error paths.
    pub fn kill_and_wait_sync(&mut self, wait: Duration) {
        if self.reaped {
            return;
        }
        self.signal();
        let deadline = Instant::now() + wait;
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) | Err(_) => {
                    self.reaped = true;
                    break;
                }
                Ok(None) => {}
            }
            if Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(POLL_INTERVAL);
        }
        if let Some(pid) = self.pid {
            wait_group_gone_sync(pid, deadline);
        }
        if !self.reaped {
            self.kill_group();
        }
    }
}

impl Drop for ProcessGroupChild {
    fn drop(&mut self) {
        if !self.reaped {
            self.kill_and_wait_sync(DEFAULT_KILL_TIMEOUT);
        }
    }
}

/// Wrap an event stream so dropping it sets `dropped`, letting the harness
/// turn loop notice a consumer that went away and terminate its child.
pub fn cancel_on_drop_stream<S>(
    stream: S,
    dropped: Arc<AtomicBool>,
) -> std::pin::Pin<Box<dyn Stream<Item = HarnessServerEvent> + Send>>
where
    S: Stream<Item = HarnessServerEvent> + Send + 'static,
{
    Box::pin(CancelOnDropStream {
        inner: Box::pin(stream),
        dropped,
    })
}

struct CancelOnDropStream<S> {
    inner: std::pin::Pin<Box<S>>,
    dropped: Arc<AtomicBool>,
}

impl<S: Stream> Stream for CancelOnDropStream<S> {
    type Item = S::Item;

    fn poll_next(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        self.get_mut().inner.as_mut().poll_next(cx)
    }
}

impl<S> Drop for CancelOnDropStream<S> {
    fn drop(&mut self) {
        self.dropped.store(true, Ordering::SeqCst);
    }
}
