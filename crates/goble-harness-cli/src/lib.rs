//! BYOH seam adaptor: drives an external harness subprocess.
//!
//! This is the "bring your own harness" piece of the `types <- protocol <-
//! runtime` split. [`CliHarness`] wraps an external binary (a CLI, an agent, a
//! tool you already use) that speaks [`goble_harness_protocol`] over stdio, and
//! fronts it as a [`HarnessRuntime`] so the daemon can drive it through the same
//! contract it uses for the internal harness.
//!
//! The subprocess is spawned per turn (one `Run`/`Resume` per process). The
//! harness binary owns its own session state (keyed by [`SessionId`]), so a
//! `Resume` request can re-attach to a prior session the same way a fresh CLI
//! invocation would. Each child leads its own process group; cancellation,
//! errors, timeouts, dropped streams and dropping the harness kill the whole
//! group and wait (bounded) for it to be reaped.
//!
//! Dependency direction: daemon → this crate → `goble-harness-{protocol,types,
//! runtime}`. It never depends on `goble-core` or `app/`.

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use goble_harness_protocol::{HarnessClientRequest, HarnessMessage, HarnessServerEvent};
use goble_harness_runtime::{
    HarnessRun, HarnessRuntime, ProcessGroupChild, DEFAULT_KILL_TIMEOUT, DEFAULT_TURN_TIMEOUT,
};
use goble_harness_types::{HarnessCapabilities, HarnessId, HarnessTurn, SessionId};
use parking_lot::Mutex;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
use tokio::process::Command;

/// Configuration for an external harness subprocess adapter.
#[derive(Debug, Clone)]
pub struct CliHarnessConfig {
    /// Identifier the daemon uses to look this harness up.
    pub id: HarnessId,
    /// The command to launch (argv; `command[0]` is the program).
    pub command: Vec<String>,
    /// Capabilities declared for this harness. `tools` may be pre-seeded here,
    /// or left empty if the harness reports tools via `ListTools` on the wire.
    pub capabilities: HarnessCapabilities,
    /// Wall-clock limit for one turn (spawn through terminal event).
    pub turn_timeout: Duration,
    /// Bound on waiting for a killed child process group to be reaped.
    pub kill_timeout: Duration,
}

impl CliHarnessConfig {
    /// A default capability set for a generic CLI harness (no voice / screen,
    /// sandboxed allow-list, tool list supplied later).
    pub fn new(id: HarnessId, command: Vec<String>) -> Self {
        Self {
            id,
            command,
            capabilities: HarnessCapabilities::internal(),
            turn_timeout: DEFAULT_TURN_TIMEOUT,
            kill_timeout: DEFAULT_KILL_TIMEOUT,
        }
    }

    /// Override the per-turn wall-clock timeout.
    pub fn with_turn_timeout(mut self, timeout: Duration) -> Self {
        self.turn_timeout = timeout;
        self
    }

    /// Override the bounded wait after killing the child group.
    pub fn with_kill_timeout(mut self, timeout: Duration) -> Self {
        self.kill_timeout = timeout;
        self
    }
}

#[derive(Clone)]
struct ActiveRun {
    cancelled: Arc<AtomicBool>,
    child: Arc<Mutex<Option<ProcessGroupChild>>>,
    kill_timeout: Duration,
}

/// A [`HarnessRuntime`] that drives an external binary over goble-harness-protocol.
pub struct CliHarness {
    config: CliHarnessConfig,
    /// All currently running turns, keyed by a per-run id, so `cancel()` and
    /// dropping the harness stop every child group without one run replacing
    /// another's cleanup slot.
    active: Arc<Mutex<HashMap<u64, ActiveRun>>>,
    next_turn: AtomicU64,
}

impl CliHarness {
    /// Build the adapter. `config.command` must be non-empty.
    pub fn new(config: CliHarnessConfig) -> anyhow::Result<Self> {
        if config.command.is_empty() {
            anyhow::bail!("goble-harness-cli requires a non-empty command");
        }
        Ok(Self {
            config,
            active: Arc::new(Mutex::new(HashMap::new())),
            next_turn: AtomicU64::new(1),
        })
    }

    fn stop_active(&self) {
        let runs: Vec<ActiveRun> = self
            .active
            .lock()
            .drain()
            .map(|(_, run)| run)
            .collect();
        for run in runs {
            run.cancelled.store(true, Ordering::SeqCst);
            // Take the guard out so the child group is killed and reaped
            // synchronously, bounded by the configured kill timeout, even if
            // the event stream is no longer being polled.
            let child = run.child.lock().take();
            if let Some(mut child) = child {
                child.kill_and_wait_sync(run.kill_timeout);
            }
        }
    }

    /// Spawn `command`, send `request`, and return a stream of the subprocess's
    /// events until a terminal `Done`/`Error` for `session_id` (or until the
    /// child is cancelled/timed out/killed).
    fn drive(
        &self,
        request: HarnessClientRequest,
        session_id: &SessionId,
        cancel: Arc<AtomicBool>,
    ) -> HarnessRun {
        let session_id = session_id.clone();
        if self.config.command.is_empty() {
            return error_stream(session_id, "harness command is empty".into());
        }

        let mut command = Command::new(&self.config.command[0]);
        command
            .args(&self.config.command[1..])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = match ProcessGroupChild::spawn(&mut command) {
            Ok(ch) => ch,
            Err(e) => return error_stream(session_id, format!("spawn harness subprocess: {e}")),
        };

        let kill_timeout = self.config.kill_timeout;
        let mut stdin = match child.child_mut().stdin.take() {
            Some(s) => s,
            None => {
                child.kill_and_wait_sync(kill_timeout);
                return error_stream(session_id, "harness stdin is not piped".into());
            }
        };
        let stdout = match child.child_mut().stdout.take() {
            Some(s) => s,
            None => {
                drop(stdin);
                child.kill_and_wait_sync(kill_timeout);
                return error_stream(session_id, "harness stdout is not piped".into());
            }
        };
        let stderr = match child.child_mut().stderr.take() {
            Some(s) => s,
            None => {
                drop(stdin);
                drop(stdout);
                child.kill_and_wait_sync(kill_timeout);
                return error_stream(session_id, "harness stderr is not piped".into());
            }
        };

        let turn_id = self.next_turn.fetch_add(1, Ordering::Relaxed);
        let child_slot = Arc::new(Mutex::new(Some(child)));
        let run_cancelled = Arc::new(AtomicBool::new(false));
        self.active.lock().insert(
            turn_id,
            ActiveRun {
                cancelled: Arc::clone(&run_cancelled),
                child: Arc::clone(&child_slot),
                kill_timeout,
            },
        );

        {
            let id = self.config.id.clone();
            tokio::spawn(async move {
                let mut lines = tokio::io::BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    log::debug!("[harness {}] {}", id.0, line);
                }
            });
        }

        let request_line = match HarnessMessage::Client(request).to_line() {
            Ok(line) => line,
            Err(e) => {
                self.active.lock().remove(&turn_id);
                let child = child_slot.lock().take();
                if let Some(mut child) = child {
                    child.kill_and_wait_sync(kill_timeout);
                }
                return error_stream(session_id, format!("encode harness request: {e}"));
            }
        };

        let turn_timeout = self.config.turn_timeout;
        let deadline = tokio::time::Instant::now() + turn_timeout;
        let stream_active = Arc::clone(&self.active);
        let stream_cancelled = Arc::clone(&run_cancelled);
        let stream_child = Arc::clone(&child_slot);
        let stream_session = session_id.clone();
        let events = async_stream::stream! {
            let mut timed_out = false;
            let mut cancelled = cancel.load(Ordering::Relaxed)
                || stream_cancelled.load(Ordering::Relaxed);
            let mut error_message: Option<String> = None;

            if !cancelled {
                let write = tokio::time::timeout_at(
                    deadline,
                    async {
                        stdin.write_all(request_line.as_bytes()).await?;
                        stdin.flush().await
                    },
                )
                .await;
                match write {
                    Ok(Ok(())) => {}
                    Ok(Err(_)) => {
                        error_message =
                            Some("failed to write request to harness stdin".into());
                    }
                    Err(_) => timed_out = true,
                }
            }

            if !cancelled && !timed_out && error_message.is_none() {
                let mut lines = tokio::io::BufReader::new(stdout).lines();
                loop {
                    if cancel.load(Ordering::Relaxed)
                        || stream_cancelled.load(Ordering::Relaxed)
                    {
                        cancelled = true;
                        break;
                    }
                    let now = tokio::time::Instant::now();
                    if now >= deadline {
                        timed_out = true;
                        break;
                    }
                    let wait = (deadline - now).min(Duration::from_millis(100));
                    match tokio::time::timeout(wait, lines.next_line()).await {
                        Ok(Ok(Some(line))) => {
                            if cancel.load(Ordering::Relaxed)
                                || stream_cancelled.load(Ordering::Relaxed)
                            {
                                cancelled = true;
                                break;
                            }
                            let Ok(msg) = HarnessMessage::from_line(&line) else {
                                continue;
                            };
                            if let HarnessMessage::Server(event) = msg {
                                let is_terminal = matches!(
                                    &event,
                                    HarnessServerEvent::Done { session_id: sid }
                                        | HarnessServerEvent::Error { session_id: sid, .. }
                                        if sid == &session_id
                                );
                                yield event;
                                if is_terminal {
                                    break;
                                }
                            }
                        }
                        Ok(Ok(None)) => break,
                        Ok(Err(_)) => break,
                        Err(_) => continue,
                    }
                }
            }

            // Kill the whole process group and wait (bounded) for it to be
            // reaped before the stream ends/errors, on every path.
            let child = stream_child.lock().take();
            if let Some(mut child) = child {
                child.terminate(kill_timeout).await;
            }
            stream_active.lock().remove(&turn_id);

            if timed_out {
                yield HarnessServerEvent::Error {
                    session_id: stream_session.clone(),
                    message: format!(
                        "harness turn timed out after {:?}.",
                        turn_timeout
                    ),
                };
            } else if let Some(message) = error_message {
                yield HarnessServerEvent::Error {
                    session_id: stream_session.clone(),
                    message,
                };
            } else {
                let _ = cancelled;
            }
        };

        let guard = ActiveRunGuard {
            active: Arc::clone(&self.active),
            turn_id,
            child: Arc::clone(&child_slot),
            kill_timeout,
        };
        HarnessRun {
            events: Box::pin(CliRunStream {
                _guard: guard,
                inner: Box::pin(events),
            }),
        }
    }
}

impl HarnessRuntime for CliHarness {
    fn id(&self) -> HarnessId {
        self.config.id.clone()
    }

    fn capabilities(&self) -> HarnessCapabilities {
        self.config.capabilities.clone()
    }

    fn run(&self, turn: HarnessTurn, cancel: Arc<AtomicBool>) -> HarnessRun {
        let session_id = turn.session_id.clone();
        self.drive(HarnessClientRequest::Run { turn }, &session_id, cancel)
    }

    fn cancel(&self) {
        self.stop_active();
    }

    fn resume(
        &self,
        session_id: &SessionId,
        response: &str,
        credential: Option<(String, String)>,
    ) -> Option<HarnessRun> {
        // The wire `Resume` request does not carry a credential; it is a
        // harness-side concern (e.g. read from its own config/store).
        let _ = credential;
        Some(self.drive(
            HarnessClientRequest::Resume {
                session_id: session_id.clone(),
                response: response.to_string(),
            },
            session_id,
            Arc::new(AtomicBool::new(false)),
        ))
    }
}

impl Drop for CliHarness {
    fn drop(&mut self) {
        self.stop_active();
    }
}

/// Cleanup guard attached to every returned stream: dropping the stream before
/// it has finished (even before its first poll) kills and reaps the child
/// group and removes the run from the harness registry.
struct ActiveRunGuard {
    active: Arc<Mutex<HashMap<u64, ActiveRun>>>,
    turn_id: u64,
    child: Arc<Mutex<Option<ProcessGroupChild>>>,
    kill_timeout: Duration,
}

impl Drop for ActiveRunGuard {
    fn drop(&mut self) {
        self.active.lock().remove(&self.turn_id);
        let child = self.child.lock().take();
        if let Some(mut child) = child {
            child.kill_and_wait_sync(self.kill_timeout);
        }
    }
}

struct CliRunStream {
    _guard: ActiveRunGuard,
    inner: std::pin::Pin<Box<dyn futures::Stream<Item = HarnessServerEvent> + Send>>,
}

impl futures::Stream for CliRunStream {
    type Item = HarnessServerEvent;

    fn poll_next(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        self.get_mut().inner.as_mut().poll_next(cx)
    }
}

/// Build a [`HarnessRun`] that immediately yields one [`HarnessServerEvent::Error`].
fn error_stream(session_id: SessionId, message: String) -> HarnessRun {
    HarnessRun {
        events: Box::pin(futures::stream::once(async move {
            HarnessServerEvent::Error { session_id, message }
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_command_is_rejected() {
        let err = CliHarness::new(CliHarnessConfig::new(HarnessId::new("cli"), vec![]));
        assert!(err.is_err());
    }

    #[test]
    fn capabilities_and_id_come_from_config() {
        let config = CliHarnessConfig::new(HarnessId::new("cli"), vec!["harness-bin".into()]);
        let harness = CliHarness::new(config).unwrap();
        assert_eq!(harness.id(), HarnessId::new("cli"));
        assert_eq!(harness.capabilities(), HarnessCapabilities::internal());
    }

    #[tokio::test]
    async fn missing_binary_emits_an_error_event() {
        // A non-existent command must not panic; it surfaces as an Error event.
        use futures::StreamExt;
        let harness = CliHarness::new(CliHarnessConfig::new(
            HarnessId::new("cli"),
            vec!["/no/such/harness/bin-xyz".into()],
        ))
        .unwrap();
        let turn = HarnessTurn::new(HarnessId::new("cli"), SessionId::new("s1"), "do it");
        // `run` itself is sync; the child spawn failure is reported in the stream.
        let mut run = harness.run(turn, Arc::new(AtomicBool::new(false)));
        let events = run.events.next().await;
        assert!(matches!(events, Some(HarnessServerEvent::Error { .. })));
    }
}
