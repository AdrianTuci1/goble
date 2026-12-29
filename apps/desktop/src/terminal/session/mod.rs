//! One pane's shell session, attached through the PTY daemon.
//!
//! This module owns the only blocking I/O in the terminal feature. Each pane
//! gets a [`TerminalSession`] that asks [`goble_pty`](goble_pty) for a session
//! in the pane's working directory and attaches a background reader to it. The
//! reader interprets every output event into the pane's
//! [`Emulator`](crate::emulator::Emulator) — a real VT screen, not a line
//! buffer — behind an `Arc<Mutex<..>>`; the UI thread takes the lock for the
//! few microseconds it needs to clone the visible rows, the cursor and the
//! input mode. Blocking reads therefore never touch the UI/window thread, and
//! the shell is never a cursor of the winit event loop.
//!
//! The daemon owns the PTY, so dropping a session only detaches: the shell
//! keeps running and a later app start can reattach to the same session id.
//! Closing a pane is explicit and calls [`TerminalSession::kill`].
//!
//! The `TerminalSession` impl is cut at method boundaries across the submodules:
//! the pump ([`pump`]), the paint state ([`view`]), the read accessors
//! ([`access`]) and the session side of the claim protocol ([`claims`]).

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::oneshot;

use goble_terminal::{HookEvent, OscEvent, Palette, ToolResult};

use crate::emulator::Emulator;
use crate::remote_backend::{PtySink, RemoteBackend};
use goble_daemon_client::PtyEvent;

use super::claim::{ClaimOutcome, PaneCommands, PendingCommandClaim, CLAIM_TIMEOUT};
use super::shell::{default_shell, resolve_cwd, shell_command};

use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(unix)]
use goble_pty::protocol::{decode_bytes, ProtocolError, Request, ServerMessage};
#[cfg(unix)]
use goble_pty::{resolve_socket_path, Client};
#[cfg(not(unix))]
use goble_pty::{LocalPty, LocalRecv, LocalSpawnOptions, LocalSubscription};

mod access;
mod claims;
mod memo;
mod pump;
mod view;

pub(crate) use memo::section_status;
pub use memo::{CachedBlockSection, TerminalSectionCacheStats};
pub use view::TerminalViewState;

/// The daemon connection and session this pane is attached to.
///
/// The control client is shared with the writer so writes, resizes and the
/// pane's explicit kill all travel over one connection. The reader has its own
/// connection but the same `client_id`, because the daemon keys subscriptions
/// by that id: detaching on the control connection therefore releases the
/// reader's subscription too.
#[cfg(unix)]
struct DaemonLink {
    control: Arc<Mutex<Client>>,
    session_id: String,
    alive: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

/// The pane's writer, as a [`Write`] over the daemon's `input` request.
#[cfg(unix)]
struct DaemonWriter {
    control: Arc<Mutex<Client>>,
    session_id: String,
}

#[cfg(unix)]
impl Write for DaemonWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let mut client = self
            .control
            .lock()
            .map_err(|_| std::io::Error::other("the PTY daemon client lock is poisoned"))?;
        let id = client.next_id();
        let response = client
            .request(Request::Input {
                id,
                session_id: self.session_id.clone(),
                bytes_b64: goble_pty::encode_bytes(buf),
            })
            .map_err(std::io::Error::other)?;
        match response {
            ServerMessage::Ok { .. } => Ok(buf.len()),
            ServerMessage::Error { message, .. } => Err(std::io::Error::other(message)),
            other => Err(std::io::Error::other(format!(
                "unexpected input response from the PTY daemon: {other:?}"
            ))),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A pane's durable remote PTY link: writes and resizes travel over the
/// daemon transport, and the backend's sink feeds output/exit into the screen.
struct RemoteLink {
    backend: Arc<RemoteBackend>,
    pane_id: String,
    alive: Arc<AtomicBool>,
}

/// The remote pane's writer, over `PtyInput` frames.
struct RemoteWriter {
    backend: Arc<RemoteBackend>,
    pane_id: String,
}

impl Write for RemoteWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.backend
            .pty_input(&self.pane_id, buf)
            .map_err(std::io::Error::other)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The in-process ConPTY session a Windows pane is attached to.
#[cfg(not(unix))]
struct LocalLink {
    session: LocalPty,
    session_id: String,
    alive: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

/// The Windows pane's writer, over the in-process ConPTY master.
#[cfg(not(unix))]
struct LocalWriter {
    session: LocalPty,
}

#[cfg(not(unix))]
impl Write for LocalWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.session.write(buf)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// One PTY-backed shell session for a terminal pane.
///
/// The reader thread owns the blocking read end and interprets bytes into the
/// shared [`Emulator`]; the UI thread only ever takes a short-lived lock to
/// clone what it paints. Writing input goes to the daemon.
pub struct TerminalSession {
    pub(super) state: Arc<Mutex<Emulator>>,
    pub(super) writer: Option<Box<dyn Write + Send>>,
    /// The daemon session behind this pane, while it is attached.
    #[cfg(unix)]
    link: Option<DaemonLink>,
    /// The in-process ConPTY session behind this pane on Windows.
    #[cfg(not(unix))]
    local: Option<LocalLink>,
    /// The remote worker PTY behind this pane, when the window is remote.
    remote: Option<RemoteLink>,
    /// The grid size the screen and the daemon were last told about.
    size: (u16, u16),
    /// Font metrics, for the reports that are measured in pixels. The pane owns
    /// the font and hands them over as it lays out.
    cell: (u16, u16),
    palette: Palette,
    title: Option<String>,
    /// Set when the program rang the bell; the pane takes it and plays it.
    bell: bool,
    /// Shell-integration events, bounded: the pane reads them, and a pane that
    /// never does must not grow the heap.
    hooks: VecDeque<HookEvent>,
    osc: VecDeque<OscEvent>,
    /// The last working directory the shell reported (`OSC 7`).
    cwd: Option<String>,
    /// The report the app has already been offered, so a directory the shell
    /// said once is never offered as a move twice.
    cwd_handed: Option<String>,
    /// Whether a shell of its own was spawned behind this session. A shell
    /// starts where it is put — by the app, or by itself when the app named no
    /// directory — so its start is never a move. A session with no shell behind
    /// it (a failed launch, a screen a test drives) has no start to discount.
    spawned: bool,
    /// Scratch directory holding this session's integration script; removed on
    /// drop. `None` when the shell has no integration or the file could not be
    /// written, and on a reattach (the running shell already sourced it).
    integration_dir: Option<PathBuf>,
    /// A command the app claimed, waiting for its `Preexec` to resolve it.
    pending_claim: Option<PendingCommandClaim>,
    /// Claim verdicts the pane has not read yet, bounded like the hooks.
    claim_outcomes: VecDeque<ClaimOutcome>,
    /// The bounded wait a new claim gets; overridden in tests.
    pub(super) claim_timeout: Duration,
    /// The harness's side of the shell-tool route for this pane. Commands are
    /// submitted here and answered from the block list's tool results.
    pub(super) commands: Arc<Mutex<PaneCommands>>,
    /// Tool calls waiting for their claimed block's result, keyed by call id.
    awaiting: HashMap<String, oneshot::Sender<Result<String, String>>>,
    /// Claimed blocks whose tool result has arrived but whose caller has not
    /// been answered yet.
    tool_results: Vec<ToolResult>,
    /// Bytes queued for a later write, with the moment each is due. A CLI agent
    /// that needs its prompt and its Enter as separate stdin reads gets the
    /// second half from the next frame, never from a blocked UI thread.
    pub(super) pending_writes: Vec<(std::time::Instant, Vec<u8>)>,
    /// Drawable sections memoized per block revision. Owned by the session,
    /// which outlives the per-frame element tree, so an idle terminal reuses
    /// the same derived `TerminalData` instead of rebuilding it every frame.
    pub(super) sections: memo::SessionSectionMemo,
}

/// How many shell-integration events a session holds before dropping the
/// oldest. The pane consumes them every frame; this is only a bound.
pub(super) const EVENT_BACKLOG: usize = 256;

impl std::fmt::Debug for TerminalSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TerminalSession")
            .field("alive", &self.is_alive())
            .field("session_id", &self.session_id())
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

impl TerminalSession {
    /// A session that failed to launch; renders the error rather than panicking.
    pub fn failed(message: String) -> Self {
        let mut emulator = Emulator::new(80, 24);
        emulator.feed(format!("(terminal error: {message})\r\n").as_bytes());
        Self::with_emulator(emulator)
    }

    /// A session around a screen with no pty behind it: how a failed launch and
    /// a test both build one.
    pub(crate) fn with_emulator(emulator: Emulator) -> Self {
        Self {
            state: Arc::new(Mutex::new(emulator)),
            writer: None,
            #[cfg(unix)]
            link: None,
            #[cfg(not(unix))]
            local: None,
            remote: None,
            size: (24, 80),
            cell: (0, 0),
            palette: Palette::xterm(),
            title: None,
            bell: false,
            hooks: VecDeque::new(),
            osc: VecDeque::new(),
            cwd: None,
            cwd_handed: None,
            spawned: false,
            integration_dir: None,
            pending_claim: None,
            claim_outcomes: VecDeque::new(),
            claim_timeout: CLAIM_TIMEOUT,
            commands: Arc::new(Mutex::new(PaneCommands::default())),
            awaiting: HashMap::new(),
            tool_results: Vec::new(),
            pending_writes: Vec::new(),
            sections: RefCell::new(Default::default()),
        }
    }

    /// Attach a writer in a test, so what the pane sends the shell can be
    /// asserted byte for byte without a pty.
    #[cfg(test)]
    pub(crate) fn set_test_writer(&mut self, writer: Box<dyn Write + Send>) {
        self.writer = Some(writer);
    }

    /// A screen with no pty behind it, for the headless preview harnesses: the
    /// drawer's real PTY path is exercised by the app and the terminal tests,
    /// while an example has no daemon to start and should still render the
    /// surface it is documenting.
    #[doc(hidden)]
    pub fn preview_screen(text: &str) -> Self {
        let mut emulator = Emulator::new(80, 24);
        emulator.feed(text.as_bytes());
        Self::with_emulator(emulator)
    }

    /// A session around a screen with a shell started behind it, the shape
    /// [`Self::spawn`] builds: a unit test has no pty to start a shell in.
    #[cfg(test)]
    pub(crate) fn started(emulator: Emulator) -> Self {
        let mut session = Self::with_emulator(emulator);
        session.spawned = true;
        session
    }

    /// Ask the daemon for a shell in `cwd` and attach to it.
    ///
    /// A daemon that cannot be reached or started is an error: the pane shows
    /// [`Self::failed`]'s report rather than silently running a shell of its
    /// own outside the daemon.
    pub fn spawn(cwd: &str) -> Result<Self, String> {
        Self::spawn_for(0, cwd, None)
    }

    /// Spawn or reattach one pane's session.
    ///
    /// `daemon_session_id` is the id the pane persisted last run. It is reused
    /// only while the daemon still reports it alive; a session the daemon no
    /// longer has gets a fresh shell instead of a stale id.
    #[cfg(unix)]
    pub(crate) fn spawn_for(
        pane_id: u64,
        cwd: &str,
        daemon_session_id: Option<&str>,
    ) -> Result<Self, String> {
        let socket = resolve_socket_path();
        let control = Client::connect_or_start()
            .map_err(|e| format!("connect to the PTY daemon at {}: {e:#}", socket.display()))?;
        Self::spawn_with_control(control, socket, pane_id, cwd, daemon_session_id)
    }

    /// As [`Self::spawn_for`], against a daemon already listening on `socket`.
    #[cfg(unix)]
    pub(crate) fn spawn_at(
        socket: &Path,
        pane_id: u64,
        cwd: &str,
        daemon_session_id: Option<&str>,
    ) -> Result<Self, String> {
        let control = Client::connect(socket)
            .map_err(|e| format!("connect to the PTY daemon at {}: {e}", socket.display()))?;
        Self::spawn_with_control(
            control,
            socket.to_path_buf(),
            pane_id,
            cwd,
            daemon_session_id,
        )
    }

    /// Windows spawns or reattaches an in-process ConPTY session instead of
    /// talking to the Unix-socket daemon. The same persisted id is reused
    /// while that session is alive in this process; after an app restart the
    /// in-process table is empty and a fresh shell starts.
    #[cfg(not(unix))]
    pub(crate) fn spawn_for(
        pane_id: u64,
        cwd: &str,
        daemon_session_id: Option<&str>,
    ) -> Result<Self, String> {
        Self::spawn_with_local(pane_id, cwd, daemon_session_id)
    }

    #[cfg(not(unix))]
    pub(crate) fn spawn_at(
        _socket: &Path,
        pane_id: u64,
        cwd: &str,
        daemon_session_id: Option<&str>,
    ) -> Result<Self, String> {
        Self::spawn_with_local(pane_id, cwd, daemon_session_id)
    }

    #[cfg(not(unix))]
    fn spawn_with_local(pane_id: u64, cwd: &str, wanted: Option<&str>) -> Result<Self, String> {
        let attach = wanted.and_then(|session_id| match LocalPty::attach(session_id, 0) {
            Ok(attached) if attached.info.alive => Some(attached),
            _ => None,
        });
        let (info, subscription, handle, integration_dir) = match attach {
            Some(attached) => (attached.info, attached.subscription, attached.session, None),
            None => {
                let launch = shell_command(&default_shell());
                let options = LocalSpawnOptions {
                    pane_id: format!("pane-{pane_id}"),
                    program: launch.program,
                    args: launch.args,
                    env: launch.env,
                    cwd: resolve_cwd(cwd).display().to_string(),
                    cols: 80,
                    rows: 24,
                };
                let session = match LocalPty::spawn(options) {
                    Ok(session) => session,
                    Err(error) => {
                        remove_integration_dir(launch.integration_dir);
                        return Err(format!("start the Windows terminal shell: {error:#}"));
                    }
                };
                let info = session.info();
                let subscription = match session.subscribe(0) {
                    Ok(subscription) => subscription,
                    Err(error) => {
                        session.kill();
                        remove_integration_dir(launch.integration_dir);
                        return Err(format!("attach to the terminal shell: {error}"));
                    }
                };
                (info, subscription, session, launch.integration_dir)
            }
        };

        let state = Arc::new(Mutex::new(Emulator::new(
            info.cols as usize,
            info.rows as usize,
        )));
        let alive = Arc::new(AtomicBool::new(info.alive));
        let stop = Arc::new(AtomicBool::new(false));
        let session_id = info.session_id.clone();
        {
            let out = Arc::clone(&state);
            let alive = Arc::clone(&alive);
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                read_local_events(subscription, out, alive, stop);
            });
        }

        let writer = Box::new(LocalWriter {
            session: handle.clone(),
        }) as Box<dyn Write + Send>;
        Ok(Self {
            state,
            writer: Some(writer),
            local: Some(LocalLink {
                session: handle,
                session_id,
                alive,
                stop,
            }),
            remote: None,
            size: (info.rows, info.cols),
            cell: (0, 0),
            palette: Palette::xterm(),
            title: None,
            bell: false,
            hooks: VecDeque::new(),
            osc: VecDeque::new(),
            cwd: None,
            cwd_handed: None,
            spawned: true,
            integration_dir,
            pending_claim: None,
            claim_outcomes: VecDeque::new(),
            claim_timeout: CLAIM_TIMEOUT,
            commands: Arc::new(Mutex::new(PaneCommands::default())),
            awaiting: HashMap::new(),
            tool_results: Vec::new(),
            pending_writes: Vec::new(),
            sections: RefCell::new(Default::default()),
        })
    }

    #[cfg(unix)]
    fn spawn_with_control(
        mut control: Client,
        socket: PathBuf,
        pane_id: u64,
        cwd: &str,
        wanted: Option<&str>,
    ) -> Result<Self, String> {
        control
            .set_read_timeout(Some(Duration::from_secs(10)))
            .map_err(|e| format!("set the PTY daemon read timeout: {e}"))?;

        // Both connections share this id so a `detach` on the control
        // connection releases the reader's subscription on the daemon, while a
        // second session for the same pane cannot detach the first. The pid is
        // part of the id because two app instances are two processes: a
        // pane-local counter alone would collide and let one instance detach
        // the other's subscription.
        static NEXT_CLIENT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let client_id = format!(
            "pane-{pane_id}-{}-{}",
            std::process::id(),
            NEXT_CLIENT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let id = control.next_id();
        match control
            .request(Request::Hello {
                id,
                client_id: client_id.clone(),
            })
            .map_err(|e| format!("hello the PTY daemon: {e}"))?
        {
            ServerMessage::Ok { .. } => {}
            other => return Err(format!("the PTY daemon refused the hello: {other:?}")),
        }

        // A persisted id is reused only when the daemon still has it alive.
        let reuse = wanted.and_then(|wanted| {
            let id = control.next_id();
            match control.request(Request::List { id }) {
                Ok(ServerMessage::Sessions { sessions, .. }) => sessions
                    .into_iter()
                    .find(|session| session.session_id == wanted && session.alive),
                _ => None,
            }
        });

        let (info, mut integration_dir, created) = match reuse {
            Some(info) => (info, None, false),
            None => {
                let launch = shell_command(&default_shell());
                let create_id = control.next_id();
                let result = control.request(Request::Create {
                    id: create_id,
                    pane_id: format!("pane-{pane_id}"),
                    cwd: resolve_cwd(cwd).display().to_string(),
                    cols: 80,
                    rows: 24,
                    shell: Some(launch.program),
                    args: launch.args,
                    env: launch.env,
                });
                match result {
                    Ok(ServerMessage::Ok {
                        session: Some(info),
                        ..
                    }) if info.alive => (info, launch.integration_dir, true),
                    Ok(ServerMessage::Error { message, .. }) => {
                        remove_integration_dir(launch.integration_dir);
                        return Err(message);
                    }
                    Ok(other) => {
                        remove_integration_dir(launch.integration_dir);
                        return Err(format!("the PTY daemon could not start a shell: {other:?}"));
                    }
                    Err(e) => {
                        remove_integration_dir(launch.integration_dir);
                        return Err(format!("create a PTY daemon session: {e}"));
                    }
                }
            }
        };
        let created_session = created.then(|| info.session_id.clone());

        // The reader has its own connection but the same client_id; attach it
        // synchronously so a refused hello/attach is reported as a spawn error
        // and a session we just created is killed instead of left detached.
        let mut reader = match Client::connect(&socket) {
            Ok(reader) => reader,
            Err(e) => {
                cleanup_failed_spawn(
                    &mut control,
                    integration_dir.take(),
                    created_session.as_deref(),
                );
                return Err(format!("connect a reader to the PTY daemon: {e}"));
            }
        };
        if let Err(e) = reader.set_read_timeout(Some(Duration::from_secs(10))) {
            cleanup_failed_spawn(
                &mut control,
                integration_dir.take(),
                created_session.as_deref(),
            );
            return Err(format!("set the PTY daemon reader timeout: {e}"));
        }
        let id = reader.next_id();
        match reader.request(Request::Hello {
            id,
            client_id: client_id.clone(),
        }) {
            Ok(ServerMessage::Ok { .. }) => {}
            Ok(other) => {
                cleanup_failed_spawn(
                    &mut control,
                    integration_dir.take(),
                    created_session.as_deref(),
                );
                return Err(format!(
                    "the PTY daemon refused the reader hello: {other:?}"
                ));
            }
            Err(e) => {
                cleanup_failed_spawn(
                    &mut control,
                    integration_dir.take(),
                    created_session.as_deref(),
                );
                return Err(format!("hello the PTY daemon reader: {e}"));
            }
        }
        let id = reader.next_id();
        let attached = match reader.request(Request::Attach {
            id,
            session_id: info.session_id.clone(),
            from_seq: 0,
        }) {
            Ok(ServerMessage::Ok {
                session: Some(info),
                ..
            }) => info,
            Ok(ServerMessage::Error { message, .. }) => {
                cleanup_failed_spawn(
                    &mut control,
                    integration_dir.take(),
                    created_session.as_deref(),
                );
                return Err(format!("attach to the PTY daemon session: {message}"));
            }
            Ok(other) => {
                cleanup_failed_spawn(
                    &mut control,
                    integration_dir.take(),
                    created_session.as_deref(),
                );
                return Err(format!(
                    "unexpected attach response from the PTY daemon: {other:?}"
                ));
            }
            Err(e) => {
                cleanup_failed_spawn(
                    &mut control,
                    integration_dir.take(),
                    created_session.as_deref(),
                );
                return Err(format!("attach to the PTY daemon session: {e}"));
            }
        };
        if !attached.alive {
            cleanup_failed_spawn(
                &mut control,
                integration_dir.take(),
                created_session.as_deref(),
            );
            return Err(format!(
                "the PTY daemon session {} is not alive",
                attached.session_id
            ));
        }
        let info = attached;
        if let Err(e) = reader.set_read_timeout(Some(Duration::from_millis(200))) {
            cleanup_failed_spawn(
                &mut control,
                integration_dir.take(),
                created_session.as_deref(),
            );
            return Err(format!("set the PTY daemon reader polling timeout: {e}"));
        }

        let state = Arc::new(Mutex::new(Emulator::new(
            info.cols as usize,
            info.rows as usize,
        )));
        let alive = Arc::new(AtomicBool::new(info.alive));
        let stop = Arc::new(AtomicBool::new(false));
        let session_id = info.session_id.clone();
        {
            let out = Arc::clone(&state);
            let alive = Arc::clone(&alive);
            let stop = Arc::clone(&stop);
            let session_id = session_id.clone();
            // Detached: it owns the blocking read end and feeds the screen until
            // the session ends or the pane detaches. The UI thread never joins.
            std::thread::spawn(move || read_events(reader, session_id, out, alive, stop));
        }

        let control = Arc::new(Mutex::new(control));
        let writer = Box::new(DaemonWriter {
            control: Arc::clone(&control),
            session_id: session_id.clone(),
        }) as Box<dyn Write + Send>;

        Ok(Self {
            state,
            writer: Some(writer),
            link: Some(DaemonLink {
                control,
                session_id,
                alive,
                stop,
            }),
            remote: None,
            size: (info.rows, info.cols),
            cell: (0, 0),
            palette: Palette::xterm(),
            title: None,
            bell: false,
            hooks: VecDeque::new(),
            osc: VecDeque::new(),
            cwd: None,
            cwd_handed: None,
            spawned: true,
            integration_dir,
            pending_claim: None,
            claim_outcomes: VecDeque::new(),
            claim_timeout: CLAIM_TIMEOUT,
            commands: Arc::new(Mutex::new(PaneCommands::default())),
            awaiting: HashMap::new(),
            tool_results: Vec::new(),
            pending_writes: Vec::new(),
            sections: RefCell::new(Default::default()),
        })
    }

    /// Attach a pane to a durable PTY on the remote worker.
    ///
    /// Nothing local is started: input/resize/kill travel over the remote
    /// transport and the worker streams output/exit/replay into the emulator.
    /// `pane_key` is the durable id the worker keeps across GUI reconnects.
    pub(crate) fn spawn_remote(
        backend: Arc<RemoteBackend>,
        pane_key: &str,
        cwd: &str,
    ) -> Result<Self, String> {
        let state = Arc::new(Mutex::new(Emulator::new(80, 24)));
        let alive = Arc::new(AtomicBool::new(true));
        let screen = Arc::clone(&state);
        let alive_flag = Arc::clone(&alive);
        let sink: PtySink = Arc::new(move |event| {
            match event {
                PtyEvent::Opened => {
                    if let Ok(mut screen) = screen.lock() {
                        // A reattach replays the scrollback after Opened; clear
                        // the old screen so the replay reconstructs it once.
                        screen.feed(b"\x1b[2J\x1b[H");
                    }
                }
                PtyEvent::Output(bytes) => {
                    if let Ok(mut screen) = screen.lock() {
                        screen.feed(&bytes);
                    }
                    alive_flag.store(true, Ordering::SeqCst);
                }
                PtyEvent::Exit(code) => {
                    alive_flag.store(false, Ordering::SeqCst);
                    if let Ok(mut screen) = screen.lock() {
                        let line = match code {
                            Some(code) => format!("\r\n[remote process exited with code {code}]\r\n"),
                            None => "\r\n[remote process exited]\r\n".to_string(),
                        };
                        screen.feed(line.as_bytes());
                    }
                }
                PtyEvent::Error(message) => {
                    alive_flag.store(false, Ordering::SeqCst);
                    if let Ok(mut screen) = screen.lock() {
                        screen.feed(format!("\r\n(remote terminal error: {message})\r\n").as_bytes());
                    }
                }
            }
        });
        backend.open_pty(pane_key, cwd, 80, 24, sink)?;
        let writer = Box::new(RemoteWriter {
            backend: Arc::clone(&backend),
            pane_id: pane_key.to_string(),
        }) as Box<dyn Write + Send>;
        Ok(Self {
            state,
            writer: Some(writer),
            #[cfg(unix)]
            link: None,
            #[cfg(not(unix))]
            local: None,
            remote: Some(RemoteLink {
                backend,
                pane_id: pane_key.to_string(),
                alive,
            }),
            size: (24, 80),
            cell: (0, 0),
            palette: Palette::xterm(),
            title: None,
            bell: false,
            hooks: VecDeque::new(),
            osc: VecDeque::new(),
            cwd: None,
            cwd_handed: None,
            spawned: true,
            integration_dir: None,
            pending_claim: None,
            claim_outcomes: VecDeque::new(),
            claim_timeout: CLAIM_TIMEOUT,
            commands: Arc::new(Mutex::new(PaneCommands::default())),
            awaiting: HashMap::new(),
            tool_results: Vec::new(),
            pending_writes: Vec::new(),
            sections: RefCell::new(Default::default()),
        })
    }

    /// The daemon session this pane is attached to, for persisting and
    /// reattaching. `None` for a failed or test-only session.
    pub fn session_id(&self) -> Option<&str> {
        if let Some(remote) = self.remote.as_ref() {
            return Some(remote.pane_id.as_str());
        }
        #[cfg(unix)]
        {
            self.link.as_ref().map(|link| link.session_id.as_str())
        }
        #[cfg(not(unix))]
        {
            self.local.as_ref().map(|link| link.session_id.as_str())
        }
    }

    /// Close the shell session behind this pane. This is the pane-close path;
    /// dropping a session only detaches.
    pub fn kill(&mut self) {
        self.kill_with_timeout(Duration::from_secs(2));
    }

    /// Close the daemon session, waiting at most `timeout` for the daemon's
    /// acknowledgement. A quit kills every session in parallel with a short
    /// timeout so an unresponsive daemon can never stall shutdown.
    pub(super) fn kill_with_timeout(&mut self, timeout: Duration) {
        #[cfg(unix)]
        if let Some(link) = self.link.take() {
            link.stop.store(true, Ordering::SeqCst);
            if let Ok(mut client) = link.control.lock() {
                let _ = client.set_read_timeout(Some(timeout));
                let _ = client.set_write_timeout(Some(timeout));
                let id = client.next_id();
                let _ = client.request(Request::Kill {
                    id,
                    session_id: link.session_id,
                });
            }
        }
        #[cfg(not(unix))]
        {
            let _ = timeout;
            if let Some(link) = self.local.take() {
                link.stop.store(true, Ordering::SeqCst);
                link.session.kill();
                link.alive.store(false, Ordering::SeqCst);
            }
        }
        if let Some(link) = self.remote.take() {
            self.writer = None;
            link.backend.close_pty(&link.pane_id);
            link.alive.store(false, Ordering::SeqCst);
        }
        self.writer = None;
    }

    /// Tell the daemon the pane's new grid size. The pixel report is what a
    /// program asking the terminal its text-area size in pixels sees.
    #[cfg(unix)]
    pub(super) fn resize_daemon(&self, rows: u16, cols: u16, cell_width: u16, cell_height: u16) {
        if let Some(remote) = self.remote.as_ref() {
            let _ = remote.backend.pty_resize(&remote.pane_id, cols, rows);
            return;
        }
        if let Some(link) = self.link.as_ref() {
            if let Ok(mut client) = link.control.lock() {
                let id = client.next_id();
                let _ = client.request(Request::Resize {
                    id,
                    session_id: link.session_id.clone(),
                    cols,
                    rows,
                    pixel_width: cols.saturating_mul(cell_width),
                    pixel_height: rows.saturating_mul(cell_height),
                });
            }
        }
    }

    /// Resize the in-process ConPTY on Windows.
    #[cfg(not(unix))]
    pub(super) fn resize_daemon(&self, rows: u16, cols: u16, cell_width: u16, cell_height: u16) {
        if let Some(remote) = self.remote.as_ref() {
            let _ = remote.backend.pty_resize(&remote.pane_id, cols, rows);
            return;
        }
        if let Some(link) = self.local.as_ref() {
            let _ = link.session.resize(
                cols,
                rows,
                cols.saturating_mul(cell_width),
                rows.saturating_mul(cell_height),
            );
        }
    }
}

#[cfg(unix)]
fn read_events(
    mut client: Client,
    session_id: String,
    state: Arc<Mutex<Emulator>>,
    alive: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
) {
    while !stop.load(Ordering::Relaxed) {
        match client.next_message() {
            Ok(ServerMessage::Output { bytes_b64, .. }) => {
                if let Ok(bytes) = decode_bytes(&bytes_b64) {
                    if let Ok(mut screen) = state.lock() {
                        screen.feed(&bytes);
                    }
                }
            }
            Ok(ServerMessage::Session { alive: now, .. }) => {
                alive.store(now, Ordering::SeqCst);
            }
            Ok(ServerMessage::Exit { .. }) => {
                alive.store(false, Ordering::SeqCst);
                break;
            }
            Ok(_) => {}
            Err(ProtocolError::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::Interrupted
                ) => {}
            Err(_) => break,
        }
    }
}

#[cfg(not(unix))]
fn read_local_events(
    subscription: LocalSubscription,
    state: Arc<Mutex<Emulator>>,
    alive: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
) {
    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        match subscription.next_timeout(goble_pty::local::SUBSCRIPTION_POLL) {
            LocalRecv::Event(goble_pty::LocalEvent::Output { bytes, .. }) => {
                if let Ok(mut screen) = state.lock() {
                    screen.feed(&bytes);
                }
            }
            LocalRecv::Event(goble_pty::LocalEvent::Exit { .. }) => {
                alive.store(false, Ordering::SeqCst);
                break;
            }
            LocalRecv::Timeout => {}
            LocalRecv::Closed => {
                alive.store(false, Ordering::SeqCst);
                break;
            }
        }
    }
}

#[cfg(unix)]
fn cleanup_failed_spawn(
    control: &mut Client,
    integration_dir: Option<PathBuf>,
    created: Option<&str>,
) {
    remove_integration_dir(integration_dir);
    if let Some(session_id) = created {
        let _ = control.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = control.set_write_timeout(Some(Duration::from_secs(2)));
        let id = control.next_id();
        let _ = control.request(Request::Kill {
            id,
            session_id: session_id.to_string(),
        });
    }
}

fn remove_integration_dir(dir: Option<PathBuf>) {
    if let Some(dir) = dir {
        let _ = std::fs::remove_dir_all(dir);
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        // Detach rather than kill: the daemon owns the shell, so it survives a
        // closed pane's session being dropped and an app restart can reattach.
        #[cfg(unix)]
        if let Some(link) = self.link.take() {
            link.stop.store(true, Ordering::SeqCst);
            if let Ok(mut client) = link.control.lock() {
                let id = client.next_id();
                let _ = client.send(&Request::Detach {
                    id,
                    session_id: link.session_id,
                });
            }
        }
        // On Windows the in-process session stays alive in the local table
        // when its pane is dropped: dropping only detaches, and the reader
        // thread exits after its next poll and releases the subscription.
        #[cfg(not(unix))]
        if let Some(link) = self.local.take() {
            link.stop.store(true, Ordering::SeqCst);
        }
        // Remote: dropping the pane detaches only (the worker keeps the durable
        // session); explicit `kill` sends ClosePty.
        let _ = self.remote.take();
        remove_integration_dir(self.integration_dir.take());
    }
}
