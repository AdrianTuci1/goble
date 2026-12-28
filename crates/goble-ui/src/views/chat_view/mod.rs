//! The chat pane's transcript: the identity header, the scrollable message list
//! and the rich composer pinned below it.
//!
//! One module per surface of the pane: the builder chain that wires the view up
//! ([`builder`]), the transcript's per-frame rebuild and its key handling
//! ([`transcript`]), and the element protocol the view answers ([`element`]).
//! What the surfaces share — the view's own state — lives here.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::elements::chat_content::{
    ChatAction, ChatMessage, RunningWorkItem, RunningWorkKind, RunningWorkPanelState, SubAgentRow,
    ToolDisplayMode,
};
use crate::elements::{
    ApprovalMode, AskUserUi, CommandProposalUi, CredentialActionCallback, CredentialEnvironment,
    DiffSummary, Element, LaneEdge, PanelScroll, Point, PopupMenuItem, ScrollState, SelectableText,
    ShortcutHint, SlashMenuItem, SlashMenuScroll, TerminalFilter, TranscriptSelection, TurnStatus,
};
use crate::geometry::{RectF, Vector2F};
use crate::vim::{Clipboard, VimState};
use goble_core::harness::CommandDecision;
use goble_core::llm::TokenUsage;
use goble_core::ssh_command::SshSession;

mod artifact_card;
mod builder;
mod changed_files_card;
mod composer_overlay;
mod element;
mod sticky;
mod surface;
mod transcript;
mod usage_popover;

#[cfg(test)]
mod tests;

/// The model tray a composer's model control opens: the models a pane can run,
/// grouped under the harness that owns each one, and the thinking levels of the
/// highlighted model.
///
/// The state is shared between the band [`ChatView`] draws above the input and
/// the composer that routes its keys, so what the arrows move and what is drawn
/// can never disagree. The open flag is the pane's own, like every other menu's.
/// The type lives with the tray element, so the composer can hold it without
/// reaching into a view; this module re-exports it beside the pane that uses it.
pub use crate::elements::ComposerModelTray;
pub use artifact_card::build_artifact_card;
pub use changed_files_card::build_changed_files_card;

/// A request to reveal one transcript message: the host stores it while the
/// frame reveals the row's painted position, then reads `applied` back so the
/// request is spent exactly once.
#[derive(Clone, Debug, Default)]
pub struct MessageReveal {
    /// The store id of the message to bring into view.
    pub message_id: String,
    /// The row's painted top, recorded by the transcript's probe each frame.
    pub geometry: Rc<RefCell<Option<f32>>>,
    /// Set by the transcript once it has scrolled the row into view.
    pub applied: Rc<RefCell<bool>>,
}

impl MessageReveal {
    pub fn new(message_id: impl Into<String>) -> Self {
        Self {
            message_id: message_id.into(),
            geometry: Rc::new(RefCell::new(None)),
            applied: Rc::new(RefCell::new(false)),
        }
    }
}

pub struct ChatView {
    header: Option<Box<dyn Element>>,
    /// The pane's work dock, drawn directly under the header and above the
    /// transcript: the one place the pane's in-flight work lives.
    work_dock: Option<Box<dyn Element>>,
    /// An inline notice rendered at the top of the transcript (inside the chat
    /// area rather than as a floating dialog), e.g. the "no API key" error.
    notice: Option<Box<dyn Element>>,
    /// The message the last turn failed on. Drawn at the end of the transcript,
    /// under the messages it belongs to, so a failed turn is readable in the
    /// conversation instead of only in the inbox.
    turn_error: Option<String>,
    /// Shared with the app's per-frame snapshot: the app hands over its `Rc`
    /// and the view keeps it for the frame instead of copying the transcript.
    messages: Rc<Vec<ChatMessage>>,
    quick_actions: Vec<(String, Rc<RefCell<dyn FnMut() + 'static>>)>,
    on_send: Option<Rc<RefCell<dyn FnMut(String) + 'static>>>,
    on_cmd_enter: Option<Rc<RefCell<dyn FnMut(String) + 'static>>>,
    /// Cmd/Ctrl+Alt+Enter in the composer: route the conversation to the cloud
    /// medium and submit the draft (warp-new's `⌘⌥⏎`). The host owns what
    /// "cloud" means, so the view only reports the chord.
    on_send_to_cloud: Option<Rc<RefCell<dyn FnMut(String) + 'static>>>,
    on_action: Option<Rc<RefCell<dyn FnMut(ChatAction) + 'static>>>,
    /// The host's stored credentials this frame, so a request whose value is
    /// already saved draws its done state instead of asking again.
    credential_environment: CredentialEnvironment,
    /// The app's one handler for a credential card's Add/Connect action.
    on_credential_action: Option<CredentialActionCallback>,
    /// The credential card the keyboard has focused, app-owned so a Tab focus
    /// survives the per-frame rebuild. The id is the request's tool-call id.
    credential_focus: Rc<RefCell<Option<String>>>,
    /// App-owned per-block filter state, keyed by a terminal block's content
    /// key; shared down to each `ChatMessageBubble` so the filter tray's open
    /// flag + selection persist across the per-frame rebuild.
    terminal_filters: Rc<RefCell<HashMap<String, TerminalFilter>>>,
    /// App-owned collapsed/expanded state for the reasoning rows, keyed by the
    /// reasoning fragment's key, shared down to each `ChatMessageBubble`.
    reasoning_expanded: Rc<RefCell<HashMap<String, bool>>>,
    /// App-owned three-state fold for the tool calls, keyed by
    /// [`tool_fold_key`], shared down to each `ChatMessageBubble`.
    tool_fold: Rc<RefCell<HashMap<String, ToolDisplayMode>>>,
    /// The tool row under the pointer, reported by the row's own paint, so a
    /// chain's header can draw its arrow and its white label.
    tool_hover: Rc<RefCell<Option<String>>>,
    /// App-owned fold per transcript card (questions, a command, the work
    /// thread), keyed by each card's own key, shared with the app so a card the
    /// user opened stays open across the rebuild.
    card_fold: Rc<RefCell<HashMap<String, bool>>>,
    /// App-owned fold per completed turn, keyed by the turn's first message
    /// id. A folded turn draws one compact batch row instead of every message
    /// it holds; the app owns the map so the fold survives the rebuild.
    turn_fold: Rc<RefCell<HashMap<String, bool>>>,
    /// Whether older history exists beyond the loaded page.
    history_has_more: bool,
    /// The app's older-history request status: idle, loading or error.
    history_status: crate::elements::HistoryLoadStatus,
    /// Load the next older page (the sentinel's row, its retry, or the wheel
    /// reaching the top edge).
    on_load_older: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    /// App-owned per-message element cache, so unchanged rows are reused
    /// across frames instead of rebuilt while a turn streams.
    row_cache: Option<Rc<RefCell<crate::elements::ChatRowCache>>>,
    /// The view that owns this transcript's rows in the shared row cache. The
    /// app passes the pane id so a split showing the same conversation keeps
    /// each pane's cached rows (and their text recording) separate.
    row_cache_scope: u64,
    /// The live sub-agent records the tool-call rows read their status from,
    /// keyed by the id of the tool call that spawned each child; held by the
    /// app from S4's `chat:subagent_*` events and handed down every frame.
    sub_agents: HashMap<String, SubAgentRow>,
    /// The model the pane's turns run on, named by a running child's row.
    sub_agent_model: String,
    /// The shared spinner phase a running child's card advances with, so its
    /// mark turns with the pane's dock and footer.
    spinner_phase: f32,
    /// Whether the transcript draws the Knowledge Work layout: one summary
    /// row instead of the individual tool chain. The app reads it from
    /// Settings → General → Interface layout (`Software Engineering` default).
    knowledge_work: bool,
    /// Whether ambient motion (the running tool text's shimmer) is on. The app
    /// sets it from `[app] reduce_motion`; reduced motion draws a still row.
    animations: bool,
    /// The whole-transcript filter, applied to every terminal block (filtered
    /// via a bar above the transcript). App-owned so it survives the rebuild.
    global_terminal_filter: Option<TerminalFilter>,
    on_copy_terminal: Option<Rc<RefCell<dyn FnMut(String) + 'static>>>,
    empty_title: Option<String>,
    empty_subtitle: Option<String>,
    /// The pane's own content size, when the app knows it, so the welcome can
    /// drop its text/logo on panes too narrow or too short to hold them.
    empty_available: Option<Vector2F>,
    /// The glyph the empty state leads with, above its title: a pane that
    /// starts on a kind of work (a cloud agent) names that with a mark.
    empty_icon: Option<&'static str>,
    /// What the composer's editor says while it is empty. `None` keeps the
    /// composer's own `Ask anything...`.
    composer_placeholder: Option<String>,
    composer_value: Rc<RefCell<String>>,
    /// The composer editor's insertion point. Shared with the host because the
    /// view is rebuilt every frame, like the draft itself.
    composer_caret: Rc<RefCell<usize>>,
    /// Modal (vim) editing for the composer editor, when the user turned it on:
    /// the host's mode state.
    composer_vim: Option<Rc<RefCell<VimState>>>,
    /// The system clipboard the composer's copy, cut, paste and its vim
    /// registers reach.
    composer_clipboard: Option<Rc<RefCell<dyn Clipboard>>>,
    /// Whether plain Enter sends the draft. False for the Send message:
    /// Cmd+Enter preference, where Enter inserts a newline.
    composer_enter_submits: bool,
    /// Where the composer editor's selection began, shared with the host so a
    /// selection survives the per-frame rebuild.
    composer_anchor: Rc<RefCell<Option<usize>>>,
    /// What the conversation has spent, from the provider's own token counts.
    /// Drawn at the end of the transcript as DSH's usage pill, with its details
    /// panel a click away; accounting only, never a price.
    usage: TokenUsage,
    /// The latest reported model call, when one exists.
    usage_last_call: Option<TokenUsage>,
    /// How many model calls reported usage.
    usage_calls: u64,
    /// The model's context window when the host knows it.
    usage_context_window: Option<u64>,
    /// The full context reading for the composer ring's click-open popover.
    context_usage: Option<crate::elements::ContextUsage>,
    /// Whether the composer context popover is open. App-owned so it survives
    /// the per-frame rebuild.
    context_menu_open: Rc<RefCell<bool>>,
    /// The changed-files card's fold, app-owned so it survives the rebuild.
    changed_files_open: Rc<RefCell<bool>>,
    /// Opens the existing review pane from the turn's changed-files card.
    on_review_changes: Option<Rc<RefCell<dyn FnMut()>>>,
    /// A changed-file row opens that file in the side panel's file tab.
    on_open_changed_file: Option<Rc<RefCell<dyn FnMut(String)>>>,
    /// Opens the `.goble` document an end-of-turn artifact card names.
    on_open_artifact: Option<Rc<RefCell<dyn FnMut(String)>>>,
    /// Whether the usage pill's details panel is open. App-owned so it survives
    /// the per-frame rebuild (the popover element is rebuilt every frame).
    usage_open: Rc<RefCell<bool>>,
    /// Fork the conversation into a new one. `None` on a surface that cannot
    /// (a mock/dev transcript with no store behind it).
    on_fork: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    /// The live tasks and subagents the closing footer counts and lists, and
    /// the app-owned flag that keeps the hover popover open across the rebuild.
    running_work: Vec<RunningWorkItem>,
    running_work_open: Rc<RefCell<bool>>,
    /// Stops the work item the popover's card names, carrying its kind and id.
    on_stop_running_work: Option<Rc<RefCell<dyn FnMut(RunningWorkKind, String) + 'static>>>,
    /// Opens the work item the popover's card names, carrying its kind and id.
    on_open_running_work: Option<Rc<RefCell<dyn FnMut(RunningWorkKind, String) + 'static>>>,
    /// The panel the summary queued for the frame's last layer and its painted
    /// rect, shared with this view so a press on a card reaches the card before
    /// the transcript behind it.
    running_work_overlay: Rc<RefCell<RunningWorkPanelState>>,
    composer_focused: bool,
    /// Whether this pane belongs to the floating mini composer state: the host
    /// sets it while the side panel is at full width and this pane is the
    /// narrow half. The view hands it to the composer, which still draws the
    /// normal card while focused or while the pane is wide enough for one.
    mini_composer: bool,
    /// The MAIN chat input's not-focused resting state: while `true`, an
    /// unfocused empty draft draws the compact pill with just its placeholder.
    /// It is separate from `mini_composer` (the fullscreen side panel's
    /// floating mini) and never applies while the composer is focused.
    composer_compact_rest: bool,
    composer_model_label: Option<String>,
    composer_path: Option<String>,
    /// The SSH session the pane's shell is bound to, when a submitted `ssh` line
    /// put it on a host (S1). Handed to the composer, which draws the session
    /// chip above the editor; a local session carries none.
    composer_ssh_session: Option<SshSession>,
    /// The files the rich input carries: the attach control adds the path the
    /// system picker returned, and the composer draws one chip per file over
    /// the editor.
    composer_attachments: Vec<String>,
    /// Photo close-button keyboard focus shared with the app's per-pane
    /// controls, so Tab/Enter survive the per-frame rebuild.
    composer_photo_focus: Rc<RefCell<Option<usize>>>,
    /// The transcript photo the enlarged preview overlay currently shows
    /// (`None` while closed). Shared with the app state so it survives frames.
    photo_preview: Rc<RefCell<Option<String>>>,
    /// Removes one composer attachment by index (the photo frame's X).
    on_remove_composer_attachment: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    composer_stop_visible: bool,
    /// The instruction strip the pane draws above its input: the gestures this
    /// pane's input answers, as key caps and names. Empty draws nothing.
    composer_hints: Vec<ShortcutHint>,
    /// The empty space the composer card keeps under itself. The agent view
    /// ships the owner's tighter inset so the input sits a few pixels lower
    /// than the shared card's standard gutter.
    composer_bottom_gutter: f32,
    /// The live turn-status footer: what the pane is doing, or what is still
    /// running once its turn stops. [`TurnStatus::Idle`] gives the row zero
    /// height, so it costs nothing when nothing is in flight.
    turn_status: TurnStatus,
    composer_harness_label: Option<String>,
    /// The glyph beside the environment label: the computer for a local
    /// environment and the cloud for a worker.
    composer_harness_icon: Option<&'static str>,
    /// The CLI harness the draft goes to, when this pane runs a custom harness:
    /// its mark takes the footer slot of the native model and approval
    /// controls.
    composer_agent_harness: Option<&'static str>,
    composer_branch_label: Option<String>,
    on_composer_change: Option<Rc<RefCell<dyn FnMut(String) + 'static>>>,
    on_composer_focus_change: Option<Rc<RefCell<dyn FnMut(bool) + 'static>>>,
    on_attach: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    on_image: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    on_voice: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    on_select_model: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    on_stop: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    /// The models the composer's model control lists, its app-owned open flag
    /// and chosen row, and the select callback. The view draws the list in the
    /// slot the command list takes over the input; the composer routes the keys
    /// that take a row from it.
    composer_model_items: Vec<PopupMenuItem>,
    composer_model_menu_open: Rc<RefCell<bool>>,
    composer_model_index: Rc<RefCell<usize>>,
    on_select_model_item: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    /// The model tray the model control opens when the host migrated to it:
    /// the same slot over the input, in two lists (models grouped by harness,
    /// and their thinking levels) instead of one flat list. `None` keeps the
    /// flat band.
    composer_model_tray: Option<ComposerModelTray>,
    /// The composer's attach (`+`) card: its app-owned open flag and keyboard
    /// highlight. `None` on a view that leaves the cell with the composer's own
    /// (short-lived) session — the app always passes one so the card survives
    /// the per-frame rebuild.
    composer_attach_menu_open: Option<Rc<RefCell<bool>>>,
    composer_attach_menu_highlight: Option<Rc<RefCell<Option<usize>>>>,
    composer_harness_items: Vec<PopupMenuItem>,
    composer_harness_menu_open: Rc<RefCell<bool>>,
    composer_harness_submenu_index: Option<Rc<RefCell<Option<usize>>>>,
    composer_harness_submenu_highlight: Option<Rc<RefCell<usize>>>,
    composer_harness_submenu_keyboard: Option<Rc<std::cell::Cell<bool>>>,
    on_select_harness_item: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    /// The pane's approval mode, drawn next to the model select. `None` on a
    /// surface with no agent turn to police; an agent view always has one.
    composer_approval_mode: Option<ApprovalMode>,
    /// The approval-mode menu's app-owned open flag, and the callback a picked
    /// or cycled mode goes through.
    composer_approval_menu_open: Rc<RefCell<bool>>,
    /// The approval-mode menu's app-owned keyboard highlight.
    composer_approval_menu_highlight: Rc<RefCell<Option<usize>>>,
    on_select_approval_mode: Option<Rc<RefCell<dyn FnMut(ApprovalMode) + 'static>>>,
    /// Settings → Appearance → Chat Layout: draw the context-usage ring in the
    /// composer immediately after the access-mode control. Off by default; when
    /// off the composer draws no ring and reserves no space for one.
    context_indicator: bool,
    composer_dir_items: Vec<PopupMenuItem>,
    /// The folder chip's label: the working directory's display name.
    composer_dir_label: Option<String>,
    composer_dir_menu_open: Rc<RefCell<bool>>,
    /// The directory tray's app-owned keyboard highlight.
    composer_dir_menu_highlight: Rc<RefCell<Option<usize>>>,
    composer_dir_menu_scroll: PanelScroll,
    on_select_dir_item: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    composer_branch_items: Vec<PopupMenuItem>,
    composer_branch_menu_open: Rc<RefCell<bool>>,
    /// The branch tray's app-owned keyboard highlight.
    composer_branch_menu_highlight: Rc<RefCell<Option<usize>>>,
    on_select_branch_item: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    /// The working tree's changed files, when the pane is in a local
    /// repository. The composer draws the diff control from it.
    composer_diff: Option<DiffSummary>,
    composer_diff_menu_open: Rc<RefCell<bool>>,
    composer_diff_menu_scroll: PanelScroll,
    on_composer_diff_open: Option<Rc<RefCell<dyn FnMut(Option<String>) + 'static>>>,
    composer_slash_items: Rc<Vec<SlashMenuItem>>,
    composer_slash_index: Rc<RefCell<usize>>,
    composer_slash_dismissed: Rc<RefCell<bool>>,
    /// The command list's scroll position: the host owns it so a wheel notch
    /// survives the per-frame rebuild.
    composer_slash_scroll: SlashMenuScroll,
    /// The floating command list the last rebuild mounted. The view holds it so
    /// its own dispatch can give the out-of-tree panel the first chance at a
    /// pointer event, before the transcript's rows behind it.
    composer_slash_overlay: Rc<RefCell<composer_overlay::OverlayPanelState>>,
    on_composer_slash_move: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    on_composer_slash_accept: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    on_composer_slash_dismiss: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    pending_ask: Option<AskUserUi>,
    on_answer_ask: Option<Rc<RefCell<dyn FnMut(String, Option<(String, String)>) + 'static>>>,
    on_skip_ask: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    /// The command the harness suspended on for approval (A6/R1). While set, an
    /// approval card closes the agent's output and the composer's keys answer
    /// the proposal until the user decides.
    composer_proposal: Option<CommandProposalUi>,
    /// The selected candidate index. App-owned so the choice survives the
    /// per-frame rebuild.
    composer_proposal_selection: Rc<RefCell<usize>>,
    /// The approval card's command viewport. App-owned for the same reason: a
    /// long command or candidate list keeps the position the user scrolled it
    /// to.
    composer_proposal_scroll: Rc<RefCell<ScrollState>>,
    /// The approval card's editable command: its text, the caret and the
    /// viewport the field scrolls in. App-owned so a command the user edits
    /// survives the per-frame rebuild.
    composer_proposal_draft: Rc<RefCell<String>>,
    composer_proposal_caret: Rc<RefCell<usize>>,
    composer_proposal_editor_scroll: Rc<RefCell<ScrollState>>,
    /// Whether the command block is open for editing, and the refusal editor
    /// the No variants carry. App-owned like the command draft.
    composer_proposal_editing: Rc<RefCell<bool>>,
    composer_proposal_follow_up: Rc<RefCell<String>>,
    composer_proposal_follow_up_caret: Rc<RefCell<usize>>,
    composer_proposal_follow_up_scroll: Rc<RefCell<ScrollState>>,
    composer_proposal_follow_up_focused: Rc<RefCell<bool>>,
    on_command_decision: Option<Rc<RefCell<dyn FnMut(crate::elements::DecisionOutcome) + 'static>>>,
    /// The prompts the user sent while the agent was running, in send order.
    /// The card above the composer draws one row per prompt; the host owns the
    /// list and what each action does.
    queued_messages: Vec<String>,
    /// Whether this conversation's queued-messages card is collapsed. The host
    /// persists it per conversation.
    queued_messages_collapsed: bool,
    /// The queued row under the pointer and the row the keyboard focused.
    /// App-owned so both survive the per-frame rebuild.
    queued_messages_hover: Rc<RefCell<Option<usize>>>,
    queued_messages_focus: Rc<RefCell<Option<usize>>>,
    on_send_queued: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    on_edit_queued: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    on_delete_queued: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    on_toggle_queued_collapsed: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    /// The Side Question origin's main-conversation text, drawn as the muted
    /// header on each of that side conversation's user bubbles. `None` on a
    /// normal conversation.
    side_origin: Option<String>,
    on_show_origin: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    /// Insert the side question into the main conversation: the extra footer
    /// action at the end of the side transcript.
    on_insert_into_main: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    /// A queued Side Question insertion over the MAIN composer: the tinted
    /// blue chip above the input.
    queued_insert: Option<crate::elements::chat_composer::QueuedInsertChip>,
    on_dismiss_queued_insert: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    /// A message to bring into view after the transcript has painted it.
    reveal: Option<MessageReveal>,
    /// The transcript's scroll offset. App-owned in practice (the view is
    /// rebuilt every frame); defaults to following the stream so a standalone
    /// view still clips and tails its content.
    scroll: Rc<RefCell<ScrollState>>,
    /// The transcript's drag selection. App-owned, so the highlight and the
    /// frozen text survive the per-frame rebuild. `None` on a view that does
    /// not offer drag-to-copy.
    transcript_selection: Option<Rc<RefCell<TranscriptSelection>>>,
    /// Every visual row the transcript's text elements drew when they were last
    /// painted. A press freezes this into `transcript_selection`, so the pointer
    /// keeps reading the text the user pressed on while the stream moves.
    text_recording: Rc<RefCell<SelectableText>>,
    /// The transcript viewport from the last paint. Mouse events are read
    /// against it: a press inside starts a selection, one outside clears it,
    /// and autoscroll starts when a drag reaches its top or bottom edge.
    transcript_viewport: Rc<RefCell<Option<RectF>>>,
    /// Where the pointer is while a transcript drag is live. The pointer can
    /// rest at the viewport's edge after the last move; the frame clock reads
    /// this to keep scrolling and extending the selection.
    drag_pointer: Option<Vector2F>,
    /// Whether this chat pane is the workspace's active pane. Only the active
    /// pane's transcript takes the fold key (`e`), so a sibling pane sharing the
    /// tree cannot swallow it. A standalone view is active.
    pane_active: bool,
    /// A read-only transcript (the sub-agent child view) drops the composer and
    /// its divider: the input line belongs to the conversation the pane sends
    /// to, so while the pane shows another conversation it would edit nothing.
    show_composer: bool,
    /// The transcript-level Escape handler, fired while the pane is active and
    /// nothing inside consumed the key first. The child view uses it to return
    /// to the parent's transcript; a plain transcript wires nothing, so Escape
    /// keeps reaching whatever is focused (the composer's proposal, say).
    on_escape: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    /// Whether the pane meters its content column: the content is centred
    /// inside the pane's own width by the app's content lane, and the pane's
    /// header above it keeps the full pane width. `false` — a standalone view
    /// or an element test — leaves the whole view at the width it is given.
    content_lane: bool,
    /// Draw the composer's context row (environment/project/branch) while the
    /// conversation is empty. A side question keeps it off.
    context_row: bool,
    /// The committed content width for this view's pane, if the user dragged
    /// the lane's invisible edge there. `None` leaves the view on the lane's
    /// aspect-ratio width (the host owns this per pane).
    content_lane_pref: Option<f32>,
    /// Whether this view's lane is the one being dragged. Only the pane the
    /// drag started in carries it, so the captured moves and the accent handle
    /// line are that pane's own.
    content_lane_dragging: bool,
    /// The lane edge being dragged, so its handle line is drawn there.
    content_lane_drag_edge: Option<LaneEdge>,
    /// The lane's drag callbacks, wired to the host's app-owned per-pane width
    /// state. The lane reports the pointer; the host resolves and stores the
    /// width.
    on_content_lane_drag_start: Option<Rc<RefCell<dyn FnMut(f32, LaneEdge, f32, f32) + 'static>>>,
    on_content_lane_drag_move: Option<Rc<RefCell<dyn FnMut(f32) + 'static>>>,
    on_content_lane_drag_end: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    root: Option<Box<dyn Element>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl ChatView {
    pub fn new() -> Self {
        Self {
            header: None,
            work_dock: None,
            notice: None,
            turn_error: None,
            messages: Rc::new(Vec::new()),
            quick_actions: Vec::new(),
            on_send: None,
            on_cmd_enter: None,
            on_send_to_cloud: None,
            on_action: None,
            credential_environment: CredentialEnvironment::default(),
            on_credential_action: None,
            credential_focus: Rc::new(RefCell::new(None)),
            terminal_filters: Rc::new(RefCell::new(HashMap::new())),
            reasoning_expanded: Rc::new(RefCell::new(HashMap::new())),
            tool_fold: Rc::new(RefCell::new(HashMap::new())),
            tool_hover: Rc::new(RefCell::new(None)),
            card_fold: Rc::new(RefCell::new(HashMap::new())),
            turn_fold: Rc::new(RefCell::new(HashMap::new())),
            history_has_more: false,
            history_status: crate::elements::HistoryLoadStatus::Idle,
            on_load_older: None,
            row_cache: None,
            row_cache_scope: 0,
            sub_agents: HashMap::new(),
            sub_agent_model: String::new(),
            spinner_phase: 0.0,
            knowledge_work: false,
            animations: true,
            global_terminal_filter: None,
            on_copy_terminal: None,
            empty_title: None,
            empty_subtitle: None,
            empty_available: None,
            empty_icon: None,
            composer_placeholder: None,
            composer_value: Rc::new(RefCell::new(String::new())),
            composer_caret: Rc::new(RefCell::new(0)),
            composer_vim: None,
            composer_clipboard: None,
            composer_enter_submits: true,
            composer_anchor: Rc::new(RefCell::new(None)),
            changed_files_open: Rc::new(RefCell::new(false)),
            on_review_changes: None,
            on_open_changed_file: None,
            on_open_artifact: None,
            usage: TokenUsage::default(),
            usage_last_call: None,
            usage_calls: 0,
            usage_context_window: None,
            context_usage: None,
            context_menu_open: Rc::new(RefCell::new(false)),
            usage_open: Rc::new(RefCell::new(false)),
            on_fork: None,
            running_work: Vec::new(),
            running_work_open: Rc::new(RefCell::new(false)),
            on_stop_running_work: None,
            on_open_running_work: None,
            running_work_overlay: Rc::new(RefCell::new(RunningWorkPanelState::default())),
            composer_focused: false,
            mini_composer: false,
            composer_compact_rest: false,
            composer_model_label: None,
            composer_path: None,
            composer_ssh_session: None,
            composer_attachments: Vec::new(),
            composer_photo_focus: Rc::new(RefCell::new(None)),
            photo_preview: Rc::new(RefCell::new(None)),
            on_remove_composer_attachment: None,
            composer_stop_visible: false,
            composer_hints: Vec::new(),
            composer_bottom_gutter: crate::elements::chat_composer::AGENT_COMPOSER_BOTTOM_GUTTER,
            turn_status: TurnStatus::Idle,
            on_composer_change: None,
            on_composer_focus_change: None,
            on_attach: None,
            on_image: None,
            on_voice: None,
            on_select_model: None,
            on_stop: None,
            composer_model_items: Vec::new(),
            composer_model_menu_open: Rc::new(RefCell::new(false)),
            composer_model_index: Rc::new(RefCell::new(0)),
            on_select_model_item: None,
            composer_model_tray: None,
            composer_attach_menu_open: None,
            composer_attach_menu_highlight: None,
            composer_harness_label: None,
            composer_harness_icon: None,
            composer_agent_harness: None,
            composer_branch_label: None,
            composer_harness_items: Vec::new(),
            composer_harness_menu_open: Rc::new(RefCell::new(false)),
            composer_harness_submenu_index: None,
            composer_harness_submenu_highlight: None,
            composer_harness_submenu_keyboard: None,
            on_select_harness_item: None,
            composer_approval_mode: None,
            composer_approval_menu_open: Rc::new(RefCell::new(false)),
            composer_approval_menu_highlight: Rc::new(RefCell::new(None)),
            on_select_approval_mode: None,
            context_indicator: false,
            composer_dir_items: Vec::new(),
            composer_dir_label: None,
            composer_dir_menu_open: Rc::new(RefCell::new(false)),
            composer_dir_menu_highlight: Rc::new(RefCell::new(None)),
            composer_dir_menu_scroll: PanelScroll::default(),
            on_select_dir_item: None,
            composer_branch_items: Vec::new(),
            composer_branch_menu_open: Rc::new(RefCell::new(false)),
            composer_branch_menu_highlight: Rc::new(RefCell::new(None)),
            on_select_branch_item: None,
            composer_diff: None,
            composer_diff_menu_open: Rc::new(RefCell::new(false)),
            composer_diff_menu_scroll: PanelScroll::default(),
            on_composer_diff_open: None,
            composer_slash_items: Rc::new(Vec::new()),
            composer_slash_index: Rc::new(RefCell::new(0)),
            composer_slash_dismissed: Rc::new(RefCell::new(false)),
            composer_slash_scroll: SlashMenuScroll::new(),
            composer_slash_overlay: Rc::new(RefCell::new(Default::default())),
            on_composer_slash_move: None,
            on_composer_slash_accept: None,
            on_composer_slash_dismiss: None,
            pending_ask: None,
            on_answer_ask: None,
            on_skip_ask: None,
            composer_proposal: None,
            composer_proposal_selection: Rc::new(RefCell::new(0)),
            composer_proposal_scroll: Rc::new(RefCell::new(ScrollState::default())),
            composer_proposal_draft: Rc::new(RefCell::new(String::new())),
            composer_proposal_caret: Rc::new(RefCell::new(0)),
            composer_proposal_editor_scroll: Rc::new(RefCell::new(ScrollState::default())),
            composer_proposal_editing: Rc::default(),
            composer_proposal_follow_up: Rc::default(),
            composer_proposal_follow_up_caret: Rc::default(),
            composer_proposal_follow_up_scroll: Rc::default(),
            composer_proposal_follow_up_focused: Rc::default(),
            on_command_decision: None,
            queued_messages: Vec::new(),
            queued_messages_collapsed: false,
            queued_messages_hover: Rc::new(RefCell::new(None)),
            queued_messages_focus: Rc::new(RefCell::new(None)),
            on_send_queued: None,
            on_edit_queued: None,
            on_delete_queued: None,
            on_toggle_queued_collapsed: None,
            side_origin: None,
            on_show_origin: None,
            on_insert_into_main: None,
            queued_insert: None,
            on_dismiss_queued_insert: None,
            reveal: None,
            scroll: Rc::new(RefCell::new(ScrollState::following())),
            transcript_selection: None,
            text_recording: Rc::new(RefCell::new(SelectableText::default())),
            transcript_viewport: Rc::new(RefCell::new(None)),
            drag_pointer: None,
            pane_active: true,
            show_composer: true,
            on_escape: None,
            content_lane: false,
            context_row: true,
            content_lane_pref: None,
            content_lane_dragging: false,
            content_lane_drag_edge: None,
            on_content_lane_drag_start: None,
            on_content_lane_drag_move: None,
            on_content_lane_drag_end: None,
            root: None,
            size: None,
            origin: None,
        }
    }
}

impl Default for ChatView {
    fn default() -> Self {
        Self::new()
    }
}
