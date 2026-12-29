//! PTY sessions for the worker's WebSocket transport.
//!
//! A client opens a terminal with `OpenPty`; the worker owns a real child shell
//! (`portable-pty`) for it and streams its output back as base64 `PtyOutput`
//! frames. Panes are durable across WebSocket disconnects: a reconnect with
//! the same `pane_id` (`OpenPty` or `AttachPty`) transfers the pane to the new
//! connection and replays a bounded scrollback ring so the GUI reconstructs the
//! screen, then carries on with the same shell process. `ClosePty` (or the
//! worker shutting down) is what kills the child; dropping a connection only
//! detaches it. `close_owned` remains for explicit cleanup/tests.
//!
//! Concurrency:
//! * `spawn` runs the openpty/spawn synchronously; the `panes` lock serializes
//!   opens so two connections cannot open the same `pane_id`.
//! * A blocking reader pumps 8 KiB chunks into a bounded queue. The queue is
//!   the backpressure: a child that outruns the WebSocket blocks on its own
//!   pty instead of growing an unbounded buffer in the worker.
//! * An async task coalesces queued chunks (up to [`MAX_OUTPUT_EVENT`]) and
//!   emits one `PtyOutput` per batch, yielding between batches so the
//!   WebSocket writer is scheduled.
//! * A blocking waiter reaps the child and emits `PtyExit`; the entry is
//!   removed first, so a pane id can be reopened as soon as the child is gone.
//!
//! Ownership: writes, resizes and closes are refused for a connection that did
//! not open the pane. Output travels on the worker-wide event channel like
//! every other `WorkerMessage`, so a second connection to the same worker can
//! see another connection's `PtyOutput`; per-connection fan-out would need the
//! socket to filter the event stream.

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use goble_core::protocol::{decode_pty_bytes, encode_pty_bytes, WorkerMessage};
use parking_lot::{Condvar, Mutex};
use portable_pty::{native_pty_system, Child, ChildKiller, CommandBuilder, MasterPty, PtySize};
use tokio::sync::{broadcast, mpsc, watch};

/// Bytes read from the pty at a time.
const READ_CHUNK: usize = 8 * 1024;

/// Largest raw byte count carried by a single `PtyOutput` frame.
const MAX_OUTPUT_EVENT: usize = 32 * 1024;

/// Chunks the reader may queue before it blocks the child on its pty.
const OUTPUT_QUEUE: usize = 32;

/// How long a shutdown waits for the waiter tasks to reap closed children.
const REAP_TIMEOUT: Duration = Duration::from_secs(2);

/// How many raw output bytes a durable pane keeps for replay on reconnect.
const REPLAY_BUFFER_BYTES: usize = 256 * 1024;

/// Owns the worker's PTY children, one per `pane_id`.
pub struct PtyManager {
    event_tx: broadcast::Sender<WorkerMessage>,
    panes: Mutex<HashMap<String, Arc<Pane>>>,
    next_generation: AtomicU64,
    /// Pane child processes whose waiter task has not reaped them yet.
    live_children: Mutex<usize>,
    reap_cv: Condvar,
    /// Test-only shell override; production resolves `$SHELL`.
    shell: Option<String>,
}

struct Pane {
    /// Distinguishes a pane from a later pane that reuses the same `pane_id`,
    /// so a stale exit task cannot remove the new one.
    generation: u64,
    /// The connection that currently controls the pane. A reconnect with the
    /// same pane id transfers ownership to the new connection.
    owner: Mutex<String>,
    pane_id: String,
    /// Direct child pid (also the PTY session/process-group leader on Unix).
    pid: Option<u32>,
    writer: Mutex<Box<dyn Write + Send>>,
    master: Mutex<Box<dyn MasterPty + Send>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    size: Mutex<(u16, u16)>,
    /// Set when the pane is closed so the output task stops promptly instead
    /// of waiting for the child's death to close the read side.
    cancel: watch::Sender<bool>,
    /// Bounded scrollback ring of raw output for re-attaching clients.
    replay: Mutex<VecDeque<u8>>,
}

impl std::fmt::Debug for PtyManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PtyManager")
            .field("panes", &self.panes.lock().len())
            .finish_non_exhaustive()
    }
}

impl PtyManager {
    pub fn new(event_tx: broadcast::Sender<WorkerMessage>) -> Arc<Self> {
        Self::with_shell(event_tx, None)
    }

    fn with_shell(event_tx: broadcast::Sender<WorkerMessage>, shell: Option<String>) -> Arc<Self> {
        Arc::new(Self {
            event_tx,
            panes: Mutex::new(HashMap::new()),
            next_generation: AtomicU64::new(1),
            live_children: Mutex::new(0),
            reap_cv: Condvar::new(),
            shell,
        })
    }

    /// Open `pane_id` for `owner` and return the events for the caller to emit.
    ///
    /// Failures — a duplicate pane, an unusable `cwd`, a shell that will not
    /// spawn — are `PtyError` events rather than errors, because they cross the
    /// wire the same way successes do. A missing `cwd` is created (a browser
    /// may open a terminal in a directory that does not exist yet); anything
    /// that cannot be created is a `PtyError`.
    pub fn spawn(
        self: &Arc<Self>,
        owner: &str,
        pane_id: &str,
        cwd: &str,
        cols: u16,
        rows: u16,
    ) -> Vec<WorkerMessage> {
        if cols == 0 || rows == 0 {
            return vec![pty_error(
                pane_id,
                "cols and rows must be greater than zero",
            )];
        }

        let cwd = if cwd.trim().is_empty() {
            workspace_root()
        } else {
            PathBuf::from(cwd)
        };
        if !cwd.is_dir() {
            if let Err(error) = std::fs::create_dir_all(&cwd) {
                return vec![pty_error(
                    pane_id,
                    format!("cwd {}: {error}", cwd.display()),
                )];
            }
        }

        // Held across the spawn so the duplicate/attach check and the insert
        // are one step. Spawning a child takes milliseconds; opens therefore
        // serialize.
        let mut panes = self.panes.lock();
        if let Some(existing) = panes.get(pane_id).cloned() {
            let current_owner = existing.owner.lock().clone();
            if current_owner == owner {
                return vec![pty_error(pane_id, "a pane with this id is already open")];
            }
            // A reconnect: transfer control of the durable shell to the new
            // connection, apply its size, and replay the scrollback ring so it
            // can rebuild the screen before live output resumes.
            *existing.owner.lock() = owner.to_string();
            if cols > 0 && rows > 0 {
                let _ = existing.master.lock().resize(PtySize {
                    rows,
                    cols,
                    pixel_width: 0,
                    pixel_height: 0,
                });
                *existing.size.lock() = (cols, rows);
            }
            drop(panes);
            let mut events = vec![WorkerMessage::PtyOpened {
                pane_id: pane_id.to_string(),
            }];
            events.extend(replay_events(&existing));
            return events;
        }

        let shell = self
            .shell
            .clone()
            .or_else(|| std::env::var("SHELL").ok().filter(|s| !s.trim().is_empty()))
            .unwrap_or_else(|| "/bin/bash".to_string());

        let pty_system = native_pty_system();
        let pair = match pty_system.openpty(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        }) {
            Ok(pair) => pair,
            Err(error) => return vec![pty_error(pane_id, format!("open pty: {error}"))],
        };

        // `CommandBuilder::new` starts from the worker's environment, which is
        // what a terminal inside the sandbox should see.
        let mut command = CommandBuilder::new(&shell);
        command.cwd(&cwd);
        let child = match pair.slave.spawn_command(command) {
            Ok(child) => child,
            Err(error) => {
                return vec![pty_error(
                    pane_id,
                    format!("spawn {shell} in {}: {error}", cwd.display()),
                )]
            }
        };
        let child_pid = child.process_id();
        drop(pair.slave);

        let reader = match pair.master.try_clone_reader() {
            Ok(reader) => reader,
            Err(error) => {
                reap_failed_spawn(child, child_pid);
                return vec![pty_error(pane_id, format!("pty reader: {error}"))];
            }
        };
        let writer = match pair.master.take_writer() {
            Ok(writer) => writer,
            Err(error) => {
                reap_failed_spawn(child, child_pid);
                return vec![pty_error(pane_id, format!("pty writer: {error}"))];
            }
        };

        let generation = self.next_generation.fetch_add(1, Ordering::Relaxed);
        let (cancel, cancel_rx) = watch::channel(false);
        let pane = Arc::new(Pane {
            generation,
            owner: Mutex::new(owner.to_string()),
            pane_id: pane_id.to_string(),
            pid: child_pid,
            writer: Mutex::new(writer),
            master: Mutex::new(pair.master),
            killer: Mutex::new(child.clone_killer()),
            size: Mutex::new((cols, rows)),
            cancel,
            replay: Mutex::new(VecDeque::new()),
        });
        panes.insert(pane_id.to_string(), Arc::clone(&pane));
        drop(panes);

        self.spawn_reader(Arc::clone(&pane), reader, cancel_rx);
        self.spawn_waiter(generation, pane_id.to_string(), child, &pane);

        vec![WorkerMessage::PtyOpened {
            pane_id: pane_id.to_string(),
        }]
    }

    /// Re-attach `pane_id` from a reconnected client without starting a new
    /// shell. The pane must already exist; a missing (exited or closed) pane is
    /// a `PtyError` so the caller can decide to open a fresh one. On success the
    /// returned events are `PtyOpened` followed by replay chunks.
    pub fn attach(
        &self,
        owner: &str,
        pane_id: &str,
        cols: u16,
        rows: u16,
    ) -> Vec<WorkerMessage> {
        if cols == 0 || rows == 0 {
            return vec![pty_error(
                pane_id,
                "cols and rows must be greater than zero",
            )];
        }
        let pane = {
            let panes = self.panes.lock();
            match panes.get(pane_id).cloned() {
                Some(pane) => pane,
                None => return vec![pty_error(pane_id, "no such pane")],
            }
        };
        *pane.owner.lock() = owner.to_string();
        let _ = pane.master.lock().resize(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        });
        *pane.size.lock() = (cols, rows);
        let mut events = vec![WorkerMessage::PtyOpened {
            pane_id: pane_id.to_string(),
        }];
        events.extend(replay_events(&pane));
        events
    }

    /// Write base64 keystrokes to the pane's stdin.
    pub fn input(&self, owner: &str, pane_id: &str, data: &str) -> Vec<WorkerMessage> {
        let pane = match self.owned(owner, pane_id) {
            Ok(pane) => pane,
            Err(events) => return events,
        };
        let bytes = match decode_pty_bytes(data) {
            Ok(bytes) => bytes,
            Err(error) => {
                return vec![pty_error(pane_id, format!("invalid base64 input: {error}"))]
            }
        };
        let mut writer = pane.writer.lock();
        match writer.write_all(&bytes).and_then(|_| writer.flush()) {
            Ok(()) => Vec::new(),
            Err(error) => vec![pty_error(pane_id, format!("write to pty: {error}"))],
        }
    }

    /// Apply a new window size to the pane.
    ///
    /// There is no protocol ack: the child observes the size through its tty
    /// (`stty size`), which is what the test asserts.
    pub fn resize(&self, owner: &str, pane_id: &str, cols: u16, rows: u16) -> Vec<WorkerMessage> {
        if cols == 0 || rows == 0 {
            return vec![pty_error(
                pane_id,
                "cols and rows must be greater than zero",
            )];
        }
        let pane = match self.owned(owner, pane_id) {
            Ok(pane) => pane,
            Err(events) => return events,
        };
        let resized = pane.master.lock().resize(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        });
        match resized {
            Ok(()) => {
                *pane.size.lock() = (cols, rows);
                Vec::new()
            }
            Err(error) => vec![pty_error(pane_id, format!("resize pty: {error}"))],
        }
    }

    /// Close one pane: remove the entry, signal cancellation, kill the child.
    ///
    /// The child is reaped by the waiter task, which is what emits the
    /// `PtyExit`. Closing a pane that already exited (or was never opened) is
    /// a no-op, so a client racing the child's exit sees no error.
    pub fn close(&self, owner: &str, pane_id: &str) -> Vec<WorkerMessage> {
        let pane = {
            let mut panes = self.panes.lock();
            match panes.get(pane_id) {
                Some(pane) if pane.owner.lock().as_str() != owner => {
                    return vec![pty_error(pane_id, "pane belongs to another connection")]
                }
                _ => panes.remove(pane_id),
            }
        };
        let Some(pane) = pane else {
            return Vec::new();
        };
        match terminate_pane(&pane) {
            Ok(()) => Vec::new(),
            Err(error) => vec![pty_error(pane_id, format!("kill pty: {error}"))],
        }
    }

    /// Close every pane owned by `owner`. Kept for explicit cleanup/tests; a
    /// WebSocket disconnect deliberately detaches instead so a GUI reconnect
    /// can reattach to the still-running shell.
    pub fn close_owned(&self, owner: &str) -> Vec<WorkerMessage> {
        self.close_where(|pane| pane.owner.lock().as_str() == owner)
    }

    /// Detach a connection from every pane it owns without killing the
    /// children. Called when a WebSocket disconnects: the worker keeps the
    /// session for a later `OpenPty`/`AttachPty` reconnect.
    pub fn detach_owned(&self, owner: &str) -> usize {
        let mut detached = 0usize;
        for pane in self.panes.lock().values() {
            let mut current = pane.owner.lock();
            if current.as_str() == owner {
                current.clear();
                detached += 1;
            }
        }
        detached
    }

    /// Close every pane and wait (bounded) for the child processes to be
    /// reaped.
    ///
    /// Panes are children of the worker process and survive its exit unless
    /// killed: each pty child is a session leader, and its descendants live in
    /// that session/process group. Shutdown kills the whole tree and waits for
    /// the waiter tasks to reap the direct children, so no zombie or orphan
    /// outlives the worker.
    pub fn close_all(&self) -> Vec<WorkerMessage> {
        let events = self.close_all_now();
        if !self.wait_reaped_blocking(REAP_TIMEOUT) {
            tracing::warn!("timed out waiting for PTY children to be reaped");
        }
        events
    }

    /// Close every pane without waiting for reaping (the waiter tasks still
    /// reap on their blocking threads).
    pub fn close_all_now(&self) -> Vec<WorkerMessage> {
        self.close_where(|_| true)
    }

    /// Close every pane, waiting asynchronously (bounded) for all children to
    /// be reaped. Used by the worker's signal-driven shutdown.
    pub async fn close_all_and_wait(&self, timeout: Duration) -> Vec<WorkerMessage> {
        let events = self.close_all_now();
        if !self.wait_reaped_async(timeout).await {
            tracing::warn!("timed out waiting for PTY children to be reaped");
        }
        events
    }

    /// Wait (blocking, bounded) until every spawned pane child has been reaped.
    pub fn wait_reaped_blocking(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut live = self.live_children.lock();
        loop {
            if *live == 0 {
                return true;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return *live == 0;
            }
            if self.reap_cv.wait_for(&mut live, remaining).timed_out() {
                return *live == 0;
            }
        }
    }

    /// Wait (async, bounded) until every spawned pane child has been reaped.
    pub async fn wait_reaped_async(&self, timeout: Duration) -> bool {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            if *self.live_children.lock() == 0 {
                return true;
            }
            let now = tokio::time::Instant::now();
            if now >= deadline {
                return *self.live_children.lock() == 0;
            }
            tokio::time::sleep((deadline - now).min(Duration::from_millis(10))).await;
        }
    }

    fn close_where(&self, matches: impl Fn(&Pane) -> bool) -> Vec<WorkerMessage> {
        let closed: Vec<Arc<Pane>> = {
            let mut panes = self.panes.lock();
            let ids: Vec<String> = panes
                .iter()
                .filter(|(_, pane)| matches(pane))
                .map(|(id, _)| id.clone())
                .collect();
            ids.into_iter().filter_map(|id| panes.remove(&id)).collect()
        };
        let mut events = Vec::new();
        for pane in closed {
            if let Err(error) = terminate_pane(&pane) {
                events.push(pty_error(&pane.pane_id, format!("kill pty: {error}")));
            }
        }
        events
    }

    /// Whether `owner` has a live pane named `pane_id`.
    pub fn is_open(&self, owner: &str, pane_id: &str) -> bool {
        self.panes
            .lock()
            .get(pane_id)
            .is_some_and(|pane| pane.owner.lock().as_str() == owner)
    }

    /// Live pane count, regardless of owner.
    pub fn pane_count(&self) -> usize {
        self.panes.lock().len()
    }

    /// The size last applied to `pane_id`, as `(cols, rows)`.
    pub fn size(&self, owner: &str, pane_id: &str) -> Option<(u16, u16)> {
        self.owned(owner, pane_id)
            .ok()
            .map(|pane| *pane.size.lock())
    }

    /// Resolve a pane this `owner` may act on.
    ///
    /// A pane belongs to the connection that opened it; another connection
    /// gets a `PtyError` rather than control of the terminal.
    fn owned(&self, owner: &str, pane_id: &str) -> Result<Arc<Pane>, Vec<WorkerMessage>> {
        match self.panes.lock().get(pane_id) {
            Some(pane) if pane.owner.lock().as_str() == owner => Ok(Arc::clone(pane)),
            Some(pane) if pane.owner.lock().is_empty() => {
                // Detached pane after a reconnect: the next input/action
                // reclaims it for whichever connection asks.
                *pane.owner.lock() = owner.to_string();
                Ok(Arc::clone(pane))
            }
            Some(_) => Err(vec![pty_error(
                pane_id,
                "pane belongs to another connection",
            )]),
            None => Err(vec![pty_error(pane_id, "no such pane")]),
        }
    }

    fn emit(&self, message: WorkerMessage) {
        let _ = self.event_tx.send(message);
    }

    /// Pump the pty into a bounded queue on a blocking thread.
    fn spawn_reader(
        self: &Arc<Self>,
        pane: Arc<Pane>,
        mut reader: Box<dyn Read + Send>,
        mut cancel: watch::Receiver<bool>,
    ) {
        let (chunks_tx, mut chunks_rx) = mpsc::channel::<Vec<u8>>(OUTPUT_QUEUE);
        tokio::task::spawn_blocking(move || {
            let mut buffer = vec![0u8; READ_CHUNK];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(read) => {
                        if chunks_tx.blocking_send(buffer[..read].to_vec()).is_err() {
                            break;
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        });

        let manager = Arc::clone(self);
        let replay_pane = Arc::clone(&pane);
        let pane_id = pane.pane_id.clone();
        tokio::spawn(async move {
            // A chunk that did not fit in the previous frame; it goes out
            // before the queue is read again so no byte is dropped.
            let mut pending: Option<Vec<u8>> = None;
            loop {
                let first = if let Some(pending) = pending.take() {
                    pending
                } else {
                    tokio::select! {
                        biased;
                        // Closing a pane stops its stream even if the child is slow
                        // to die; the reader ends when the pty does.
                        changed = cancel.changed() => {
                            let _ = changed;
                            break;
                        }
                        chunk = chunks_rx.recv() => match chunk {
                            Some(chunk) => chunk,
                            None => break,
                        },
                    }
                };
                // Coalesce what the queue already holds into one frame. Bounded
                // by MAX_OUTPUT_EVENT so a fast producer cannot make the worker
                // spend an unbounded time on one message. A chunk that would
                // cross the cap is split: the tail waits for the next frame.
                let mut batch = first;
                while batch.len() < MAX_OUTPUT_EVENT {
                    match chunks_rx.try_recv() {
                        Ok(next) => {
                            let room = MAX_OUTPUT_EVENT - batch.len();
                            if next.len() <= room {
                                batch.extend_from_slice(&next);
                            } else {
                                batch.extend_from_slice(&next[..room]);
                                pending = Some(next[room..].to_vec());
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                {
                    let mut replay = replay_pane.replay.lock();
                    let overflow = (replay.len() + batch.len()).saturating_sub(REPLAY_BUFFER_BYTES);
                    for _ in 0..overflow {
                        replay.pop_front();
                    }
                    replay.extend(batch.iter().copied());
                }
                manager.emit(WorkerMessage::PtyOutput {
                    pane_id: pane_id.clone(),
                    data: encode_pty_bytes(&batch),
                });
                tokio::task::yield_now().await;
            }
        });
    }

    /// Reap the child on a blocking thread, then remove the pane and report
    /// `PtyExit`. Removal happens before the event so a reopened pane id is not
    /// clobbered by this stale task.
    fn spawn_waiter(
        self: &Arc<Self>,
        generation: u64,
        pane_id: String,
        mut child: Box<dyn Child + Send + Sync>,
        pane: &Arc<Pane>,
    ) {
        // The waiter needs the pane's cancel sender so a child that exits on
        // its own also stops the output stream.
        let cancel = pane.cancel.clone();
        let manager = Arc::clone(self);
        self.begin_child();
        tokio::task::spawn_blocking(move || {
            let _reap_guard = ReapGuard(Arc::clone(&manager));
            let code = match child.wait() {
                Ok(status) => Some(status.exit_code() as i32),
                Err(_) => None,
            };
            let _ = cancel.send(true);
            manager.forget(generation, &pane_id);
            manager.emit(WorkerMessage::PtyExit { pane_id, code });
        });
    }

    fn begin_child(&self) {
        *self.live_children.lock() += 1;
    }

    fn child_reaped(&self) {
        let mut live = self.live_children.lock();
        *live = live.saturating_sub(1);
        self.reap_cv.notify_all();
    }

    fn forget(&self, generation: u64, pane_id: &str) {
        let mut panes = self.panes.lock();
        if panes
            .get(pane_id)
            .is_some_and(|pane| pane.generation == generation)
        {
            panes.remove(pane_id);
        }
    }
}

/// A waiter decrements the live-child count when its blocking task ends,
/// whether the child exited normally or wait failed.
struct ReapGuard(Arc<PtyManager>);

impl Drop for ReapGuard {
    fn drop(&mut self) {
        self.0.child_reaped();
    }
}

/// Split a pane's bounded replay ring into `PtyOutput` frames no larger than
/// [`MAX_OUTPUT_EVENT`] raw bytes, oldest first.
fn replay_events(pane: &Pane) -> Vec<WorkerMessage> {
    let replay = pane.replay.lock();
    if replay.is_empty() {
        return Vec::new();
    }
    let bytes: Vec<u8> = replay.iter().copied().collect();
    bytes
        .chunks(MAX_OUTPUT_EVENT)
        .map(|chunk| WorkerMessage::PtyOutput {
            pane_id: pane.pane_id.clone(),
            data: encode_pty_bytes(chunk),
        })
        .collect()
}

/// Cancel the output stream, signal the direct child, and terminate the whole
/// pty session/process group. The waiter task reaps the direct child.
fn terminate_pane(pane: &Pane) -> std::io::Result<()> {
    let _ = pane.cancel.send(true);
    let killed = pane.killer.lock().kill();
    if let Some(pid) = pane.pid {
        terminate_process_session(pid);
    }
    killed
}

/// Kill a child that failed half-way through a PTY spawn and reap it so a
/// reader/writer setup error cannot leave a zombie shell behind.
fn reap_failed_spawn(mut child: Box<dyn Child + Send + Sync>, pid: Option<u32>) {
    if let Some(pid) = pid {
        terminate_process_session(pid);
    }
    let _ = child.kill();
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match child.try_wait() {
            Ok(Some(_)) | Err(_) => return,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(None) => {
                // SIGKILL was already delivered; the final wait is bounded in
                // practice. Do not drop the child unreaped.
                let _ = child.wait();
                return;
            }
        }
    }
}

#[cfg(unix)]
fn terminate_process_session(leader: u32) {
    use nix::sys::signal::{kill, Signal};
    use nix::unistd::Pid;

    let Ok(raw) = i32::try_from(leader) else {
        return;
    };
    if raw <= 0 || raw == std::process::id() as i32 {
        return;
    }
    // Snapshot the session members and process-tree descendants before
    // signalling the leader: a pty child is a session leader (`setsid`), so its
    // descendants stay in that session even if they moved to their own process
    // group; the ppid walk also reaches descendants in the fallback/error paths.
    let mut targets = session_members(leader);
    targets.extend(descendant_pids(leader));
    targets.push(leader);
    targets.sort_unstable();
    targets.dedup();
    let _ = kill(Pid::from_raw(-raw), Signal::SIGKILL);
    let _ = kill(Pid::from_raw(raw), Signal::SIGKILL);
    for pid in targets {
        if pid != std::process::id() {
            let _ = kill(Pid::from_raw(pid as i32), Signal::SIGKILL);
        }
    }
}

#[cfg(not(unix))]
fn terminate_process_session(_leader: u32) {}

/// All pids whose Linux `/proc/<pid>/stat` session id equals `leader`.
#[cfg(target_os = "linux")]
fn session_members(leader: u32) -> Vec<u32> {
    let mut members = Vec::new();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return members;
    };
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().into_string().ok() else {
            continue;
        };
        let Ok(pid) = name.parse::<u32>() else {
            continue;
        };
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        // Field 2 (`comm`) is parenthesised and may contain spaces; parse after
        // the last `)`: state, ppid, pgrp, session.
        let Some(close) = stat.rfind(')') else {
            continue;
        };
        let mut fields = stat[close + 1..].split_whitespace();
        let _state = fields.next();
        let _ppid = fields.next();
        let _pgrp = fields.next();
        let Some(session) = fields.next() else {
            continue;
        };
        if session.parse::<u32>().ok() == Some(leader) {
            members.push(pid);
        }
    }
    members
}

#[cfg(all(unix, not(target_os = "linux")))]
fn session_members(_leader: u32) -> Vec<u32> {
    Vec::new()
}

/// All descendants of `root` found by walking Linux `/proc/<pid>/stat` ppid
/// links. Captured before the root is killed so reparenting cannot hide them.
#[cfg(target_os = "linux")]
fn descendant_pids(root: u32) -> Vec<u32> {
    let mut children: std::collections::HashMap<u32, Vec<u32>> = std::collections::HashMap::new();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().into_string().ok() else {
            continue;
        };
        let Ok(pid) = name.parse::<u32>() else {
            continue;
        };
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        let Some(close) = stat.rfind(')') else {
            continue;
        };
        let mut fields = stat[close + 1..].split_whitespace();
        let _state = fields.next();
        let Some(ppid) = fields.next().and_then(|value| value.parse::<u32>().ok()) else {
            continue;
        };
        children.entry(ppid).or_default().push(pid);
    }
    let mut descendants = Vec::new();
    let mut stack = vec![root];
    while let Some(parent) = stack.pop() {
        if let Some(kids) = children.get(&parent) {
            for &kid in kids {
                if kid != root {
                    descendants.push(kid);
                    stack.push(kid);
                }
            }
        }
    }
    descendants
}

#[cfg(all(unix, not(target_os = "linux")))]
fn descendant_pids(_root: u32) -> Vec<u32> {
    Vec::new()
}

/// Where an empty `OpenPty.cwd` lands, and where attachments are stored. A
/// sandbox is provisioned with the project's shared workspace path, so
/// terminals open there; local development falls back to the worker's own
/// directory.
pub(crate) fn workspace_root() -> PathBuf {
    ["GOBLE_WORKSPACE_PATH", "GOBLIN_WORKSPACE_ROOT"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .map(PathBuf::from)
        .find(|path| path.is_dir())
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("/"))
}

fn pty_error(pane_id: &str, message: impl std::fmt::Display) -> WorkerMessage {
    WorkerMessage::PtyError {
        pane_id: pane_id.to_string(),
        message: message.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::time::timeout;

    const TEST_TIMEOUT: Duration = Duration::from_secs(10);

    /// `/bin/sh` exists on both the macOS test host and the Linux sandbox, so
    /// the tests do not depend on the runner's `$SHELL`.
    fn test_manager() -> (Arc<PtyManager>, broadcast::Receiver<WorkerMessage>) {
        let (tx, rx) = broadcast::channel(256);
        (PtyManager::with_shell(tx, Some("/bin/sh".to_string())), rx)
    }

    /// Kills every child even when a test fails before its explicit cleanup,
    /// so a panic cannot leave a shell or a blocked waiter behind.
    struct Cleanup(Arc<PtyManager>);

    impl Drop for Cleanup {
        fn drop(&mut self) {
            self.0.close_all();
        }
    }

    async fn next_matching(
        events: &mut broadcast::Receiver<WorkerMessage>,
        matches: impl Fn(&WorkerMessage) -> bool,
    ) -> WorkerMessage {
        timeout(TEST_TIMEOUT, async {
            loop {
                let message = events.recv().await.expect("event channel closed");
                if matches(&message) {
                    return message;
                }
            }
        })
        .await
        .expect("timed out waiting for a worker message")
    }

    /// Collect decoded output until it contains `needle`. The terminal echoes
    /// input, so callers pick a needle that only the child can produce.
    async fn wait_for_output(
        events: &mut broadcast::Receiver<WorkerMessage>,
        needle: &str,
    ) -> String {
        timeout(TEST_TIMEOUT, async {
            let mut seen = String::new();
            loop {
                match events.recv().await.expect("event channel closed") {
                    WorkerMessage::PtyOutput { data, .. } => {
                        seen.push_str(&String::from_utf8_lossy(
                            &decode_pty_bytes(&data).expect("output is base64"),
                        ));
                        if seen.contains(needle) {
                            return seen;
                        }
                    }
                    WorkerMessage::PtyError { message, .. } => panic!("pty error: {message}"),
                    _ => {}
                }
            }
        })
        .await
        .expect("timed out waiting for pty output")
    }

    #[tokio::test]
    async fn test_open_input_output_and_close() {
        let (manager, mut events) = test_manager();
        let _cleanup = Cleanup(Arc::clone(&manager));
        let dir = tempfile::tempdir().unwrap();

        let opened = manager.spawn("conn-1", "pane-1", dir.path().to_str().unwrap(), 80, 24);
        assert_eq!(
            opened,
            vec![WorkerMessage::PtyOpened {
                pane_id: "pane-1".to_string()
            }]
        );

        // `hel%s` + `lo` prints `hello`, while the terminal echo of the command
        // does not contain `hello`: a match proves the child's output.
        let input = manager.input(
            "conn-1",
            "pane-1",
            &encode_pty_bytes(b"printf 'hel%s\\n' lo\n"),
        );
        assert!(
            input.is_empty(),
            "a successful write emits nothing: {input:?}"
        );
        wait_for_output(&mut events, "hello").await;

        assert!(manager.close("conn-1", "pane-1").is_empty());
        assert!(
            !manager.is_open("conn-1", "pane-1"),
            "close removes the pane before the child is reaped"
        );
        let exit = next_matching(
            &mut events,
            |m| matches!(m, WorkerMessage::PtyExit { pane_id, .. } if pane_id == "pane-1"),
        )
        .await;
        assert!(matches!(exit, WorkerMessage::PtyExit { code: Some(_), .. }));
        assert_eq!(manager.pane_count(), 0);
    }

    #[tokio::test]
    async fn test_resize_changes_the_size_the_child_sees() {
        let (manager, mut events) = test_manager();
        let _cleanup = Cleanup(Arc::clone(&manager));
        let dir = tempfile::tempdir().unwrap();
        manager.spawn("conn", "pane", dir.path().to_str().unwrap(), 80, 24);

        manager.input("conn", "pane", &encode_pty_bytes(b"stty size\n"));
        wait_for_output(&mut events, "24 80").await;

        assert!(manager.resize("conn", "pane", 100, 30).is_empty());
        assert_eq!(manager.size("conn", "pane"), Some((100, 30)));

        manager.input("conn", "pane", &encode_pty_bytes(b"stty size\n"));
        wait_for_output(&mut events, "30 100").await;

        assert!(manager.close("conn", "pane").is_empty());
    }

    #[tokio::test]
    async fn test_duplicate_open_is_a_pty_error() {
        let (manager, _events) = test_manager();
        let _cleanup = Cleanup(Arc::clone(&manager));
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path().to_str().unwrap();

        manager.spawn("conn", "pane", cwd, 80, 24);
        let duplicate = manager.spawn("conn", "pane", cwd, 80, 24);

        assert_eq!(
            duplicate,
            vec![WorkerMessage::PtyError {
                pane_id: "pane".to_string(),
                message: "a pane with this id is already open".to_string(),
            }]
        );
        assert_eq!(manager.pane_count(), 1);
        manager.close("conn", "pane");
    }

    #[tokio::test]
    async fn test_closing_the_owner_removes_only_its_panes() {
        let (manager, mut events) = test_manager();
        let _cleanup = Cleanup(Arc::clone(&manager));
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path().to_str().unwrap();

        manager.spawn("conn-a", "pane-a", cwd, 80, 24);
        manager.spawn("conn-b", "pane-b", cwd, 80, 24);

        // A pane belongs to the connection that opened it.
        let stray = manager.input("conn-b", "pane-a", &encode_pty_bytes(b"x"));
        assert!(
            matches!(&stray[..], [WorkerMessage::PtyError { pane_id, .. }] if pane_id == "pane-a"),
            "another connection must not write to the pane: {stray:?}"
        );

        assert!(manager.close_owned("conn-a").is_empty());
        assert!(!manager.is_open("conn-a", "pane-a"));
        assert!(
            manager.is_open("conn-b", "pane-b"),
            "another owner's pane survives"
        );
        assert_eq!(manager.pane_count(), 1);

        next_matching(
            &mut events,
            |m| matches!(m, WorkerMessage::PtyExit { pane_id, .. } if pane_id == "pane-a"),
        )
        .await;

        assert!(manager.close_owned("conn-b").is_empty());
        assert_eq!(manager.pane_count(), 0);
    }

    #[tokio::test]
    async fn test_unknown_pane_is_a_pty_error_and_close_is_idempotent() {
        let (manager, _events) = test_manager();
        let missing = manager.input("conn", "nope", &encode_pty_bytes(b"x"));
        assert_eq!(
            missing,
            vec![WorkerMessage::PtyError {
                pane_id: "nope".to_string(),
                message: "no such pane".to_string(),
            }]
        );
        assert!(manager.close("conn", "nope").is_empty());
        assert_eq!(manager.pane_count(), 0);
    }

    #[tokio::test]
    async fn test_missing_cwd_is_created() {
        let (manager, _events) = test_manager();
        let _cleanup = Cleanup(Arc::clone(&manager));
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("new").join("deeper");

        let opened = manager.spawn("conn", "pane", nested.to_str().unwrap(), 80, 24);
        assert!(matches!(&opened[..], [WorkerMessage::PtyOpened { .. }]));
        assert!(nested.is_dir(), "the pane's cwd is created when missing");
        manager.close("conn", "pane");
    }

    #[tokio::test]
    async fn test_output_frames_are_capped() {
        let (manager, mut events) = test_manager();
        let _cleanup = Cleanup(Arc::clone(&manager));
        let dir = tempfile::tempdir().unwrap();
        manager.spawn("conn", "pane", dir.path().to_str().unwrap(), 80, 24);

        // 64 KiB from a fast producer: every frame must stay within the cap.
        manager.input(
            "conn",
            "pane",
            &encode_pty_bytes(b"yes x | head -c 65536\n"),
        );

        let produced = timeout(TEST_TIMEOUT, async {
            let mut produced = 0usize;
            while produced < 65536 {
                match events.recv().await.expect("event channel closed") {
                    WorkerMessage::PtyOutput { data, .. } => {
                        let bytes = decode_pty_bytes(&data).unwrap();
                        assert!(
                            bytes.len() <= MAX_OUTPUT_EVENT,
                            "a frame carried {} bytes",
                            bytes.len()
                        );
                        produced += bytes.len();
                    }
                    WorkerMessage::PtyError { message, .. } => panic!("pty error: {message}"),
                    _ => {}
                }
            }
            produced
        })
        .await
        .expect("timed out waiting for the producer");

        assert!(produced >= 65536);
        manager.close("conn", "pane");
    }

    fn read_pid(path: &std::path::Path) -> u32 {
        for _ in 0..400 {
            if let Ok(text) = std::fs::read_to_string(path) {
                if let Ok(pid) = text.trim().parse::<u32>() {
                    return pid;
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("pid file {} never appeared", path.display());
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
            true
        }
    }

    fn wait_pid_gone(pid: u32) -> bool {
        for _ in 0..500 {
            if !pid_alive(pid) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    #[tokio::test]
    async fn test_close_all_kills_pty_descendants_and_waits_to_reap() {
        let (manager, mut events) = test_manager();
        let dir = tempfile::tempdir().unwrap();
        let shell_pid_file = dir.path().join("shell.pid");
        let child_pid_file = dir.path().join("child.pid");
        let cwd = dir.path().to_str().unwrap().to_string();

        manager.spawn("conn", "pane", &cwd, 80, 24);
        manager.input(
            "conn",
            "pane",
            &encode_pty_bytes(
                format!(
                    "echo $$ > '{}'; sleep 120 & echo $! > '{}'\n",
                    shell_pid_file.display(),
                    child_pid_file.display()
                )
                .as_bytes(),
            ),
        );
        let shell_pid = read_pid(&shell_pid_file);
        let child_pid = read_pid(&child_pid_file);
        assert_ne!(shell_pid, child_pid);

        timeout(TEST_TIMEOUT, async {
            assert!(manager.close_all().is_empty());
            assert_eq!(manager.pane_count(), 0);
            assert_eq!(
                *manager.live_children.lock(),
                0,
                "close_all waits for the waiter task to reap the shell"
            );
            assert!(wait_pid_gone(shell_pid), "pty shell survived close_all");
            assert!(
                wait_pid_gone(child_pid),
                "pty descendant survived close_all"
            );
            // The waiter emitted the exit for the reaped shell.
            let exit = next_matching(
                &mut events,
                |m| matches!(m, WorkerMessage::PtyExit { pane_id, .. } if pane_id == "pane"),
            )
            .await;
            assert!(matches!(exit, WorkerMessage::PtyExit { .. }));
        })
        .await
        .expect("close_all timed out");
    }

    #[tokio::test]
    async fn test_failed_spawn_reaps_the_child_and_its_descendants() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("grandchild.pid");
        let script = format!("sleep 120 & echo $! > '{}'; wait", pid_file.display());
        let mut cmd = std::process::Command::new("/bin/sh");
        cmd.args(["-c", &script]);
        let child = cmd.spawn().expect("spawn fixture shell");
        let shell_pid = child.id();
        let grandchild_pid = read_pid(&pid_file);

        timeout(TEST_TIMEOUT, async {
            reap_failed_spawn(Box::new(child), Some(shell_pid));
            assert!(!pid_alive(shell_pid), "direct child was not reaped");
            assert!(
                wait_pid_gone(grandchild_pid),
                "descendant survived failed-spawn cleanup"
            );
        })
        .await
        .expect("failed-spawn cleanup timed out");
    }

    #[tokio::test]
    async fn test_durable_pane_reattaches_with_replay_and_survives_detach() {
        let (manager, mut events) = test_manager();
        let _cleanup = Cleanup(Arc::clone(&manager));
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path().to_str().unwrap();

        manager.spawn("conn-a", "durable", cwd, 80, 24);
        manager.input("conn-a", "durable", &encode_pty_bytes(b"printf 'replay-%s\\n' marker\n"));
        wait_for_output(&mut events, "replay-marker").await;

        // A dropped connection only detaches; the shell keeps running.
        assert_eq!(manager.detach_owned("conn-a"), 1);
        assert_eq!(manager.pane_count(), 1, "detached pane survives");
        assert!(!manager.is_open("conn-a", "durable"));

        // The reconnected client reopens the same pane id: the worker attaches
        // the existing shell (no fresh prompt-only shell) and replays output.
        let reattached = manager.spawn("conn-b", "durable", cwd, 100, 30);
        assert!(matches!(
            reattached.first(),
            Some(WorkerMessage::PtyOpened { pane_id }) if pane_id == "durable"
        ));
        let replay: String = reattached
            .iter()
            .filter_map(|message| match message {
                WorkerMessage::PtyOutput { data, .. } => {
                    Some(String::from_utf8_lossy(&decode_pty_bytes(data).unwrap()).to_string())
                }
                _ => None,
            })
            .collect();
        assert!(
            replay.contains("replay-marker"),
            "the replay ring returns the scrollback: {replay:?}"
        );
        assert_eq!(manager.size("conn-b", "durable"), Some((100, 30)));
        assert_eq!(manager.pane_count(), 1);

        manager.input("conn-b", "durable", &encode_pty_bytes(b"printf 'after-%s\\n' reconnect\n"));
        wait_for_output(&mut events, "after-reconnect").await;
        manager.close("conn-b", "durable");
        let exit = next_matching(
            &mut events,
            |m| matches!(m, WorkerMessage::PtyExit { pane_id, .. } if pane_id == "durable"),
        )
        .await;
        assert!(matches!(exit, WorkerMessage::PtyExit { .. }));
        assert_eq!(manager.pane_count(), 0);
    }

    #[tokio::test]
    async fn test_attach_rejects_a_missing_pane() {
        let (manager, _events) = test_manager();
        let attached = manager.attach("conn", "missing", 80, 24);
        assert!(matches!(
            &attached[..],
            [WorkerMessage::PtyError { pane_id, message }]
                if pane_id == "missing" && message.contains("no such pane")
        ));
    }
}
