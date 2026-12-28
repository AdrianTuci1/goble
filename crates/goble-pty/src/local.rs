//! An in-process PTY session backend.
//!
//! On Unix the app attaches to the long-lived `goble-pty-daemon` so a shell
//! outlives the app. Windows has no Unix-socket daemon in this build: the
//! desktop app instead owns a ConPTY session in-process through this module,
//! behind the same `TerminalSession`/`TerminalRegistry` seam. It keeps the
//! same semantics that matter to the app — a byte-exact replay ring, multiple
//! attached subscriptions, detach without kill, and clean kill on close — and
//! the same protocol `SessionInfo` shape.
//!
//! Keeping the implementation platform-neutral (it only calls `portable-pty`,
//! which uses ConPTY on Windows and a Unix pty elsewhere) means its replay,
//! attach/detach and kill lifecycle are exercised by tests on Linux too. The
//! desktop chooses this backend on Windows only; Unix continues to use the
//! daemon unchanged.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;
#[cfg(windows)]
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use portable_pty::{native_pty_system, Child, ChildKiller, CommandBuilder, MasterPty, PtySize};
use uuid::Uuid;

use crate::protocol::SessionInfo;
use crate::session::{ReplayRing, REPLAY_CAPACITY};

type SharedInner = Arc<LocalInner>;
type Sessions = Mutex<HashMap<String, SharedInner>>;

/// How long a blocking subscription wait polls before letting the caller check
/// its stop flag. Mirrors the daemon reader's 200 ms poll for the same reason:
/// detaching never blocks a UI thread on a quiet shell.
pub const SUBSCRIPTION_POLL: Duration = Duration::from_millis(200);

static SESSIONS: OnceLock<Sessions> = OnceLock::new();
static NEXT_SUBSCRIBER: AtomicU64 = AtomicU64::new(1);

fn sessions() -> &'static Sessions {
    SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// What to start in a local PTY.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalSpawnOptions {
    pub pane_id: String,
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: String,
    pub cols: u16,
    pub rows: u16,
}

/// One event delivered to an attached subscription.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalEvent {
    /// A byte range of output; `seq` is its first byte's absolute offset.
    Output { seq: u64, bytes: Vec<u8> },
    /// The child exited with `code`.
    Exit { code: i32 },
}

/// The result of waiting for the next local event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalRecv {
    Event(LocalEvent),
    Timeout,
    Closed,
}

struct LocalState {
    info: SessionInfo,
    ring: ReplayRing,
    subscribers: Vec<(u64, Sender<LocalEvent>)>,
}

struct LocalInner {
    session_id: String,
    state: Mutex<LocalState>,
    writer: Mutex<Box<dyn Write + Send>>,
    master: Mutex<Box<dyn MasterPty + Send>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    pid: Option<u32>,
}

impl std::fmt::Debug for LocalInner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalInner")
            .field("session_id", &self.session_id)
            .field("pid", &self.pid)
            .finish_non_exhaustive()
    }
}

/// A handle to a local PTY session.
///
/// Cloning the handle shares the session; dropping every handle only detaches
/// (the session stays in the in-process table until it exits or is killed).
#[derive(Clone)]
pub struct LocalPty {
    inner: SharedInner,
    session_id: String,
}

impl std::fmt::Debug for LocalPty {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalPty")
            .field("session_id", &self.session_id)
            .field("alive", &self.is_alive())
            .finish_non_exhaustive()
    }
}

/// A subscription to a local session: replayed history followed by live output.
pub struct LocalSubscription {
    id: u64,
    inner: SharedInner,
    session_id: String,
    rx: mpsc::Receiver<LocalEvent>,
}

impl std::fmt::Debug for LocalSubscription {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalSubscription")
            .field("id", &self.id)
            .field("session_id", &self.session_id)
            .finish_non_exhaustive()
    }
}

impl Drop for LocalSubscription {
    fn drop(&mut self) {
        if let Ok(mut state) = lock(&self.inner.state) {
            state.subscribers.retain(|(id, _)| *id != self.id);
        }
    }
}

/// An attach result: the session handle, its current info, and a subscription
/// that already carries any replay.
#[derive(Debug)]
pub struct LocalAttach {
    pub session: LocalPty,
    pub subscription: LocalSubscription,
    pub info: SessionInfo,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::LockResult<MutexGuard<'_, T>> {
    mutex.lock()
}

fn poisoned<T>(value: std::sync::LockResult<MutexGuard<'_, T>>) -> MutexGuard<'_, T> {
    value.unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn same_handle(a: &SharedInner, b: &SharedInner) -> bool {
    Arc::ptr_eq(a, b)
}

fn register(inner: SharedInner) {
    poisoned(sessions().lock()).insert(inner.session_id.clone(), inner);
}

fn find(session_id: &str) -> Option<SharedInner> {
    poisoned(sessions().lock()).get(session_id).cloned()
}

fn remove_if_registered(inner: &SharedInner) -> Option<SharedInner> {
    let mut table = poisoned(sessions().lock());
    if table
        .get(&inner.session_id)
        .is_some_and(|registered| same_handle(registered, inner))
    {
        table.remove(&inner.session_id)
    } else {
        None
    }
}

/// Tell the child's terminal what kind of terminal it is running in. Same
/// values the Unix daemon applies, so a program behaves the same on Windows.
fn apply_terminal_environment(command: &mut CommandBuilder) {
    command.env("TERM", "xterm-256color");
    command.env("COLORTERM", "truecolor");
    command.env("TERM_PROGRAM", "Goble");
    command.env_remove("NO_COLOR");
}

fn kill_child_tree(pid: Option<u32>, killer: &Mutex<Box<dyn ChildKiller + Send + Sync>>) {
    #[cfg(windows)]
    if let Some(pid) = pid.filter(|pid| *pid != 0) {
        // `taskkill /T /F` walks the child tree: ConPTY's direct child is the
        // shell, and a command it launched must die with it. This is what the
        // sandbox runner already uses on Windows.
        let _ = Command::new("taskkill")
            .args(crate::win_shell::taskkill_args(pid))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = pid;
    if let Ok(mut killer) = lock(killer) {
        let _ = killer.kill();
    }
}

impl LocalPty {
    /// Open a new PTY and start `options.program` in it.
    pub fn spawn(options: LocalSpawnOptions) -> Result<Self> {
        if options.cols == 0 || options.rows == 0 {
            bail!("cols and rows must be greater than zero");
        }
        if options.program.trim().is_empty() {
            bail!("the shell program is empty");
        }
        let cwd = if options.cwd.trim().is_empty() {
            std::env::current_dir().context("resolve the current directory")?
        } else {
            PathBuf::from(&options.cwd)
        };
        if !cwd.is_dir() {
            bail!("working directory {} does not exist", cwd.display());
        }

        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows: options.rows,
                cols: options.cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .context("open a pty")?;

        let mut command = CommandBuilder::new(&options.program);
        command.cwd(&cwd);
        for arg in &options.args {
            command.arg(arg);
        }
        for (key, value) in &options.env {
            command.env(key, value);
        }
        apply_terminal_environment(&mut command);

        let mut child = pair
            .slave
            .spawn_command(command)
            .with_context(|| format!("spawn {} in {}", options.program, cwd.display()))?;
        drop(pair.slave);

        let reader = match pair.master.try_clone_reader() {
            Ok(reader) => reader,
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error).context("clone the pty reader");
            }
        };
        let writer = match pair.master.take_writer() {
            Ok(writer) => writer,
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error).context("take the pty writer");
            }
        };

        let killer = child.clone_killer();
        let pid = child.process_id();
        let session_id = Uuid::new_v4().to_string();
        let info = SessionInfo {
            session_id: session_id.clone(),
            pane_id: options.pane_id,
            alive: true,
            cols: options.cols,
            rows: options.rows,
        };
        let inner: SharedInner = Arc::new(LocalInner {
            session_id: session_id.clone(),
            state: Mutex::new(LocalState {
                info,
                ring: ReplayRing::new(REPLAY_CAPACITY),
                subscribers: Vec::new(),
            }),
            writer: Mutex::new(writer),
            master: Mutex::new(pair.master),
            killer: Mutex::new(killer),
            pid,
        });
        register(Arc::clone(&inner));
        spawn_session_io(Arc::clone(&inner), reader, child);
        Ok(Self { inner, session_id })
    }

    /// Attach to an existing in-process session at byte offset `from_seq`.
    pub fn attach(session_id: &str, from_seq: u64) -> std::result::Result<LocalAttach, String> {
        let inner = find(session_id).ok_or_else(|| format!("no session {session_id}"))?;
        let session = Self {
            inner,
            session_id: session_id.to_string(),
        };
        let info = session.info();
        if !info.alive {
            return Err(format!("session {session_id} is not alive"));
        }
        let subscription = session.subscribe(from_seq)?;
        Ok(LocalAttach {
            session,
            subscription,
            info,
        })
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    /// The session's current shape and liveness.
    pub fn info(&self) -> SessionInfo {
        poisoned(lock(&self.inner.state)).info.clone()
    }

    pub fn is_alive(&self) -> bool {
        poisoned(lock(&self.inner.state)).info.alive
    }

    /// Subscribe to this session: replay from `from_seq` first, then live
    /// output and the exit event.
    pub fn subscribe(&self, from_seq: u64) -> std::result::Result<LocalSubscription, String> {
        let id = NEXT_SUBSCRIBER.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        {
            let mut state = poisoned(lock(&self.inner.state));
            if !state.info.alive {
                return Err(format!("session {} is not alive", self.session_id));
            }
            // Send the replay while holding the state lock: live output is
            // delivered under the same lock, so it cannot overtake or interleave
            // with the replay.
            for (seq, bytes) in state.ring.chunks_from(from_seq) {
                let _ = tx.send(LocalEvent::Output { seq, bytes });
            }
            state.subscribers.push((id, tx));
        }
        Ok(LocalSubscription {
            id,
            inner: Arc::clone(&self.inner),
            session_id: self.session_id.clone(),
            rx,
        })
    }

    /// Write raw input bytes to the PTY.
    pub fn write(&self, bytes: &[u8]) -> std::io::Result<()> {
        let alive = poisoned(lock(&self.inner.state)).info.alive;
        if !alive {
            return Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                format!("session {} is not alive", self.session_id),
            ));
        }
        let mut writer = poisoned(lock(&self.inner.writer));
        writer.write_all(bytes)?;
        writer.flush()
    }

    /// Resize the PTY and report the new size on the session.
    pub fn resize(&self, cols: u16, rows: u16, pixel_width: u16, pixel_height: u16) -> Result<()> {
        if cols == 0 || rows == 0 {
            bail!("cols and rows must be greater than zero");
        }
        {
            let master = poisoned(lock(&self.inner.master));
            master
                .resize(PtySize {
                    rows,
                    cols,
                    pixel_width,
                    pixel_height,
                })
                .with_context(|| format!("resize session {}", self.session_id))?;
        }
        let mut state = poisoned(lock(&self.inner.state));
        state.info.cols = cols;
        state.info.rows = rows;
        Ok(())
    }

    /// Kill the child tree and end the session. Detached subscribers receive
    /// an `Exit` event with `-1`; a session that already exited is left alone.
    pub fn kill(&self) {
        let _ = remove_if_registered(&self.inner);
        let was_alive = poisoned(lock(&self.inner.state)).info.alive;
        if !was_alive {
            return;
        }
        kill_child_tree(self.inner.pid, &self.inner.killer);
        let mut state = poisoned(lock(&self.inner.state));
        if !state.info.alive {
            return;
        }
        state.info.alive = false;
        let event = LocalEvent::Exit { code: -1 };
        state
            .subscribers
            .retain(|(_, tx)| tx.send(event.clone()).is_ok());
    }
}

/// Kill every in-process session, attached or detached. The app calls this on
/// quit so no ConPTY shell outlives the window even if a pane detached its
/// session earlier. Unix's daemon has its own sweep/kill path; this is for
/// the Windows in-process backend.
pub fn kill_all_sessions() {
    let all: Vec<SharedInner> = poisoned(sessions().lock())
        .drain()
        .map(|(_, v)| v)
        .collect();
    for inner in all {
        let was_alive = poisoned(lock(&inner.state)).info.alive;
        if !was_alive {
            continue;
        }
        kill_child_tree(inner.pid, &inner.killer);
        let mut state = poisoned(lock(&inner.state));
        if !state.info.alive {
            continue;
        }
        state.info.alive = false;
        let event = LocalEvent::Exit { code: -1 };
        state
            .subscribers
            .retain(|(_, tx)| tx.send(event.clone()).is_ok());
    }
}

impl LocalSubscription {
    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    /// Wait at most `timeout` for the next event.
    pub fn next_timeout(&self, timeout: Duration) -> LocalRecv {
        match self.rx.recv_timeout(timeout) {
            Ok(event) => LocalRecv::Event(event),
            Err(RecvTimeoutError::Timeout) => LocalRecv::Timeout,
            Err(RecvTimeoutError::Disconnected) => LocalRecv::Closed,
        }
    }

    /// Block until the next event.
    pub fn recv(&self) -> std::result::Result<LocalEvent, RecvTimeoutError> {
        self.rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
    }
}

fn spawn_session_io(
    inner: SharedInner,
    mut reader: Box<dyn Read + Send>,
    mut child: Box<dyn Child + Send + Sync>,
) {
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => deliver_output(&inner, &buf[..n]),
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        // Read the exit status only after the pty reaches EOF so the exit event
        // follows every output byte.
        let code = child
            .wait()
            .map(|status| status.exit_code() as i32)
            .unwrap_or(-1);
        finish_session(&inner, code);
    });
}

fn deliver_output(inner: &SharedInner, bytes: &[u8]) {
    let mut state = poisoned(lock(&inner.state));
    if !state.info.alive {
        return;
    }
    let seq = state.ring.push(bytes);
    let event = LocalEvent::Output {
        seq,
        bytes: bytes.to_vec(),
    };
    // A departed subscriber is dropped; an in-process receiver only stops
    // accepting once its thread has gone away, so sends never block the pty.
    state
        .subscribers
        .retain(|(_, tx)| tx.send(event.clone()).is_ok());
}

fn finish_session(inner: &SharedInner, code: i32) {
    {
        let mut state = poisoned(lock(&inner.state));
        if !state.info.alive {
            // `kill` already ended it (and sent its exit event).
            return;
        }
        state.info.alive = false;
        let event = LocalEvent::Exit { code };
        state
            .subscribers
            .retain(|(_, tx)| tx.send(event.clone()).is_ok());
    }
    let _ = remove_if_registered(inner);
}
