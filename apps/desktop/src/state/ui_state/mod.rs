//! One pane-tree state machine: the `UiState` value and its inherent methods.
//!
//! The struct's fields are declared here; its methods live one module per
//! concern ([`refresh`], [`pane_move`], [`panes`], [`agents`], [`session`],
//! [`settings`], [`close`], [`mock`], [`spaces`], [`worker`]) as separate
//! `impl UiState` blocks, which are the same block to the compiler as one.
//! [`title`] is not one of them: the subject a conversation is named with is
//! derived from its first prompt (the model-backed title request included), not
//! held by the state machine.

use std::cell::Cell;

use super::*;

use goble_ui::elements::conversation_list_item::SidebarGroupUi;
use goble_ui::elements::LaneEdge;

use goble_core::hosts::HostEntry;

use crate::ui::settings::SettingsUiState;

mod agents;
mod artifacts;
mod chat_paging;
mod close;
mod file_find;
mod file_menu;
mod file_spotlight;
mod git_jobs;
mod harness_titles;
mod inbox;
mod mock;
mod onboarding;
mod pane_move;
mod panes;
mod preview;
mod recent;
mod refresh;
mod remote;
mod responsive;
mod reviewer;
mod session;
mod session_menu;
mod settings;
mod settings_tasks;
mod telemetry_consent;
mod ssh_window;
mod spaces;
mod title;
mod work_dock;
mod worker;
mod workspace_rows;

pub use agents::{side_question_context, PaneAgentState, TurnOutcome};
pub use file_menu::{FileMenu, FileRevertTarget};
pub use file_spotlight::{is_markdown_file, is_skill_document};
pub use inbox::{
    AnnouncementEntry, InboxItem, InboxKind, ANNOUNCEMENT_LIFETIME, ANNOUNCEMENT_STAGGER,
};
pub use onboarding::{ONBOARDING_STEPS, ONBOARDING_USAGE};
pub use pane_move::{PaneDrag, PaneDrop, PaneMove};
pub use preview::{
    MediaPreviewAction, PreviewData, PreviewKind, PreviewTabEntry, PreviewTabRecord,
    PreviewTabSnapshot,
};
pub(crate) use recent::filter_recent_files;
pub use recent::RecentScanWorker;
pub use responsive::{
    pane_slot_min_width, Responsive, PANE_MIN_WIDTH, RESPONSIVE_HYSTERESIS,
    SECONDARY_PANEL_BREAKPOINT, SIDEBAR_AUTO_COLLAPSE,
};
pub use reviewer::{review_for, DiffReviewState, DiffViewMode};
pub use session_menu::{ArchiveConfirm, SidebarRename, ToastKind, ToastNotice};
pub use ssh_window::SshWindowSession;
pub use title::{deterministic_subject, generate_and_store_title, spawn_title_generation};
pub use workspace_rows::{SidebarWorkspace, SidebarWorkspaceRename};

/// The title a conversation gets when it is created without a subject of its
/// own. It is a placeholder, not a subject: a tab whose agent holds such a
/// conversation still reads [`NEW_AGENT_TAB_LABEL`], and the conversation's
/// first prompt replaces it with a subject ([`title`]) — the model-generated
/// title when a provider answers, the deterministic topic phrase otherwise.
pub const NEW_CONVERSATION_TITLE: &str = "New conversation";

/// The label a tab whose pane holds an agent draws while that agent's
/// conversation has no subject yet. Once the conversation has one, the tab
/// reads the subject instead (see [`UiState::space_label`]).
pub const NEW_AGENT_TAB_LABEL: &str = "New Agent";

/// The reserved pane id the side panel's Agent tab owns.
///
/// The side panel is a second surface beside the pane tree, but its Agent tab
/// is a real conversation agent: it has its own store conversation (created on
/// its first prompt), its own draft, transcript, model and turn events. A
/// reserved id outside the pane tree gives it exactly the same per-pane
/// machinery ([`UiState::pane_sessions`], `pane_runtime`, `pane_chat`) without
/// appearing as a leaf, so the active pane's chat is never reused.
pub const SIDE_AGENT_PANE_ID: u64 = u64::MAX - 1;
/// The reserved pane id the right panel's Files tab reads a file under, so a
/// file opens in the panel without touching the main pane tree.
pub const SIDE_FILE_PANE_ID: u64 = u64::MAX - 2;
/// The reserved id the side panel's Subagent tab uses for the child view's
/// pane-bound actions. It is not a leaf and never enters the pane tree.
pub const SIDE_SUB_AGENT_PANE_ID: u64 = u64::MAX - 3;
/// The reserved pane id the side panel's Terminal tab owns.
///
/// The side terminal is its own daemon session, never keyed by a workspace
/// pane: closing the tab kills only this shell and can never touch the active
/// chat pane's agent shell. Keeping it outside the pane tree also means
/// converting the active pane to a remote viewer or closing it cannot take
/// the side terminal with it.
pub const SIDE_TERMINAL_PANE_ID: u64 = u64::MAX - 4;

/// The subject a fresh side-panel agent conversation starts under. It is a
/// placeholder like [`NEW_CONVERSATION_TITLE`], replaced by the first prompt's
/// subject through the same title path a pane's conversation uses.
pub const SIDE_AGENT_TITLE: &str = "New side question";

/// How much of the main conversation a Side Question carries as context, in
/// characters (roughly four per token).
///
/// The side question is answered against what was just discussed, so the most
/// recent turns are read first and the walk stops when this budget is spent.
/// The budget is deliberately a fraction of a model context window: the side
/// question needs the recent thread, not the main conversation's whole
/// lifetime, and its own exchange still has to fit beside it.
pub const SIDE_QUESTION_CONTEXT_BUDGET: usize = 16_000;

/// The longest single main-conversation message included in a Side Question's
/// context. One huge tool result must not spend the whole budget before the
/// turns around it are read.
pub const SIDE_QUESTION_CONTEXT_MESSAGE_LIMIT: usize = 2_000;

/// The name a fresh cloud agent draws while its conversation has no subject
/// yet: a viewer pane starts on the worker, and the surface that opens for it
/// says what it is about to do.
pub const NEW_CLOUD_AGENT_TITLE: &str = "New cloud agent";

/// What the composer's model control reads while no model is configured: the
/// pane's own model value stays empty — [`UiState::pane_agent_model`] reports
/// nothing chosen, which is what [`UiState::can_run_agent_turn`] decides on —
/// and only the label the view draws says what is missing.
///
/// The element that draws the label owns the words, and this is that very
/// constant re-exported, so the two cannot come to say different things.
pub use goble_ui::elements::chat_composer::MODEL_NOT_CONFIGURED;

/// The window two presses on the same tab are one gesture in, in milliseconds —
/// a double click. warp-new's own value and its own name
/// (`crates/octomusui/src/windowing/winit/event_loop/mod.rs::MULTI_CLICK_INTERVAL`).
pub const MULTI_CLICK_INTERVAL_MS: u128 = 400;

/// A run of presses on one workspace tab, counted the way warp-new counts a
/// multi-click: on the press, against the *previous press* rather than against
/// any release between them.
#[derive(Clone, Copy, Debug)]
pub struct SpacePressRun {
    pub index: usize,
    pub pressed_at: std::time::Instant,
    pub count: u32,
}

/// An open workspace tab menu: the tab it belongs to and the point the right
/// click landed on, which is where the panel hangs from.
#[derive(Clone, Copy, Debug)]
pub struct SpaceMenu {
    pub index: usize,
    pub at: goble_ui::Vector2F,
}

/// One tab in the right side panel. The panel opens on [`Overview`]; the "+"
/// menu adds the other four, and each draws the active pane's own surface.
///
/// [`Overview`]: Self::Overview
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SideTabKind {
    /// The original panel: search, the pane's real actions, its sub-agents and
    /// its background work.
    Overview,
    /// The active pane's agent chat, with its transcript and composer.
    Agent,
    /// The file the active pane shows, when that pane is a file view.
    Files,
    /// The active pane's live shell, in the panel instead of a pane leaf.
    Terminal,
    /// The active pane's live work items and their descriptions.
    TaskOutput,
    /// The active pane's working-tree review: the changed-file rail and the
    /// diff, inside the panel like Terminal and Side Question (Q).
    Review,
    /// A freshly opened, not-yet-chosen tab. It shows Overview's launcher and
    /// is replaced by the first kind chosen from it.
    NewTab,
    /// 616: the hover-opened file tab, backed by `side_file_tab`.
    FileTab,
    /// 535: the embedded browser tab (platform webview; honest placeholder
    /// when the build has no native view).
    Browser,
    /// A native photo preview. The payload is the stable id of the
    /// [`PreviewTabEntry`] this chip draws; one chip per path.
    ImagePreview(u32),
    /// A native video preview, keyed like [`Self::ImagePreview`].
    VideoPreview(u32),
    /// A spawned sub-agent's own conversation in the side panel. It is its own
    /// kind, distinct from [`Self::Agent`] (Side Question), and its chip wears
    /// the robot mark. The child it shows is `side_sub_agent_id`.
    SubAgent,
}

impl SideTabKind {
    /// The title the tab chip and the panel header draw.
    pub fn title(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Agent => "Side Question",
            Self::Files => "Files",
            Self::Terminal => "Terminal",
            Self::TaskOutput => "Task output",
            Self::Review => "Review",
            Self::NewTab => "New tab",
            Self::Browser => "Browser",
            Self::FileTab => "File",
            Self::ImagePreview(_) => "Image",
            Self::VideoPreview(_) => "Video",
            Self::SubAgent => "Subagent",
        }
    }

    /// The tab chip's glyph.
    pub fn icon(self) -> &'static str {
        match self {
            Self::Overview => "message-plus-square",
            Self::Agent => "side-question",
            Self::Files => "file",
            Self::Terminal => "terminal-square",
            Self::TaskOutput => "terminal-2",
            Self::Review => "review-file",
            Self::NewTab => "plus",
            Self::Browser => "globe",
            Self::FileTab => "file",
            Self::ImagePreview(_) => "image",
            Self::VideoPreview(_) => "video",
            Self::SubAgent => "robot",
        }
    }

    /// The preview record this chip draws, when it is a preview chip.
    pub fn preview_id(self) -> Option<u32> {
        match self {
            Self::ImagePreview(id) | Self::VideoPreview(id) => Some(id),
            _ => None,
        }
    }

    pub fn is_preview(self) -> bool {
        self.preview_id().is_some()
    }
}

/// One interaction in the right side panel's tab strip. The strip is rebuilt
/// every frame, so every callback sends a value here and the app state machine
/// answers it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SideTabAction {
    /// Make the tab at this index the panel's surface.
    Select(usize),
    /// Close the tab at this index, selecting a neighbour when it was active.
    Close(usize),
    /// Add this kind (or show it when it is already a tab).
    Add(SideTabKind),
    /// Move by this many tabs, wrapping at both ends. A horizontal swipe sends
    /// `-1` (next) or `1` (previous).
    Cycle(i32),
    /// Show or hide the inner Terminals/Background Tasks rail.
    ToggleRail,
    /// Point the Terminal tab at this terminal without adding a tab or moving
    /// the pane tree. The rail's row click sends this.
    SelectTerminal(u64),
    /// Open the Background Task Output tab on this finished/running task.
    OpenTaskOutput(String),
    /// Move the tab at the first index to the second index.
    Reorder(usize, usize),
    /// Take the Side Question conversation's transcript into a new normal
    /// conversation, open that conversation in the main panel and close the
    /// side tab.
    ContinueSideQuestion,
    /// Delete the Side Question's conversation and close its tab, returning the
    /// panel to the surface it had before.
    DeleteSideQuestion,
    /// Switch to the main conversation and reveal the turn this side question
    /// started from.
    ShowSideQuestionOrigin,
    /// Queue the side question into the MAIN composer as the blue chip.
    InsertSideQuestionIntoMain,
}

/// A request to bring one message row into view in a mounted pane. The app
/// owns it so the transcript can paint the row first and scroll it into view
/// on the next frame, then report the reveal as spent.
#[derive(Clone, Debug)]
pub struct PaneMessageReveal {
    pub pane_id: u64,
    pub reveal: goble_ui::MessageReveal,
}

/// 512: the side panel's per-conversation state. Tabs, the active tab, the
/// open/closed flag and the width/maximized flags travel with the conversation
/// rather than the window.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SidePanelConversationState {
    pub tabs: Vec<SideTabKind>,
    pub active: usize,
    pub open: bool,
    pub split_ratio: f32,
    pub maximized: bool,
    pub browser_url: String,
    /// 1015: the Browser tab's page title, kept with the conversation so
    /// switching away and back does not lose it before the page reloads.
    pub browser_title: String,
    /// 1017: the page favicon, also per conversation.
    pub browser_favicon: Option<goble_ui::platform::BrowserFavicon>,
    pub review_rail_width: f32,
    /// 848: the side file tab's tree column, per conversation.
    pub file_tree_open: bool,
    pub file_tree_width: f32,
    /// The file shown by the FileTab, per conversation.
    #[serde(default)]
    pub file_tab: Option<String>,
    /// The native photo/video tabs open in this conversation's panel. The
    /// pixels and decoder are rebuilt on restore; these records keep the chip
    /// ids and the one-tab-per-path identity.
    #[serde(default)]
    pub preview_tabs: Vec<PreviewTabRecord>,
    /// The Side Question conversation this panel owns, per conversation.
    ///
    /// A side question is a real chat of its own, but it is reached only
    /// through this panel: the id travels with the origin conversation's side
    /// panel state, so closing the panel or switching away and back restores
    /// the same question. `None` means this conversation has not asked one yet.
    #[serde(default)]
    pub side_chat_id: Option<String>,
    /// The side composer's unsent draft, per origin conversation.
    #[serde(default)]
    pub side_draft: String,
    /// The main turn this side question started from, per origin conversation.
    #[serde(default)]
    pub side_origin: Option<SideQuestionOrigin>,
}

impl Default for SidePanelConversationState {
    fn default() -> Self {
        Self {
            tabs: vec![SideTabKind::Overview],
            active: 0,
            open: false,
            split_ratio: 0.5,
            maximized: false,
            browser_url: String::new(),
            browser_title: String::new(),
            browser_favicon: None,
            review_rail_width: 0.0,
            file_tree_open: true,
            file_tree_width: 240.0,
            file_tab: None,
            preview_tabs: Vec::new(),
            side_chat_id: None,
            side_draft: String::new(),
            side_origin: None,
        }
    }
}

/// One opening/closing transition of the side panel.
///
/// The width is not animated in place: the panel's committed share
/// (`side_split_ratio`) stays what the user dragged it to, and this transition
/// carries a `0..=1` fraction of it. `0` is fully closed, `1` fully open, and
/// the frame's eased value in between is what the sheet and the topbar's panel
/// section lay the panel out at. The transition is app-owned so it survives the
/// per-frame rebuild and the frame clock can run it out.
#[derive(Clone, Copy, Debug)]
pub struct SidePanelAnimation {
    pub started: std::time::Instant,
    pub from: f32,
    pub to: f32,
}

/// How long the side panel takes to open or close: inside the owner's
/// 180–240 ms window, ease-out.
pub const SIDE_PANEL_ANIMATION: std::time::Duration = std::time::Duration::from_millis(210);

impl SidePanelAnimation {
    /// The eased fraction of the transition at `now`: ease-out cubic, so the
    /// panel moves quickly at first and settles into its final width.
    pub fn fraction_at(&self, now: std::time::Instant) -> f32 {
        let elapsed = now.saturating_duration_since(self.started).as_secs_f32();
        let total = SIDE_PANEL_ANIMATION.as_secs_f32().max(f32::EPSILON);
        let t = (elapsed / total).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - t) * (1.0 - t) * (1.0 - t);
        self.from + (self.to - self.from) * eased
    }
}

/// Deterministic counters for refresh work, so tests and benchmarks can show
/// what a streaming delta reads and redraws without timing flakiness.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RefreshWorkCounters {
    /// Calls to the full sidebar rebuild ([`UiState::refresh_conversations`]).
    pub full_conversation_refreshes: usize,
    /// Scoped refreshes of the one conversation a live event named.
    pub scoped_conversation_refreshes: usize,
    /// Calls to [`UiState::refresh_pane`] and its scoped variant.
    pub pane_refreshes: usize,
    /// Store reads of a pane's transcript page.
    pub pane_page_reads: usize,
    /// Store reads of a conversation's messages for its sidebar preview.
    pub conversation_preview_reads: usize,
    /// Calls to [`UiState::refresh_artifacts`].
    pub artifact_refreshes: usize,
}

pub struct UiState {
    pub current_tab: AppTab,
    pub conversations: Vec<ConversationEntry>,
    pub selected_id: Option<String>,
    /// Conversations the reader has opened in this session: a finished turn
    /// only earns DSH's green "unread" dot until the conversation is opened.
    pub read_conversations: std::collections::HashSet<String>,
    /// 772: per-window conversation/view history for the topbar arrows.
    pub nav_back: Vec<String>,
    pub nav_forward: Vec<String>,
    nav_navigating: bool,
    pub search_query: String,
    pub search_focused: bool,
    /// The sidebar search field's insertion point. The element tree is rebuilt
    /// every frame, so the caret lives here; it is reset to the end whenever
    /// the app writes a query the field did not type itself.
    pub sidebar_search_caret: Rc<RefCell<usize>>,
    pub new_conversation_draft: String,
    pub create_focused: bool,
    pub chat_messages: SharedTranscript,
    /// A suspended agent question, rendered inline at the end of the transcript.
    /// Set from the `chat:ask_user` event and re-read from the store so it
    /// survives a refresh or app restart.
    pub pending_ask: Option<AskUserUi>,
    /// Whether each conversation's queued-messages card is collapsed. Keyed by
    /// the conversation id, so folding it in one conversation leaves another
    /// expanded; an absent entry is the expanded default.
    pub queued_messages_collapsed: HashMap<String, bool>,
    /// The main-conversation turn the open Side Question started from. It is
    /// captured on the side question's first send and reset with the side
    /// conversation, so a later side question never inherits a stale origin.
    pub side_question_origin: Option<SideQuestionOrigin>,
    /// Side Questions queued into a MAIN composer, keyed by the conversation
    /// they were inserted into. A chip is never a draft: it is dropped on send
    /// or dismiss and never appears in an unrelated conversation.
    pub side_inserts: HashMap<String, SideInsert>,
    /// The message row a pane should reveal after it has painted it (Show).
    /// The transcript reports `applied`, and the next rebuild clears it.
    pub reveal_request: Option<PaneMessageReveal>,
    pub composer_draft: String,
    pub composer_focused: bool,
    /// AF: the Side Question composer's own focus, independent of the active
    /// pane's composer.
    pub side_composer_focused: bool,
    /// Model choices shown in the composer's model dropdown.
    pub models: Vec<String>,
    /// The same models grouped the way the model tray lists them: one column
    /// per provider the configuration declares models for, each with the
    /// thinking levels its harness runs them at. Read from the desktop's
    /// catalog, so the tray shows what a turn can actually run.
    pub model_groups: Vec<goble_desktop_service::ModelGroup>,
    /// T3-style integration snapshots (Antigravity and the CLI integrations):
    /// detection, auth, models and config path, loaded once per settings/model
    /// refresh rather than per frame.
    pub integrations: Vec<goble_core::integration::IntegrationSnapshot>,
    /// The harness's own composer catalog: the commands and skills a draft can
    /// list, and the models it runs with their thinking levels. Read from the
    /// desktop, so the composer lists what the harness advertises instead of a
    /// table kept here.
    pub composer_catalog: goble_harness_types::HarnessCatalog,
    /// Currently selected model (shown as the composer's model label).
    pub selected_model: String,
    /// Harnesses the composer can route a turn to (native only in this build).
    pub harnesses: Vec<HarnessEntry>,
    /// The harness the active pane routes turns to (default `internal`).
    pub selected_harness: String,
    /// App-owned open flag for the composer model menu.
    pub model_menu_open: Rc<RefCell<bool>>,
    /// App-owned open flags for the composer harness / dir / branch menus.
    pub harness_menu_open: Rc<RefCell<bool>>,
    pub dir_menu_open: Rc<RefCell<bool>>,
    /// The shell-bar composer's directory tray scroll offset, app-owned beside
    /// its open flag so a deep directory keeps the position the wheel left it.
    pub dir_menu_scroll: PanelScroll,
    pub branch_menu_open: Rc<RefCell<bool>>,
    /// The git branch of the active pane's working directory (best-effort,
    /// read from `.git/HEAD`). Shown as the composer's branch pill when set.
    pub composer_branch: String,
    pub agent_name: String,
    pub agent_busy: bool,
    /// Whether the agent auto-approves `ask_user` questions (skip the ask).
    pub auto_approve: bool,
    /// Whether the agent runs with agent teamwork enabled. The model popover's
    /// first-level switch edits this and the settings store persists it.
    pub agent_teamwork: bool,
    /// The app-wide command-approval policy. A change here is written to the
    /// store and copied into every pane, so the composer, the proposal path and
    /// a restart all read the same mode.
    pub approval_mode: ApprovalMode,
    /// Programs a prior "always allow" decision put in the app-wide policy.
    /// A later proposal whose command starts with one runs without asking.
    pub approval_allowlist: Vec<String>,
    /// Programs a prior "allow in this conversation" decision put in a pane's
    /// policy, keyed by pane id. Kept apart from the global list so one
    /// conversation's grant never leaks into another's.
    pub pane_approval_allowlist: std::collections::HashMap<u64, Vec<String>>,
    /// Whether the first-run onboarding overlay is up.
    pub onboarding_open: bool,
    /// Which of the three onboarding steps is up: usage, name, telemetry.
    pub onboarding_step: usize,
    /// The usage card the onboarding flow has selected (`work`, `personal`,
    /// `learning`), empty until one is picked.
    pub onboarding_usage: String,
    /// The friendly name being typed in onboarding, before it is committed.
    pub onboarding_name: String,
    /// Whether the onboarding consent step is set to share. Applied only when
    /// the flow finishes.
    pub onboarding_share: bool,
    /// The telemetry consent in force, as the profile page draws it.
    pub share_telemetry: bool,
    /// A telemetry handle injected by tests. `None` uses the process-wide
    /// handle installed by `main`, so every settings/onboarding path exercises
    /// the real consent without tests fighting over process global state.
    pub telemetry_override: Option<std::sync::Arc<goble_telemetry::Telemetry>>,
    /// The default model the profile page shows and changes.
    pub settings_default_model: String,
    pub right_sidebar_open: bool,
    /// Whether the agent/window is currently fullscreen (borderless). Lives in
    /// app state so it survives the per-frame element rebuild.
    pub fullscreen: bool,
    /// The sub-agent child views open in a pane, keyed by pane id: the child's
    /// own conversation shown in the pane, entered from the parent transcript's
    /// row ([`UiState::open_sub_agent`]) and left again with Esc
    /// ([`UiState::close_sub_agent_view`]).
    pub sub_agent_views: HashMap<u64, SubAgentChildView>,
    /// The sub-agent child view open in the SIDE PANEL's Subagent tab. It is
    /// one surface, like every side tab: opening another child replaces the
    /// view and focuses the one tab.
    pub side_sub_agent_view: Option<SubAgentChildView>,
    /// The Subagent tab's own scroll, independent of the active pane's
    /// transcript so reading a child never moves the parent.
    pub side_sub_agent_scroll: Rc<RefCell<ScrollState>>,
    /// Whether each group of an agent pane's work dock is open, keyed by
    /// [`goble_ui::WorkSection::key`]. An absent key is an open group, so a
    /// section the user never folded lists its rows. Shared with the UI so a
    /// fold survives the per-frame element rebuild.
    pub work_dock_open: Rc<RefCell<HashMap<String, bool>>>,
    /// Whether each group of the work dock has revealed the rows behind
    /// `show N more`, keyed the same way.
    pub work_dock_show_all: Rc<RefCell<HashMap<String, bool>>>,
    /// The pane drawn over the whole panes space, if any. Lives in app state so
    /// it survives the per-frame element rebuild; `None` is the tree's own
    /// layout. A pane id from another space simply does not match, so the
    /// expansion is per-space without being stored per-space.
    pub maximized_pane: Option<u64>,
    /// Per-terminal-block filter state (open flag + selected filter), keyed by
    /// the block's content key. Shared with the UI so the filter tray's open
    /// state + selection survive the per-frame element rebuild.
    pub terminal_filters: Rc<RefCell<HashMap<String, TerminalFilter>>>,
    /// Per-reasoning-row collapsed/expanded state, keyed by the row's
    /// `<conversation>:<step>` key. Shared with the UI so a row the user
    /// expanded stays expanded across the per-frame element rebuild.
    pub reasoning_expanded: Rc<RefCell<HashMap<String, bool>>>,
    /// Per-tool-call three-state fold (`Collapsed -> Truncated -> Expanded`),
    /// keyed by the call's id. Shared with the UI next to `reasoning_expanded`
    /// so a call the user folded stays folded across the per-frame rebuild.
    pub tool_fold: Rc<RefCell<HashMap<String, ToolDisplayMode>>>,
    /// Per-transcript-card fold (questions, a terminal command, the work
    /// thread), keyed by the card's own `key`. Shared with the UI so a card the
    /// user opened stays open across the per-frame rebuild.
    pub card_fold: Rc<RefCell<HashMap<String, bool>>>,
    /// App-owned fold per completed turn, keyed by the turn's first store
    /// message id. The transcript draws a folded turn as one batch row.
    pub turn_fold: Rc<RefCell<HashMap<String, bool>>>,
    /// App-owned per-message render cache: a streaming delta rebuilds only the
    /// row whose revision changed, not every loaded message.
    pub chat_row_cache: Rc<RefCell<goble_ui::elements::ChatRowCache>>,
    /// Paged history per conversation: the loaded window's cursor, whether the
    /// store has older rows, and the sentinel's idle/loading/error status.
    pub chat_pages: HashMap<String, ChatPageState>,
    /// Remembered reading position per conversation, so returning to a
    /// conversation restores where the reader was rather than jumping to the
    /// tail.
    pub conversation_scroll: HashMap<String, ChatScrollMemory>,
    /// The tool row (a chain's header, keyed by its group key) the pointer is
    /// over, reported by the row's own paint. The next frame reads it to draw
    /// the row's arrow and its white label without a hover band behind it.
    pub tool_hover: Rc<RefCell<Option<String>>>,
    /// The inline credential card the keyboard focused, by the request tool
    /// call's id. App-owned so Tab focus survives the per-frame rebuild.
    pub credential_focus: Rc<RefCell<Option<String>>>,
    /// Whole-transcript terminal filter (open flag + selected filter) per pane,
    /// so the filter bar of one pty/agent pane does not open in its sibling.
    pub terminal_global_filters: HashMap<u64, TerminalFilter>,
    pub crons_open: bool,
    /// The workflow-runs views open in a pane, keyed by pane id: the ledger's
    /// runs shown in the pane itself, entered from the work dock's workflow row
    /// or the workflow toggle ([`UiState::open_workflow_view`]) and left with
    /// Esc ([`UiState::close_workflow_view`]).
    pub workflow_views: HashMap<u64, WorkflowView>,
    /// Whether the keyboard shortcuts panel is up.
    pub shortcuts_help_open: bool,
    /// The shortcuts panel's filter text, and the row it highlights — an index
    /// into the rows the filter leaves. Both survive the per-frame tree rebuild
    /// and both reset when the panel is opened.
    pub shortcuts_help_filter: String,
    pub shortcuts_help_index: usize,
    /// Scroll offset of the shortcuts panel's list, so a filtered list keeps
    /// the place the keyboard scrolled it to across the per-frame rebuild.
    pub shortcuts_help_scroll: Rc<RefCell<ScrollState>>,
    pub crons: Vec<CronEntry>,
    /// Harness workflows (real daemon workflow store).
    pub workflows: Vec<WorkflowEntry>,
    /// Workflow runs, newest first (real `workflow_runs` ledger): live runs as
    /// the service records them at start, and settled ones.
    pub workflow_runs: Vec<WorkflowRunEntry>,
    /// Executions from the daemon execution ledger (real data).
    pub executions: Vec<ExecutionEntry>,
    /// Durable tasks from the persistence layer (real data).
    pub tasks: Vec<TaskEntry>,
    /// Chronological records derived from execution/session/task data.
    pub timeline: Vec<TimelineEntry>,
    /// Cost rows derived from real execution/usage records.
    pub costs: Vec<CostEntry>,
    pub settings_profile_name: String,
    pub settings_dark_mode: bool,
    pub settings_llm_provider: String,
    pub settings_llm_model: String,
    pub settings_llm_api_key: String,
    /// Human label for where that key came from (environment/config/store).
    pub llm_credential_source: Option<String>,
    pub settings_llm_base_url: String,
    pub settings_llm_temperature: String,
    pub settings_workers: Vec<(String, String, String, bool)>,
    /// The settings tab's own state: the file projection, the keyboard's
    /// position, the field drafts and the dialogs. One field, not a field per
    /// row; the pages live in `ui::settings`.
    pub settings: crate::ui::settings::SharedSettings,
    /// The update checker, when this build knows a release host. `None` keeps
    /// the Updates section written but inert: a build with nowhere to check
    /// opens no sockets and offers no install.
    pub update: Option<std::sync::Arc<crate::update::UpdateService>>,
    /// What that checker last published, refreshed from it on every rebuild so
    /// the page reads one frame behind the worker thread.
    pub update_view: crate::update::UpdateView,
    /// Whether the rich input uses modal (vim) editing. Persisted in the store
    /// as `vim_mode`; each pane keeps its own mode/registers in
    /// [`PaneControls::vim`].
    pub vim_mode: bool,
    /// Whether closing a file pane with unsaved edits saves the buffer first.
    /// Persisted as `auto_save_on_close`; off asks the user at the close.
    pub auto_save_on_close: bool,
    /// Whether code in the diff and standalone file views wraps long lines.
    /// One app-wide choice shared by both surfaces and persisted as
    /// `word_wrap`; on by default so diffs and file views open wrapped.
    pub word_wrap: bool,
    /// Settings → Appearance → Chat Layout: the conversation column width.
    /// Persisted as `[app] conversation_width`.
    pub conversation_width: crate::ui::settings::state::ConversationWidth,
    /// Settings → Appearance → Chat Layout: show the context-window/quota
    /// indicator beside the composer's send button.
    pub context_quota_indicator: bool,
    /// Settings → Appearance → Accessibility: optimize the interface and
    /// terminal output for screen readers.
    pub screen_reader_mode: bool,
    /// The pane a close is waiting on: a file view whose buffer is dirty and
    /// the user has not answered "save?" yet. The close dialog reads this.
    pub pending_close_pane: Option<u64>,
    /// The one file chip a close is waiting on, as `(pane, path)`. Closing a
    /// chip asks only about that file, so the pane and its other files stay.
    pub pending_close_file: Option<(u64, String)>,
    /// The tokens each conversation has spent, keyed by conversation id, summed
    /// from the provider-reported usage of its own model calls (`chat:usage`).
    /// Accounting only; nothing here is a price.
    pub conversation_usage: HashMap<String, goble_ui::TokenUsage>,
    /// The most recent model call's reported usage per conversation, and how
    /// many calls have reported one. The usage dialog shows the last call
    /// beside the session total; the host reports per call, not per turn.
    pub conversation_last_usage: HashMap<String, goble_ui::TokenUsage>,
    pub conversation_usage_calls: HashMap<String, u64>,
    /// The latest provider-reported prompt size per conversation, persisted in
    /// the store and updated by every live `chat:usage` event. The composer
    /// context ring reads this against the model's configured window.
    pub conversation_context_input: HashMap<String, u64>,
    /// The latest model request's estimated system/tools/messages composition
    /// per conversation, updated by `chat:context` and loaded from the store on
    /// restore; the context popover's breakdown rows and bar segments read it.
    pub conversation_context_breakdown: HashMap<String, goble_core::llm::ContextBreakdown>,
    /// Each configured model's declared context window, keyed by both its
    /// slug and model id. The composer's context ring reads the same window
    /// the turn compactor does, and unknown/unconfigured models stay absent.
    pub model_context_windows: HashMap<String, u64>,
    /// Custom theme color overrides as `#rrggbb` hex, set via the color wheel
    /// pickers in Settings→Appearance. `None` uses the theme's built-in color.
    pub theme_primary: Option<String>,
    pub theme_secondary: Option<String>,
    pub theme_accent: Option<String>,
    pub theme_bg: Option<String>,
    pub theme_surface: Option<String>,
    /// The preset palette in force (`ThemePreset::key`), or `None` for the
    /// Default base the dark-mode switch styles.
    pub theme_preset: Option<String>,
    /// Which theme channel the single color wheel in Settings→Appearance edits.
    pub theme_color_target: crate::ui::color_picker::ColorTarget,
    /// Active color-wheel drag (which region), owned here so the per-frame
    /// element rebuild keeps the drag alive.
    pub theme_color_drag: Rc<RefCell<Option<crate::ui::color_picker::ColorPickerDrag>>>,
    /// First-run: whether the "configure a model key" banner is shown in chat.
    pub show_llm_key_banner: bool,
    /// First-run: whether the "local or remote workspace?" choice is shown.
    pub show_workspace_choice: bool,
    /// First-run routing decision once the user picks Local or Remote.
    pub workspace_routing: Option<WorkspaceRouting>,
    /// Settings → Agent & Approval: the `[remote_agents.<name>]` tables read
    /// from the config, refreshed at startup and by the page's reload row.
    pub remote_agents: Vec<RemoteAgentEntry>,
    /// `[remote] mode`: a sandbox platform, or a gateway server.
    pub remote_mode: goble_core::config::RemoteMode,
    /// `[remote] gateway_url`, as configured.
    pub remote_gateway_url: String,
    /// `[remote] worker_token`, as configured. Stored beside the URL so the
    /// form on the page can show what is already there.
    pub remote_gateway_token: String,
    /// Settings → Agent & Approval: the `config.toml` that holds `[remote]`
    /// and `[remote_agents.*]`, named on the page so the configuration has a
    /// visible home.
    pub remote_config_path: String,
    /// What the last cloud-agent deploy reported: the row above says a worker
    /// is being shipped, or names the sandbox it landed in, or why it stopped.
    pub remote_deploy: RemoteDeploy,
    /// First-run: whether the model-provider dialog is open over the chat.
    pub llm_dialog_open: bool,
    /// Editable model-provider form values + focus, held here so text/focus
    /// survive the per-frame element rebuild while the dialog is open.
    pub llm_dialog_provider: Rc<RefCell<String>>,
    pub llm_dialog_model: Rc<RefCell<String>>,
    pub llm_dialog_api_key: Rc<RefCell<String>>,
    pub llm_dialog_base_url: Rc<RefCell<String>>,
    pub llm_dialog_temperature: Rc<RefCell<String>>,
    pub llm_dialog_focus: Rc<RefCell<Option<LlmFormField>>>,
    pub sidebar_width: f32,
    pub sidebar_dragging: bool,
    pub sidebar_drag_origin_x: f32,
    pub sidebar_drag_start_width: f32,
    /// The right side panel's share of the content width while it is open and
    /// unmaximized: the panel gets `side_split_ratio` of the width the left
    /// sidebar leaves, the main card gets the rest. `0.5` is the equal split.
    ///
    /// Persisted with the pane layout (`PersistedPaneState::side_split_ratio`,
    /// clamped to `0.25..=0.75` on restore), so the split the user dragged
    /// survives a restart. The value lives in app state (not the frame) so a
    /// drag survives the per-frame element rebuild, and it is restored across
    /// per-frame rebuilds and pane/space switches in one run.
    pub side_split_ratio: f32,
    /// The live opening/closing animation of the side panel, if one is running.
    /// The panel's width is the resolved split share scaled by the eased
    /// `0..=1` fraction this animation carries; it lives in app state so the
    /// per-frame element rebuild can keep the width travelling.
    pub side_panel_anim: Option<SidePanelAnimation>,
    /// Whether the shared main/side-panel boundary is being dragged. Carried in
    /// app state so the per-frame element rebuild keeps the drag alive.
    pub side_split_dragging: bool,
    /// The user's committed content width, per pane: the pane whose invisible
    /// content-lane edge they dragged lays its content out at that width
    /// (clamped into the pane by the lane's own resolver every frame). A pane
    /// with no entry keeps the lane's aspect-ratio width (64% of the pane's own
    /// width, clamped). Entries are pruned with the pane (`forget_pane`).
    pub content_lane_prefs: HashMap<u64, f32>,
    /// Which pane owns the live content-lane drag, if one is in flight. Only
    /// that pane's lane draws the accent handle line and takes the captured
    /// moves; the move/end handlers write only its preference, so dragging one
    /// pane never resizes its siblings.
    pub content_lane_drag_pane: Option<u64>,
    /// Whether the content lane's invisible edge is being dragged. Carried in
    /// app state so the per-frame element rebuild keeps the drag alive.
    pub content_lane_dragging: bool,
    /// The edge being dragged, so the lane draws its accent handle line there.
    pub content_lane_drag_edge: Option<LaneEdge>,
    /// Where that drag's pointer press landed, the content width and the
    /// available column it started from: the move handler widens the lane by
    /// twice the pointer's travel from here, so a press on the strip does not
    /// jump the width. The drag is symmetric about the centre, so the edge's
    /// direction is the pointer-delta sign.
    pub content_lane_drag_origin_x: f32,
    pub content_lane_drag_start_width: f32,
    pub content_lane_drag_column: f32,
    /// The preference the drag started from, and whether the pointer actually
    /// moved: a click that grabs a handle without dragging must leave the
    /// width axis exactly as it was instead of committing a preference.
    pub content_lane_drag_start_pref: Option<f32>,
    pub content_lane_drag_moved: bool,
    /// Whether the left conversation sidebar is shown. Toggled by the topbar's
    /// sidebar button; the main area fills the window when it is hidden.
    pub sidebar_visible: bool,
    /// 832: the app-owned width transition for the sidebar. `Some` while the
    /// sidebar is collapsing/expanding, so the sheet's left inset and the
    /// sidebar column move together instead of jumping.
    pub sidebar_anim: Option<SidePanelAnimation>,
    /// The responsive layout's decisions for the frame being built (see
    /// [`responsive`]): the sidebar auto-collapse, the secondary panels leaving
    /// the view, and the focused-pane fallback. Recomputed every frame from the
    /// measured window width before the snapshot is taken.
    pub responsive: Responsive,
    /// The narrow side of the sidebar auto-collapse breakpoint on the last
    /// frame: the hysteresis memory, and what detects the crossing that drops a
    /// manual re-expand override.
    pub responsive_narrow: bool,
    /// The user re-expanded the auto-collapsed sidebar below the breakpoint
    /// (DeepSeek Harness's `narrowExpanded`): the preference is untouched, so
    /// growing the window restores the pre-squeeze layout. Cleared at the next
    /// breakpoint crossing.
    pub sidebar_narrow_expanded: bool,
    /// The window width the responsive decisions were last computed from, so a
    /// manual sidebar toggle inside a breakpoint can re-solve them immediately
    /// (the next frame re-measures anyway).
    pub responsive_width: f32,
    /// Whether the sidebar's conversation list shows every conversation. While
    /// false only a few cards are drawn, followed by a "View all" button.
    pub conversations_expanded: bool,
    /// Which of the sidebar's views is showing: the conversations list, the
    /// project explorer or global search.
    pub sidebar_view: SidebarView,
    /// Conversations the user starred, by id. They are collected at the top of
    /// the sidebar and marked on their own cards.
    pub starred_conversations: HashSet<String>,
    /// The sidebar sections the user collapsed, by key: `starred`, or
    /// `folder:<name>` for one of the conversation folders.
    pub collapsed_sections: HashSet<String>,
    /// The directories the project explorer has open, by absolute path.
    pub explorer_expanded: HashSet<String>,
    /// The explorer row under the pointer, by path, shared with the tree so its
    /// hover-dependent colour survives the per-frame element rebuild — hover
    /// itself is read at paint time, so the row styles one frame after the
    /// pointer reaches it.
    pub explorer_hover: Rc<RefCell<Option<String>>>,
    /// The Review files-rail row under the pointer, by path, shared with the
    /// rail so its hover ink survives the per-frame element rebuild (1384).
    pub review_hover: Rc<RefCell<Option<String>>>,
    /// The Workspaces row under the pointer on the last frame, by key:
    /// `header:settings`, `header:new`, `action:new-conversation`,
    /// `group:<folder>` or `session:<id>`. The rows swap their trailing cluster
    /// on hover, which is a *layout* change, so hover must be known while the
    /// next frame is built — the same phase-lag contract as `explorer_hover`.
    pub sidebar_hover_row: Rc<RefCell<Option<String>>>,
    /// The Workspaces row the sidebar's keyboard focus is on, by key, or
    /// `None` when the sidebar does not hold the keyboard.
    pub sidebar_focus_row: Rc<RefCell<Option<String>>>,
    /// Whether the Workspaces header's view-options menu is open (the sliders
    /// button). Shared with the popup so it survives the rebuild.
    pub sidebar_menu_open: Rc<RefCell<bool>>,
    /// The Workspaces list's grouping choice: one flat list (`true`) or one
    /// block per project/folder (`false`, the default).
    pub sidebar_flat_list: Rc<RefCell<bool>>,
    /// The Workspaces list's order: most recent first (the default) or the
    /// user's manual order, which drag reordering writes.
    pub sidebar_recent_first: Rc<RefCell<bool>>,
    /// The Workspaces list's archived filter (hide / show / only archived
    /// rows), owned here because the view-options popup's selection must
    /// survive the per-frame rebuild.
    pub sidebar_archived_filter: Rc<RefCell<crate::ui::ArchivedFilter>>,
    /// The open "Rename conversation" dialog, if any.
    pub sidebar_rename: Option<SidebarRename>,
    /// The sidebar's durable Workspaces rows: the directories the user added
    /// with the Workspaces header's "+" (DSH's workspace list). A row that has
    /// no conversations yet is listed from here; the folder groups the sessions
    /// imply are matched to these rows by the directory's last segment.
    pub sidebar_workspaces: Vec<SidebarWorkspace>,
    /// The open "Rename workspace" dialog, if any.
    pub sidebar_workspace_rename: Option<SidebarWorkspaceRename>,
    /// Per-workspace-group tray state, shared with the rows so an open menu
    /// survives the per-frame element rebuild (the session rows' `agent_cards`
    /// is the same contract).
    pub sidebar_group_ui: Rc<RefCell<HashMap<String, Rc<RefCell<SidebarGroupUi>>>>>,
    /// The open stop-and-archive confirmation, if any.
    pub archive_confirm: Option<ArchiveConfirm>,
    /// The transient notice in the bottom-right stack, if one is up.
    pub toast: Option<ToastNotice>,
    /// When the notice above stops being drawn on its own.
    pub toast_until: Option<std::time::Instant>,
    /// Whether the bottom-right toast stack is focused/expanded independently
    /// of pointer hover (clicking it focuses it; clicking away or leaving it
    /// blurs back to the collapsed staircase).
    pub toast_stack_focused: Rc<RefCell<bool>>,
    /// Monotonic id source for the toasts, so the surface can tell one from the
    /// next.
    pub next_toast_seq: u64,
    /// The sidebar's drag-reorder gesture: the press, whether it became a drag
    /// and which row currently carries the insert marker.
    pub sidebar_drag: Rc<RefCell<goble_ui::elements::conversation_list_item::SidebarDrag>>,
    /// The user's manual order of conversations inside each group (group label
    /// to conversation ids). Session-scoped: reordering is not persisted.
    pub sidebar_session_order: Rc<RefCell<std::collections::HashMap<String, Vec<String>>>>,
    /// Global search: the query, the rows it produced and whether it has run at
    /// all. The search is run when the query changes, never per frame.
    pub global_search_query: String,
    pub global_search_rows: Vec<SearchRow>,
    pub global_search_searched: bool,
    /// Why the search has nothing to show, when that is not simply an empty
    /// result: no ripgrep on this machine, or a query ripgrep refused.
    pub global_search_error: Option<String>,
    pub global_search_focused: bool,
    /// The global search field's insertion point, held the way the sidebar
    /// search's is.
    pub global_search_caret: Rc<RefCell<usize>>,
    /// The walk behind the query, on a thread of its own: reading every file
    /// under the root is far too slow to run between two keystrokes. The field
    /// hands it the query and the frame collects the answer.
    pub global_search_worker: Rc<SearchWorker>,
    /// The quiet-period gate in front of the search worker: typing records the
    /// newest query and the frame loop starts its walk once typing rests.
    pub global_search_debounce: SearchDebounce,
    /// Scroll offset of the sidebar's conversation list (owned here so it
    /// survives the per-frame element rebuild).
    pub sidebar_scroll: Rc<RefCell<ScrollState>>,
    /// Scroll offsets of the project explorer's and the global search's lists.
    pub explorer_scroll: Rc<RefCell<ScrollState>>,
    pub global_search_scroll: Rc<RefCell<ScrollState>>,
    /// The Overview launcher's sections the user expanded with "See all", by
    /// key (`side-questions`, `background-tasks`). App-owned so the toggle
    /// survives the per-frame element rebuild: the search header is pinned and
    /// only the list under it scrolls, so a fold must not reset when the list
    /// moves.
    pub overview_expanded_sections: HashSet<String>,
    /// 1424: the Overview section whose full list/page is open, by key
    /// (`side-questions`, `background-tasks`, `artifacts`). `None` is the
    /// launcher; `Some` is the section's own scrollable page with a Back
    /// control. App-owned so the page survives the per-frame rebuild.
    pub overview_section_page: Option<String>,
    /// 1424: the row holding the Overview's keyboard focus: a "See all"
    /// control (`overview:see-all:<key>`) or the page's Back control
    /// (`overview:section-back`). Tab moves it, Enter/Space activates it.
    pub overview_focus_key: Rc<RefCell<Option<String>>>,
    /// 908: Overview sections the user unchecked in Customize Sections.
    /// Only these names are hidden; the default is every section visible.
    pub overview_hidden_sections: HashSet<String>,
    /// The Overview launcher's list scroll offset. The section list is rebuilt
    /// every frame; this keeps the user's place below the pinned search field.
    pub overview_scroll: Rc<RefCell<ScrollState>>,
    /// The Markdown documents each conversation produced, keyed by conversation
    /// id and kept oldest first. Refreshed from real files on conversation load
    /// and after an agent write, never synthesized.
    pub conversation_artifacts: HashMap<String, Vec<crate::state::Artifact>>,
    /// Which conversation wrote each real `.goble` document, keyed by the
    /// canonical file path. Two conversations can share a project directory;
    /// this is what keeps a document out of the sibling conversation's list.
    pub artifact_claims: HashMap<String, String>,
    /// Project workspaces whose artifact claims have already been rebuilt from
    /// the store, so the scan runs once per workspace per session rather than
    /// on every write.
    pub artifact_claim_workspaces: HashSet<String>,
    /// Q: the centered spotlight window opened by the topbar Search.
    pub spotlight: crate::ui::spotlight::SpotlightState,
    /// Whether the topbar workspace frame is in inline-rename mode (entered by
    /// double-clicking the tab, or from its menu's "Rename tab" row).
    pub space_rename_editing: bool,
    /// Whether the platform's chord modifier — Command on macOS, Ctrl elsewhere
    /// — is held down. While it is, every workspace tab draws its own shortcut
    /// number in its trailing slot (see `WorkspaceChip`). Not persisted: it
    /// describes the keyboard this instant, and a restart has no key down.
    pub command_held: bool,
    /// The run of presses on a workspace tab that the strip is counting: which
    /// tab, when it was pressed, and how many presses in a row this is.
    ///
    /// warp-new's own rule (`crates/octomusui/src/windowing/winit/event_loop/
    /// mod.rs::determine_click_count_and_update_button_state`): the count is
    /// read on the *press* and acted on at the release, so the time a press is
    /// held does not come out of the window between two presses. App-owned
    /// rather than a local of the per-frame actions: the element tree — and the
    /// callbacks in it — is rebuilt every frame, so a cell made with them would
    /// forget the first press before the second one arrives and the rename
    /// could never open.
    pub space_press_run: Rc<RefCell<Option<SpacePressRun>>>,
    /// The in-progress space name while renaming.
    pub space_rename_draft: String,
    /// Whether the rename field holds focus.
    pub space_rename_focused: bool,
    /// The workspace tab whose right-click menu is open, and the point the
    /// pointer was at when it opened — warp-new hangs that menu from the
    /// pointer itself (`TabContextMenuAnchor::Pointer`). `None` when no menu is
    /// open; the menu element is built for the frame this names, and a press
    /// outside its panel clears it (`on_space_menu_close`), because only the app
    /// outlives the frame that press happened in.
    pub space_menu: Rc<RefCell<Option<SpaceMenu>>>,
    /// The file row/card context menu that is open, if any: the path it acts
    /// on and the point it hangs from. App-owned because the tree is rebuilt
    /// every frame.
    pub file_menu: Rc<RefCell<Option<FileMenu>>>,
    /// In-flight desktop git jobs, with their pane/window cancellation flags.
    pub(crate) git_jobs: Rc<RefCell<crate::git_process::GitJobRegistry>>,
    /// Background git tasks whose results the frame loop folds in before the
    /// snapshot reads pane paths and the open file menu.
    pub(crate) git_tasks: git_jobs::GitTaskState,
    /// Background Settings test/discovery probes; the frame loop folds their
    /// answers into the page state.
    pub(crate) settings_tasks: settings_tasks::SettingsTasks,
    /// Per-card interaction state (hover / delete menu), owned here so it
    /// survives the per-frame element rebuild. Keyed by conversation id.
    pub agent_cards: HashMap<String, Rc<RefCell<AgentCardUi>>>,
    /// Hover flag for the sidebar's "New conversation" row, owned here so the row
    /// highlight survives the per-frame element rebuild.
    pub new_agent_hover: Rc<RefCell<bool>>,
    /// Multiple "spaces" (warp-new style): each is a pane tree shown as a tab
    /// in the top bar. `active_space` selects the one currently rendered.
    pub spaces: Vec<Space>,
    pub active_space: usize,
    /// Hovered space tab index (app state so the highlight survives the
    /// per-frame element rebuild).
    pub space_hover: Option<usize>,
    /// Space tab currently pressed (MouseDown), used to detect a drag start.
    pub space_press: Option<usize>,
    /// Where that press landed, in window coordinates: the drag starts only
    /// once the pointer has travelled away from it, so a click that wobbles a
    /// pixel still selects.
    pub space_press_at: Option<goble_ui::Vector2F>,
    /// Space tab currently being dragged (reordering in progress).
    pub space_drag: Option<usize>,
    /// The pane lifted out of its grid toward the topbar's tab strip (dropped
    /// there, it becomes a tab of its own). Owned here because the element tree
    /// is rebuilt every frame, so the drag has to survive the rebuild.
    pub pane_drag: Option<PaneDrag>,
    /// The bounds each pane leaf was drawn at on the last frame, in window
    /// coordinates, keyed by pane id. Written while the panes paint; read by
    /// the drag handlers, which have to know what pane the pointer is over and
    /// where the drop ghost belongs. A pane the last frame did not draw has no
    /// entry, so it cannot be a drop target.
    pub pane_bounds: Rc<RefCell<HashMap<u64, goble_ui::geometry::RectF>>>,
    /// Monotonic id counter so new panes never collision with existing ones.
    pub next_pane_id: u64,
    /// The leaf pane currently focused (target for splits/closes, highlighted).
    pub active_pane_id: u64,
    /// The split node currently being dragged, if any.
    pub dragging_pane_id: Option<u64>,
    /// The current working path shown in the composer.
    pub composer_path: String,
    /// Per-pane hover flags (keyed by pane id) so pane-header hover survives
    /// the per-frame element rebuild.
    pub pane_hover: HashMap<u64, Rc<RefCell<bool>>>,
    /// Per-pane conversation identity + composer draft + cwd. Keyed by pane id;
    /// every chat leaf pane has an entry so it is an independent session.
    pub pane_sessions: HashMap<u64, PaneSession>,
    /// Runtime per-pane transcript/ask/queued/busy state (not persisted).
    pub pane_runtime: HashMap<u64, PaneRuntime>,
    /// Deterministic counters for refresh work (tests/benchmarks). Zeroed by
    /// [`Self::reset_refresh_work`] before a measured sequence.
    pub refresh_work: RefreshWorkCounters,
    /// Per-pane viewer sessions, keyed by pane id: which worker the pane's
    /// conversation runs on and how that connection stands. An entry exists for
    /// a viewer pane (a [`crate::ui::PaneKind::Worker`] leaf) and for no other
    /// kind — a pane that leaves viewer shape drops its entry, because it no
    /// longer has a connection to report. Not persisted: which worker a routing
    /// resolves to is the worker pool's answer, re-resolved when the pane adopts
    /// the routing again.
    pub pane_workers: HashMap<u64, WorkerSession>,
    /// Per-pane SSH bindings, keyed by pane id and persisted with the layout.
    /// A saved-host pane keeps its host name here so its session chip and the
    /// reconnect offer survive a restart; a pane the user moved with a typed
    /// `ssh` line keeps the resolved session.
    pub pane_ssh: HashMap<u64, SshPaneBinding>,
    /// The sidebar chat a pane's CLI harness conversation was registered under,
    /// keyed by pane id and harness id: a harness launched in a pane opens one
    /// conversation in the sidebar, and launching the same harness there again
    /// returns to that conversation instead of stacking a duplicate.
    pub harness_chats: HashMap<(u64, String), String>,
    /// What the harness's own session store answered when a conversation still
    /// named for its harness was looked up, keyed by conversation id: the title
    /// it offered, or the empty string when it offered none. The store is the
    /// filesystem, so a conversation is looked at once per run rather than on
    /// every sidebar rebuild; see [`UiState::refresh_conversations`].
    pub harness_title_attempts: HashMap<String, String>,
    /// The harness conversations whose card was named from the session the
    /// conversation owns, by conversation id. A conversation with a session is
    /// named from that session once per run; the set keeps the store from being
    /// read again on every sidebar rebuild.
    pub harness_session_titles: std::collections::HashSet<String>,
    /// SQLite-backed harness title/session lookups run on this worker so the
    /// `sqlite3` helper never blocks the UI refresh path.
    pub(crate) harness_title_worker: harness_titles::HarnessTitleWorker,
    /// The saved hosts read from `~/.goble/hosts.toml`, in file order. Filled
    /// when the host picker opens, never while the window draws.
    pub ssh_host_entries: Vec<HostEntry>,
    /// Whether the Cmd+Shift+N host picker is up and the row it highlights.
    pub ssh_host_picker_open: bool,
    pub ssh_host_picker_index: usize,
    /// The "Open SSH Host" overlay opened from the Workspaces "+" menu: its
    /// draft target, focus, chosen config, parsed hosts and honest error.
    pub ssh_target_open: bool,
    pub ssh_target_draft: String,
    pub ssh_target_focused: bool,
    pub ssh_config_path: String,
    pub ssh_config_hosts: Vec<goble_core::ssh_hosts::SshHost>,
    /// Whether the config above has been read at least once. The composer's
    /// SSH submenu reads it lazily; this keeps an empty config from being
    /// reparsed on every frame.
    pub ssh_config_hosts_loaded: bool,
    /// Recently chosen SSH host aliases, most recent first. The composer's SSH
    /// submenu draws its "Recent" group from this and writes it through the
    /// `ui.ssh_recents` setting so it survives a restart.
    pub ssh_recent_hosts: Vec<String>,
    pub ssh_target_error: Option<String>,
    /// The remote SSH window's own session, when this window was opened for an
    /// SSH host. `None` in a local (This Computer) window.
    pub ssh_window: Option<SshWindowSession>,
    /// Remote agent turns this window started, keyed by the worker trace id:
    /// `(pane_id, conversation_id)`, so worker events route back to the pane.
    pub remote_traces: HashMap<String, (u64, String)>,
    /// Streaming assistant text accumulated from remote `AssistantDelta`
    /// frames, keyed by trace id, flushed when the turn's final reply lands.
    pub remote_streaming: HashMap<String, String>,
    /// The single interchangeable status line the main-window "Open SSH Host"
    /// overlay shows while a connection is being prepared (`Preparing SSH
    /// connection…` → `Installing Goble to remote host…` → `Starting Goble
    /// server on remote…` → `Connected` / error). `None` when idle.
    pub ssh_connect_progress: Option<crate::ssh_remote::SshConnectionState>,
    /// The status-file channel shared with the launched remote window process
    /// (only set by the real launcher; tests/previews drive the state above).
    pub ssh_connect_status_file: Option<std::path::PathBuf>,
    /// When the status file was last read, so the per-frame poll is throttled
    /// instead of stat/open on every frame while a connection prepares.
    pub ssh_connect_status_checked: Option<std::time::Instant>,
    /// The open state of the remote window's workspace selector popover.
    pub ssh_selector_menu_open: Rc<RefCell<bool>>,
    /// Every SSH-window launch the local window requested (recorded even when
    /// no OS launcher is installed, so tests/previews observe the request).
    pub ssh_window_launch_requests: Vec<(HostEntry, String)>,
    /// The host-window launcher. `main` installs the real process spawner; a
    /// test/preview leaves it unset and records the request only.
    pub ssh_window_launcher:
        Option<Rc<RefCell<dyn FnMut(&HostEntry, &str) -> Result<(), String>>>>,
    /// Whether the Workspaces header's add menu is up.
    pub sidebar_add_menu_open: Rc<RefCell<bool>>,
    /// Whether the Conversations header's add menu is up.
    pub conversations_add_menu_open: Rc<RefCell<bool>>,
    /// The sidebar Automations popover.
    pub automations_open: bool,
    /// 684: side-panel open state to restore when Automations closes.
    pub automations_restore_sidebar: Option<bool>,
    /// 702-705: Automation page filter/New menu state.
    pub automations_filter: Rc<Cell<usize>>,
    pub automations_new_menu_open: Rc<RefCell<bool>>,
    /// Keyboard row in the Automations popover (`crons.len()` = New automation).
    pub automations_highlight: usize,
    /// Whether the Customizations page owns the content area. It is its own
    /// full page (not the Settings overlay) and is exclusive with Automations
    /// and Settings.
    pub customizations_open: bool,
    /// The side-panel open state to restore when Customizations closes, the
    /// same bookkeeping the Automations page keeps.
    pub customizations_restore_sidebar: Option<bool>,
    /// The Customizations -> Plugins surface's app-owned state: cards, grouped
    /// rows, collapse/hover/selection, menu flags and scroll. Shared with the
    /// per-frame builder so interactions survive the rebuild.
    pub plugins_page: Rc<RefCell<crate::ui::customizations::PluginsPageState>>,
    /// Whether the composer's project pill menu is up.
    pub project_menu_open: Rc<RefCell<bool>>,
    /// The chat transcript's changed-files card fold, shared across rebuilds.
    pub changed_files_open: Rc<RefCell<bool>>,
    /// The settings overlay (not a pane): open flag and the hamburger's state
    /// in the narrow window.
    pub settings_overlay_open: bool,
    pub settings_overlay_hamburger: Rc<RefCell<bool>>,
    /// Whether the settings sheet floats (wide) or fills the window (narrow).
    pub settings_overlay_wide: bool,
    /// The chrome row's Overview popover.
    pub chrome_overview_open: Rc<RefCell<bool>>,
    pub chrome_more_open: Rc<RefCell<bool>>,
    /// Whether the right overview panel is maximized over the main pane.
    pub side_panel_maximized: bool,
    /// The tabs the right side panel shows, in strip order. It always starts on
    /// [`SideTabKind::Overview`]; the "+" menu appends the active pane's other
    /// surfaces. The app machine keeps it non-empty (see
    /// [`UiState::ensure_side_tabs`]).
    pub side_tabs: Vec<SideTabKind>,
    /// 512: each conversation's own side-panel state, keyed by conversation id.
    pub side_panel_by_chat: std::collections::HashMap<String, SidePanelConversationState>,
    /// 535: the live browser URL for the active conversation.
    pub browser_url: Rc<RefCell<String>>,
    /// The URL bar's editable draft: typing never navigates until Enter.
    pub browser_url_draft: Rc<RefCell<String>>,
    /// Whether the URL bar owns the keyboard.
    pub browser_url_focused: Rc<RefCell<bool>>,
    /// The URL bar's insertion point and horizontal scroll, kept across the
    /// per-frame element rebuild so Arrow/Home/End editing does not jump to
    /// the end of the URL on every frame.
    pub browser_url_caret: Rc<RefCell<usize>>,
    pub browser_url_scroll: Rc<RefCell<f32>>,
    /// Whether the whole URL is selected (the URL bar selects all on focus;
    /// the first typed character replaces it).
    pub browser_url_select_all: Rc<RefCell<bool>>,
    /// 1015/1017: the live page record the platform WebView writes. It is the
    /// same handle `WindowControl` holds (assigned in `RootView::new`), so a
    /// title or favicon update reaches this frame without a reopen.
    pub browser_meta: Rc<RefCell<goble_ui::platform::BrowserMeta>>,
    /// Shared with `WindowControl`: set when the Browser tab closes so the
    /// platform loop destroys the native WebView instead of keeping its
    /// renderer/network processes alive for the app lifetime.
    pub browser_close_requested: Rc<std::cell::Cell<bool>>,
    /// 534: the Review Files Changed rail width (per conversation). `0.0`
    /// means the rail has not been sized yet and uses its default 40% share;
    /// a drag or a double-click reset stores a real width.
    pub review_rail_width: Rc<RefCell<f32>>,
    /// A Review rail drag is in flight. Shared with the per-frame split so the
    /// pointer keeps resizing the rail after the element tree is rebuilt.
    pub review_rail_resizing: Rc<RefCell<bool>>,
    /// 616: Review topbar menus (Uncommitted pill / Commit split).
    pub review_uncommitted_open: Rc<RefCell<bool>>,
    pub review_commit_open: Rc<RefCell<bool>>,
    /// The inner Terminals/Background Tasks rail is open in Terminal and Task
    /// Output. AF: the per-tab topbar toggles it.
    pub side_rail_open: bool,
    /// The terminal pane the side panel's Terminal tab is attached to. It is
    /// always the reserved [`SIDE_TERMINAL_PANE_ID`], kept across re-opens so
    /// focusing Terminal never attaches a second shell and never shares a key
    /// with a workspace pane's shell.
    pub side_terminal_pane: Option<u64>,
    /// The background task whose output the panel's Background Task Output tab
    /// shows. `None` asks the tab for the newest run.
    pub side_task_output: Option<String>,
    /// The pane + working directory a Review side tab shows. The tab reads the
    /// pane's own diff controls and `pane_diffs[pane]`, so opening Review does
    /// not split a diff pane into the layout.
    pub side_review: Option<(u64, String)>,
    /// The file the side panel's Files tab shows, independent of the active
    /// pane's kind. A click anywhere that names a file sets this and activates
    /// the Files tab.
    pub side_file: Option<String>,
    /// Whether the side panel's file tab draws its file as formatted Markdown
    /// (an artifact, or a Markdown file whose preview the user turned on)
    /// instead of the ordinary text editor.
    pub side_file_formatted: bool,
    /// The Markdown files the user chose to view formatted, keyed by path. The
    /// tab's current mode is `side_file_formatted`; this map is what makes the
    /// mode stick when the File tab returns to the same document.
    pub markdown_preview_modes: HashMap<String, bool>,
    /// 616: the path the hover-opened file tab shows.
    pub side_file_tab: Option<String>,
    /// The native photo/video preview tabs, in strip creation order. Each
    /// entry owns one decoder/view state and is named by a `SideTabKind`
    /// preview variant carrying its id.
    pub preview_tabs: Vec<PreviewTabEntry>,
    /// The next stable preview id. Ids are never reused inside a session, so a
    /// closing tab cannot be confused with a new one in the same frame.
    pub preview_next_id: u32,
    /// The most recently opened file anywhere (a chat link, the explorer, the
    /// review list). The Files tab opens onto this file instead of its empty
    /// state — no extra "open a file" press needed.
    pub last_opened_file: Option<String>,
    /// The Files tab's explorer view: true shows the workspace tree inside the
    /// side panel, false shows the file the tab opened.
    pub side_files_show_explorer: bool,
    /// 848: whether a side-panel file tab draws the workspace tree beside its
    /// file. Every file opens with the tree shown; the tab's topbar toggles it.
    pub side_file_tree_open: bool,
    /// Whether the standalone-file topbar's ellipsis menu is open. App-owned
    /// because the element tree is rebuilt every frame.
    pub file_topbar_menu_open: Rc<RefCell<bool>>,
    /// 848: the tree column's width in logical points, dragged from the divider
    /// between the tree and the file. Shared with the split element so a drag
    /// survives the per-frame tree rebuild.
    pub side_file_tree_width: Rc<RefCell<f32>>,
    /// 848: whether the tree's divider is being dragged.
    pub side_file_tree_resizing: Rc<RefCell<bool>>,
    /// 1299/1300: the file tab's Find bar: open flag, query, the three search
    /// options, which match is current, focus and the request to scroll the
    /// code to that match. The matches themselves are derived each frame.
    pub file_find_open: bool,
    pub file_find_query: String,
    pub file_find_case_sensitive: bool,
    pub file_find_whole_word: bool,
    pub file_find_regex: bool,
    pub file_find_current: usize,
    pub file_find_focus: bool,
    pub file_find_caret: usize,
    pub file_find_scroll: f32,
    pub file_find_total: Rc<RefCell<usize>>,
    pub file_find_scroll_pending: Rc<RefCell<bool>>,
    /// 849: the workspace files the "Open File" spotlight lists, newest first.
    /// Read from the workspace when the spotlight opens, never per frame.
    pub recent_files: Vec<RecentFile>,
    /// The recent-file walk runs on its own worker; this is true while the
    /// spotlight's listing is still being read.
    pub recent_files_loading: bool,
    /// The worker behind that walk, keyed by the spotlight's open generation.
    pub recent_scan_worker: RecentScanWorker,
    /// 849: the "Open File" spotlight's open flag and query. It overlays the
    /// shell and is dismissed by Escape or an outside press.
    pub file_spotlight_open: bool,
    pub file_spotlight_query: String,
    /// 849: whether the list shows every row or the first four and the muted
    /// "Show N more…" row.
    pub file_spotlight_expanded: bool,
    /// The keyboard selection in the filtered recent-file list.
    pub file_spotlight_selected: usize,
    pub file_spotlight_scroll: Rc<RefCell<ScrollState>>,
    /// The index in [`Self::side_tabs`] the panel is showing. Kept in range by
    /// the side-tab methods; a stale value falls back to Overview.
    pub active_side_tab: usize,
    /// Whether the side panel's "+" menu is open. Shared with the popup so its
    /// open state survives the per-frame element rebuild.
    pub side_tab_add_menu_open: Rc<RefCell<bool>>,
    /// Horizontal swipe travel accumulated by the side panel's content wrapper
    /// (in logical points). Owned here because the wrapper is rebuilt every
    /// frame; one thresholded swipe moves exactly one tab.
    pub side_swipe_accum: Rc<RefCell<f32>>,
    /// Send a prompt immediately while a turn runs instead of queueing it.
    pub send_immediately: bool,
    /// Whether Cmd+Enter (rather than Enter) sends a message from the composer.
    pub send_with_cmd_enter: bool,
    /// Whether remote control is enabled in `[remote] enabled`.
    pub remote_enabled: bool,
    /// Settings → General → Interface layout. Software Engineering is the
    /// default; Knowledge Work draws the stored work summary instead of the
    /// tool chain.
    pub interface_layout: super::InterfaceLayout,
    /// Whether ambient motion (the running tool shimmer, spinners) is off.
    pub reduce_motion: bool,
    /// A saved host whose session just ended, offered for reconnect: the pane
    /// it ran in and the entry's name. Cleared by reconnecting or dismissing.
    pub ssh_reconnect_prompt: Option<(u64, String)>,
    /// The floating pane drag in progress, shared with the pane elements so it
    /// survives the per-frame tree rebuild.
    pub floating_drag: Rc<RefCell<Option<FloatingDrag>>>,
    /// Worker agent executions observed live from the `agent:*` events, keyed
    /// by trace id. `agent:started` inserts, `agent:finished` removes (it is no
    /// longer in flight); the product pages are still re-read from the service
    /// by `executions:updated`.
    pub live_executions: HashMap<String, LiveExecution>,
    /// Per-pane rich-input controls (auto-approve, model, branch, harness mode,
    /// dropdown open flags), keyed by pane id so two pty/agent panes in the
    /// same workspace never share them.
    pub pane_controls: HashMap<u64, PaneControls>,
    /// Per-pane review view choices (unified/split, wrapping, the folded
    /// directories of the changed-file tree, and the header selector's state),
    /// keyed by pane id. Shared with the UI so they survive the per-frame
    /// element rebuild.
    pub diff_reviews: Rc<RefCell<HashMap<u64, DiffReviewState>>>,
    /// Per-pane transcript scroll offset, keyed by pane id. Owned here (not on
    /// the element, which is rebuilt every frame) so a pane's scrollback
    /// position and its follow-the-stream state survive the rebuild.
    pub pane_chat_scroll: HashMap<u64, Rc<RefCell<ScrollState>>>,
    /// Per-pane transcript drag selection, keyed by pane id. Owned here so the
    /// highlight and the frozen text survive the per-frame rebuild, and so two
    /// chat panes never share a selection.
    pub pane_transcript_selection: HashMap<u64, Rc<RefCell<goble_ui::TranscriptSelection>>>,
    /// Per-pane expanded state of the transcript's usage disclosure, keyed by
    /// pane id. Owned here for the same reason as the scroll offset: the element
    /// tree is rebuilt every frame.
    pub pane_usage_open: HashMap<u64, Rc<RefCell<bool>>>,
    /// Per-pane open state of the composer context-usage popover, keyed by pane
    /// id and owned here so it survives the per-frame element rebuild.
    pub pane_context_open: HashMap<u64, Rc<RefCell<bool>>>,
    /// Per-pane open state of the transcript's running-work popover, keyed by
    /// pane id. Owned here for the same reason as the usage disclosure: the
    /// element tree is rebuilt every frame.
    pub pane_running_work_open: HashMap<u64, Rc<RefCell<bool>>>,
    /// Files the pane's rich input carries, keyed by pane id: what the attach
    /// control picked and the chips over the editor draw. Owned here (the
    /// element is rebuilt every frame) and spent with the draft they belong to
    /// (see `send_agent_prompt`).
    pub pane_attachments: HashMap<u64, Vec<String>>,
    /// Per-pane scroll offset of the terminal pane's own command sections (the
    /// block view), keyed by pane id. Owned here for the same reason as the
    /// transcript scroll: the pane's element tree is rebuilt every frame.
    pub pane_terminal_scroll: HashMap<u64, Rc<RefCell<ScrollState>>>,
    /// Per-pane scroll offset of a pane's file view, keyed by pane id. A file
    /// view opens at its first line and keeps the user's place, so it is a plain
    /// offset rather than the terminal's follow-the-end state.
    pub file_scroll: HashMap<u64, Rc<RefCell<ScrollState>>>,
    /// Per-pane horizontal offset of a pane's file view, keyed by pane id. The
    /// lines do not wrap, so the view scrolls sideways to the end of the
    /// longest one. Kept beside the vertical offset for the same reason.
    pub file_hscroll: HashMap<u64, Rc<RefCell<ScrollState>>>,
    /// Paths the Refresh control asked to re-read on the next frame, even
    /// while the file cache's stat throttle is still warm.
    pub file_refresh_requests: HashSet<String>,
    /// The files each pane holds open as chips, in the order they were opened.
    /// A pane keeps one `PaneKind::File` path — the one it shows — and the
    /// list here names the files it can switch between without leaving the
    /// pane.
    pub pane_open_files: HashMap<u64, Vec<String>>,
    /// The editor buffer of every file a pane keeps open, keyed by pane and
    /// file, mirrored from the frame's `FileCache` so the close action can see
    /// whether any of them has unsaved edits (and save them) without the file
    /// cache.
    pub file_buffers: HashMap<(u64, String), Rc<RefCell<crate::ui::file_view::FileBuffer>>>,
    /// Live per-pane terminal sessions (PTY child + output buffer) and the local
    /// input mirrors used to route `Cmd+Enter` to the agent. Not persisted; a
    /// terminal pane is re-spawned in its cwd on next render.
    pub terminal: Rc<RefCell<TerminalRegistry>>,
    /// Whether the Cmd+K command palette overlay is open.
    pub command_palette_open: bool,
    /// The palette's filter text, used to narrow the command list.
    pub command_palette_query: String,
    /// The palette's selected row index.
    pub command_palette_index: usize,
    /// The global inbox: approvals, questions and terminal reports from every
    /// pane, newest first. Owned here because the inbox is app-wide, not a
    /// property of the pane on screen.
    pub inbox: Vec<InboxItem>,
    /// Whether the inbox overlay is up.
    pub inbox_open: bool,
    /// The row the inbox overlay highlights (an index into [`Self::inbox`]).
    pub inbox_index: usize,
    /// Why the last jump did not land (its pane closed, or nothing was
    /// selected), shown by the overlay instead of failing silently.
    pub inbox_error: Option<String>,
    /// Scroll offset of the inbox overlay's list.
    pub inbox_scroll: Rc<RefCell<ScrollState>>,
    /// The rect the topbar's inbox control painted at, recorded by the control
    /// itself. The panel is a window-level popover hung from that rect, one
    /// frame behind it — the same seam the settings model menu uses.
    pub inbox_anchor: Rc<RefCell<Option<goble_ui::RectF>>>,
    /// The live announcements in the bottom-right stack, newest first. Each
    /// entry names an inbox item and carries its own deadline; set where the
    /// item is raised, so every card names a report this run produced and
    /// never one read back from the store at startup.
    pub announcements: Vec<AnnouncementEntry>,
    /// Monotonic id source for event-derived inbox items.
    pub next_inbox_id: u64,
    /// Settings → Notifications: whether agent OS notifications are enabled
    /// (`app.agent_notifications`, default true). Synced from config on every
    /// settings refresh/write.
    pub agent_notifications: bool,
    /// Settings → Notifications: whether agent sounds play
    /// (`app.agent_sounds`, default false).
    pub agent_sounds: bool,
    /// Settings → Notifications: sound output volume, 0–100
    /// (`app.agent_sound_volume`, default 100).
    pub agent_sound_volume: u8,
    /// Whether the app window currently has OS focus. Shared with the
    /// platform window handle so a focus change suppresses notifications for
    /// the visible conversation without waiting for a frame.
    pub window_focused: Rc<Cell<bool>>,
    /// Real (or injected) OS notification/sound delivery backend.
    pub notification_backend: Rc<RefCell<dyn crate::notifications::NotificationBackend>>,
    /// Gating/dedupe/throttle policy for agent notifications.
    pub notification_policy: crate::notifications::NotificationPolicy,
    /// The last agent alert decision/result, kept for tests, previews and
    /// honest diagnostics.
    pub last_alert_outcome: Option<crate::notifications::AlertOutcome>,
    /// The agent-management panel (the topbar's dashboard): whether it is up,
    /// what narrows the roster, and its drafts.
    pub agent_dashboard: AgentDashboardState,
    /// First run: a compact "getting started" hint shown once the workspace
    /// choice is made.
    pub show_onboarding_tip: bool,
    /// App-owned open flag for the topbar "+" menu (choose an environment to
    /// open a new space, or add a new medium), so it survives the per-frame
    /// element rebuild.
    pub add_space_menu_open: Rc<RefCell<bool>>,
    /// App-owned open flag for the topbar compact environment selector, so it
    /// survives the per-frame element rebuild.
    pub env_selector_open: Rc<RefCell<bool>>,
    /// The environment menu's hovered row (an item index), shared with the menu
    /// so its hover tray survives the per-frame element rebuild — hover itself
    /// is read at paint time.
    pub env_selector_hover: Rc<RefCell<Option<usize>>>,
    /// The one menu the window recognised as open on the last frame, mirrored
    /// from the UI's shared open-menu registry (`AppContext::open_menus`) after
    /// the tree painted: a `None` means no menu is up. The registry stays the
    /// authority (it owns the close handle and the surface the pointer belongs
    /// to); this is the app-level view of the same state, so a test or a
    /// reader of the state machine can see which menu the window is drawing.
    pub open_menu: Option<goble_ui::elements::MenuId>,
    /// Whether the "add a new medium" dialog is open over the app.
    pub add_medium_dialog_open: bool,
    /// The new medium's name as typed in the add-medium dialog.
    pub add_medium_draft: String,
    /// Whether the add-medium dialog's text field is focused.
    pub add_medium_focused: bool,
    /// The Create Project modal: open/tab/target and the Remote resource tray.
    /// App-owned so it survives the per-frame element rebuild.
    pub new_project: crate::ui::new_project::NewProjectDialog,
    /// App-owned open flag for the terminal pane's "Run agent" menu.
    pub terminal_run_agent_menu_open: Rc<RefCell<bool>>,
    /// Whether the user has completed (or dismissed) the first-run flow. Kept
    /// in the backend store so a returning run skips the onboarding overlays
    /// and the getting-started tip.
    pub onboarding_done: bool,
}

impl UiState {
    /// A snapshot of the refresh work counters for deterministic assertions.
    pub fn refresh_work(&self) -> RefreshWorkCounters {
        self.refresh_work
    }

    /// Zero the refresh work counters before a measured refresh sequence.
    pub fn reset_refresh_work(&mut self) {
        self.refresh_work = RefreshWorkCounters::default();
    }

    /// 902: any navigation leaves the full Automations surface first and
    /// restores the side-panel state the page hid. Call this at the start of
    /// every navigation handler so no two full surfaces can overlap.
    pub fn leave_automations(&mut self) {
        if !self.automations_open {
            return;
        }
        self.automations_open = false;
        if let Some(open) = self.automations_restore_sidebar.take() {
            self.right_sidebar_open = open;
        }
    }

    /// Close the Customizations page and restore the side panel it hid. It is
    /// navigation, so every route that leaves a full page calls this (through
    /// [`Self::leave_content_pages`]) before it lands.
    pub fn leave_customizations(&mut self) {
        if !self.customizations_open {
            return;
        }
        self.customizations_open = false;
        if let Some(open) = self.customizations_restore_sidebar.take() {
            self.right_sidebar_open = open;
        }
    }

    /// Leave both full content-area pages. Every navigation target calls this
    /// first, so Automations, Customizations and the Settings overlay can
    /// never be open together.
    pub fn leave_content_pages(&mut self) {
        self.leave_automations();
        self.leave_customizations();
    }

    /// Open the Automations page. It is exclusive with the Customizations page
    /// and the Settings sheet: both are closed before it takes the content
    /// area, and the side panel it hides is remembered for the close.
    pub fn open_automations(&mut self) {
        self.leave_customizations();
        self.settings_overlay_open = false;
        self.settings.environment_modal = None;
        self.automations_restore_sidebar = Some(self.right_sidebar_open);
        self.right_sidebar_open = false;
        self.automations_open = true;
        self.automations_highlight = usize::MAX;
    }

    /// The sidebar row's click: open the page, or close it when it already owns
    /// the content area.
    pub fn toggle_automations(&mut self) {
        if self.automations_open {
            self.leave_automations();
        } else {
            self.open_automations();
        }
        self.automations_highlight = usize::MAX;
    }

    /// Open the Customizations page. It is exclusive with the other full
    /// surfaces: Automations is left (restoring the panel it hid) and the
    /// Settings sheet / its environment dialog are closed before the page
    /// takes the content area.
    pub fn open_customizations(&mut self) {
        self.leave_automations();
        self.settings_overlay_open = false;
        self.settings.environment_modal = None;
        self.customizations_restore_sidebar = Some(self.right_sidebar_open);
        self.right_sidebar_open = false;
        self.customizations_open = true;
    }

    /// The sidebar row's click: open the page, or close it when it already owns
    /// the content area.
    pub fn toggle_customizations(&mut self) {
        if self.customizations_open {
            self.leave_customizations();
        } else {
            self.open_customizations();
        }
    }
}

impl UiState {
    /// Persist the reader's read set so unread completions keep their green dot
    /// across restarts.
    pub fn persist_read_conversations(&self, desktop: &goble_desktop_service::DesktopState) {
        let json = serde_json::to_string(&self.read_conversations).unwrap_or_default();
        if let Err(error) = desktop.set_ui_read_chats(&json) {
            log::warn!("persist read conversations failed: {error}");
        }
    }

    /// 908/909: whether an Overview/search section is enabled in Customize
    /// Sections.
    pub fn overview_section_enabled(&self, title: &str) -> bool {
        !self.overview_hidden_sections.contains(title)
    }

    /// Toggle one section from the Customize Sections checklist.
    pub fn toggle_overview_section(&mut self, title: &str) {
        if !self.overview_hidden_sections.remove(title) {
            self.overview_hidden_sections.insert(title.to_string());
        }
    }

    /// 1424: the sections whose "See all" is currently offered, in the order
    /// the Overview draws them. The keyboard's Tab cycle walks exactly these
    /// keys, so a hidden or non-overflowing section is never a dead stop.
    pub fn overview_see_all_keys(&self) -> Vec<String> {
        let mut keys = Vec::new();
        if self.overview_section_enabled("Side Questions") && self.side_questions().len() > 4 {
            keys.push("side-questions".to_string());
        }
        let tasks = self.pane_background_tasks(self.active_pane_id).len();
        if self.overview_section_enabled("Background Tasks") && tasks > 4 {
            keys.push("background-tasks".to_string());
        }
        if self.overview_section_enabled("Artifacts") && self.artifacts().len() > 4 {
            keys.push("artifacts".to_string());
        }
        keys
    }

    /// 1424: open one section's full list/page. The page lives in the side
    /// panel's Overview tab, so opening it from the tasks rail also brings that
    /// tab forward; the scroll offset starts at the top of the full list.
    pub fn open_overview_section_page(&mut self, key: impl Into<String>) {
        self.overview_section_page = Some(key.into());
        self.overview_scroll.borrow_mut().reset();
        *self.overview_focus_key.borrow_mut() = None;
        self.add_side_tab(SideTabKind::Overview);
        self.right_sidebar_open = true;
    }

    /// 1424: leave a section's full list and return to the launcher.
    pub fn close_overview_section_page(&mut self) {
        self.overview_section_page = None;
        self.overview_scroll.borrow_mut().reset();
        *self.overview_focus_key.borrow_mut() = None;
    }
}

#[cfg(test)]
mod overview_section_tests {
    use super::*;

    #[test]
    fn overview_sections_toggle_and_default_to_visible() {
        let mut state = UiState::mock();
        assert!(state.overview_section_enabled("Artifacts"));
        state.toggle_overview_section("Artifacts");
        assert!(!state.overview_section_enabled("Artifacts"));
        state.toggle_overview_section("Artifacts");
        assert!(state.overview_section_enabled("Artifacts"));
    }
}
