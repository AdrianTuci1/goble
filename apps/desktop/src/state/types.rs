use std::sync::{Arc, Mutex};

use super::*;

/// The outcome of a review pane's git job, written by its worker thread and
/// read by the next frame.
pub type DiffGitResult = Arc<Mutex<Option<Result<String, String>>>>;

/// The interface layout chosen in Settings → General → Interface layout.
///
/// Software Engineering is the product default and draws every run of tool
/// calls as a "Worked for …" chain. Knowledge Work draws the same run as one
/// short natural-language summary; the summary is computed and kept on the
/// message in both modes, so switching only changes what is drawn.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum InterfaceLayout {
    /// Research/writing mode: a summary instead of individual tool rows.
    KnowledgeWork,
    /// The full developer interface, and the default.
    #[default]
    SoftwareEngineering,
}

impl InterfaceLayout {
    /// The value stored under `[app] interface_layout`.
    pub fn config_value(self) -> &'static str {
        match self {
            Self::KnowledgeWork => "knowledge",
            Self::SoftwareEngineering => "software",
        }
    }

    /// Read the stored value. An absent or unknown value is the default;
    /// `knowledge` (and the longer `knowledge-work` spelling) selects the
    /// simplified mode.
    pub fn from_config(value: Option<&str>) -> Self {
        match value.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
            Some("knowledge") | Some("knowledge-work") | Some("knowledge_work") => {
                Self::KnowledgeWork
            }
            _ => Self::SoftwareEngineering,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::KnowledgeWork => "Knowledge Work",
            Self::SoftwareEngineering => "Software Engineering",
        }
    }

    pub fn is_knowledge_work(self) -> bool {
        self == Self::KnowledgeWork
    }
}

/// Per-pane conversation identity + composer draft + working directory.
///
/// Each chat leaf pane owns a distinct conversation in the store plus its own
/// composer draft and cwd, so two panes never share a transcript. This is the
/// subset persisted across an app restart (`draft` + `path` + `conversation_id`
/// survive; the transcript is re-read from the store keyed by conversation id).
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct PaneSession {
    /// The store conversation id this pane is bound to. Empty means the pane
    /// lazily uses the currently selected conversation (`selected_id`).
    pub conversation_id: String,
    /// This pane's composer draft, independent of other panes.
    pub draft: String,
    /// This pane's working directory (shown as the composer's path label).
    pub path: String,
    /// The daemon session the pane's shell was last attached to, so the app
    /// can reattach to the same shell after a restart. Empty for a pane that
    /// has never had a shell; a session the daemon no longer holds is replaced
    /// by a fresh one, never reused by id.
    #[serde(default)]
    pub daemon_session_id: String,
}

/// The SSH binding a pane has, persisted with the layout.
///
/// A pane opened from the saved-host picker remembers the entry's `name`; a
/// pane the user moved with a typed `ssh …` line remembers only the resolved
/// session. When the session ends (`exit`), a named host keeps its name here as
/// the reconnect offer, while an anonymous one leaves nothing behind.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SshPaneBinding {
    /// The `~/.goble/hosts.toml` entry this pane was opened from, when it was.
    #[serde(default)]
    pub host_name: Option<String>,
    /// The session the pane's shell is on, as the chip and command routing read
    /// it. `None` once the session ended.
    #[serde(default)]
    pub session: Option<goble_core::ssh_command::SshSession>,
    /// The saved host to offer reconnecting to after its session ended.
    #[serde(default)]
    pub reconnect: Option<String>,
}

/// How a viewer pane's session stands with the worker its conversation runs
/// on.
///
/// A viewer pane ([`crate::ui::PaneKind::Worker`]) has no local shell, so these
/// are the whole of what a connection can become: the pane reports the state it
/// is in and never degrades into a terminal. The transition rule lives in
/// [`crate::state::UiState::worker_status_serving`] and its siblings — the
/// app sets these from what the worker itself reported, never by guessing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaneAttach {
    /// The pane's conversation is routed to a worker and its session is being
    /// opened; nothing has come back from the worker yet.
    Connecting,
    /// The worker's channel is live: the session's transcript is what the
    /// worker streams.
    Attached,
    /// The connection dropped. The run outlives the client — the worker drives
    /// its own daemon — so the pane keeps the conversation and reports the
    /// drop; re-attaching is what brings the stream back, never a shell.
    Detached { reason: String },
    /// The connection could not be established at all: no worker is paired for
    /// the routing, or the connect was refused. Never retried silently.
    Failed { message: String },
}

impl PaneAttach {
    /// The line the pane draws for this state, naming the worker it is about.
    ///
    /// The words live here, beside the state they describe, so the pane's
    /// surface and the tests that read it cannot come to say different things.
    pub fn words(&self, worker_id: &str) -> String {
        let worker = if worker_id.trim().is_empty() {
            "no paired worker".to_string()
        } else {
            worker_id.to_string()
        };
        match self {
            PaneAttach::Connecting => format!("connecting to {worker}…"),
            PaneAttach::Attached => format!("{worker} · connected"),
            PaneAttach::Detached { reason } => format!("{worker} · disconnected: {reason}"),
            PaneAttach::Failed { message } => format!("{worker} · not connected: {message}"),
        }
    }

    /// Whether the worker's stream is up for this pane.
    pub fn is_attached(&self) -> bool {
        matches!(self, PaneAttach::Attached)
    }
}

/// A viewer pane's session: the worker its conversation runs on, how that
/// connection stands, and the session the pane rejoined on it. Keyed by pane id
/// in [`crate::state::UiState::pane_workers`], which holds an entry for a viewer
/// pane and for no other kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerSession {
    /// The paired worker the conversation's turns run on. Empty while none has
    /// been resolved — no worker is paired yet, so the pane's state is
    /// [`PaneAttach::Failed`] and says so.
    pub worker_id: String,
    pub attach: PaneAttach,
    /// What the conversation's session on that worker is, as the last
    /// (re-)attach found it. `None` while no attach has run yet.
    pub session: Option<WorkerPaneSession>,
}

/// What a viewer pane's conversation has on the worker, as the pane's last
/// (re-)attach found it.
///
/// The run lives on the worker, so a pane that opens — or comes back after a
/// drop — rejoins the session and replays the turns it missed
/// ([`crate::state::UiState::attach_worker_session`]). A conversation with no
/// session says so: the pane neither starts one nor draws an empty transcript as
/// if the conversation were new.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkerPaneSession {
    /// The pane rejoined the session: the session's own id, and how many of its
    /// turns the pane has replayed. A re-attach hands back the same id, which is
    /// what makes a drop-and-return a rejoin and not a new session.
    Attached { session_id: String, turns: usize },
    /// The conversation has no session to rejoin. The pane says so instead of
    /// starting one.
    NoSession,
}

impl WorkerPaneSession {
    /// The line the pane adds to its connection report. The words live here,
    /// beside the state they describe, as [`PaneAttach`]'s do.
    pub fn words(&self) -> String {
        match self {
            Self::Attached { session_id, turns } => format!(
                "session {session_id} · {turns} {} replayed",
                if *turns == 1 { "turn" } else { "turns" }
            ),
            Self::NoSession => "no session to rejoin".to_string(),
        }
    }
}

/// One worker agent execution the app has seen start and not yet seen finish,
/// built from the `agent:*` events the desktop service emits.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveExecution {
    /// The execution/trace id the service keys the run by.
    pub trace_id: String,
    /// The agent that owns the run, when the service names one.
    pub agent_id: String,
    /// The worker the run executes on.
    pub worker_id: String,
    /// The service's status for the run; `running` while it is in flight,
    /// since a finished run leaves the live set.
    pub status: String,
    /// The run's own start time (RFC3339), carried by `agent:started` from the
    /// service's ledger record. Never a time the app guessed from arrival.
    pub started_at: String,
    /// The agent's own runtime state (checklist / notes / self-feedback), last
    /// reported by `agent:state_update`.
    pub runtime_state: Option<serde_json::Value>,
    /// A short label for the most recent activity the agent reported
    /// (`agent:log` / `agent:tool_result`), so neither event is dropped.
    pub last_activity: Option<String>,
}

/// The one answer to "what work is in flight right now", read by the chrome.
///
/// Everything here is observed, not inferred: `turn_started_at` is `Some` only
/// when the app itself watched the turn start (it issued the turn); the wire
/// carries no turn-start event, so a turn whose start was not seen reports
/// `None` rather than a made-up time.
#[derive(Clone, Debug, Default)]
pub struct LiveWork {
    /// Worker agent executions currently running.
    pub executions: Vec<LiveExecution>,
    /// The active pane's tool calls that have started and not yet finished. The
    /// harness's hidden lookups are left out, as is a spawn call whose child is
    /// counted in [`Self::running_sub_agents`]: that child is the work, and
    /// counting both would make one spawn read as two items.
    pub tool_calls: Vec<ToolCall>,
    /// The active pane's sub-agent children still running, the same set the
    /// pane header's chip counts.
    pub running_sub_agents: usize,
    /// Whether the active pane's turn is running.
    pub turn_busy: bool,
    /// The proposal id the active pane is waiting on for approval, if any.
    pub pending_approval: Option<String>,
    /// The question the active pane is waiting on, if any.
    pub pending_question: Option<String>,
    /// When the active pane's current turn started, when the app observed it.
    pub turn_started_at: Option<std::time::Instant>,
}

impl LiveWork {
    /// Items in flight beside the active pane's turn: its tool calls, its
    /// running sub-agent children and every running execution — the same items
    /// the pane header's chip lists, plus the app-wide executions. This is the
    /// number the topbar's live cue shows, and zero is its inert state.
    pub fn work_count(&self) -> usize {
        self.tool_calls.len() + self.running_sub_agents + self.executions.len()
    }

    /// The topbar spinner's phase, from the age of the observed turn start. A
    /// start that was not observed leaves the spinner on its first frame rather
    /// than inventing a time.
    pub fn spinner_phase(&self) -> f32 {
        // The same period `goble_ui`'s `TurnStatusFooter` uses, so the two
        // spinners advance together.
        const PERIOD_MS: u128 = 480;
        self.turn_started_at
            .map(|started| (started.elapsed().as_millis() % PERIOD_MS) as f32 / PERIOD_MS as f32)
            .unwrap_or(0.0)
    }
}

/// One piece of background work a single pane can be charged with, as the pane
/// header's work chip counts and lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaneWorkItem {
    pub kind: PaneWorkKind,
    /// The one line the chip's tooltip shows for the item.
    pub description: String,
}

/// One background task the terminal rail and the Background Task Output tab
/// list: a tool call the pane started, whether it is still running or has
/// finished. The record keeps the call's own output so the output tab can show
/// what a finished run produced instead of only naming it.
///
/// Running rows are derived from the pane's in-flight calls on every frame;
/// finished rows are kept here after the call leaves that map, because the
/// live map deliberately holds only work that has not ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackgroundTaskRecord {
    /// The tool call id, which is the stable row key and the task output
    /// selection.
    pub id: String,
    /// The one-line name the row draws, phrased by the call's tool family.
    pub description: String,
    /// The exact command the task executed, when the tool call carries one
    /// (`run_command`/`Shell` arguments). Empty for a task with no command
    /// line, such as a timer or a lookup; the detail view then falls back to
    /// the row's description so the header still names the work.
    pub command: String,
    /// The call's lifecycle: `Running` for live work, `Finished`/`Error` once
    /// it has ended.
    pub status: ToolCallStatus,
    /// The call's own output/result text. Empty while a call has produced
    /// nothing yet.
    pub output: String,
    /// How long the call has run so far, or how long it took once finished.
    /// `None` when the app never observed the start.
    pub elapsed: Option<Duration>,
}

impl BackgroundTaskRecord {
    /// Whether the task is still running.
    pub fn is_running(&self) -> bool {
        self.status == ToolCallStatus::Running
    }

    /// The one-line name every card and topbar tab gives the task: the exact
    /// command when the call carried one, else the row's description, else
    /// the generic fallback. Status and time are deliberately not part of it.
    pub fn title(&self) -> &str {
        if !self.command.trim().is_empty() {
            return self.command.trim();
        }
        if !self.description.trim().is_empty() {
            return self.description.trim();
        }
        "Background task"
    }

    /// The status word the row states beside the name. A non-zero exit is
    /// still a completed run, not a failed state.
    pub fn status_label(&self) -> &'static str {
        match self.status {
            ToolCallStatus::Running => "Running",
            ToolCallStatus::Finished | ToolCallStatus::Error => "Completed",
            ToolCallStatus::Pending => "Pending",
        }
    }
}

/// One question the user asked in the side-panel Agent conversation.
///
/// The Side Question tab is a real conversation of its own ([`SIDE_AGENT_PANE_ID`]),
/// so its questions are the user rows of that conversation's transcript. The
/// Overview lists them as the live "Side Questions" section instead of a
/// placeholder; the newest one is the question the tab currently has open.
///
/// [`SIDE_AGENT_PANE_ID`]: crate::state::SIDE_AGENT_PANE_ID
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SideQuestion {
    /// The first line of the question, which is what the Overview row draws.
    pub title: String,
    /// Whether this is the question the Side Question tab has open: the newest
    /// one, marked "Open" in the Overview list.
    pub active: bool,
    /// The main-conversation turn this side question started from. Stored with
    /// the side question so its bubbles can lead with that origin and Show can
    /// return to it, even after the main conversation has moved on.
    pub origin: Option<SideQuestionOrigin>,
}

/// The main-conversation turn a Side Question started from.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SideQuestionOrigin {
    /// The main conversation's id.
    pub conversation_id: String,
    /// The store message id of the turn's user row.
    pub message_id: String,
    /// That row's text, already truncated for the bubble header.
    pub text: String,
}

/// A Side Question queued into the MAIN composer: the blue chip above the
/// input. It is keyed by the conversation it was inserted into and is never a
/// draft, so switching conversations cannot carry it along.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SideInsert {
    /// The conversation the chip belongs to (the main one).
    pub conversation_id: String,
    /// The short side-question title drawn in the blue accent.
    pub title: String,
    /// The muted continuation/truncation under the title.
    pub detail: String,
    /// The text the next main send prepends (the side question's words).
    pub prompt: String,
}

/// One Markdown document an agent produced for a conversation.
///
/// An artifact is a real `.md` file on disk, tied to the conversation whose
/// workspace or tool calls named it. The app keeps no synthetic rows: a path
/// that no longer exists is absent, and every field below is read from the
/// file's own heading and metadata (or the tool call that wrote it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Artifact {
    /// The absolute path of the file on disk.
    pub path: String,
    /// The path as the row draws it: relative to the conversation's workspace
    /// when it lives there, otherwise the usual collapsed home path.
    pub display_path: String,
    /// The canonical project/workspace root this artifact belongs to.
    pub workspace: String,
    /// The conversation this document belongs to.
    pub conversation_id: String,
    /// The first Markdown heading, or the file name when the document has none.
    pub title: String,
    /// The document's opening prose with Markdown syntax removed, at most the
    /// first three body lines. Empty when the document has no body text.
    pub preview: String,
    /// The file's creation time (RFC3339), or its modification time when the
    /// filesystem does not record a separate creation time.
    pub created_at: String,
    /// The file's modification time (RFC3339).
    pub updated_at: String,
    /// How the app found it: an agent's write tool call or a Markdown file
    /// created/updated in the conversation's workspace.
    pub source: ArtifactSource,
    /// The store row whose write call produced the document, when one is known.
    /// The end-of-turn chat card attaches to that writing turn.
    pub message_id: Option<String>,
}

/// How an [`Artifact`] was discovered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArtifactSource {
    /// A tool call that wrote or edited the document.
    AgentWrite,
    /// A Markdown file in the conversation's workspace whose mtime falls in
    /// the conversation's lifetime.
    Workspace,
}

impl ArtifactSource {
    /// The short word the row can show beside the path.
    pub fn label(self) -> &'static str {
        match self {
            Self::AgentWrite => "agent",
            Self::Workspace => "workspace",
        }
    }
}

/// One workspace file the "Open File" spotlight lists: a real file on disk,
/// newest modification first, read by [`crate::state::UiState::open_file_spotlight`].
///
/// Nothing here is invented: a path that no longer exists is dropped when the
/// spotlight opens, and the time is the file's own modification time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentFile {
    /// The absolute path of the file on disk.
    pub path: String,
    /// The path as the row draws it: relative to the workspace when it lives
    /// there, otherwise the usual collapsed home path.
    pub display_path: String,
    /// The file's own name, for the row's bold first column.
    pub name: String,
    /// The file's modification time (RFC3339), the list's sort key.
    pub modified_at: String,
}

/// What a [`PaneWorkItem`] is, spelled in the chip's tooltip. Durable scheduled
/// tasks and workflows have no kind here because nothing attributes them to a
/// pane: they are registered app-wide, so they stay on the app-level cue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneWorkKind {
    /// A tool call this pane's turn started and has not seen finish.
    Task,
    /// A sub-agent child this pane spawned that is still running.
    SubAgent,
}

impl PaneWorkKind {
    /// The kind's word in the chip's tooltip, one per item.
    pub fn label(self) -> &'static str {
        match self {
            Self::Task => "task",
            Self::SubAgent => "sub-agent",
        }
    }
}

/// One pane's transcript shared cheaply across the runtime and every per-frame
/// snapshot. Cloning hands out another `Rc` pointer; a mutation copies the
/// `Vec` only if a snapshot still holds it (copy-on-write), so a frame that
/// only reads the transcript performs no per-frame transcript clone.
#[derive(Clone, Debug, Default)]
pub struct SharedTranscript(Rc<Vec<ChatMessage>>);

impl SharedTranscript {
    pub fn new(messages: Vec<ChatMessage>) -> Self {
        Self(Rc::new(messages))
    }

    /// The shared handle the per-frame snapshots carry.
    pub fn shared(&self) -> Rc<Vec<ChatMessage>> {
        Rc::clone(&self.0)
    }

    /// Whether two transcript handles point at the same allocation. Used by
    /// the snapshot tests to lock the zero-clone contract.
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    /// Whether this transcript shares its allocation with `shared`.
    pub fn same_shared(&self, shared: &Rc<Vec<ChatMessage>>) -> bool {
        Rc::ptr_eq(&self.0, shared)
    }
}

impl From<Vec<ChatMessage>> for SharedTranscript {
    fn from(messages: Vec<ChatMessage>) -> Self {
        Self::new(messages)
    }
}

impl std::ops::Deref for SharedTranscript {
    type Target = Vec<ChatMessage>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for SharedTranscript {
    fn deref_mut(&mut self) -> &mut Self::Target {
        Rc::make_mut(&mut self.0)
    }
}

/// Runtime per-pane state not persisted across restarts: the transcript, the
/// suspended ask, the queued prompt and the busy flag. Re-read from the store
/// (keyed by [`PaneSession::conversation_id`]) on every refresh.
#[derive(Clone, Debug, Default)]
pub struct PaneRuntime {
    pub messages: SharedTranscript,
    /// The raw store rows behind `messages`: exactly the pages this pane has
    /// loaded, oldest first. Paging prepends here, and a refresh merges the
    /// newest page into it instead of replacing the reader's loaded window.
    pub loaded_rows: Vec<goble_desktop_service::ChatMessage>,
    /// The conversation `loaded_rows` belongs to. A pane rebound to another
    /// conversation starts from that conversation's latest page.
    pub loaded_for: String,
    /// A viewer pane's transcript as the session itself recorded it: the rows
    /// the pane replayed when it (re-)attached, in session order. Kept so the
    /// pane's transcript can be re-resolved from the session's own recording
    /// instead of this machine's rows about a conversation that runs elsewhere
    /// (see [`crate::state::UiState::attach_worker_session`]).
    pub session_rows: Vec<goble_desktop_service::ChatMessage>,
    /// Parsed-message cache, so a refresh re-parses only the rows whose content
    /// changed instead of every message on every event.
    pub parse_cache: MessageParseCache,
    pub pending_ask: Option<AskUserUi>,
    /// The command the harness suspended on for approval, fed by
    /// `chat:command_proposed`. While set the composer shows the proposal card.
    pub pending_command: Option<CommandProposalUi>,
    /// The app-owned selected candidate index for `pending_command`, so the
    /// composer's selection survives the per-frame rebuild.
    pub command_selection: Option<Rc<RefCell<usize>>>,
    /// The approval card's command viewport. App-owned for the same reason:
    /// the card is rebuilt every frame, and a long command or candidate list
    /// keeps the position the user scrolled it to.
    pub command_scroll: Rc<RefCell<goble_ui::ScrollState>>,
    /// The approval card's editable command: its text, the caret and the
    /// viewport the field scrolls in. Seeded from the first candidate when the
    /// proposal arrives, then owned by the user's edits until the decision.
    pub command_draft: Rc<RefCell<String>>,
    pub command_caret: Rc<RefCell<usize>>,
    pub command_editor_scroll: Rc<RefCell<goble_ui::ScrollState>>,
    /// Whether the command block is open for editing.
    pub command_editing: Rc<RefCell<bool>>,
    /// The follow-up text a No variant carries, and where it is edited.
    pub command_follow_up: Rc<RefCell<String>>,
    pub command_follow_up_caret: Rc<RefCell<usize>>,
    pub command_follow_up_scroll: Rc<RefCell<goble_ui::ScrollState>>,
    pub command_follow_up_focused: Rc<RefCell<bool>>,
    /// The prompts the pane's composer queued while its turn ran, in the order
    /// the user sent them. The head is the next prompt the finished turn sends.
    pub queued_prompts: Vec<String>,
    pub busy: bool,
    /// What this pane's agent is doing, derived from the real turn/approval/ask
    /// events (and, for a TUI agent, the terminal's own mode and running
    /// command). [`PaneAgentState::Unknown`] until an event reports otherwise.
    pub agent_state: PaneAgentState,
    /// When this pane's current turn started, when the app observed it (it
    /// issued the turn). `None` means the start was not observed — the chrome
    /// must not invent an elapsed time for it.
    pub turn_started_at: Option<std::time::Instant>,
    /// Live tool calls still running for this pane, keyed by call id. Fed by the
    /// `chat:tool` event and overlaid on the transcript immediately, so a
    /// running call is visible before the turn ends. A finish/error clears the
    /// entry and the re-read from the store carries the terminal state.
    pub in_flight_tools: HashMap<String, ToolCall>,
    /// When each in-flight call above was first seen running, keyed by call id.
    /// The work dock's task rows read their elapsed time from this; a call the
    /// app did not observe starting has no entry and states no elapsed time.
    pub in_flight_since: HashMap<String, std::time::Instant>,
    /// Background tasks that have finished, newest first, with their output
    /// and measured duration. A task is moved here when its `chat:tool` event
    /// stops running, so the terminal rail can still list a completed run and
    /// its output after the live in-flight map has dropped it.
    pub task_history: Vec<BackgroundTaskRecord>,
    /// When this pane's work dock first drew live work. The dock's spinner
    /// advances from it, so a child that outlives the turn still turns.
    pub work_started_at: Option<std::time::Instant>,
    /// The model's reasoning (thinking) steps this pane has seen, fed by the
    /// live `chat:reasoning` events. One list for every conversation the pane
    /// owns — its own turn and the children it spawned — and a conversation's
    /// rows replace its own when its next reasoning turn starts (step 0).
    pub reasoning: Vec<ReasoningRow>,
    /// The sub-agent children this pane spawned, fed by the live
    /// `chat:subagent_*` events and keyed by the child's own conversation id.
    /// The parent transcript's rows read their status, activity and elapsed time
    /// from here, never from the call's arguments.
    pub sub_agents: HashMap<String, SubAgentRecord>,
    /// The message the last turn failed on (`chat:error`), kept so the
    /// transcript can show it in the conversation that failed. Cleared when the
    /// next turn starts or a turn succeeds.
    pub turn_error: Option<String>,
}

/// One live sub-agent child, held by the pane that spawned it: the row the
/// parent's transcript draws, plus the id of the parent tool call that spawned
/// it (the key the transcript looks the record up by).
#[derive(Clone, Debug, PartialEq)]
pub struct SubAgentRecord {
    pub parent_call_id: String,
    pub row: SubAgentRow,
}

/// One pane's sub-agent child view (S6): the child's own conversation, shown in
/// the pane it was entered from. The rows are read from the store under the
/// child's chat id — the conversation S2 gave the child — and parsed through the
/// same [`MessageParseCache`] a pane's transcript uses, so the child's messages
/// reach the one message renderer, not a bespoke one.
///
/// The view borrows the agent-view mechanism (A7): entering pushed the child's
/// card into the pane's block list and pointed the pane's filter at the child's
/// conversation. `returned_to` is what the pane showed before — the shell, or
/// the parent's own agent view when the row was clicked from inside it — and
/// Esc restores it, which is how the conversation the user came from is always
/// reachable again.
#[derive(Clone, Debug)]
pub struct SubAgentChildView {
    /// The child's conversation id, which is also the store key for its rows.
    pub child_id: String,
    /// The live record's row, so the view's title can carry the child's type,
    /// description, status and elapsed time. `None` when the record is gone (the
    /// view stays open on a child that has since left the pane's live set).
    pub row: Option<SubAgentRow>,
    /// The child's transcript, in store order.
    pub messages: SharedTranscript,
    /// What the pane was showing before the child was entered.
    pub(crate) returned_to: BlockView,
    /// The child rows' parse cache, so a refresh re-parses only what changed.
    pub(crate) parse_cache: MessageParseCache,
    /// The message typed into the child view, and its caret. A child that has
    /// ended can be woken with a follow-up in its own conversation, the way
    /// grok-build's subagent takeover accepts a prompt in the child's input.
    pub draft: Rc<RefCell<String>>,
    pub caret: Rc<RefCell<usize>>,
    /// Where the child input's shift-selection began, `None` when nothing is
    /// selected.
    pub selection_anchor: Rc<RefCell<Option<usize>>>,
}

impl SubAgentChildView {
    /// Re-read the child's rows from the store and take the live record's row,
    /// which is what keeps the view's title current while the child runs.
    pub(crate) fn refresh(&mut self, row: Option<SubAgentRow>, desktop: &DesktopState) {
        self.row = row;
        match desktop.list_chat_messages(&self.child_id) {
            Ok(rows) => {
                let mut messages = self.parse_cache.resolve(&rows);
                // The child's prompt is the first user row its parent wrote
                // into its conversation (the run records it before the first
                // model call). It is the hand-off, so the child view draws it
                // as the parent-message card rather than as one more user
                // bubble the child might appear to have typed.
                if let Some(first) = messages
                    .iter_mut()
                    .find(|message| message.role == ChatRole::User)
                {
                    first.parent_message = true;
                }
                self.messages = messages.into();
            }
            Err(e) => log::warn!("list_chat_messages({}): {e}", self.child_id),
        }
    }
}

/// The workflow-runs view a pane shows: the ledger's runs in the pane, with one
/// run's detail open or the list itself. It is the pane's own surface, entered
/// from the work dock's workflow row ([`UiState::open_workflow_view`]) or the
/// workflow toggle, and left with Esc ([`UiState::close_workflow_view`]).
///
/// The rows are read live from the run ledger each frame, so a run that settles
/// while its detail is open reports its final state without reopening the view.
#[derive(Clone, Debug, Default)]
pub struct WorkflowView {
    /// The id of the run whose detail is open; `None` lists the runs.
    pub selected: Option<String>,
}

/// One reasoning (thinking) step carried by the live `chat:reasoning` events,
/// accumulated as the step's deltas stream in.
#[derive(Clone, Debug, PartialEq)]
pub struct ReasoningRow {
    /// The store conversation the step belongs to (used to key its expand state
    /// and to scope the row to its pane).
    pub chat_id: String,
    pub step: usize,
    pub mode: String,
    pub text: String,
    pub done: bool,
}

impl PaneRuntime {
    /// Start the work dock's clock if it is not already running, so the dock's
    /// spinner advances from the pane's first live work.
    pub(crate) fn start_dock_clock(&mut self) {
        self.work_started_at
            .get_or_insert_with(std::time::Instant::now);
    }

    /// The work dock's spinner phase: the same period and frame order as the
    /// turn footer, advanced from the pane's first live work rather than from
    /// the turn, so a background child keeps turning after the turn ends.
    pub fn work_dock_phase(&self) -> f32 {
        const PERIOD_MS: u128 = 480;
        self.work_started_at
            .or(self.turn_started_at)
            .map(|started| (started.elapsed().as_millis() % PERIOD_MS) as f32 / PERIOD_MS as f32)
            .unwrap_or(0.0)
    }

    /// Drop the suspended command and the edit state that belonged to it.
    /// Called wherever a proposal is settled or abandoned, so the next one
    /// opens on its own candidate instead of the previous draft.
    pub(crate) fn reset_command_edit(&mut self) {
        self.pending_command = None;
        self.command_selection = None;
        *self.command_draft.borrow_mut() = String::new();
        *self.command_caret.borrow_mut() = 0;
        *self.command_editor_scroll.borrow_mut() = goble_ui::ScrollState::default();
        *self.command_editing.borrow_mut() = false;
        *self.command_follow_up.borrow_mut() = String::new();
        *self.command_follow_up_caret.borrow_mut() = 0;
        *self.command_follow_up_scroll.borrow_mut() = goble_ui::ScrollState::default();
        *self.command_follow_up_focused.borrow_mut() = false;
    }

    /// Fold one live reasoning transition into the pane's accumulated steps.
    ///
    /// A `started` at step 0 begins a new reasoning turn for its conversation,
    /// so that conversation's previous rows are dropped and another's are left
    /// alone; a `delta` appends to the conversation's open step; a `done`
    /// finalises the step with the authoritative full text.
    pub(crate) fn apply_reasoning(&mut self, event: &goble_desktop_service::ReasoningEvent) {
        use goble_desktop_service::ReasoningPhase;
        match event.phase {
            ReasoningPhase::Started => {
                let step = event.step.unwrap_or(0);
                if step == 0 {
                    self.reasoning.retain(|row| row.chat_id != event.chat_id);
                }
                if let Some(row) = self
                    .reasoning
                    .iter_mut()
                    .find(|r| r.chat_id == event.chat_id && r.step == step)
                {
                    row.mode = event.mode.clone();
                    row.done = false;
                } else {
                    self.reasoning.push(ReasoningRow {
                        chat_id: event.chat_id.clone(),
                        step,
                        mode: event.mode.clone(),
                        text: String::new(),
                        done: false,
                    });
                }
            }
            ReasoningPhase::Delta => match self
                .reasoning
                .iter_mut()
                .rev()
                .find(|row| row.chat_id == event.chat_id)
            {
                Some(row) => row.text.push_str(&event.delta),
                None => self.reasoning.push(ReasoningRow {
                    chat_id: event.chat_id.clone(),
                    step: 0,
                    mode: String::new(),
                    text: event.delta.clone(),
                    done: false,
                }),
            },
            ReasoningPhase::Done => {
                let step = event.step.unwrap_or(0);
                if let Some(row) = self
                    .reasoning
                    .iter_mut()
                    .find(|r| r.chat_id == event.chat_id && r.step == step)
                {
                    row.mode = event.mode.clone();
                    if let Some(content) = &event.content {
                        row.text = content.clone();
                    }
                    row.done = true;
                }
            }
        }
    }

    /// Open the row for a child S4 just spawned. The map is keyed by the child's
    /// own conversation id, because that is the only id the progress and finish
    /// events carry.
    pub(crate) fn apply_subagent_spawned(
        &mut self,
        event: &goble_desktop_service::SubAgentSpawnedEvent,
    ) {
        self.sub_agents.insert(
            event.subagent_id.clone(),
            SubAgentRecord {
                parent_call_id: event.parent_call_id.clone(),
                row: SubAgentRow {
                    child_id: event.subagent_id.clone(),
                    subagent_type: event.subagent_type.clone(),
                    description: event.description.clone(),
                    status: SubAgentRowStatus::Running,
                    activity: String::new(),
                    elapsed: Duration::ZERO,
                    turns: 0,
                    tool_calls: 0,
                    tokens: 0,
                    outcome: None,
                    background: event.run_in_background,
                },
            },
        );
    }

    /// Fold one live progress transition into the child's record. A record that
    /// never spawned (an app that joined mid-turn) is opened from the event, so
    /// the row still reads its status rather than falling back to the arguments.
    pub(crate) fn apply_subagent_progress(
        &mut self,
        event: &goble_desktop_service::SubAgentProgressEvent,
    ) {
        let entry = self
            .sub_agents
            .entry(event.subagent_id.clone())
            .or_insert_with(|| SubAgentRecord {
                parent_call_id: event.subagent_id.clone(),
                row: SubAgentRow {
                    child_id: event.subagent_id.clone(),
                    subagent_type: String::new(),
                    description: String::new(),
                    status: SubAgentRowStatus::Running,
                    activity: String::new(),
                    elapsed: Duration::ZERO,
                    turns: 0,
                    tool_calls: 0,
                    tokens: 0,
                    outcome: None,
                    background: false,
                },
            });
        entry.row.status = SubAgentRowStatus::from_wire(&event.status);
        if !event.activity.is_empty() {
            entry.row.activity = event.activity.clone();
        }
        entry.row.turns = event.turns;
        entry.row.tool_calls = event.tool_calls;
        entry.row.tokens = event.tokens;
        entry.row.elapsed = Duration::from_millis(event.duration_ms);
    }

    /// Fold a child's terminal status into its record: the outcome it ended with
    /// and the duration it took, replacing the live elapsed clock.
    pub(crate) fn apply_subagent_finished(
        &mut self,
        event: &goble_desktop_service::SubAgentFinishedEvent,
    ) {
        let Some(entry) = self.sub_agents.get_mut(&event.subagent_id) else {
            return;
        };
        entry.row.status = SubAgentRowStatus::from_wire(&event.status);
        entry.row.outcome = event
            .output
            .clone()
            .or_else(|| event.error.clone())
            .filter(|text| !text.is_empty());
        entry.row.activity = String::new();
        entry.row.turns = event.turns;
        entry.row.tool_calls = event.tool_calls;
        entry.row.tokens = event.tokens;
        entry.row.elapsed = Duration::from_millis(event.duration_ms);
    }
}

/// Fold one provider-reported model call into a conversation's running token
/// total. Accounting only: no part of this is a price, and a call the provider
/// reported no cache accounting for leaves the cached figure absent rather than
/// folding in a zero.
pub(crate) fn fold_token_usage(
    total: &mut goble_ui::TokenUsage,
    event: &goble_desktop_service::TokenUsageEvent,
) {
    total.input = total.input.saturating_add(event.input);
    total.output = total.output.saturating_add(event.output);
    if let Some(cached) = event.cached {
        total.cached = Some(total.cached.unwrap_or(0).saturating_add(cached));
    }
}

/// One `chat:usage` event as the app receives it: which conversation spent the
/// tokens, and what the model call reported.
#[derive(Clone, Debug, serde::Deserialize)]
pub struct TokenUsagePayload {
    pub chat_id: String,
    pub usage: goble_desktop_service::TokenUsageEvent,
}

/// One `chat:context` event as the app receives it: which conversation's
/// latest model call reported this context occupancy and request composition.
#[derive(Clone, Debug, serde::Deserialize)]
pub struct ContextUsagePayload {
    pub chat_id: String,
    pub context: goble_desktop_service::ContextUsageEvent,
}

/// The rich-input controls of one pane.
///
/// The workspace is only a container: everything the composer shows for one
/// pty/agent session (auto-approve, model, git branch, harness mode and the
/// dropdown open flags) lives here, keyed by pane id, so two pty/agent windows
/// in the same workspace keep independent controls instead of sharing the
/// window-global ones.
#[derive(Clone, Debug)]
pub struct PaneControls {
    /// Whether this pane auto-approves `ask_user` questions.
    pub auto_approve: bool,
    /// How this pane treats a command the harness proposes: run it at once,
    /// ask first, let the harness decide, or require review. The composer
    /// draws the control; the turn carries this mode to the harness, which
    /// enforces it.
    pub approval_mode: ApprovalMode,
    /// Whether the approval-mode menu is open. App-owned like the model menu's
    /// flag, so it survives the per-frame rebuild.
    pub approval_menu_open: Rc<RefCell<bool>>,
    /// The row the approval-mode menu's keyboard highlight is on. App-owned so
    /// Up/Down survive the per-frame rebuild.
    pub approval_menu_highlight: Rc<RefCell<Option<usize>>>,
    /// This pane's model (shown as the composer's model label).
    pub model: String,
    /// The environment (medium) this pane's conversation runs on, as the
    /// conversation's own row holds it: the medium id chosen in the composer at
    /// submit time, or empty while nothing has been chosen — the pane then draws
    /// the environment its routing implies and the turn carries that same one
    /// (see [`crate::state::UiState::pane_environment`]). Only a conversation
    /// running on a worker draws the control, so only a viewer pane ever fills
    /// it in.
    pub environment: String,
    /// This pane's git branch pill value.
    pub branch: String,
    /// Whether the harness is active for this pane: the rich input routes
    /// turns to the agent instead of the plain shell. Toggled at the rich
    /// input with Cmd+Enter; Esc returns the pane to the plain pty.
    ///
    /// This is the **one flag** that decides which surface the pane draws —
    /// [`Self::surface`] is that decision, and every reader takes it from there
    /// — so a pane that goes back to its shell clears this together with
    /// [`Self::view`] (`UiState::leave_agent_view`).
    pub harness_mode: bool,
    /// Why this pane last refused to enter agent mode, when it refused. A
    /// refusal is never silent — the pane draws the reason over the shell it
    /// stayed on — and it is cleared by a switch that succeeds.
    pub harness_refusal: Option<String>,
    /// Which conversation's agent view this pane's agent surface shows, while
    /// [`Self::harness_mode`] is on. Cmd+Enter and a click on a conversation's
    /// card enter a view; Esc returns the pane to the shell. It is never the
    /// answer to "which surface is this pane drawing" on its own — ask
    /// [`Self::surface`] — which is what keeps a shell pane from being read as
    /// an agent one after its mode went off.
    pub view: BlockView,
    pub model_menu_open: Rc<RefCell<bool>>,
    /// Whether the transcript's running-work summary has its hover popover
    /// open. App-owned like the usage disclosure, so hovering the row keeps the
    /// panel up across the per-frame rebuild.
    pub running_work_open: Rc<RefCell<bool>>,
    /// Whether this pane's model tray — the column picker the model control
    /// opens — is up. App-owned like the flat menu's flag, so it survives the
    /// per-frame rebuild.
    pub model_tray_open: Rc<RefCell<bool>>,
    /// Whether the composer's attach (`+`) card is up, and the row its keyboard
    /// highlight is on. Both are app-owned because the composer is rebuilt
    /// every frame; the card is DSH's menu surface above the `+`.
    pub attach_menu_open: Rc<RefCell<bool>>,
    pub attach_menu_highlight: Rc<RefCell<Option<usize>>>,
    /// Whether the pane header's ellipsis menu is up. App-owned so it survives
    /// the per-frame header rebuild.
    pub header_menu_open: Rc<RefCell<bool>>,
    /// Whether this agent pane's bottom terminal dock is open, and its height.
    /// The dock is opened from the header's terminal icon (T3 Code's bottom
    /// drawer), never by switching the pane's whole surface.
    pub terminal_dock_open: bool,
    pub terminal_dock_height: f32,
    /// The dock's resize handle being dragged. The dock element is rebuilt each
    /// frame, so the gesture has to live on the pane.
    pub terminal_dock_dragging: Rc<RefCell<bool>>,
    /// The rows the tray's three columns are on. App-owned so the highlight the
    /// arrows and the pointer move survives the rebuild.
    pub model_tray_state: Rc<RefCell<goble_ui::ModelTrayState>>,
    /// The thinking level this pane's turns run at, named the way the harness
    /// names it: `on` plans the turn in explicit steps first, `off` answers it
    /// directly. Written by the tray and persisted per conversation.
    pub thinking: String,
    /// The row this pane's model menu has selected. App-owned like the caret
    /// and the slash menu's row: the composer element is rebuilt every frame,
    /// and the highlight the arrows move has to survive that.
    pub model_index: Rc<RefCell<usize>>,
    pub harness_menu_open: Rc<RefCell<bool>>,
    /// The open SSH Host flyout inside the environment tray: its parent row,
    /// its keyboard row and whether the keyboard opened it. App-owned because
    /// the composer (and the tray) is rebuilt every frame.
    pub harness_submenu_index: Rc<RefCell<Option<usize>>>,
    pub harness_submenu_highlight: Rc<RefCell<usize>>,
    pub harness_submenu_keyboard: Rc<Cell<bool>>,
    /// The SSH flyout's search query and caret, shared with its field so typing
    /// filters the host rows on the next frame.
    pub ssh_menu_query: Rc<RefCell<String>>,
    pub ssh_menu_caret: Rc<RefCell<usize>>,
    pub dir_menu_open: Rc<RefCell<bool>>,
    /// The row the directory tray's keyboard highlight is on.
    pub dir_menu_highlight: Rc<RefCell<Option<usize>>>,
    /// This pane's directory tray scroll offset. The tray is capped at
    /// `MENU_MAX_VISIBLE_ROWS` rows, and the tree is rebuilt every frame, so the
    /// offset the wheel left has to live here to survive it.
    pub dir_menu_scroll: PanelScroll,
    pub branch_menu_open: Rc<RefCell<bool>>,
    /// The row the branch tray's keyboard highlight is on.
    pub branch_menu_highlight: Rc<RefCell<Option<usize>>>,
    /// Whether this pane's changed-files menu is open, and the position the
    /// wheel left it at. App-owned like the other dropdowns, so both survive
    /// the per-frame rebuild.
    pub diff_menu_open: Rc<RefCell<bool>>,
    pub diff_menu_scroll: PanelScroll,
    /// The review pane's own view state: the file selected in its sidebar
    /// (`None` draws every file), the per-file expanded overrides, whether the
    /// sidebar is shown, and the offsets of the two scroll regions. All of it
    /// is app-owned because the tree is rebuilt every frame.
    pub diff_selected: Rc<RefCell<Option<String>>>,
    pub diff_expanded: Rc<RefCell<std::collections::BTreeMap<String, bool>>>,
    /// Which file bodies the user asked to see as a diff instead of the
    /// editor. An entry is only written when the header's toggle is pressed;
    /// without one an editable file shows its text directly.
    pub diff_editing: Rc<RefCell<std::collections::BTreeMap<String, bool>>>,
    pub diff_edit_focus: Rc<RefCell<Option<String>>>,
    pub diff_sidebar: Rc<RefCell<bool>>,
    pub diff_scroll: Rc<RefCell<ScrollState>>,
    pub diff_list_scroll: Rc<RefCell<ScrollState>>,
    /// One horizontal offset per file: a box whose lines are wider than the
    /// pane swipes sideways on its own while the list keeps its vertical
    /// offset.
    pub diff_hscroll: Rc<RefCell<std::collections::BTreeMap<String, Rc<RefCell<ScrollState>>>>>,
    /// The files the last frame actually laid out, as absolute paths. The read
    /// cache takes its work list from here, so a review reads the files in
    /// view instead of every changed file.
    pub diff_visible: Rc<RefCell<Vec<String>>>,
    /// The commit bar under the toolbar, its message, and the last git job's
    /// word (`true` for a success). The job itself runs off this thread: a push
    /// waits on the network, and the window must keep painting while it does.
    pub diff_commit_open: Rc<RefCell<bool>>,
    /// Whether the commit bar's message field holds the keyboard. A press in
    /// the diff body takes it away, so editing a file is not typed into the
    /// commit message as well.
    pub diff_commit_focus: Rc<RefCell<bool>>,
    /// Whether the commit split button's menu (push, pull request) is open.
    pub diff_commit_menu_open: Rc<RefCell<bool>>,
    /// Whether the review topbar's ellipsis actions menu is open. App-owned so
    /// the menu survives the per-frame rebuild.
    pub diff_actions_menu_open: Rc<RefCell<bool>>,
    pub diff_commit_message: Rc<RefCell<String>>,
    /// The file whose revert icon was pressed, while its header asks whether
    /// to discard the change. One at a time, and never a press that reverts on
    /// its own: the icon sits beside the others and a misclick must not throw
    /// away uncommitted work.
    pub diff_revert_confirm: Rc<RefCell<Option<String>>>,
    pub diff_git_status: Rc<RefCell<Option<(String, bool)>>>,
    /// A commit/push/pull-request job is running off the frame. The Commit
    /// control uses this to keep its shape while showing the reason it cannot
    /// start a second job.
    pub diff_git_busy: Rc<RefCell<bool>>,
    pub diff_git_result: DiffGitResult,
    /// Bumped when the review should read the working tree again; the diff
    /// cache keys on it, so a bump re-reads at once.
    pub diff_refresh: Rc<RefCell<u64>>,
    /// Where this pane's rich input draws its insertion beam, as a character
    /// index into the draft. App-owned because the composer element is rebuilt
    /// every frame and would otherwise lose the position on each one.
    pub caret: Rc<RefCell<usize>>,
    /// Keyboard focus among the composer photo frames' close controls
    /// (Tab/Shift+Tab cycles, Enter/Space removes), app-owned so it survives
    /// the per-frame rebuild.
    pub photo_focus: Rc<RefCell<Option<usize>>>,
    /// The transcript photo open in this pane's enlarged preview overlay, or
    /// `None` while closed. App-owned so the overlay survives the rebuild.
    pub photo_preview: Rc<RefCell<Option<String>>>,
    /// Where this pane's shift-selection began, `None` when nothing is
    /// selected. App-owned for the same reason as the caret: a copy takes what
    /// is between this index and the beam.
    pub selection_anchor: Rc<RefCell<Option<usize>>>,
    /// This pane's modal (vim) editing state: the mode, the half-typed command
    /// and the registers. One per pane, so two editors keep independent modes;
    /// the composer is rebuilt every frame, so it lives here and not in the
    /// element tree.
    pub vim: Rc<RefCell<VimState>>,
    /// The row this pane's slash-command menu has selected. App-owned like the
    /// caret: the composer element is rebuilt every frame, and the highlight
    /// has to survive that. Reset to the first row whenever the draft changes,
    /// the way the query resets the list.
    pub slash_index: Rc<RefCell<usize>>,
    /// Whether Escape has put this pane's slash menu away. The menu is open
    /// while the draft is a command, so without this flag Escape would have to
    /// clear what was typed to close it; the flag lets the menu close and the
    /// draft stay. The next edit clears it, so typing brings the menu back.
    pub slash_dismissed: Rc<RefCell<bool>>,
    /// The command list's first visible row. App-owned like `slash_index`: the
    /// menu is rebuilt every frame, and a wheel notch has to survive that.
    pub slash_scroll: SlashMenuScroll,
    /// The queued-messages row under the pointer, app-owned like the other
    /// menu highlights so the card's actions survive the per-frame rebuild.
    pub queued_hover: Rc<RefCell<Option<usize>>>,
    /// The queued-messages row the keyboard focused (a click on a row, then
    /// Up/Down). `None` leaves the composer holding the keyboard.
    pub queued_focus: Rc<RefCell<Option<usize>>>,
}

impl PaneControls {
    pub fn new(model: String, approval_mode: ApprovalMode, branch: String) -> Self {
        Self {
            auto_approve: matches!(approval_mode, ApprovalMode::AlwaysApprove),
            approval_mode,
            approval_menu_open: Rc::new(RefCell::new(false)),
            approval_menu_highlight: Rc::new(RefCell::new(None)),
            model,
            environment: String::new(),
            branch,
            harness_mode: false,
            harness_refusal: None,
            view: BlockView::Terminal,
            model_menu_open: Rc::new(RefCell::new(false)),
            running_work_open: Rc::new(RefCell::new(false)),
            model_tray_open: Rc::new(RefCell::new(false)),
            attach_menu_open: Rc::new(RefCell::new(false)),
            attach_menu_highlight: Rc::new(RefCell::new(None)),
            header_menu_open: Rc::new(RefCell::new(false)),
            terminal_dock_open: false,
            terminal_dock_height: 240.0,
            terminal_dock_dragging: Rc::new(RefCell::new(false)),
            model_tray_state: Rc::new(RefCell::new(goble_ui::ModelTrayState::default())),
            thinking: "on".to_string(),
            model_index: Rc::new(RefCell::new(0)),
            harness_menu_open: Rc::new(RefCell::new(false)),
            harness_submenu_index: Rc::new(RefCell::new(None)),
            harness_submenu_highlight: Rc::new(RefCell::new(0)),
            harness_submenu_keyboard: Rc::new(Cell::new(false)),
            ssh_menu_query: Rc::new(RefCell::new(String::new())),
            ssh_menu_caret: Rc::new(RefCell::new(0)),
            dir_menu_open: Rc::new(RefCell::new(false)),
            dir_menu_highlight: Rc::new(RefCell::new(None)),
            dir_menu_scroll: PanelScroll::default(),
            branch_menu_open: Rc::new(RefCell::new(false)),
            branch_menu_highlight: Rc::new(RefCell::new(None)),
            diff_menu_open: Rc::new(RefCell::new(false)),
            diff_menu_scroll: PanelScroll::default(),
            diff_selected: Rc::new(RefCell::new(None)),
            diff_expanded: Rc::new(RefCell::new(std::collections::BTreeMap::new())),
            diff_editing: Rc::new(RefCell::new(std::collections::BTreeMap::new())),
            diff_edit_focus: Rc::new(RefCell::new(None)),
            // The diffs are the point of the pane; the file list is an optional
            // rail the user opens from the topbar.
            diff_sidebar: Rc::new(RefCell::new(true)),
            diff_scroll: Rc::new(RefCell::new(ScrollState::smooth())),
            diff_list_scroll: Rc::new(RefCell::new(ScrollState::smooth())),
            diff_hscroll: Rc::new(RefCell::new(std::collections::BTreeMap::new())),
            diff_visible: Rc::new(RefCell::new(Vec::new())),
            diff_commit_open: Rc::new(RefCell::new(false)),
            diff_commit_focus: Rc::new(RefCell::new(false)),
            diff_commit_menu_open: Rc::new(RefCell::new(false)),
            diff_actions_menu_open: Rc::new(RefCell::new(false)),
            diff_commit_message: Rc::new(RefCell::new(String::new())),
            diff_revert_confirm: Rc::new(RefCell::new(None)),
            diff_git_status: Rc::new(RefCell::new(None)),
            diff_git_busy: Rc::new(RefCell::new(false)),
            diff_git_result: Arc::new(Mutex::new(None)),
            diff_refresh: Rc::new(RefCell::new(0)),
            caret: Rc::new(RefCell::new(0)),
            photo_focus: Rc::new(RefCell::new(None)),
            photo_preview: Rc::new(RefCell::new(None)),
            selection_anchor: Rc::new(RefCell::new(None)),
            vim: Rc::new(RefCell::new(VimState::new())),
            slash_index: Rc::new(RefCell::new(0)),
            slash_dismissed: Rc::new(RefCell::new(false)),
            slash_scroll: SlashMenuScroll::new(),
            queued_hover: Rc::new(RefCell::new(None)),
            queued_focus: Rc::new(RefCell::new(None)),
        }
    }

    /// The surface this pane draws: the agent view of [`Self::view`]'s
    /// conversation while the pane's harness is on, the shell otherwise.
    ///
    /// One decision, read by the pane that draws the surface
    /// (`crate::ui::terminal::build_terminal`) and by every reader of
    /// [`crate::state::UiState::pane_view`], so what a caller sees and what the
    /// pane paints can never name different surfaces. A pane is only in agent
    /// mode with a conversation's view in hand: the writes go through
    /// `UiState::enter_agent_view` / `UiState::leave_agent_view`.
    pub fn surface(&self) -> BlockView {
        if self.harness_mode {
            self.view.clone()
        } else {
            BlockView::Terminal
        }
    }
}

impl Default for PaneControls {
    fn default() -> Self {
        Self::new(String::new(), ApprovalMode::Manual, String::new())
    }
}

/// How many messages one history page holds. A page is a screen or three of
/// transcript, so older content arrives in a single read and the store query
/// stays index-bounded.
pub const CHAT_PAGE_LIMIT: usize = 60;

/// The wheel must be this close to the loaded page's top before the transcript
/// asks for the next older page.
pub const CHAT_PAGE_EDGE: f32 = 96.0;

/// How long after one automatic older-page request the next is refused. The
/// wheel can fire several events at the top edge within one gesture; one page
/// per gesture is enough, and a manual retry/row press bypasses this.
pub const CHAT_PAGE_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(300);

/// The paged-history state of one conversation: how far back the loaded window
/// reaches, whether the store has more, and the request status the top-edge
/// sentinel draws.
#[derive(Clone, Debug, Default)]
pub struct ChatPageState {
    pub has_more: bool,
    pub before_cursor: Option<i64>,
    pub status: goble_ui::elements::HistoryLoadStatus,
    pub last_request: Option<std::time::Instant>,
}

impl ChatPageState {
    /// Whether the app may start another older-page request now: idle, with
    /// older rows behind the cursor, and outside the debounce window.
    pub fn can_load_older(&self, now: std::time::Instant) -> bool {
        self.has_more
            && self.status.can_request()
            && self
                .last_request
                .map(|at| now.saturating_duration_since(at) >= CHAT_PAGE_DEBOUNCE)
                .unwrap_or(true)
    }
}

/// A remembered reading position for one conversation. Restoring it puts the
/// pane's scroll state back where the reader left it — offset and follow flag —
/// so switching conversations and returning does not jump to the tail.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ChatScrollMemory {
    pub offset: f32,
    pub pinned: bool,
}
