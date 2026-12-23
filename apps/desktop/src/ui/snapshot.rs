use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use goble_harness_types::MediumKind;
use goble_ui::elements::conversation_list_item::SidebarGroupUi;
use goble_ui::elements::{
    AgentCardUi, ChatMessage as UiChatMessage, ConversationEntry, DiffSummary, LaneEdge,
    PanelScroll, PopupMenuItem, TerminalFilter,
};
use goble_ui::geometry::Vector2F;
use goble_ui::ScrollState;

use crate::state::{
    ArchiveConfirm, BackgroundTaskRecord, InboxItem, PaneAttach, PaneControls, PaneDrag,
    PaneWorkItem, Responsive, SideTabKind, SidebarRename, SidebarWorkspace, SidebarWorkspaceRename,
    SpaceMenu, WorkerPaneSession,
};
use crate::terminal::TerminalRegistry;
use crate::ui::settings::SettingsUiState;
use crate::ui::FloatingDrag;

use super::color_picker;
use super::pane::Space;
use super::toast_stack::ToastCardModel;
use super::types::{
    AgentDashboardState, AppTab, ArchivedFilter, CostEntry, CronEntry, ExecutionEntry, ExplorerRow,
    HarnessEntry, LlmFormField, McpSearchEntry, McpServerEntry, RemoteAgentEntry, SearchRow,
    SettingsCategory, SidebarView, TaskEntry, TimelineEntry, VaultSecretEntry, WorkflowEntry,
    WorkflowRunEntry, WorkspaceRouting,
};

/// What a pane's sub-agent child view (S6) shows: the child's own conversation,
/// with the live record that titles the view. The rows are the child's, read
/// from the store under the child's chat id and parsed on the app side, so the
/// view draws them through the same message renderer the parent's transcript
/// uses.
#[derive(Clone, Debug)]
pub struct SubAgentViewSnapshot {
    pub child_id: String,
    /// The live record's row: the title's type, description, status and elapsed
    /// time. `None` when the child has no record in this pane anymore, which
    /// leaves the conversation itself on screen.
    pub row: Option<goble_ui::SubAgentRow>,
    pub messages: Rc<Vec<UiChatMessage>>,
    /// The message typed into the child view, and its caret: the app owns both
    /// so the composer survives the per-frame rebuild.
    pub draft: std::rc::Rc<std::cell::RefCell<String>>,
    pub caret: std::rc::Rc<std::cell::RefCell<usize>>,
    /// Where the child input's shift-selection began, `None` when nothing is
    /// selected.
    pub selection_anchor: std::rc::Rc<std::cell::RefCell<Option<usize>>>,
    /// The scroll this child view owns. A tab and a pane view of the same child
    /// keep independent scrolls, so reading one never moves the other.
    pub scroll: Rc<RefCell<ScrollState>>,
}

/// What a pane's workflow-runs view shows: which run's detail is open, or
/// `None` for the run list. The runs themselves are read from
/// [`UiSnapshot::workflow_runs`], so a run that settles while the view is open
/// reports its final state without reopening it.
#[derive(Clone, Debug)]
pub struct WorkflowViewSnapshot {
    pub selected: Option<String>,
}

/// A viewer pane's session as its surface draws it: which worker the
/// conversation runs on, and how the connection stands. `None` on every pane
/// that is not a viewer pane ([`crate::ui::PaneKind::Worker`]), which is why a
/// chat pane and a viewer pane cannot be drawn from the same data by accident.
#[derive(Clone, Debug)]
pub struct WorkerPaneSnapshot {
    /// The paired worker the conversation's turns run on. Empty while none has
    /// been resolved — the pane's state names what is missing.
    pub worker_id: String,
    pub attach: PaneAttach,
    /// The session the pane (re-)attached to on that worker, or that the
    /// conversation has none. `None` before any attach has run, so the pane
    /// never claims a session it has not rejoined.
    pub session: Option<WorkerPaneSession>,
}

impl WorkerPaneSnapshot {
    /// The line the pane leads its transcript with: which worker, how the
    /// connection stands, and what the conversation's session there is. The
    /// words are [`PaneAttach`]'s and [`WorkerPaneSession`]'s own.
    ///
    /// A conversation with no session says so here — the line is the pane's own
    /// report, and "no session to rejoin" is a state of it, not silence.
    pub fn connection_line(&self) -> String {
        let connection = self.attach.words(&self.worker_id);
        match &self.session {
            Some(session) => format!("{connection} · {}", session.words()),
            None => connection,
        }
    }

    /// What the composer's directory control reads for this pane. There is no
    /// local directory behind a viewer pane — drawing one would name this
    /// machine for work that is not running on it — so the pill names where the
    /// conversation actually runs.
    pub fn location_label(&self) -> String {
        if self.worker_id.trim().is_empty() {
            "no worker".to_string()
        } else {
            self.worker_id.clone()
        }
    }
}

/// Per-pane chat data used to render a chat leaf: its own transcript, composer
/// draft, working-directory label, suspended ask and queued prompt. Each chat
/// pane is an independent session, so this is keyed by pane id and never shared.
#[derive(Clone, Debug)]
pub struct PaneChatSnapshot {
    pub conversation_id: String,
    pub messages: Rc<Vec<UiChatMessage>>,
    /// Whether the store has older rows beyond the loaded page. The transcript
    /// draws its top-edge sentinel while this is true (or while loading/errored).
    pub history_has_more: bool,
    /// The older-history request status the sentinel draws.
    pub history_status: goble_ui::elements::HistoryLoadStatus,
    pub composer_draft: String,
    pub composer_path: String,
    /// Whether this pane's composer owns the keyboard.
    pub composer_focused: bool,
    /// This pane's viewer session, when the pane is a viewer pane: the worker
    /// its conversation runs on and the state of that connection. `None` for
    /// every other pane, including a chat pane — which is what makes the two
    /// distinguishable on screen (the viewer pane draws the connection's own
    /// report, and there is no shell behind it).
    pub worker: Option<WorkerPaneSnapshot>,
    /// The files this pane's rich input carries (the attach control added
    /// them), drawn as chips over the editor.
    pub composer_attachments: Vec<String>,
    /// The Side Question origin, when this pane is the side panel's Agent
    /// transcript: the user bubbles lead with its main-conversation text and
    /// Show action.
    pub side_origin: Option<crate::state::SideQuestionOrigin>,
    /// A Side Question queued into this pane's MAIN conversation: the tinted
    /// blue chip above the composer.
    pub queued_insert: Option<goble_ui::elements::QueuedInsertChip>,
    /// A message row this pane should reveal after painting it (Show).
    pub reveal: Option<goble_ui::MessageReveal>,
    pub pending_ask: Option<goble_ui::AskUserUi>,
    /// A command the harness suspended on for approval, rendered by the
    /// composer's proposal card (A5).
    pub pending_command: Option<goble_ui::CommandProposalUi>,
    /// The app-owned selected candidate index for `pending_command`, so the
    /// composer's selection survives the per-frame rebuild.
    pub command_selection: Rc<RefCell<usize>>,
    /// The approval card's app-owned command viewport, so a long command or a
    /// candidate list keeps the position it was scrolled to.
    pub command_scroll: Rc<RefCell<goble_ui::ScrollState>>,
    /// The approval card's editable command: the text, its caret and the
    /// viewport the field scrolls in. App-owned for the same reason.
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
    /// The pane's queued prompts, oldest first: the card above the composer
    /// lists one row per prompt and the finished turn sends the head.
    pub queued_prompts: Vec<String>,
    /// Whether this conversation's queued-messages card is collapsed. The app
    /// owns it per conversation, so switching away and back keeps the fold.
    pub queued_messages_collapsed: bool,
    pub agent_busy: bool,
    /// The live turn-status footer's state (C2): the activity/elapsed while the
    /// pane's turn is busy, or the still-running kinds once it stops, or
    /// [`goble_ui::TurnStatus::Idle`] when nothing is in flight.
    pub turn_status: goble_ui::TurnStatus,
    /// The pane's live sub-agent records, keyed by the id of the parent tool
    /// call that spawned each child; the parent transcript's rows read their
    /// status, activity and elapsed time from these.
    pub sub_agents: HashMap<String, goble_ui::SubAgentRow>,
    /// The live tasks and subagents the transcript's closing summary counts and
    /// its hover popover lists. Empty when nothing runs.
    pub running_work: Vec<goble_ui::RunningWorkItem>,
    /// Whether this pane's running-work popover is open. App-owned so a hover
    /// survives the per-frame rebuild.
    pub running_work_open: Rc<RefCell<bool>>,
    /// The groups the pane's work dock lists: its in-flight workflows,
    /// sub-agents, tasks and watchers, each with its fold state. Empty when
    /// nothing is in flight, which draws no dock at all.
    pub work_dock: Vec<goble_ui::WorkGroup>,
    /// The dock's spinner phase, supplied by the pane's own work clock so every
    /// live row turns together with the footer's indicator.
    pub work_dock_phase: f32,
    /// The message the pane's last turn failed on, drawn inline at the end of
    /// the transcript so a failed turn is readable where it happened.
    pub turn_error: Option<String>,
    /// The sub-agent child view this pane shows (S6): the child's own
    /// conversation, entered from the pane's sub-agent strip. `None` when the
    /// pane shows its own transcript.
    pub sub_agent_view: Option<SubAgentViewSnapshot>,
    /// The workflow-runs view this pane shows, when it has one: the ledger's
    /// runs in place of the pane's own surface, with one run's detail open or
    /// the list. `None` when the pane shows its ordinary surface.
    pub workflow_view: Option<WorkflowViewSnapshot>,
    /// This pane's transcript scroll offset (app-owned, so the scrollback
    /// position and follow-the-stream flag survive the per-frame rebuild).
    pub scroll: Rc<RefCell<ScrollState>>,
    /// This pane's transcript drag selection: the highlight and the frozen text
    /// a press captured. App-owned for the same reason as the scroll offset.
    pub text_selection: Rc<RefCell<goble_ui::TranscriptSelection>>,
    /// The tokens this conversation has spent, summed from the provider-reported
    /// usage of its own model calls. Accounting only, never a price.
    pub usage: goble_ui::TokenUsage,
    /// The latest reported model call's usage, when one has been reported.
    pub usage_last_call: Option<goble_ui::TokenUsage>,
    /// How many model calls have reported usage for this conversation.
    pub usage_calls: u64,
    /// The latest provider-reported prompt size for the context ring, seeded
    /// from the store on restore or updated live.
    pub context_input: Option<u64>,
    /// The latest request's estimated system/tools/messages composition.
    pub context_breakdown: Option<goble_ui::ContextBreakdown>,
    /// Whether the composer context-usage popover is open. App-owned so it
    /// survives the per-frame rebuild.
    pub context_open: Rc<RefCell<bool>>,
    /// The model's context window, when this host's configuration states one.
    pub usage_context_window: Option<u64>,
    /// Whether the usage disclosure is expanded. App-owned so it survives the
    /// per-frame rebuild.
    pub usage_open: Rc<RefCell<bool>>,
    /// The transcript changed-files card's fold.
    pub changed_files_open: Rc<RefCell<bool>>,
}

/// The composer's warp-new style context pills: which harness (the selected
/// environment medium), which working directory and which git branch the next
/// turn is scoped to. The harness is window-wide; the directory and branch are
/// the pane's own, read off the machine when their menus open. The menu open
/// flags are app-owned so they survive the per-frame element rebuild.
///
/// The project tray's New Project row: choosing it opens the native folder
/// chooser and binds the picked directory to the current conversation.
pub const COMPOSER_NEW_PROJECT: &str = "__new_project__";
/// The project tray's No Project row: clear the project and hide the branch
/// chip in the composer.
pub const COMPOSER_CLEAR_PROJECT: &str = "__clear_project__";
/// The branch tray's "Work in a New Worktree" action.
pub const COMPOSER_NEW_WORKTREE: &str = "__new_worktree__";

#[derive(Clone, Debug)]
pub struct ComposerContext {
    pub harness_label: String,
    /// The glyph that names the pane's environment: the computer for a local
    /// pane and the cloud for one running on a worker.
    pub harness_icon: &'static str,
    pub harness_ids: Vec<String>,
    pub harness_items: Vec<PopupMenuItem>,
    pub harness_menu_open: Rc<RefCell<bool>>,
    /// The environment tray's SSH Host flyout state and search field.
    pub harness_submenu_index: Rc<RefCell<Option<usize>>>,
    pub harness_submenu_highlight: Rc<RefCell<usize>>,
    pub harness_submenu_keyboard: Rc<std::cell::Cell<bool>>,
    pub ssh_menu_query: Rc<RefCell<String>>,
    pub ssh_menu_caret: Rc<RefCell<usize>>,
    pub dir_ids: Vec<String>,
    pub dir_items: Vec<PopupMenuItem>,
    /// The folder chip's label: the working directory's display name.
    pub dir_label: String,
    pub dir_menu_open: Rc<RefCell<bool>>,
    /// The row the directory tray's keyboard highlight is on. App-owned so the
    /// highlight survives the per-frame rebuild.
    pub dir_menu_highlight: Rc<RefCell<Option<usize>>>,
    /// The directory tray's scroll offset, shared with the app so a tray longer
    /// than its row cap keeps its position across the per-frame rebuild.
    pub dir_menu_scroll: PanelScroll,
    pub branch_label: String,
    pub branch_ids: Vec<String>,
    pub branch_items: Vec<PopupMenuItem>,
    pub branch_menu_open: Rc<RefCell<bool>>,
    /// The row the branch tray's keyboard highlight is on.
    pub branch_menu_highlight: Rc<RefCell<Option<usize>>>,
    /// The working tree's changed files. `None` outside a local repository;
    /// a clean repository arrives as an empty summary and draws no control.
    pub diff: Option<DiffSummary>,
    pub diff_menu_open: Rc<RefCell<bool>>,
    pub diff_menu_scroll: PanelScroll,
}


/// The remote SSH window's selector/connection state, as one frame sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshWindowSnapshot {
    /// The host label (`SSH: <host>`, `Connected to <host>`).
    pub host: String,
    /// The concrete destination (`user@host:port`) the session connects to.
    pub address: String,
    /// The live connection lifecycle state.
    pub state: crate::ssh_remote::SshConnectionState,
    /// The one-line connection state the sidebar status row shows.
    pub status_label: String,
    /// Whether the remote harness is ready and the server is running.
    pub connected: bool,
}

/// Plain snapshot of the main UI state used to build the tree. Owned by the
/// host app; rendered from scratch every frame so state changes show up live.
#[derive(Clone, Debug)]
pub struct UiSnapshot {
    pub current_tab: AppTab,
    pub conversations: Vec<ConversationEntry>,
    pub selected_id: Option<String>,
    /// The active pane's conversation has no messages yet: the topbar hides
    /// its More/Overview/side-panel launchers on that welcome surface.
    pub active_conversation_empty: bool,
    pub can_nav_back: bool,
    pub can_nav_forward: bool,
    pub search_query: String,
    pub search_focused: bool,
    /// The search field's insertion point, shared with the element so the beam
    /// survives the per-frame rebuild.
    pub sidebar_search_caret: Rc<RefCell<usize>>,
    pub new_conversation_draft: String,
    pub create_focused: bool,
    pub chat_messages: Rc<Vec<UiChatMessage>>,
    /// App-owned fold per completed turn, keyed by its first message id.
    pub turn_fold: std::rc::Rc<std::cell::RefCell<std::collections::HashMap<String, bool>>>,
    /// App-owned per-message element cache, so a streaming turn rebuilds only
    /// the row that changed.
    pub chat_row_cache: std::rc::Rc<std::cell::RefCell<goble_ui::elements::ChatRowCache>>,
    /// A suspended agent question shown inline at the end of the transcript.
    pub pending_ask: Option<goble_ui::AskUserUi>,
    /// The active pane's queued prompts, used only by the fallback snapshot for
    /// a pane the per-pane map has not seen yet.
    pub queued_prompts: Vec<String>,
    pub composer_draft: String,
    pub composer_focused: bool,
    /// Whether the side panel's floating quick-ask composer owns the keyboard.
    /// It is a separate surface from the main pane's composer (the reserved
    /// side-conversation pane is always "focused" for its Agent tab, so that
    /// field cannot carry this state).
    pub side_composer_focused: bool,
    /// Model choices shown in the composer's model dropdown.
    pub models: Vec<String>,
    /// The same models grouped for the composer's model tray: one column per
    /// provider the configuration declares models for, each with the thinking
    /// levels its harness runs them at.
    pub model_groups: Vec<goble_desktop_service::ModelGroup>,
    /// Detected integration snapshots for the selector and Settings.
    pub integrations: Vec<goble_core::integration::IntegrationSnapshot>,
    /// Where the composer's API key came from, when it has one.
    pub llm_credential_source: Option<String>,
    /// 535: the active browser tab's URL (per-conversation state).
    pub browser_url: std::rc::Rc<std::cell::RefCell<String>>,
    pub browser_url_draft: std::rc::Rc<std::cell::RefCell<String>>,
    pub browser_url_focused: std::rc::Rc<std::cell::RefCell<bool>>,
    pub browser_url_caret: std::rc::Rc<std::cell::RefCell<usize>>,
    pub browser_url_scroll: std::rc::Rc<std::cell::RefCell<f32>>,
    pub browser_url_select_all: std::rc::Rc<std::cell::RefCell<bool>>,
    /// 1015: the active page's document title. Empty until the WebView reports
    /// one (or after navigation), when the chip falls back to the hostname.
    pub browser_title: String,
    /// 1017: the active page's favicon, drawn at the chip's leading edge and
    /// inside the URL pill. `None` draws the globe.
    pub browser_favicon: Option<goble_ui::platform::BrowserFavicon>,
    pub review_rail_width: std::rc::Rc<std::cell::RefCell<f32>>,
    /// The rail drag's live flag: kept outside the element tree so a pointer
    /// move still resizes after the per-frame rebuild.
    pub review_rail_resizing: std::rc::Rc<std::cell::RefCell<bool>>,
    pub review_uncommitted_open: std::rc::Rc<std::cell::RefCell<bool>>,
    pub review_commit_open: std::rc::Rc<std::cell::RefCell<bool>>,
    /// The harness's own composer catalog: what a draft can list behind `/` and
    /// `$`, and the models the tray shows.
    pub composer_catalog: goble_harness_types::HarnessCatalog,
    /// The paths a `@` draft lists, read from the active pane's working
    /// directory while that draft asks for them. Empty otherwise.
    pub mention_paths: Vec<String>,
    /// Settings → Appearance → Chat Layout: draw the context indicator ring
    /// after the composer's access-mode control.
    pub context_quota_indicator: bool,
    /// Currently selected model (shown as the composer's model label).
    pub selected_model: String,
    /// Harnesses the composer can route a turn to (native + registered BYOH).
    pub harnesses: Vec<HarnessEntry>,
    /// The harness the active pane routes turns to (default `internal`).
    pub selected_harness: String,
    /// App-owned open flag for the composer model menu, so open state survives
    /// the per-frame element rebuild.
    pub model_menu_open: Rc<RefCell<bool>>,
    pub agent_name: String,
    pub agent_busy: bool,
    /// The topbar live cue (C3): the count of work in flight beside the active
    /// pane's turn (`LiveWork::work_count`) and the spinner phase from the
    /// observed turn start. Zero is the inert state.
    pub live_work_count: usize,
    pub live_work_phase: f32,
    /// The pane header's work chip, keyed by pane id: the items that pane's own
    /// background work is made of (its in-flight tool calls and its running
    /// sub-agent children). A pane with no entry draws no chip at all.
    pub pane_live_work: HashMap<u64, Vec<PaneWorkItem>>,
    /// The terminal rail's background tasks, keyed by pane id: the pane's
    /// in-flight tasks followed by the runs that have finished, newest first.
    /// Unlike [`Self::pane_live_work`], this keeps completed runs and their
    /// output so the panel can show history, not only work in flight.
    pub pane_background_tasks: HashMap<u64, Vec<BackgroundTaskRecord>>,
    /// The terminal pane the side panel's Terminal tab shows: its reserved
    /// side-terminal pane id, independent of every workspace pane.
    pub side_terminal_pane: u64,
    /// Every terminal the panel's rail lists: its own attached terminal, then
    /// the terminal panes the active space explicitly holds. Normally one.
    pub side_terminal_ids: Vec<u64>,
    /// The background task the Background Task Output tab shows. `None` asks
    /// the tab for the newest run.
    pub side_task_output: Option<String>,
    /// Whether the agent auto-approves `ask_user` questions.
    pub auto_approve: bool,
    /// Whether the model popover's agent-teamwork switch is on, as persisted in
    /// the settings store.
    pub agent_teamwork: bool,
    /// The app-wide approval policy the composer menu and the settings page
    /// draw.
    pub approval_mode: goble_ui::ApprovalMode,
    /// First-run onboarding: whether the overlay is up and which step it shows,
    /// plus the answers being collected.
    pub onboarding_open: bool,
    pub onboarding_step: usize,
    pub onboarding_usage: String,
    pub onboarding_name: String,
    pub onboarding_share: bool,
    /// Telemetry consent in force, for the Profile page's switch.
    pub share_telemetry: bool,
    /// The model new agents start on.
    pub settings_default_model: String,
    pub right_sidebar_open: bool,
    /// Whether the agent/window is fullscreen (borderless). Rendered as the
    /// checked state of `/fullscreen` in the palette.
    pub fullscreen: bool,
    /// The pane drawn over the whole panes space, if any.
    pub maximized_pane: Option<u64>,
    /// Per-terminal-block filter state (open flag + selected filter), keyed by
    /// content; shared with app state so the filter tray persists.
    pub terminal_filters: Rc<RefCell<HashMap<String, TerminalFilter>>>,
    /// Collapsed/expanded state per reasoning row, keyed by the row's
    /// `<conversation>:<step>` key; shared with app state so a row the user
    /// expanded stays expanded.
    pub reasoning_expanded: Rc<RefCell<HashMap<String, bool>>>,
    /// Three-state fold per tool call (`Collapsed -> Truncated -> Expanded`),
    /// keyed by the call's id; shared with app state so a fold survives the
    /// per-frame rebuild.
    pub tool_fold: Rc<RefCell<HashMap<String, goble_ui::ToolDisplayMode>>>,
    /// Fold per transcript card (questions, a terminal command, the work
    /// thread), keyed by the card's own key; shared with app state so an open
    /// card survives the rebuild.
    pub card_fold: Rc<RefCell<HashMap<String, bool>>>,
    /// The tool row under the pointer, set by the row's own paint; the next
    /// frame draws that row's arrow and white label.
    pub tool_hover: Rc<RefCell<Option<String>>>,
    /// The inline credential card the keyboard focused, by the request tool
    /// call's id; app-owned so a Tab focus survives the rebuild.
    pub credential_focus: Rc<RefCell<Option<String>>>,
    /// Whole-transcript terminal filters (open flag + selected filter) keyed by
    /// pane id, so each pty/agent pane keeps its own filter bar.
    pub terminal_global_filters: HashMap<u64, TerminalFilter>,
    /// Per-pane scroll offset of the terminal pane's command sections, shared
    /// with app state so a scrollback position survives the per-frame rebuild.
    pub pane_terminal_scroll: HashMap<u64, Rc<RefCell<goble_ui::ScrollState>>>,
    /// Per-pane scroll offset of a pane's file view, shared with app state so a
    /// file keeps the user's place across the per-frame rebuild.
    pub file_scroll: HashMap<u64, Rc<RefCell<goble_ui::ScrollState>>>,
    /// Per-pane horizontal offset of a pane's file view. The lines do not wrap,
    /// so the view scrolls sideways to the end of the longest one.
    pub file_hscroll: HashMap<u64, Rc<RefCell<goble_ui::ScrollState>>>,
    /// What each open file view draws, keyed by pane id — its body and the
    /// body's highlighted runs. Read while the snapshot is built (never per
    /// frame), so a pane that shows a file reads and highlights it once.
    pub pane_files: HashMap<u64, crate::ui::file_view::FileContent>,
    /// What each open diff pane draws, keyed by pane id. `Some(None)` is a
    /// directory with no repository to review; an id the map does not hold has
    /// not been read yet. Read while the snapshot is built, under the same
    /// cache the diff summary uses, so a frame that changes nothing reads no
    /// git.
    pub pane_diffs: HashMap<u64, Option<std::rc::Rc<crate::ui::pickers::DiffDetail>>>,
    /// The changed files each review pane has opened for editing, keyed by the
    /// pane's id and the file's absolute path. Read while the snapshot is
    /// built, only for the files in edit mode, so the panel reads and
    /// highlights a file once and never per frame.
    pub pane_diff_editors:
        HashMap<u64, HashMap<String, std::rc::Rc<crate::ui::file_view::DiffEditor>>>,
    /// The files each pane holds open as chips, in the order they were opened.
    /// The file a pane shows is its `PaneKind::File` path, independent of this
    /// order, so switching files never moves a chip.
    pub pane_open_files: HashMap<u64, Vec<String>>,
    /// The editing state of every file a pane keeps open, keyed by pane and
    /// file. Shared with the read cache that settles it every frame, so the
    /// text the pane edits, its caret and its unsaved-changes mark outlive the
    /// per-frame rebuild.
    pub file_buffers: HashMap<(u64, String), Rc<RefCell<crate::ui::file_view::FileBuffer>>>,
    pub crons_open: bool,
    /// The active pane's work clock, so a live row in the dock, a live workflow
    /// view and the footer's indicator turn together.
    pub work_dock_phase: f32,
    /// Whether the keyboard shortcuts panel is up (also an overlay over the
    /// workspace, opened with Ctrl+.).
    pub shortcuts_help_open: bool,
    /// The shortcuts panel's filter text and the row it highlights (an index
    /// into the rows the filter leaves).
    pub shortcuts_help_filter: String,
    pub shortcuts_help_index: usize,
    /// Scroll offset of the shortcuts panel's list.
    pub shortcuts_help_scroll: Rc<RefCell<ScrollState>>,
    pub crons: Vec<CronEntry>,
    /// Workflows registered with the embedded daemon (real data).
    pub workflows: Vec<WorkflowEntry>,
    /// Workflow runs, newest first (real run ledger): the live ones the dock
    /// lists and the settled ones as the ledger recorded them.
    pub workflow_runs: Vec<WorkflowRunEntry>,
    /// Executions from the daemon execution ledger (real data).
    pub executions: Vec<ExecutionEntry>,
    /// Durable tasks from the persistence layer (real data).
    pub tasks: Vec<TaskEntry>,
    /// Chronological record derived from execution/session/task data.
    pub timeline: Vec<TimelineEntry>,
    /// Cost rows derived from real execution/usage records.
    pub costs: Vec<CostEntry>,
    pub settings_profile_name: String,
    pub settings_dark_mode: bool,
    pub settings_llm_provider: String,
    pub settings_llm_model: String,
    pub settings_llm_api_key: String,
    pub settings_llm_base_url: String,
    pub settings_llm_temperature: String,
    pub settings_workers: Vec<(String, String, String, bool)>,
    /// The settings tab's whole state: the file projection and the tab's
    /// interaction state. One field rather than one per row.
    pub settings: Rc<SettingsUiState>,
    /// The page the settings tab shows, read off its leaf.
    /// The settings tab's two-region keyboard focus, and the pane control it is
    /// on.
    /// Whether the focused pane control is a text field holding the caret.
    /// Settings → Agent & Approval: the default-model menu's open flag, and the
    /// rect its field last painted at. The menu is drawn at the window's top
    /// layer, hung from that rect.
    /// Settings → Environment: the persisted groups with their secrets, the
    /// group the pane has open, and the fields a new or edited secret is typed
    /// into.
    /// Settings → Connections: the `~/.ssh` read and the host alias the page
    /// has selected. The read is cached in app state — the page draws it, it
    /// never reads the directory itself.
    /// Settings → Updates: what the update checker last published, and whether
    /// this build has a release host to check at all.
    pub update: crate::update::UpdateView,
    pub update_configured: bool,
    /// Whether the rich input uses modal (vim) editing, and which pane states
    /// to read for the mode badge.
    pub vim_mode: bool,
    /// Settings → General → Interface layout: which transcript presentation the
    /// app draws. The stored work summary is already on each message, so this is
    /// the only switch a live layout change flips.
    pub interface_layout: crate::state::InterfaceLayout,
    /// Whether ambient motion is suppressed (`[app] reduce_motion`).
    pub reduce_motion: bool,
    /// Whether closing a file pane with unsaved edits saves it first instead
    /// of asking.
    pub auto_save_on_close: bool,
    /// Whether code in the diff and standalone file views wraps long lines.
    pub word_wrap: bool,
    /// The pane a close is waiting on, or `None` when no dialog is up.
    pub pending_close_pane: Option<u64>,
    /// The one file chip a close is waiting on, as `(pane, path)`.
    pub pending_close_file: Option<(u64, String)>,
    pub theme_primary: Option<String>,
    pub theme_secondary: Option<String>,
    pub theme_accent: Option<String>,
    pub theme_bg: Option<String>,
    pub theme_surface: Option<String>,
    /// The preset palette in force (`ThemePreset::key`), or `None` for Default.
    pub theme_preset: Option<String>,
    /// Which theme channel the single color wheel in Settings→Appearance edits.
    pub theme_color_target: color_picker::ColorTarget,
    pub theme_color_drag: Rc<RefCell<Option<color_picker::ColorPickerDrag>>>,
    /// First-run: whether the "configure a model key" banner is shown in chat.
    pub show_llm_key_banner: bool,
    /// What that banner is headed: the missing API key, or a key with no
    /// provider/model behind it.
    pub llm_notice_heading: &'static str,
    /// First-run: whether the "local or remote workspace?" choice is shown.
    pub show_workspace_choice: bool,
    /// First-run routing decision once the user picks Local or Remote.
    pub workspace_routing: Option<WorkspaceRouting>,
    /// Settings → Agent & Approval: the `[remote_agents.<name>]` tables the
    /// config declares, in name order, with the credentials each still lacks.
    /// Read from app state every frame, so a reload shows up at once.
    pub remote_agents: Vec<RemoteAgentEntry>,
    /// `[remote] mode`: a sandbox platform, or a gateway server.
    pub remote_mode: goble_core::config::RemoteMode,
    /// `[remote] gateway_url`, as configured.
    pub remote_gateway_url: String,
    /// Whether Remote has somewhere to run (gateway, ready platform table, or a
    /// paired worker). Choosers open Remote's settings when it is false.
    pub remote_configured: bool,
    /// What the settings page's Remote section says under its heading.
    pub remote_status: String,
    /// The `config.toml` the page names as Remote's configuration file.
    pub remote_config_path: String,
    /// First-run: whether the model-provider dialog is open over the chat.
    pub llm_dialog_open: bool,
    /// Editable model-form fields, held in app-owned ref cells so the text and
    /// focus survive the per-frame element rebuild while the dialog is open.
    pub llm_dialog_provider: Rc<RefCell<String>>,
    pub llm_dialog_model: Rc<RefCell<String>>,
    pub llm_dialog_api_key: Rc<RefCell<String>>,
    pub llm_dialog_base_url: Rc<RefCell<String>>,
    pub llm_dialog_temperature: Rc<RefCell<String>>,
    pub llm_dialog_focus: Rc<RefCell<Option<LlmFormField>>>,
    pub sidebar_width: f32,
    pub sidebar_dragging: bool,
    /// The right side panel's share of the content width while it is open and
    /// unmaximized (`0.5` = equal split). The build lays the main card and the
    /// panel out at `(1 - ratio)` and `ratio` of the measured content width,
    /// with the same minimum width on each and the ratio clamped to
    /// `0.25..=0.75`. Persisted in the pane layout and restored on startup
    /// (see `UiState::side_split_ratio`).
    pub side_split_ratio: f32,
    /// The live `0..=1` width fraction of the side panel: `0` closed, `1`
    /// fully open, or the eased midpoint while it is opening/closing. The
    /// committed split share is `side_split_ratio`; this only scales it for the
    /// transition.
    pub side_panel_fraction: f32,
    /// Whether the shared main/side-panel boundary is being dragged.
    pub side_split_dragging: bool,
    /// The user's committed content-lane width PER PANE: a pane with an entry
    /// lays its content out at that width (re-clamped into the pane each
    /// frame); a pane with none keeps the aspect-ratio width. The lane element
    /// resolves the entry against the pane's own column.
    pub content_lane_prefs: HashMap<u64, f32>,
    /// Which pane owns the live content-lane drag, if one is in flight, so
    /// only that pane's lane draws the handle line and takes the moves.
    pub content_lane_drag_pane: Option<u64>,
    /// Whether a content-lane edge is being dragged (carried here so the
    /// per-frame rebuild does not forget it).
    pub content_lane_dragging: bool,
    /// The lane edge being dragged, so its handle line is drawn there.
    pub content_lane_drag_edge: Option<LaneEdge>,
    /// Whether the left conversation sidebar is shown (the user's preference).
    pub sidebar_visible: bool,
    /// 832: eased sidebar width (1 expanded, 0 retracted) for this frame.
    pub sidebar_fraction: f32,
    /// The responsive layout's decisions for this frame: whether the sidebar is
    /// auto-collapsed, the secondary panels leave the view and only the active
    /// pane is drawn (see `state::ui_state::responsive`).
    pub responsive: Responsive,
    /// Whether the sidebar lists every conversation (false shows a few cards
    /// plus a "View all" button).
    pub conversations_expanded: bool,
    /// Which of the sidebar's views is showing.
    pub sidebar_view: SidebarView,
    /// The sidebar's cached visible conversation order (also used by the
    /// root's Cmd/Ctrl+1..9 shortcut), shared from the frame's sidebar model.
    pub sidebar_visible_ids: Rc<Vec<String>>,
    /// Conversation id -> Command-digit chip (1..9) in the visible order.
    pub sidebar_shortcut_digits: Rc<HashMap<String, u8>>,
    /// Conversation id -> hover-card directory, resolved once per model build.
    pub card_directories: Rc<HashMap<String, String>>,
    /// The starred conversations, by id: the sidebar's Starred section.
    pub starred: Rc<HashSet<String>>,
    /// The sidebar sections the user collapsed, by key.
    pub collapsed_sections: Rc<HashSet<String>>,
    /// The project explorer: which directory the tree shows (the active pane's
    /// working directory) and its rows, flattened to what is on screen.
    pub explorer_root: String,
    pub explorer_rows: Vec<ExplorerRow>,
    /// Whether any folder in the tree is open. The sticky root row's chevron
    /// and its collapse-all control read this: a tree with an open folder is
    /// expanded, an empty set is collapsed.
    pub explorer_root_expanded: bool,
    /// The explorer row the pointer was over on the last frame, by path: the
    /// tree draws that row's chevron, icon and label in the main colour and
    /// every other row in the muted one, and hover is only known while the
    /// previous frame paints (see `HoverRow::with_hover_key`).
    pub explorer_hover: Rc<RefCell<Option<String>>>,
    /// The Review files-rail row the pointer was over on the last frame, by
    /// path. The rail brightens that row's name and icon and leaves every other
    /// row muted; the same one-frame phase lag as `explorer_hover` applies.
    pub review_hover: Rc<RefCell<Option<String>>>,
    /// The Workspaces row under the pointer on the last frame, by key
    /// (`header:settings`, `header:new`, `action:new-conversation`,
    /// `group:<folder>`, `session:<id>`), shared with the rows.
    pub sidebar_hover_row: Rc<RefCell<Option<String>>>,
    /// The Workspaces row holding the sidebar's keyboard focus, by key.
    pub sidebar_focus_row: Rc<RefCell<Option<String>>>,
    /// Whether the Workspaces header menu (sliders) is open.
    pub sidebar_menu_open: Rc<RefCell<bool>>,
    /// The Workspaces header's add menu (New Project / SSH Host…).
    pub sidebar_add_menu_open: Rc<RefCell<bool>>,
    pub conversations_add_menu_open: Rc<RefCell<bool>>,
    pub automations_open: bool,
    pub automations_filter: std::rc::Rc<std::cell::Cell<usize>>,
    pub automations_new_menu_open: std::rc::Rc<std::cell::RefCell<bool>>,
    pub automations_highlight: usize,
    /// Whether the Customizations page owns the content area. It is its own
    /// full page, exclusive with Automations and Settings.
    pub customizations_open: bool,
    /// The Customizations -> Plugins page's own app-owned state.
    pub plugins_page: Rc<RefCell<crate::ui::customizations::PluginsPageState>>,
    pub project_menu_open: Rc<RefCell<bool>>,
    /// The chat changed-files card's fold.
    pub changed_files_open: Rc<RefCell<bool>>,
    /// The settings overlay's open flag and narrow-window hamburger.
    pub settings_overlay_open: bool,
    pub settings_overlay_hamburger: Rc<RefCell<bool>>,
    pub settings_overlay_wide: bool,
    /// The chrome row's Overview popover and side-panel maximize state.
    pub chrome_overview_open: Rc<RefCell<bool>>,
    pub chrome_more_open: Rc<RefCell<bool>>,
    pub side_panel_maximized: bool,
    /// The right side panel's tabs, the selected one and whether its "+" menu
    /// is open. The panel draws one of these surfaces in its content area.
    pub side_tabs: Vec<SideTabKind>,
    pub active_side_tab: usize,
    /// The child conversation the side panel's Subagent tab shows. `None` while
    /// the tab has no mounted child.
    pub side_sub_agent_view: Option<SubAgentViewSnapshot>,
    /// AF: inner Terminals/Background Tasks rail visibility.
    pub side_rail_open: bool,
    /// Y: the file the side panel's Files tab shows, independent of the active
    /// pane's kind.
    pub side_file: Option<String>,
    pub side_file_tab: Option<String>,
    /// The native photo/video preview tabs open in the side panel. Each shares
    /// its view state with the tab record, so a zoom or a decoded frame reaches
    /// the next rebuild.
    pub preview_tabs: Vec<crate::state::PreviewTabSnapshot>,
    /// Whether the side panel's file tab draws its file as formatted Markdown.
    pub side_file_formatted: bool,
    pub side_files_show_explorer: bool,
    /// 848: the side file tab's tree column.
    pub side_file_tree_open: bool,
    /// Whether the standalone-file topbar's ellipsis menu is open.
    pub file_topbar_menu_open: std::rc::Rc<std::cell::RefCell<bool>>,
    pub side_file_tree_width: std::rc::Rc<std::cell::RefCell<f32>>,
    pub side_file_tree_resizing: std::rc::Rc<std::cell::RefCell<bool>>,
    /// 1299/1300: the side file tab's Find bar.
    pub file_find_open: bool,
    pub file_find_query: String,
    pub file_find_case_sensitive: bool,
    pub file_find_whole_word: bool,
    pub file_find_regex: bool,
    pub file_find_current: usize,
    pub file_find_focus: bool,
    pub file_find_caret: usize,
    pub file_find_scroll: f32,
    pub file_find_total: std::rc::Rc<std::cell::RefCell<usize>>,
    pub file_find_scroll_pending: std::rc::Rc<std::cell::RefCell<bool>>,
    /// 849: the "Open File" spotlight's real recent files and its controls.
    pub recent_files: Vec<crate::state::RecentFile>,
    pub recent_files_loading: bool,
    pub file_spotlight_open: bool,
    pub file_spotlight_query: String,
    pub file_spotlight_expanded: bool,
    pub file_spotlight_selected: usize,
    pub file_spotlight_scroll: std::rc::Rc<std::cell::RefCell<goble_ui::ScrollState>>,
    /// Q: the topbar spotlight window.
    pub spotlight: crate::ui::spotlight::SpotlightState,
    pub side_tab_add_menu_open: Rc<RefCell<bool>>,
    /// Horizontal swipe travel accumulated by the panel's content wrapper.
    pub side_swipe_accum: Rc<RefCell<f32>>,
    /// The list's grouping: one flat list or one block per project.
    pub sidebar_flat_list: Rc<RefCell<bool>>,
    /// The list's order: most recent first, or the user's manual drag order.
    pub sidebar_recent_first: Rc<RefCell<bool>>,
    /// The sidebar's drag-reorder gesture, shared with the rows.
    pub sidebar_drag: Rc<RefCell<goble_ui::elements::conversation_list_item::SidebarDrag>>,
    /// The user's manual order of conversations inside each group.
    pub sidebar_session_order: Rc<RefCell<std::collections::HashMap<String, Vec<String>>>>,
    /// Global search: the query, its rows and whether it has run.
    pub global_search_query: String,
    pub global_search_rows: Vec<SearchRow>,
    pub global_search_searched: bool,
    pub global_search_error: Option<String>,
    pub global_search_focused: bool,
    /// The global search field's insertion point, shared with the element.
    pub global_search_caret: Rc<RefCell<usize>>,
    /// Scroll offset of the sidebar's conversation list.
    pub sidebar_scroll: Rc<RefCell<ScrollState>>,
    /// Scroll offsets of the project explorer's and the global search's lists.
    pub explorer_scroll: Rc<RefCell<ScrollState>>,
    pub global_search_scroll: Rc<RefCell<ScrollState>>,
    /// 639: the live side questions asked in the side-panel Agent conversation,
    /// newest last. Read from that conversation's own runtime rows, so the
    /// Overview's count and rows are real.
    pub side_questions: Vec<crate::state::SideQuestion>,
    /// The active conversation's real Markdown artifacts, oldest first. Empty
    /// is the honest empty state: no `.md` file was produced for it.
    pub artifacts: Vec<crate::state::Artifact>,
    /// 640: the Overview sections expanded with "See all", by key, and the
    /// scroll offset of the section list under the pinned search header.
    pub overview_expanded_sections: Vec<String>,
    /// 1424: the Overview section whose full list/page is open, by key.
    pub overview_section_page: Option<String>,
    /// 1424: the Overview row holding keyboard focus (a See all control or the
    /// page's Back control), shared with the root's Tab/Enter handling.
    pub overview_focus_key: Rc<RefCell<Option<String>>>,
    pub overview_hidden_sections: Vec<String>,
    pub overview_scroll: Rc<RefCell<ScrollState>>,
    /// Whether the topbar workspace frame is in inline-rename mode.
    pub space_rename_editing: bool,
    /// Whether the platform's chord modifier (Command on macOS, Ctrl elsewhere)
    /// is held: each workspace tab then draws its own shortcut number in its
    /// trailing slot, in place of the close control.
    pub command_held: bool,
    /// The in-progress space name while renaming.
    pub space_rename_draft: String,
    /// Whether the rename field holds focus.
    pub space_rename_focused: bool,
    /// The workspace tab whose right-click menu is open and the point the
    /// pointer was at when it opened, so the bar can hang the panel from it.
    pub space_menu: Rc<RefCell<Option<SpaceMenu>>>,
    /// The open file row/card context menu, if any.
    pub file_menu: Rc<RefCell<Option<crate::state::FileMenu>>>,
    /// Per-card interaction state (hover / delete menu), shared with the
    /// card elements so selections and menus persist across frames.
    pub agent_cards: HashMap<String, Rc<RefCell<AgentCardUi>>>,
    /// Hover flag for the sidebar's "New conversation" row, owned here so the row's
    /// highlight survives the per-frame element rebuild.
    pub new_agent_hover: Rc<RefCell<bool>>,
    /// Multiple "spaces": each is a pane tree rendered as a top-bar tab. The
    /// active space's tree is what `build_ui` renders as the main content.
    pub spaces: Vec<Space>,
    pub active_space: usize,
    /// Hovered space tab index (app state so it survives the per-frame rebuild).
    pub space_hover: Option<usize>,
    /// Space tab currently pressed (MouseDown), used to detect a drag start.
    pub space_press: Option<usize>,
    /// Where that press landed, in window coordinates (see
    /// [`crate::state::UiState::space_press_at`]).
    pub space_press_at: Option<goble_ui::Vector2F>,
    /// Space tab currently being dragged (reordering in progress).
    pub space_drag: Option<usize>,
    /// The pane lifted out of its grid toward the tab strip, if any: the strip
    /// draws the insertion marker from it and the bar draws its ghost card.
    pub pane_drag: Option<PaneDrag>,
    /// The bounds each pane leaf was drawn at on the last frame, in window
    /// coordinates, keyed by pane id: what the drag handlers resolve the pane
    /// under the pointer against, and where the drop ghost is drawn. Shared with
    /// app state, so the frame that reads it is one paint behind the pointer's
    /// own frame.
    pub pane_bounds: Rc<RefCell<HashMap<u64, goble_ui::geometry::RectF>>>,
    /// The bounds the panes were drawn at on the frame before this one. The
    /// live registry is cleared before each build and refilled while the panes
    /// paint, so a pane building its own layout cannot read the width it is
    /// about to be drawn at from it; this copy is one frame behind and is what
    /// a pane's content reads to adapt to the split it sits in.
    pub pane_bounds_prev: HashMap<u64, goble_ui::geometry::RectF>,
    /// The floating pane drag in progress. Shared with app state so a gesture
    /// that began in one frame continues in the next.
    pub floating_drag: Rc<RefCell<Option<FloatingDrag>>>,
    /// The saved SSH hosts from `~/.goble/hosts.toml`, and the picker that
    /// offers them (Cmd+Shift+N).
    pub ssh_host_entries: Vec<goble_core::hosts::HostEntry>,
    pub ssh_host_picker_open: bool,
    pub ssh_host_picker_index: usize,
    /// The "Open SSH Host" overlay's live state.
    pub ssh_target_open: bool,
    pub ssh_target_draft: String,
    pub ssh_target_focused: bool,
    pub ssh_config_path: String,
    pub ssh_config_hosts: Vec<goble_core::ssh_hosts::SshHost>,
    pub ssh_target_error: Option<String>,
    /// Recently chosen SSH host aliases, most recent first, drawn under
    /// "Recent" in the Open SSH Host overlay.
    pub ssh_recent_hosts: Vec<String>,
    /// The single interchangeable status line the main-window "Open SSH Host"
    /// overlay shows while a connection is connecting/installing/starting or
    /// has failed. `None` when idle.
    pub ssh_connect_progress: Option<crate::ssh_remote::SshConnectionState>,
    /// The remote SSH window's host and live connection state, when this
    /// window is an SSH workspace. `None` in a local This Computer window, so
    /// only the remote window draws the SSH workspace selector and tint.
    pub ssh_window: Option<SshWindowSnapshot>,
    /// The remote window's workspace selector popover open flag.
    pub ssh_selector_menu_open: Rc<RefCell<bool>>,
    /// A saved host whose session ended, with the pane it ran in.
    pub ssh_reconnect_prompt: Option<(u64, String)>,
    /// The focused leaf pane (target for splits/closes, highlighted).
    pub active_pane_id: u64,
    /// The split node currently being dragged, if any.
    pub dragging_pane_id: Option<u64>,
    /// The current working path shown in the composer.
    pub composer_path: String,
    /// Warp-new composer context pills (harness / working dir / git branch),
    /// built per pane id: two pty/agent panes in one workspace each get their
    /// own pills and their own open flags.
    pub composer_context: HashMap<u64, ComposerContext>,
    /// Per-pane hover flags (keyed by pane id) so pane-header hover survives
    /// the per-frame element rebuild.
    pub pane_hover: HashMap<u64, Rc<RefCell<bool>>>,
    /// Per-pane chat data (transcript + draft + path) keyed by pane id, so each
    /// chat pane renders its own independent session.
    pub pane_chat: HashMap<u64, PaneChatSnapshot>,
    /// What each mounted pane calls itself when it talks to an agent: the
    /// conversation's subject, or [`crate::state::NEW_AGENT_TAB_LABEL`] while
    /// that conversation has none. The agent view centres it in its bar.
    pub pane_titles: HashMap<u64, String>,
    /// Per-pane rich-input controls (auto-approve, model, branch, harness mode,
    /// dropdown open flags), keyed by pane id.
    pub pane_controls: HashMap<u64, PaneControls>,
    /// Shared cache of the composer's slash/skill/mention menus.
    pub slash_cache: Rc<RefCell<crate::ui::palette::SlashCommandCache>>,
    /// Live terminal sessions + input mirrors, shared with the terminal pane
    /// elements so they can spawn/read/write a PTY without blocking the UI
    /// thread. Cloned by `Rc` each frame (never the sessions themselves).
    pub terminal: Rc<RefCell<TerminalRegistry>>,
    /// Whether the Cmd+K command palette overlay is open.
    pub command_palette_open: bool,
    /// The palette's filter text, used to narrow the command list.
    pub command_palette_query: String,
    /// The palette's selected row index.
    pub command_palette_index: usize,
    /// The global inbox's items, newest first, and how many are unread (the
    /// topbar control's badge).
    pub inbox_items: Vec<InboxItem>,
    pub inbox_unread_count: usize,
    /// Whether the inbox overlay is up, the row it highlights, and the reason
    /// the last jump did not land.
    pub inbox_open: bool,
    pub inbox_index: usize,
    pub inbox_error: Option<String>,
    /// Scroll offset of the inbox overlay's list.
    pub inbox_scroll: Rc<RefCell<ScrollState>>,
    /// The rect the topbar's inbox control painted at: the popover hangs from
    /// it, one frame behind the control's own paint.
    pub inbox_anchor: Rc<RefCell<Option<goble_ui::RectF>>>,
    /// The live bottom-right toast cards, oldest first so the newest card is
    /// last (the front of the collapsed stack and the bottom of the expanded
    /// list).
    pub toast_cards: Vec<ToastCardModel>,
    /// Whether the bottom-right stack is focused/expanded beyond pointer hover.
    pub toast_stack_focused: Rc<RefCell<bool>>,
    /// The agent-management panel's own state: its open flag, the roster's
    /// filter and grouping, its cursor, the drafts and the rename field.
    pub agent_dashboard: AgentDashboardState,
    /// First run: a compact "getting started" hint shown once the workspace
    /// choice is made, so the first-run flow lands on the chat with a tip.
    pub show_onboarding_tip: bool,
    /// App-owned open flag for the topbar "+" menu (choose an environment to
    /// open a new space, or add a new medium).
    pub add_space_menu_open: Rc<RefCell<bool>>,
    /// App-owned open flag for the topbar compact environment selector.
    pub env_selector_open: Rc<RefCell<bool>>,
    /// The environment menu's hovered row (an item index), shared with the menu
    /// so its hover tray survives the per-frame rebuild.
    pub env_selector_hover: Rc<RefCell<Option<usize>>>,
    /// Whether the "add a new medium" dialog is open over the app.
    pub add_medium_dialog_open: bool,
    /// The new medium's name as typed in the add-medium dialog.
    pub add_medium_draft: String,
    /// Whether the add-medium dialog's text field is focused.
    pub add_medium_focused: bool,
    /// The Create Project modal's state (open, tab, target, resource tray).
    pub new_project: crate::ui::new_project::NewProjectDialog,
    /// App-owned open flag for the terminal pane's "Run agent" menu, so the
    /// popup survives the per-frame element rebuild.
    pub terminal_run_agent_menu_open: Rc<RefCell<bool>>,
    /// The window's size on the previous frame: the session row's tray is tall,
    /// and a row near the bottom edge flips it above itself with this.
    pub window_size: Vector2F,
    /// The Workspaces list's archived filter (hide / show / only).
    pub sidebar_archived_filter: ArchivedFilter,
    /// The open "Rename conversation" dialog, if any.
    pub sidebar_rename: Option<SidebarRename>,
    /// The sidebar's durable Workspaces rows: the directories the user added
    /// with the header's "+" (DSH's workspace list), in insertion order.
    pub sidebar_workspaces: Vec<SidebarWorkspace>,
    /// The open "Rename workspace" dialog, if any.
    pub sidebar_workspace_rename: Option<SidebarWorkspaceRename>,
    /// Per-workspace-group tray state, shared with the rows (the same contract
    /// as `agent_cards` for the session rows' trays).
    pub sidebar_group_ui: Rc<
        RefCell<
            HashMap<
                String,
                Rc<RefCell<goble_ui::elements::conversation_list_item::SidebarGroupUi>>,
            >,
        >,
    >,
    /// The open stop-and-archive confirmation, if any.
    pub archive_confirm: Option<ArchiveConfirm>,
}

impl UiSnapshot {
    /// The workspace group row's tray state cell for `section`, created on first
    /// use and shared with the state so an open tray survives the per-frame
    /// element rebuild.
    pub fn group_ui(&self, section: &str) -> Rc<RefCell<SidebarGroupUi>> {
        self.sidebar_group_ui
            .borrow_mut()
            .entry(section.to_string())
            .or_default()
            .clone()
    }

    /// Whether the onboarding step on screen has an answer worth advancing
    /// with. Mirrors [`crate::state::UiState::onboarding_can_advance`] for the
    /// element tree, which only sees the snapshot.
    pub fn onboarding_can_advance(&self) -> bool {
        match self.onboarding_step {
            0 => !self.onboarding_usage.trim().is_empty(),
            1 => !self.onboarding_name.trim().is_empty(),
            _ => true,
        }
    }

    /// The newest recorded run for `workflow_id`, if any.
    pub fn latest_run(&self, workflow_id: &str) -> Option<&WorkflowRunEntry> {
        self.workflow_runs
            .iter()
            .find(|run| run.workflow_id == workflow_id)
    }
}

/// Plain snapshot of the AI domain state (vault + MCP connectors) used to
/// build the auxiliary panels. Owned by the host app.
#[derive(Clone, Debug)]
pub struct AiSnapshot {
    pub connectors_open: bool,
    pub vault_open: bool,
    pub vault_unlocked: bool,
    pub vault_secrets: Vec<VaultSecretEntry>,
    pub vault_unlock_draft: String,
    pub vault_new_key: String,
    pub vault_new_value: String,
    pub vault_error: Option<String>,
    pub connector_search: String,
    pub connectors: Vec<McpServerEntry>,
    pub install_open: bool,
    pub install_editing_id: Option<String>,
    pub install_name: String,
    pub install_source: String,
    pub install_source_value: String,
    pub install_search_query: String,
    pub install_search_results: Vec<McpSearchEntry>,
    pub install_selected_secrets: Vec<String>,
    pub install_error: Option<String>,
    pub installing: bool,
}

/// A single session/run shown in the per-project observability panel.
#[derive(Clone, Debug)]
pub struct ProjectSessionEntry {
    pub session_id: String,
    pub medium: String,
    pub created_at: String,
    pub status: String,
}

/// A project group in the projects panel: its sessions and a "what's running"
/// status derived from the project's tasks.
#[derive(Clone, Debug)]
pub struct ProjectEntry {
    pub project_id: String,
    pub directory: String,
    pub status: String,
    pub sessions: Vec<ProjectSessionEntry>,
}

/// Plain snapshot of the per-project observability panel. Owned by the host
/// app and rebuilt from [`crate::projects::ProjectsState`] every frame.
#[derive(Clone, Debug)]
pub struct ProjectsSnapshot {
    pub projects: Vec<ProjectEntry>,
}

/// A session leaf in the environment tree: one run scoped to a project on a
/// medium. `path` is the working directory the turn runs in (and the active
/// pane's cwd is set to it when the session is chosen).
#[derive(Clone, Debug)]
pub struct MediaSession {
    pub id: String,
    pub label: String,
    pub path: String,
}

/// A project branch in the environment tree, holding the sessions that run on
/// that project through the parent medium.
#[derive(Clone, Debug)]
pub struct MediaProject {
    pub id: String,
    pub label: String,
    pub sessions: Vec<MediaSession>,
}

/// A top-level medium node in the environment tree (Local, VM, Remote worker,
/// Browser, Container), each expandable to its projects, each project
/// expandable to its sessions. `id` is the [`goble_harness_types::MediumId`]
/// string carried on the turn.
#[derive(Clone, Debug)]
pub struct MediaNode {
    pub kind: MediumKind,
    pub id: String,
    pub label: String,
    pub projects: Vec<MediaProject>,
}

/// Plain snapshot of the environment-tree selector state. Owned by the host
/// app and rebuilt from [`crate::media::MediaState`] every frame.
#[derive(Clone, Debug)]
pub struct MediaSnapshot {
    pub mediums: Vec<MediaNode>,
    /// The id of the currently selected medium.
    pub selected_medium: String,
    /// The id of the currently selected project (under the selected medium).
    pub selected_project: String,
    /// The id of the currently selected session leaf, or empty when the user
    /// has not picked one yet (the turn then runs on the pane's own session).
    pub selected_session: String,
    /// Keys of the tree branches currently expanded (medium / project nodes).
    pub expanded: Vec<String>,
}

impl UiSnapshot {
    /// 908/909: whether an Overview/search section is enabled.
    pub fn overview_section_enabled(&self, title: &str) -> bool {
        !self
            .overview_hidden_sections
            .iter()
            .any(|hidden| hidden == title)
    }
}
