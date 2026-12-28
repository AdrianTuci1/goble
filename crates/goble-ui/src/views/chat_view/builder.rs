use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::elements::chat_content::{
    ChatAction, ChatMessage, RunningWorkItem, RunningWorkKind, SubAgentRow, ToolDisplayMode,
};
use crate::elements::{
    AskUserUi, CommandProposalUi, Element, PanelScroll, PopupMenuItem, ScrollState, ShortcutHint,
    SlashMenuItem, SlashMenuScroll, TerminalFilter, TurnStatus,
};
use crate::vim::{Clipboard, VimState};
use goble_core::harness::CommandDecision;
use goble_core::llm::TokenUsage;
use goble_core::ssh_command::SshSession;

use super::{ChatView, ComposerModelTray};

impl ChatView {
    /// Attach the app-owned transcript drag selection, which turns the
    /// transcript into a selectable surface: a press on its text starts a
    /// selection, a drag extends it, and the release copies what it covered
    /// through [`Self::with_on_copy_terminal`]. The app owns the selection so
    /// the highlight survives the per-frame rebuild.
    pub fn with_transcript_selection(
        mut self,
        selection: Rc<RefCell<crate::elements::TranscriptSelection>>,
    ) -> Self {
        self.transcript_selection = Some(selection);
        self
    }

    /// Attach the app-owned transcript scroll state, so the offset (and the
    /// user's scrollback position) survives the per-frame rebuild.
    pub fn with_scroll_state(mut self, scroll: Rc<RefCell<ScrollState>>) -> Self {
        self.scroll = scroll;
        self
    }

    /// Mark whether this chat pane is the workspace's active pane, so only the
    /// active pane's transcript takes the fold key.
    pub fn with_pane_active(mut self, active: bool) -> Self {
        self.pane_active = active;
        self
    }

    /// Drop the composer and its divider: a transcript that only shows a
    /// conversation (the sub-agent child view) must not offer an input line
    /// that writes to a different one.
    pub fn without_composer(mut self) -> Self {
        self.show_composer = false;
        self
    }

    /// Wire the transcript-level Escape key: fired when this pane is active and
    /// nothing inside it consumed the key first (the child view's way back to
    /// the parent's transcript).
    pub fn with_on_escape<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_escape = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Meter this view's content column with the app's content lane: the
    /// transcript, hints and composer are centred inside the pane's own width
    /// (the app's width axis: ratio 0.64 clamped 680-920, a per-pane
    /// preference wins, a narrow pane stays full width), while the pane header
    /// stays an overlay at the full pane width and never resizes with it.
    ///
    /// The host owns the preference and the drag state per pane; the view only
    /// hands the lane's gestures back. A view that is not wired stays at the
    /// width it is given (standalone element tests and previews).
    #[allow(clippy::too_many_arguments)]
    /// Allow or suppress the composer context row for this view.
    pub fn with_context_row(mut self, enabled: bool) -> Self {
        self.context_row = enabled;
        self
    }

    pub fn with_content_lane(
        mut self,
        preference: Option<f32>,
        dragging: bool,
        drag_edge: Option<crate::elements::LaneEdge>,
        on_drag_start: Rc<RefCell<dyn FnMut(f32, crate::elements::LaneEdge, f32, f32)>>,
        on_drag_move: Rc<RefCell<dyn FnMut(f32)>>,
        on_drag_end: Rc<RefCell<dyn FnMut()>>,
    ) -> Self {
        self.content_lane = true;
        self.content_lane_pref = preference;
        self.content_lane_dragging = dragging;
        self.content_lane_drag_edge = drag_edge;
        self.on_content_lane_drag_start = Some(on_drag_start);
        self.on_content_lane_drag_move = Some(on_drag_move);
        self.on_content_lane_drag_end = Some(on_drag_end);
        self
    }

    pub fn with_header(mut self, header: Box<dyn Element>) -> Self {
        self.header = Some(header);
        self
    }

    /// Draw the pane's work dock under the header, above the transcript. The
    /// pane builds it (its groups, spinner phase and controls), so the view
    /// only has to give it the slot.
    pub fn with_work_dock(mut self, dock: Option<Box<dyn Element>>) -> Self {
        self.work_dock = dock;
        self
    }

    /// Render `notice` at the top of the transcript, inside the chat area.
    pub fn with_notice(mut self, notice: Option<Box<dyn Element>>) -> Self {
        self.notice = notice;
        self
    }

    /// Draw `error` at the end of the transcript: the message the last turn
    /// failed on.
    pub fn with_turn_error(mut self, error: Option<String>) -> Self {
        self.turn_error = error;
        self
    }

    pub fn with_messages(mut self, messages: Vec<ChatMessage>) -> Self {
        self.messages = Rc::new(messages);
        self
    }

    /// Draw a transcript the host already shares through `Rc`: the view keeps
    /// the same allocation instead of copying the message list.
    pub fn with_shared_messages(mut self, messages: Rc<Vec<ChatMessage>>) -> Self {
        self.messages = messages;
        self
    }

    pub fn with_quick_action<F: FnMut() + 'static>(
        mut self,
        label: impl Into<String>,
        callback: F,
    ) -> Self {
        self.quick_actions
            .push((label.into(), Rc::new(RefCell::new(callback))));
        self
    }

    pub fn with_on_send<F: FnMut(String) + 'static>(mut self, callback: F) -> Self {
        self.on_send = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Cmd/Ctrl+Enter in the composer starts a NEW agent conversation (warp-new).
    pub fn with_composer_on_cmd_enter<F: FnMut(String) + 'static>(mut self, callback: F) -> Self {
        self.on_cmd_enter = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Cmd/Ctrl+Alt+Enter in the composer submits the draft to the cloud agent
    /// (warp-new's `⌘⌥⏎`). The host routes the conversation and runs the turn.
    pub fn with_composer_on_send_to_cloud<F: FnMut(String) + 'static>(
        mut self,
        callback: F,
    ) -> Self {
        self.on_send_to_cloud = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn with_on_action<F: FnMut(ChatAction) + 'static>(mut self, callback: F) -> Self {
        self.on_action = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Set the app-owned per-block terminal filter map (shared with app state so
    /// the tray open flag + selection persist across the per-frame rebuild).
    pub fn with_terminal_filters(
        mut self,
        terminal_filters: Rc<RefCell<HashMap<String, TerminalFilter>>>,
    ) -> Self {
        self.terminal_filters = terminal_filters;
        self
    }

    /// Set the app-owned collapsed/expanded map for the transcript's reasoning
    /// rows, so a row the user expanded stays expanded across rebuilds.
    pub fn with_reasoning_expanded(
        mut self,
        reasoning_expanded: Rc<RefCell<HashMap<String, bool>>>,
    ) -> Self {
        self.reasoning_expanded = reasoning_expanded;
        self
    }

    /// Set the app-owned fold map for the transcript's cards (questions, a
    /// terminal command, the work thread), keyed by each card's `key`, so a
    /// card the user opened stays open across rebuilds.
    pub fn with_card_fold(mut self, card_fold: Rc<RefCell<HashMap<String, bool>>>) -> Self {
        self.card_fold = card_fold;
        self
    }

    /// Set the app-owned fold map for completed turns, keyed by the turn's
    /// first message id. A folded turn is one compact batch row; the app owns
    /// the map, so the user's fold survives the per-frame rebuild.
    pub fn with_turn_fold(mut self, turn_fold: Rc<RefCell<HashMap<String, bool>>>) -> Self {
        self.turn_fold = turn_fold;
        self
    }

    /// Hand the transcript its paged-history status and the request that loads
    /// the next older page. The top-edge sentinel draws `status`; `has_more`
    /// keeps the affordance visible while older rows exist.
    pub fn with_history(
        mut self,
        has_more: bool,
        status: crate::elements::HistoryLoadStatus,
        on_load_older: Rc<RefCell<dyn FnMut() + 'static>>,
    ) -> Self {
        self.history_has_more = has_more;
        self.history_status = status;
        self.on_load_older = Some(on_load_older);
        self
    }

    /// Set the app-owned row cache. With it attached, a row whose message
    /// revision and fold state did not change reuses the same element across
    /// frames; only the streaming row rebuilds.
    pub fn with_row_cache(mut self, row_cache: Rc<RefCell<crate::elements::ChatRowCache>>) -> Self {
        self.row_cache = Some(row_cache);
        self
    }

    /// Name the view that owns this transcript's rows in the shared row cache
    /// (the app passes its pane id). The scope also selects the text recording
    /// the cached rows paint into, so a split pane showing the same
    /// conversation never steals the other pane's selection text.
    pub fn with_row_cache_scope(mut self, scope: u64) -> Self {
        self.row_cache_scope = scope;
        self
    }

    /// Set the app-owned three-state fold map for the transcript's tool calls,
    /// keyed by [`tool_fold_key`], so a fold survives the rebuild.
    pub fn with_tool_fold(
        mut self,
        tool_fold: Rc<RefCell<HashMap<String, ToolDisplayMode>>>,
    ) -> Self {
        self.tool_fold = tool_fold;
        self
    }

    /// Set the app-owned cell that names the tool row under the pointer, so a
    /// chain's header can draw its arrow without a hover band behind it.
    pub fn with_tool_hover(mut self, tool_hover: Rc<RefCell<Option<String>>>) -> Self {
        self.tool_hover = tool_hover;
        self
    }

    /// Set the live sub-agent records for this pane's transcript, keyed by the
    /// id of the tool call that spawned each child. The map is rebuilt from the
    /// app's S4 events every frame, so a running child's row re-draws with it.
    pub fn with_sub_agents(mut self, sub_agents: HashMap<String, SubAgentRow>) -> Self {
        self.sub_agents = sub_agents;
        self
    }

    /// Set the model a running child's transcript row names beside what the
    /// child is doing. Empty draws `Responding` alone.
    pub fn with_sub_agent_model(mut self, model: impl Into<String>) -> Self {
        self.sub_agent_model = model.into();
        self
    }

    /// Set the shared spinner phase a running child's card advances with, so
    /// its mark turns with the pane's dock and footer.
    pub fn with_spinner_phase(mut self, phase: f32) -> Self {
        self.spinner_phase = phase;
        self
    }

    /// Choose the interface layout for this transcript. Knowledge Work draws
    /// the stored work summary in place of the tool chain; Software Engineering
    /// draws the chain. It only changes what is rendered.
    pub fn with_knowledge_work(mut self, knowledge_work: bool) -> Self {
        self.knowledge_work = knowledge_work;
        self
    }

    /// Whether the transcript may animate. Reduced motion turns the running
    /// tool shimmer off; completed rows never shimmer either way.
    pub fn with_animations(mut self, animations: bool) -> Self {
        self.animations = animations;
        self
    }

    /// Set the whole-transcript filter (app-owned), applied to every terminal
    /// block in this conversation.
    pub fn with_global_terminal_filter(mut self, filter: Option<TerminalFilter>) -> Self {
        self.global_terminal_filter = filter;
        self
    }

    /// Set the handler for a terminal block's copy button (receives the block
    /// text); `None` hides no-op copy (the button is hidden if not provided).
    pub fn with_on_copy_terminal(
        mut self,
        on_copy: Option<Rc<RefCell<dyn FnMut(String) + 'static>>>,
    ) -> Self {
        self.on_copy_terminal = on_copy;
        self
    }

    /// The pane's content size (from the app's window/sidebar/panel layout),
    /// used to hide the welcome text and mark when they cannot fit.
    pub fn with_empty_available(mut self, size: crate::geometry::Vector2F) -> Self {
        self.empty_available = Some(size);
        self
    }

    pub fn with_empty_state(
        mut self,
        title: impl Into<String>,
        subtitle: impl Into<String>,
    ) -> Self {
        self.empty_title = Some(title.into());
        self.empty_subtitle = Some(subtitle.into());
        self
    }

    /// Put a glyph over the empty state's title, so the pane that starts here
    /// says what kind of work it starts (the cloud for a cloud agent).
    pub fn with_empty_state_icon(mut self, icon: &'static str) -> Self {
        self.empty_icon = Some(icon);
        self
    }

    /// Say what the composer is for while it is empty, instead of the default
    /// `Ask anything...`. The text is the pane's, so a cloud agent's input can
    /// invite the run it opens.
    pub fn with_composer_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.composer_placeholder = Some(placeholder.into());
        self
    }

    pub fn composer_value(&self) -> String {
        self.composer_value.borrow().clone()
    }

    /// Sets the composer draft from external state (the snapshot). The draft is
    /// re-applied on every layout, so typing is driven by the app-owned value.
    pub fn with_composer_value(self, value: impl Into<String>) -> Self {
        *self.composer_value.borrow_mut() = value.into();
        self
    }

    pub fn with_composer_on_change<F: FnMut(String) + 'static>(mut self, callback: F) -> Self {
        self.on_composer_change = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn with_composer_focused(mut self, focused: bool) -> Self {
        self.composer_focused = focused;
        self
    }

    /// Mark this pane as the narrow half of a full-width side panel. Its
    /// composer then rests as the floating mini pill while the pane is narrow
    /// and the input is not focused; focusing it expands the normal card, and
    /// blurring it returns the mini. A wide pane keeps the normal card even
    /// with this flag set, so the state only applies while the side panel is
    /// actually taking the width.
    pub fn with_mini_composer(mut self, enabled: bool) -> Self {
        self.mini_composer = enabled;
        self
    }

    /// Let the MAIN chat input rest as a compact unfocused pill with just its
    /// placeholder. This is the normal chat composer's own state, separate
    /// from the fullscreen side panel's floating mini; focus or a non-empty
    /// draft draws the normal card.
    pub fn with_composer_compact_rest(mut self, enabled: bool) -> Self {
        self.composer_compact_rest = enabled;
        self
    }

    /// Share the composer's insertion point with the host, so the beam survives
    /// the per-frame rebuild.
    pub fn with_composer_caret(mut self, caret: Rc<RefCell<usize>>) -> Self {
        self.composer_caret = caret;
        self
    }

    /// The tokens this conversation has spent, from the provider's own counts.
    /// Drawn as the transcript's footer usage pill, whose click opens the
    /// details panel; accounting only, never a price.
    /// The changed-files card's fold, shared with the app so opening it
    /// survives the per-frame element rebuild.
    /// Tell the transcript which credentials the host already stores, so a
    /// request card whose value is present draws its done state (check plus
    /// `Added`/`Connected`) and drops its request action.
    pub fn with_credential_environment(
        mut self,
        environment: crate::elements::CredentialEnvironment,
    ) -> Self {
        self.credential_environment = environment;
        self
    }

    /// The app's handler for an inline credential card's Add/Connect action.
    pub fn with_on_credential_action<F: FnMut(crate::elements::CredentialAction) + 'static>(
        mut self,
        callback: F,
    ) -> Self {
        self.on_credential_action = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Attach the app-owned keyboard focus for credential cards. The app owns
    /// the cell so Tab/Enter keep working across the per-frame rebuild.
    pub fn with_credential_focus(mut self, focus: Rc<RefCell<Option<String>>>) -> Self {
        self.credential_focus = focus;
        self
    }

    pub fn with_changed_files_open(mut self, open: Rc<RefCell<bool>>) -> Self {
        self.changed_files_open = open;
        self
    }

    /// The Review action at the card's trailing edge: open the existing diff
    /// pane for this pane's directory.
    pub fn with_on_review_changes<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_review_changes = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// A changed-file row opens that file in the side panel's file tab; the
    /// Review action still opens the whole-diff Review tab.
    pub fn with_on_open_changed_file<F: FnMut(String) + 'static>(mut self, callback: F) -> Self {
        self.on_open_changed_file = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// The end-of-turn artifact card's open action. The callback receives the
    /// artifact's absolute path, the same value the Artifacts list hands its
    /// opener.
    pub fn with_on_open_artifact<F: FnMut(String) + 'static>(mut self, callback: F) -> Self {
        self.on_open_artifact = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn with_usage(mut self, usage: TokenUsage) -> Self {
        self.usage = usage;
        self
    }

    /// Plumb the usage dialog's per-call data: the latest reported model call,
    /// how many calls have reported one, and the model's context window when
    /// the host knows it. `None`/0 are honest unknowns.
    pub fn with_usage_detail(
        mut self,
        last_call: Option<TokenUsage>,
        calls: u64,
        context_window: Option<u64>,
    ) -> Self {
        self.usage_last_call = last_call;
        self.usage_calls = calls;
        self.usage_context_window = context_window;
        self
    }

    /// Share the usage popover's open state with the host, so it survives the
    /// per-frame rebuild.
    pub fn with_usage_open(mut self, open: Rc<RefCell<bool>>) -> Self {
        self.usage_open = open;
        self
    }

    /// Plumb the composer context ring's full reading: the provider-reported
    /// prompt size, the model's configured window and the request composition
    /// its click-open popover lists.
    pub fn with_context_usage(mut self, usage: crate::elements::ContextUsage) -> Self {
        self.context_usage = Some(usage);
        self
    }

    /// Share the composer context popover's open state with the host, so it
    /// survives the per-frame rebuild.
    pub fn with_context_menu_open(mut self, open: Rc<RefCell<bool>>) -> Self {
        self.context_menu_open = open;
        self
    }

    /// Fork this conversation into a new one (the transcript footer's Fork).
    pub fn with_on_fork<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_fork = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Set the live tasks and subagents the closing summary counts and its
    /// popover lists. An empty list draws no summary row at all, which is how a
    /// finished run makes the row disappear.
    pub fn with_running_work(mut self, items: Vec<RunningWorkItem>) -> Self {
        self.running_work = items;
        self
    }

    /// Share the summary popover's open flag with the host, so a hover survives
    /// the per-frame rebuild.
    pub fn with_running_work_open(mut self, open: Rc<RefCell<bool>>) -> Self {
        self.running_work_open = open;
        self
    }

    /// Wire the popover's Stop control: it names the item's kind and id, and
    /// the host stops that work and lets the next frame count what is left.
    pub fn with_on_stop_running_work(
        mut self,
        callback: Rc<RefCell<dyn FnMut(RunningWorkKind, String) + 'static>>,
    ) -> Self {
        self.on_stop_running_work = Some(callback);
        self
    }

    /// Wire a press on a popover card: it names the item's kind and id, and
    /// the host opens that subagent's tab or that task's output.
    pub fn with_on_open_running_work(
        mut self,
        callback: Rc<RefCell<dyn FnMut(RunningWorkKind, String) + 'static>>,
    ) -> Self {
        self.on_open_running_work = Some(callback);
        self
    }

    /// Lead every user bubble with the Side Question's origin: the main
    /// conversation's text (already truncated) and the Show action that
    /// reveals it. Wired only on the side panel's Agent transcript.
    pub fn with_side_origin<F: FnMut() + 'static>(
        mut self,
        text: impl Into<String>,
        on_show: F,
    ) -> Self {
        self.side_origin = Some(text.into());
        self.on_show_origin = Some(Rc::new(RefCell::new(on_show)));
        self
    }

    /// The extra footer action at the end of a Side Question transcript:
    /// `Insert into main conversation`.
    pub fn with_on_insert_into_main<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_insert_into_main = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// The queued Side Question chip over the MAIN composer.
    pub fn with_queued_insert(
        mut self,
        chip: Option<crate::elements::chat_composer::QueuedInsertChip>,
    ) -> Self {
        self.queued_insert = chip;
        self
    }

    /// Dismiss the queued Side Question chip without sending it.
    pub fn with_on_dismiss_queued_insert<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_dismiss_queued_insert = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Bring one message's row into view once the transcript has painted it.
    /// The host reads `applied` back and drops the request.
    pub fn with_reveal_message(mut self, reveal: Option<super::MessageReveal>) -> Self {
        self.reveal = reveal;
        self
    }

    /// Turn on modal (vim) editing for the composer editor: the host's mode
    /// state and the system clipboard its `"+`/`"*` registers reach.
    pub fn with_composer_vim(
        mut self,
        vim: Rc<RefCell<VimState>>,
        clipboard: Rc<RefCell<dyn Clipboard>>,
    ) -> Self {
        self.composer_vim = Some(vim);
        self.composer_clipboard = Some(clipboard);
        self
    }

    /// Whether plain Enter sends the composer draft. False when Send message
    /// is set to Cmd+Enter: Enter inserts a newline and Cmd+Enter sends.
    pub fn with_composer_enter_submits(mut self, enter_submits: bool) -> Self {
        self.composer_enter_submits = enter_submits;
        self
    }

    /// The system clipboard the composer's own copy, cut and paste use. Wired
    /// whether or not modal editing is on, so Cmd/Ctrl+C and Cmd/Ctrl+V work in
    /// the input the way they work in every other one.
    pub fn with_composer_clipboard(mut self, clipboard: Rc<RefCell<dyn Clipboard>>) -> Self {
        self.composer_clipboard = Some(clipboard);
        self
    }

    /// Share the composer editor's selection anchor with the host, so a
    /// shift-selection survives the per-frame rebuild.
    pub fn with_composer_anchor(mut self, anchor: Rc<RefCell<Option<usize>>>) -> Self {
        self.composer_anchor = anchor;
        self
    }

    pub fn with_composer_model_label(mut self, label: impl Into<String>) -> Self {
        self.composer_model_label = Some(label.into());
        self
    }

    pub fn with_composer_path(mut self, path: impl Into<String>) -> Self {
        self.composer_path = Some(path.into());
        self
    }

    /// The SSH session this pane's shell is bound to, when a submitted `ssh`
    /// line put it on a host. The composer names it above its editor, so the
    /// pane's agent view says where the session under it is; a local session
    /// carries no chip.
    pub fn with_composer_ssh_session(mut self, session: Option<SshSession>) -> Self {
        self.composer_ssh_session = session;
        self
    }

    /// The files the rich input carries: one chip per file over the editor. The
    /// app owns the list (the attach control's picker writes it), so it is
    /// handed down every frame like the draft itself.
    pub fn with_composer_attachments(mut self, attachments: Vec<String>) -> Self {
        self.composer_attachments = attachments;
        self
    }

    /// Share the composer photo close-button keyboard focus cell with the app.
    pub fn with_composer_photo_focus(mut self, focus: Rc<RefCell<Option<usize>>>) -> Self {
        self.composer_photo_focus = focus;
        self
    }

    /// The composer attachment remove callback: the photo frame's X names the
    /// exact attachment index and the host drops only that one.
    pub fn with_composer_on_remove_attachment<F: FnMut(usize) + 'static>(
        mut self,
        callback: F,
    ) -> Self {
        self.on_remove_composer_attachment = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Share the transcript photo preview's open-path cell with the app. A
    /// frame passing the same `Rc` keeps the overlay open across rebuilds.
    pub fn with_photo_preview_state(mut self, state: Rc<RefCell<Option<String>>>) -> Self {
        self.photo_preview = state;
        self
    }

    pub fn with_composer_harness_label(mut self, label: impl Into<String>) -> Self {
        self.composer_harness_label = Some(label.into());
        self
    }

    /// The glyph that names the pane's environment beside its label: a
    /// computer for a local environment and a cloud for a worker.
    pub fn with_composer_harness_icon(mut self, icon: &'static str) -> Self {
        self.composer_harness_icon = Some(icon);
        self
    }

    /// The CLI harness this pane talks to. Its mark is drawn in the footer in
    /// place of the native agent's model and approval controls, which a custom
    /// harness does not use.
    pub fn with_composer_agent_harness(mut self, harness: &'static str) -> Self {
        self.composer_agent_harness = Some(harness);
        self
    }

    pub fn with_composer_branch_label(mut self, label: impl Into<String>) -> Self {
        self.composer_branch_label = Some(label.into());
        self
    }

    pub fn with_composer_stop_visible(mut self, visible: bool) -> Self {
        self.composer_stop_visible = visible;
        self
    }

    /// The instruction strip the pane draws above its input: the gestures this
    /// pane's input answers, as key caps and names.
    pub fn with_composer_hints(mut self, hints: Vec<ShortcutHint>) -> Self {
        self.composer_hints = hints;
        self
    }

    /// Set the empty space under the composer card. The agent view ships the
    /// tight bottom gutter by default; a host keeps the shared card's standard
    /// gutter when it wants the input where the terminal band would put it.
    pub fn with_composer_bottom_gutter(mut self, gutter: f32) -> Self {
        self.composer_bottom_gutter = gutter.max(0.0);
        self
    }

    /// Set the live turn-status footer's state (the app reads it from C1's live
    /// accessor). [`TurnStatus::Idle`] draws nothing and takes zero height.
    pub fn with_turn_status(mut self, status: TurnStatus) -> Self {
        self.turn_status = status;
        self
    }

    pub fn with_composer_on_focus_change<F: FnMut(bool) + 'static>(mut self, callback: F) -> Self {
        self.on_composer_focus_change = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn with_composer_on_attach<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_attach = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// The composer's Add image gesture: an image-filtered file chooser whose
    /// picked paths attach as photos. Hosts that do not wire it keep the
    /// "Add files" row only.
    pub fn with_composer_on_image<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_image = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn with_composer_on_voice<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_voice = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn with_composer_on_select_model<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_select_model = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn with_composer_on_stop<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_stop = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Set the composer's model list (items, app-owned open flag, app-owned
    /// selected row, select callback). The view draws the list over the input,
    /// in the slot the command list takes (see `transcript::ChatView::model_menu`).
    pub fn with_composer_model_menu<F: FnMut(usize) + 'static>(
        mut self,
        items: Vec<PopupMenuItem>,
        open: Rc<RefCell<bool>>,
        index: Rc<RefCell<usize>>,
        callback: F,
    ) -> Self {
        self.composer_model_items = items;
        self.composer_model_menu_open = open;
        self.composer_model_index = index;
        self.on_select_model_item = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Set the composer's harness dropdown (items, open flag, select callback).
    pub fn with_composer_harness_menu<F: FnMut(usize) + 'static>(
        mut self,
        items: Vec<PopupMenuItem>,
        open: Rc<RefCell<bool>>,
        callback: F,
    ) -> Self {
        self.composer_harness_items = items;
        self.composer_harness_menu_open = open;
        self.on_select_harness_item = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Share the composer environment tray's flyout state with the app.
    pub fn with_composer_harness_submenu_state(
        mut self,
        index: Rc<RefCell<Option<usize>>>,
        highlight: Rc<RefCell<usize>>,
        keyboard: Rc<std::cell::Cell<bool>>,
    ) -> Self {
        self.composer_harness_submenu_index = Some(index);
        self.composer_harness_submenu_highlight = Some(highlight);
        self.composer_harness_submenu_keyboard = Some(keyboard);
        self
    }

    /// The folder chip's label over the editor: the working directory's
    /// display name. The menu below moves the pane to another folder.
    pub fn with_composer_dir_label(mut self, label: impl Into<String>) -> Self {
        self.composer_dir_label = Some(label.into());
        self
    }

    /// Set the composer's working-directory dropdown.
    pub fn with_composer_dir_menu<F: FnMut(usize) + 'static>(
        mut self,
        items: Vec<PopupMenuItem>,
        open: Rc<RefCell<bool>>,
        callback: F,
    ) -> Self {
        self.composer_dir_items = items;
        self.composer_dir_menu_open = open;
        self.on_select_dir_item = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Share the composer's directory tray scroll offset with the app, so a
    /// directory with more rows than the tray's cap keeps the position the wheel
    /// left it at across the per-frame rebuild.
    pub fn with_composer_dir_menu_scroll(mut self, scroll: PanelScroll) -> Self {
        self.composer_dir_menu_scroll = scroll;
        self
    }

    /// Share the directory tray's keyboard highlight with the app, so the row
    /// Up/Down moved to survives the per-frame rebuild.
    pub fn with_composer_dir_menu_highlight(
        mut self,
        highlight: Rc<RefCell<Option<usize>>>,
    ) -> Self {
        self.composer_dir_menu_highlight = highlight;
        self
    }
    /// Set the composer's model control to the column tray: the harnesses the
    /// pane can run on, the models inside each and the thinking levels of the
    /// highlighted one. The band is drawn over the input, in the slot the
    /// draft's command list holds while the draft is a command.
    pub fn with_composer_model_tray(mut self, tray: ComposerModelTray) -> Self {
        self.composer_model_tray = Some(tray);
        self
    }

    /// Share the composer's attach (`+`) card state with the view: the open
    /// flag the footer control toggles and the row its keyboard highlight is
    /// on. Both are app-owned because the composer is rebuilt every frame.
    pub fn with_composer_attach_menu(
        mut self,
        open: Rc<RefCell<bool>>,
        highlight: Rc<RefCell<Option<usize>>>,
    ) -> Self {
        self.composer_attach_menu_open = Some(open);
        self.composer_attach_menu_highlight = Some(highlight);
        self
    }

    /// Set the composer's git-branch dropdown.
    pub fn with_composer_branch_menu<F: FnMut(usize) + 'static>(
        mut self,
        items: Vec<PopupMenuItem>,
        open: Rc<RefCell<bool>>,
        callback: F,
    ) -> Self {
        self.composer_branch_items = items;
        self.composer_branch_menu_open = open;
        self.on_select_branch_item = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Share the branch tray's keyboard highlight with the app, like the
    /// directory tray's.
    pub fn with_composer_branch_menu_highlight(
        mut self,
        highlight: Rc<RefCell<Option<usize>>>,
    ) -> Self {
        self.composer_branch_menu_highlight = highlight;
        self
    }

    /// The working tree's changed files: the totals the composer's diff
    /// control draws and the rows its menu lists. `None` outside a local
    /// repository.
    pub fn with_composer_diff(
        mut self,
        summary: crate::elements::DiffSummary,
        open: Rc<RefCell<bool>>,
    ) -> Self {
        self.composer_diff = Some(summary);
        self.composer_diff_menu_open = open;
        self
    }

    /// Share the diff menu's scroll offset with the app, so a long list keeps
    /// the position the wheel left it at across the per-frame rebuild.
    pub fn with_composer_diff_menu_scroll(mut self, scroll: PanelScroll) -> Self {
        self.composer_diff_menu_scroll = scroll;
        self
    }

    /// What the composer's diff menu opens: the host's review panel, on the
    /// chosen file (`None` for "Open all changes").
    pub fn with_composer_diff_open<F: FnMut(Option<String>) + 'static>(
        mut self,
        callback: F,
    ) -> Self {
        self.on_composer_diff_open = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Set the composer's slash-command menu: the commands the host offers for
    /// the draft being typed (already filtered by it), the app-owned selection,
    /// the app-owned Escape flag, and the three gestures the menu answers.
    pub fn with_composer_slash_menu(
        mut self,
        items: impl Into<Rc<Vec<SlashMenuItem>>>,
        index: Rc<RefCell<usize>>,
        dismissed: Rc<RefCell<bool>>,
    ) -> Self {
        self.composer_slash_items = items.into();
        self.composer_slash_index = index;
        self.composer_slash_dismissed = dismissed;
        self
    }

    /// Share the app-owned first visible row of the slash menu. The view is
    /// rebuilt every frame, so the host keeps the scroll position the wheel
    /// left the list at.
    pub fn with_composer_slash_scroll(mut self, scroll: SlashMenuScroll) -> Self {
        self.composer_slash_scroll = scroll;
        self
    }

    /// Fired when the slash menu's selection moves.
    pub fn with_composer_on_slash_move<F: FnMut(usize) + 'static>(mut self, callback: F) -> Self {
        self.on_composer_slash_move = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Fired when a slash command is run (Enter, Tab or a click on its row).
    pub fn with_composer_on_slash_accept<F: FnMut(usize) + 'static>(mut self, callback: F) -> Self {
        self.on_composer_slash_accept = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Fired on Escape: the menu closes and the draft stays as typed.
    pub fn with_composer_on_slash_dismiss<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_composer_slash_dismiss = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Set the pending ask rendered inline at the end of the transcript. When
    /// `Some`, the chat renders an `AskUserCard` (warp-new model) in the
    /// message stream instead of pinning a question to the composer.
    pub fn with_pending_ask(mut self, ask: Option<AskUserUi>) -> Self {
        self.pending_ask = ask;
        self
    }

    /// Fired with the composed response when the user submits the inline ask.
    pub fn with_on_answer_ask<F: FnMut(String, Option<(String, String)>) + 'static>(
        mut self,
        callback: F,
    ) -> Self {
        self.on_answer_ask = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Fired when the user skips the inline ask.
    pub fn with_on_skip_ask<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_skip_ask = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Show a command the harness suspended on for approval (A6/R1) at the end
    /// of the agent's output.
    ///
    /// A new proposal seeds the editor with its first candidate, so the card
    /// opens ready to run or edit. The seed is keyed on the proposal id: a
    /// draft the user emptied or changed is left alone between frames.
    pub fn with_command_proposal(mut self, proposal: Option<CommandProposalUi>) -> Self {
        if let Some(next) = proposal.as_ref() {
            let is_new = self
                .composer_proposal
                .as_ref()
                .map(|current| current.id != next.id)
                .unwrap_or(true);
            if is_new {
                let first = next.candidates.first().cloned().unwrap_or_default();
                *self.composer_proposal_caret.borrow_mut() = first.chars().count();
                *self.composer_proposal_draft.borrow_mut() = first;
                *self.composer_proposal_selection.borrow_mut() = 0;
                *self.composer_proposal_scroll.borrow_mut() = ScrollState::default();
                *self.composer_proposal_editor_scroll.borrow_mut() = ScrollState::default();
                *self.composer_proposal_editing.borrow_mut() = false;
                *self.composer_proposal_follow_up.borrow_mut() = String::new();
                *self.composer_proposal_follow_up_caret.borrow_mut() = 0;
                *self.composer_proposal_follow_up_scroll.borrow_mut() = ScrollState::default();
                *self.composer_proposal_follow_up_focused.borrow_mut() = false;
            }
        }
        self.composer_proposal = proposal;
        self
    }

    /// The app-owned selected candidate index for the approval card.
    pub fn with_command_proposal_selection(mut self, selected: Rc<RefCell<usize>>) -> Self {
        self.composer_proposal_selection = selected;
        self
    }

    /// The app-owned viewport the approval card's command scrolls in.
    pub fn with_command_proposal_scroll(mut self, scroll: Rc<RefCell<ScrollState>>) -> Self {
        self.composer_proposal_scroll = scroll;
        self
    }

    /// The app-owned command the approval card edits: its text, the caret and
    /// the viewport the field scrolls in. All three must live outside the view,
    /// which is rebuilt every frame.
    pub fn with_command_proposal_draft(
        mut self,
        draft: Rc<RefCell<String>>,
        caret: Rc<RefCell<usize>>,
        editor_scroll: Rc<RefCell<ScrollState>>,
    ) -> Self {
        self.composer_proposal_draft = draft;
        self.composer_proposal_caret = caret;
        self.composer_proposal_editor_scroll = editor_scroll;
        self
    }

    /// The app-owned decision-card editing state: whether the command block is
    /// open, and the follow-up text/beam/viewport its No variants carry.
    pub fn with_command_proposal_editing(
        mut self,
        editing: Rc<RefCell<bool>>,
        follow_up: Rc<RefCell<String>>,
        follow_up_caret: Rc<RefCell<usize>>,
        follow_up_scroll: Rc<RefCell<ScrollState>>,
        follow_up_focused: Rc<RefCell<bool>>,
    ) -> Self {
        self.composer_proposal_editing = editing;
        self.composer_proposal_follow_up = follow_up;
        self.composer_proposal_follow_up_caret = follow_up_caret;
        self.composer_proposal_follow_up_scroll = follow_up_scroll;
        self.composer_proposal_follow_up_focused = follow_up_focused;
        self
    }

    /// Draw the pane's approval mode next to the composer's model select.
    pub fn with_composer_approval_mode(mut self, mode: crate::elements::ApprovalMode) -> Self {
        self.composer_approval_mode = Some(mode);
        self
    }

    /// Settings → Appearance → Chat Layout: enable the composer's context
    /// indicator — an empty ring with a progress arc after the access-mode
    /// control, reflecting `usage_last_call` against `usage_context_window`.
    pub fn with_context_indicator(mut self, enabled: bool) -> Self {
        self.context_indicator = enabled;
        self
    }

    /// Alias matching the Appearance setting's key (`context_quota_indicator`).
    pub fn with_context_quota_indicator(self, enabled: bool) -> Self {
        self.with_context_indicator(enabled)
    }

    /// The mode menu's app-owned open flag.
    pub fn with_composer_approval_menu_open(mut self, open: Rc<RefCell<bool>>) -> Self {
        self.composer_approval_menu_open = open;
        self
    }

    /// The mode menu's app-owned keyboard highlight, like its open flag.
    pub fn with_composer_approval_menu_highlight(
        mut self,
        highlight: Rc<RefCell<Option<usize>>>,
    ) -> Self {
        self.composer_approval_menu_highlight = highlight;
        self
    }

    /// Fired with the mode the user picked from the menu or cycled to with
    /// Shift+Tab, so the host stores it on the pane.
    pub fn with_on_select_approval_mode<F: FnMut(crate::elements::ApprovalMode) + 'static>(
        mut self,
        callback: F,
    ) -> Self {
        self.on_select_approval_mode = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Fired with `(proposal id, decision)` when the user approves, edits or
    /// rejects a proposed command, so the host can resume the suspended turn.
    pub fn with_on_command_decision<F: FnMut(crate::elements::DecisionOutcome) + 'static>(
        mut self,
        callback: F,
    ) -> Self {
        self.on_command_decision = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// The prompts queued while the agent was busy, in send order. The card
    /// above the composer draws one row per prompt.
    pub fn with_queued_messages(mut self, messages: Vec<String>) -> Self {
        self.queued_messages = messages;
        self
    }

    /// Whether this conversation's queued-messages card is folded.
    pub fn with_queued_messages_collapsed(mut self, collapsed: bool) -> Self {
        self.queued_messages_collapsed = collapsed;
        self
    }

    /// The app-owned row under the pointer and the row the keyboard focused.
    pub fn with_queued_messages_interaction(
        mut self,
        hover: Rc<RefCell<Option<usize>>>,
        focus: Rc<RefCell<Option<usize>>>,
    ) -> Self {
        self.queued_messages_hover = hover;
        self.queued_messages_focus = focus;
        self
    }

    /// Fired with the row the user asked to send now; sends it immediately and
    /// interrupts the in-flight turn.
    pub fn with_on_send_queued<F: FnMut(usize) + 'static>(mut self, callback: F) -> Self {
        self.on_send_queued = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Fired with the row the user asked to edit; the host puts its words back
    /// into the composer and drops the row.
    pub fn with_on_edit_queued<F: FnMut(usize) + 'static>(mut self, callback: F) -> Self {
        self.on_edit_queued = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Fired with the row the user asked to delete.
    pub fn with_on_delete_queued<F: FnMut(usize) + 'static>(mut self, callback: F) -> Self {
        self.on_delete_queued = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Fired when the header's disclosure chevron folds or opens the card.
    pub fn with_on_toggle_queued_collapsed<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_toggle_queued_collapsed = Some(Rc::new(RefCell::new(callback)));
        self
    }
}
