use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use super::image::{
    lookup_image, resolve_image_target, ChatImage, ImageFigure, ImageLoading, ImageLookup,
};
use super::quote_rail::{QuoteRail, QUOTE_RAIL_WIDTH};
use super::tool_call::{build_live_chain_row, build_tool_call_rows, clipped_line, to_text_span};
use crate::color::ColorU;
use crate::elements::chat_content::{
    group_fragments_into_blocks, ChatAction, ChatBlock, ChatFragment, ChatPlan, ChatRole,
    InlineStyle, ListItem, QuestionsCard, SubAgentRow, TerminalCommandCard, ToolCall,
    ToolDisplayMode, WorkStep, WorkStepStatus, WorkThread,
};
use crate::elements::chat_typography;
use crate::elements::conversation_list_item::truncate_with_ellipsis;
use crate::elements::table_grid::{TableCell, TableGrid};
use crate::elements::terminal_block::TerminalBlockPlumbing;
use crate::elements::{
    Axis, Border, Chip, ConstrainedBox, Container, CrossAxisAlignment, Divider, EdgeInsets,
    Element, Empty, Expanded, FileAttachmentRow, Fill, Flex, HoverRow, Icon, InlineText, LayoutContext,
    MainAxisAlignment, MainAxisSize, Padding, PaintContext, PhotoGrid, Point, ScrollState,
    Scrollable, SizeConstraint, TerminalFilter, Text, TextSpan, TopbarButton,
};
use crate::event::DispatchedEvent;
use crate::geometry::{vec2f, Vector2F};
use crate::platform::text_atlas::FontWeight;
use crate::theme::{ColorToken, FontFamily, SpacingToken};

/// The paragraph size of a transcript row; the marker is centred on the
/// first line's box rather than on the row's top edge. DSH's 14 px content
/// size, from the shared chat type sheet.
const MESSAGE_FONT_SIZE: f32 = chat_typography::BODY_SIZE;
/// An assistant paragraph's line height: DSH's 14 / 24.
const MESSAGE_LINE_HEIGHT: f32 = chat_typography::BODY_LH;
/// The user's own message: DSH's 14 / 22 bubble line height.
const USER_MESSAGE_LINE_HEIGHT: f32 = chat_typography::USER_LH;
/// Whether a block is prose (the markdown body, which DSH separates with its
/// 16 px block gap) or a process step (a reasoning row, a notice, a command
/// block, which keep the tighter step rhythm).
#[derive(Clone, Copy, PartialEq, Eq)]
enum BlockFlow {
    Prose,
    Process,
}

impl BlockFlow {
    fn of(block: &ChatBlock) -> Self {
        match block {
            ChatBlock::Reasoning { .. } | ChatBlock::Notice { .. } | ChatBlock::Terminal(_) => {
                Self::Process
            }
            _ => Self::Prose,
        }
    }
}

/// Lays a user bubble out at DSH's capped width and paints it against the
/// transcript's trailing edge.
///
/// The row itself still spans the lane — the assistant's rows and the sticky
/// turn's row probe both expect a full-width row — but the bubble inside it is
/// only as wide as its text, capped at [`user_bubble_max_width`], and
/// right-aligned. A `Flex` row would also work, but the wrapper states the
/// constraint and the paint offset in one place: the bubble is laid out under
/// the capped width, then painted at `row_width - bubble_width`.
///
/// [`user_bubble_max_width`]: crate::elements::chat_typography::user_bubble_max_width
struct RightAlignedBubble {
    child: Box<dyn Element>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl RightAlignedBubble {
    fn new(child: Box<dyn Element>) -> Self {
        Self {
            child,
            size: None,
            origin: None,
        }
    }
}

impl Element for RightAlignedBubble {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &crate::elements::AppContext,
    ) -> Vector2F {
        let lane = constraint.max.x;
        let max_width = chat_typography::user_bubble_max_width(lane);
        let child_constraint = SizeConstraint::new(
            vec2f(0.0, constraint.min.y),
            vec2f(max_width, constraint.max.y),
        );
        let child_size = self.child.layout(child_constraint, ctx, app);
        // The wrapper claims the lane so the sticky row probe, the transcript
        // column and the hover/selection surfaces all see the same row width;
        // only the painted bubble inside is narrow.
        let width = if lane.is_finite() {
            lane.max(child_size.x)
        } else {
            child_size.x
        };
        let size = vec2f(width, child_size.y);
        self.size = Some(size);
        size
    }

    fn paint(
        &mut self,
        origin: Vector2F,
        ctx: &mut PaintContext,
        app: &crate::elements::AppContext,
    ) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let row_width = self.size.map(|size| size.x).unwrap_or(0.0);
        let child_width = self.child.size().map(|size| size.x).unwrap_or(row_width);
        // The bubble keeps a small inset from the lane's trailing edge instead
        // of touching it: the chat column's right margin reads the same for the
        // user's message as for the assistant's prose.
        let right_inset =
            chat_typography::USER_BUBBLE_RIGHT_INSET.min((row_width - child_width).max(0.0));
        self.child.paint(
            origin + vec2f((row_width - child_width - right_inset).max(0.0), 0.0),
            ctx,
            app,
        );
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    fn dispatch_event(
        &mut self,
        event: &DispatchedEvent,
        ctx: &mut crate::elements::EventContext,
        app: &crate::elements::AppContext,
    ) -> bool {
        self.child.dispatch_event(event, ctx, app)
    }
}

pub struct ChatMessageBubble {
    role: ChatRole,
    fragments: Vec<ChatFragment>,
    tool_calls: Vec<ToolCall>,
    /// The plan this turn produced, when it produced one. It is the first
    /// content of the tool chain, under the chain header that states its
    /// progress, so it stays visible while the run is live and after it
    /// settles.
    plan: Option<ChatPlan>,
    /// Whether this message belongs to the turn that is running right now. The
    /// live run parent stays expanded (and its Working tail stays visible)
    /// until the turn completes, not merely until its last call finishes.
    turn_running: bool,
    on_action: Option<Rc<RefCell<dyn FnMut(ChatAction) + 'static>>>,
    /// The transcript's text recording, shared with every text-bearing block so
    /// a drag over the transcript can select and copy what was drawn.
    text_selection: Option<Rc<RefCell<crate::elements::SelectableText>>>,
    /// App-owned per-block filter state, keyed by a terminal block's content
    /// key; shared so the tray's open flag + selection persist across frames.
    terminal_filters: Rc<RefCell<HashMap<String, TerminalFilter>>>,
    /// Kept for the app's existing wiring. Reasoning is never rendered, so the
    /// map no longer changes what the bubble paints.
    #[allow(dead_code)]
    reasoning_expanded: Rc<RefCell<HashMap<String, bool>>>,
    /// App-owned three-state fold per tool call, keyed by the call's
    /// [`tool_fold_key`](crate::elements::chat_content::tool_fold_key); shared so a call the user folded stays folded (and one
    /// they opened stays open) across the per-frame rebuild.
    tool_fold: Rc<RefCell<HashMap<String, ToolDisplayMode>>>,
    /// The tool row under the pointer, reported by the row's paint; the next
    /// frame draws that row's arrow and its white label.
    tool_hover: Rc<RefCell<Option<String>>>,
    /// App-owned fold per transcript card (questions, command, work thread),
    /// keyed by the card's own `key`; shared so a card the user opened stays
    /// open across the per-frame rebuild.
    card_fold: Rc<RefCell<HashMap<String, bool>>>,
    /// The live sub-agent records the parent's tool-call rows read their status
    /// from, keyed by the id of the tool call that spawned the child. The app
    /// holds them from S4's `chat:subagent_*` events.
    sub_agents: HashMap<String, SubAgentRow>,
    /// The model the pane's turns run on, which a running child's row names
    /// beside what the child is doing. Empty draws no model there.
    sub_agent_model: String,
    /// The shared spinner phase a running sub-agent card's mark advances with.
    spinner_phase: f32,
    /// Whether this transcript draws the Knowledge Work layout: the stored
    /// work summary instead of the individual tool chain.
    knowledge_work: bool,
    /// Whether the running tool text and the Working tail shimmer.
    animations: bool,
    /// The app-stored summary of this turn's tool run, drawn in Knowledge Work.
    work_summary: Option<String>,
    /// The run's RFC3339 start/finish. `finished` is `None` while running, so
    /// the parent row can state the live clock.
    work_started_at: Option<String>,
    work_finished_at: Option<String>,
    /// The turn's current live phase, and the age the host observed for it.
    /// While a running message has no call yet the bubble draws this as its
    /// first chain row; once a call lands the row keeps the call's own label.
    /// `None` on a settled message.
    live_chain_label: Option<String>,
    live_chain_elapsed: Option<Duration>,
    /// The whole-transcript filter, applied to every terminal block.
    global_terminal_filter: Option<TerminalFilter>,
    on_copy_terminal: Option<Rc<RefCell<dyn FnMut(String) + 'static>>>,
    /// A muted origin line the side-question bubble leads with: the main
    /// conversation's text where this question started, plus a Show action
    /// that reveals it.
    origin_header: Option<String>,
    on_show_origin: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    /// The fold key of the `Message from Parent Agent` card a sub-agent's first
    /// user row is drawn as. `None` keeps the ordinary user bubble.
    parent_message_key: Option<String>,
    /// Photo files attached to a user message, drawn as rounded frames ABOVE
    /// the message bubble (never inside it).
    photo_attachments: Vec<String>,
    /// Non-image files attached to a user message, drawn as icon+basename tags
    /// ABOVE the message bubble (never as raw filesystem paths in its text).
    file_attachments: Vec<String>,
    /// Clicking one of those frames opens the host's enlarged photo preview.
    on_open_photo: Option<Rc<RefCell<dyn FnMut(String) + 'static>>>,
    band_padding: Option<EdgeInsets>,
    root: Option<Box<dyn Element>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl ChatMessageBubble {
    pub fn new(role: ChatRole, fragments: Vec<ChatFragment>) -> Self {
        Self {
            role,
            fragments,
            tool_calls: Vec::new(),
            plan: None,
            turn_running: false,
            on_action: None,
            text_selection: None,
            terminal_filters: Rc::new(RefCell::new(HashMap::new())),
            reasoning_expanded: Rc::new(RefCell::new(HashMap::new())),
            tool_fold: Rc::new(RefCell::new(HashMap::new())),
            tool_hover: Rc::new(RefCell::new(None)),
            card_fold: Rc::new(RefCell::new(HashMap::new())),
            sub_agents: HashMap::new(),
            sub_agent_model: String::new(),
            spinner_phase: 0.0,
            knowledge_work: false,
            animations: true,
            work_summary: None,
            work_started_at: None,
            work_finished_at: None,
            live_chain_label: None,
            live_chain_elapsed: None,
            global_terminal_filter: None,
            on_copy_terminal: None,
            origin_header: None,
            on_show_origin: None,
            parent_message_key: None,
            photo_attachments: Vec::new(),
            file_attachments: Vec::new(),
            on_open_photo: None,
            band_padding: None,
            root: None,
            size: None,
            origin: None,
        }
    }

    /// Use an explicit band inset instead of the transcript's default. The
    /// formatted Markdown viewer owns its one 6 px edge.
    pub fn with_band_padding(mut self, padding: EdgeInsets) -> Self {
        self.band_padding = Some(padding);
        self
    }

    /// Lead a user bubble with the Side Question origin: the muted
    /// `Started during “…”` line and its Show action.
    pub fn with_origin_header<F: FnMut() + 'static>(
        mut self,
        text: impl Into<String>,
        on_show: F,
    ) -> Self {
        self.origin_header = Some(text.into());
        self.on_show_origin = Some(Rc::new(RefCell::new(on_show)));
        self
    }

    /// Draw this user row as the `Message from Parent Agent` disclosure card
    /// that leads a sub-agent's own transcript. `key` is the shared card-fold
    /// key, so the chevron's open state survives the per-frame rebuild.
    pub fn with_parent_message_card(mut self, key: impl Into<String>) -> Self {
        self.parent_message_key = Some(key.into());
        self
    }

    /// Photos attached to a user message: rounded frames drawn above the
    /// message bubble, in submission order.
    pub fn with_photo_attachments(mut self, photos: Vec<String>) -> Self {
        self.photo_attachments = photos;
        self
    }

    /// Non-image files attached to a user message: icon+basename tags drawn
    /// above the message bubble, in submission order.
    pub fn with_file_attachments(mut self, files: Vec<String>) -> Self {
        self.file_attachments = files;
        self
    }

    /// The host's handler for opening a transcript photo in the enlarged
    /// preview overlay.
    pub fn with_on_open_photo<F: FnMut(String) + 'static>(mut self, callback: F) -> Self {
        self.on_open_photo = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn with_tool_calls(mut self, tool_calls: Vec<ToolCall>) -> Self {
        self.plan = ChatPlan::from_tool_calls(&tool_calls);
        self.tool_calls = tool_calls;
        self
    }

    /// Draw the turn's plan card. A plan derived from the calls still wins: the
    /// caller passes the same value the message carries.
    pub fn with_plan(mut self, plan: Option<ChatPlan>) -> Self {
        self.plan = plan;
        self
    }

    /// Mark this message as part of the turn that is still running, so its tool
    /// run parent stays live/open even between individual calls.
    pub fn with_turn_running(mut self, running: bool) -> Self {
        self.turn_running = running;
        self
    }

    /// Share the app-owned cell that names the tool row under the pointer, so
    /// a chain's header can draw its arrow without a hover band behind it.
    pub fn with_tool_hover(mut self, tool_hover: Rc<RefCell<Option<String>>>) -> Self {
        self.tool_hover = tool_hover;
        self
    }

    /// Share the app-owned fold map for the transcript cards (questions, a
    /// terminal command, the work thread), keyed by each card's `key`.
    pub fn with_card_fold(mut self, card_fold: Rc<RefCell<HashMap<String, bool>>>) -> Self {
        self.card_fold = card_fold;
        self
    }

    /// Share the transcript's text recording with this bubble, so every text
    /// block it draws can be selected and copied.
    pub fn with_text_selection(
        mut self,
        selection: Rc<RefCell<crate::elements::SelectableText>>,
    ) -> Self {
        self.text_selection = Some(selection);
        self
    }

    /// Attach the transcript's recording to `element` when the bubble has one.
    fn recorded(&self, element: InlineText) -> InlineText {
        match &self.text_selection {
            Some(selection) => element.with_text_selection(Rc::clone(selection)),
            None => element,
        }
    }

    fn recorded_text(&self, element: Text) -> Text {
        match &self.text_selection {
            Some(selection) => element.with_text_selection(Rc::clone(selection)),
            None => element,
        }
    }

    pub fn with_on_action<F: FnMut(ChatAction) + 'static>(mut self, callback: F) -> Self {
        self.on_action = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn with_terminal_filters(
        mut self,
        terminal_filters: Rc<RefCell<HashMap<String, TerminalFilter>>>,
    ) -> Self {
        self.terminal_filters = terminal_filters;
        self
    }

    /// Set the app-owned collapsed/expanded map for this bubble's reasoning
    /// rows, so a row the user expanded stays expanded across frames.
    pub fn with_reasoning_expanded(
        mut self,
        reasoning_expanded: Rc<RefCell<HashMap<String, bool>>>,
    ) -> Self {
        self.reasoning_expanded = reasoning_expanded;
        self
    }

    /// Set the app-owned three-state fold map for this bubble's tool calls, so
    /// a folded call stays folded across the per-frame rebuild.
    pub fn with_tool_fold(
        mut self,
        tool_fold: Rc<RefCell<HashMap<String, ToolDisplayMode>>>,
    ) -> Self {
        self.tool_fold = tool_fold;
        self
    }

    /// Set the live sub-agent records this bubble's rows read their status from,
    /// keyed by the id of the tool call that spawned each child.
    pub fn with_sub_agents(mut self, sub_agents: HashMap<String, SubAgentRow>) -> Self {
        self.sub_agents = sub_agents;
        self
    }

    /// Set the model a running child's row names beside what the child is
    /// doing (`Responding (deepseek)`).
    pub fn with_sub_agent_model(mut self, model: impl Into<String>) -> Self {
        self.sub_agent_model = model.into();
        self
    }

    /// Set the shared spinner phase a running sub-agent card's mark advances
    /// with, so it turns with the pane's dock and footer.
    pub fn with_spinner_phase(mut self, phase: f32) -> Self {
        self.spinner_phase = phase;
        self
    }

    /// Draw the Knowledge Work layout for this message: one natural-language
    /// summary row in place of the tool chain.
    pub fn with_knowledge_work(mut self, knowledge_work: bool) -> Self {
        self.knowledge_work = knowledge_work;
        self
    }

    /// Whether the running tool text and the Working tail may shimmer.
    pub fn with_animations(mut self, animations: bool) -> Self {
        self.animations = animations;
        self
    }

    /// The app-stored summary of this turn's tool run. It is set in both
    /// layouts; Software Engineering simply does not draw it.
    pub fn with_work_summary(mut self, summary: Option<String>) -> Self {
        self.work_summary = summary;
        self
    }

    /// The turn's live phase (and observed age) for a running message that has
    /// no tool call yet. The bubble draws it as the first row of the tool
    /// chain, so the chain's header is the one live surface and no separate
    /// thinking/Working block is needed.
    pub fn with_live_chain(mut self, label: Option<String>, elapsed: Option<Duration>) -> Self {
        self.live_chain_label = label;
        self.live_chain_elapsed = elapsed;
        self
    }

    /// The run's span, used by the parent row's duration and live label.
    pub fn with_work_span(
        mut self,
        started_at: Option<String>,
        finished_at: Option<String>,
    ) -> Self {
        self.work_started_at = started_at;
        self.work_finished_at = finished_at;
        self
    }

    pub fn with_global_terminal_filter(mut self, filter: Option<TerminalFilter>) -> Self {
        self.global_terminal_filter = filter;
        self
    }

    pub fn with_on_copy_terminal(
        mut self,
        on_copy: Option<Rc<RefCell<dyn FnMut(String) + 'static>>>,
    ) -> Self {
        self.on_copy_terminal = on_copy;
        self
    }

    pub fn role(&self) -> ChatRole {
        self.role
    }

    pub fn fragments(&self) -> &[ChatFragment] {
        &self.fragments
    }

    /// The plumbing every terminal block this bubble draws shares: the
    /// app-owned per-block filter state, the whole-transcript filter and the
    /// copy handler.
    fn terminal_plumbing(&self) -> TerminalBlockPlumbing {
        TerminalBlockPlumbing::new(
            self.terminal_filters.clone(),
            self.global_terminal_filter.clone(),
            self.on_copy_terminal.clone(),
        )
    }

    fn rebuild(&mut self, app: &crate::elements::AppContext, lane: f32) {
        // The transcript's prose rhythm: DSH's markdown block gap is 16 px; the
        // process rows keep the older, tighter rhythm (a reasoning row and a
        // notice are steps of the reply rather than prose blocks).
        let prose_gap = chat_typography::block_gap(app);
        let process_gap = app.theme.spacing_px(SpacingToken::Sm);
        let parent_message = self.parent_message_key.is_some();
        // The parent-message card is flat prose inside a card, not a right-
        // aligned user bubble: it takes the assistant's full width, body size
        // and markdown rhythm so its rich body (paragraphs, code chips, bold,
        // numbered list) reads exactly as it was written.
        let user = self.role == ChatRole::User && !parent_message;

        // A user bubble hugs its widest block up to DSH's cap. The assistant's
        // rows stay a full-width stretch column.
        let content_max = if user {
            (chat_typography::user_bubble_max_width(lane) - 2.0 * chat_typography::BAND_PADDING_X)
                .max(0.0)
        } else {
            f32::INFINITY
        };
        // The width a block may lay itself out in: the lane less the band's
        // own inset. A table uses it to decide whether it fits or scrolls.
        let content_lane = if user {
            content_max
        } else {
            (lane - 2.0 * chat_typography::BAND_PADDING_X).max(0.0)
        };
        let mut column = Flex::column().with_cross_axis_alignment(if user {
            CrossAxisAlignment::Start
        } else {
            CrossAxisAlignment::Stretch
        });

        // The assistant's own words lead the calls they announce: the harness
        // stores a step's preamble in the same row as its calls, and grok-build
        // paints that message before the calls it made. The calls are part of
        // the reply and take no terminal plumbing: a call never draws a block,
        // a copy button or a filter, which belong to a command the user ran.
        //
        // The gaps are per pair rather than the column's uniform spacing: DSH's
        // prose-block gap is 16 px, while the process rows (reasoning, notices)
        // keep the tighter step rhythm. A heading carries its own DSH top
        // margin: 32 px over the blocks, i.e. the gap plus the rest of the
        // margin; h4's margin is the 16 px gap alone.
        // A side-question bubble opens with where it started: the main
        // conversation's text (truncated) behind a muted branch mark, and a
        // Show action that takes the reader back to that turn. It is part of
        // the bubble's own surface, so it reads as provenance of the words
        // under it rather than as another message.
        if user {
            if let Some(origin) = self.origin_header.clone() {
                if let Some(header) = self.build_origin_header(&origin, app, content_max) {
                    column = column.with_child(header);
                    column = column.with_child(
                        Empty::new()
                            .with_size(vec2f(0.0, chat_typography::block_gap(app)))
                            .finish(),
                    );
                }
            }
        }
        let blocks = group_fragments_into_blocks(&self.fragments);
        let mut previous: Option<BlockFlow> = None;
        for block in &blocks {
            // Reasoning is never drawn in the transcript. The live tool
            // chain's first row carries the phase while the model thinks, and
            // the thought's tokens stay out of the chat in every state: no
            // streaming body, no settled `Thought` disclosure, no block. It
            // also takes no space, so skipping it is the first thing the loop
            // does.
            if matches!(block, ChatBlock::Reasoning { .. }) {
                continue;
            }
            let flow = BlockFlow::of(block);
            let gap = match previous {
                None => 0.0,
                Some(BlockFlow::Prose) if flow == BlockFlow::Prose => prose_gap,
                Some(_) => process_gap,
            };
            if gap > 0.0 {
                column = column.with_child(Empty::new().with_size(vec2f(0.0, gap)).finish());
            }
            let mut element = self.render_block(block, app, content_lane);
            // DSH's heading margins: h1–h3 keep 32 px above and 16 below, h4
            // 16 either side. The pair gap already supplies 16 below; the top
            // margin is split between the pair gap and a padding on the
            // heading, so the space above a heading is 32 from the prose above
            // it, or the whole margin when it opens the message.
            if let ChatBlock::Heading { level, .. } = block {
                if *level <= 3 {
                    let top = (chat_typography::H1_TOP_MARGIN - gap).max(0.0);
                    if top > 0.0 {
                        element =
                            Padding::new(element, EdgeInsets::new(0.0, top, 0.0, 0.0)).finish();
                    }
                }
            }
            if user && content_max.is_finite() {
                element = ConstrainedBox::new(element)
                    .with_max_width(content_max)
                    .finish();
            }
            column = column.with_child(element);
            previous = Some(flow);
        }

        // A running message with no call yet still owns the chain's first row:
        // the phase (`Thinking`, `Reading files`, `Running tests`) and the
        // observed clock. It sits exactly where the calls will be drawn, so the
        // chain starts in place instead of being pinned to the chat's bottom.
        // A plan is chain content: the header that states its progress is the
        // same header the calls fold under.
        let has_chain_call = self.plan.is_some()
            || self
                .tool_calls
                .iter()
                .any(|call| !ChatPlan::is_plan_tool(&call.name));
        if self.turn_running && !has_chain_call {
            if let Some(label) = self.live_chain_label.as_deref() {
                let gap = match previous {
                    Some(BlockFlow::Prose) => prose_gap,
                    Some(BlockFlow::Process) => process_gap,
                    None => 0.0,
                };
                if gap > 0.0 {
                    column = column.with_child(Empty::new().with_size(vec2f(0.0, gap)).finish());
                }
                let mut row = build_live_chain_row(
                    label,
                    self.live_chain_elapsed,
                    self.spinner_phase,
                    self.animations,
                    app,
                );
                if user && content_max.is_finite() {
                    row = ConstrainedBox::new(row)
                        .with_max_width(content_max)
                        .finish();
                }
                column = column.with_child(row);
                previous = Some(BlockFlow::Process);
            }
        }

        if has_chain_call {
            // The reply's own prose hands the calls the same gap it gives the
            // next paragraph; a process row keeps the tight step rhythm.
            let gap = match previous {
                Some(BlockFlow::Prose) => prose_gap,
                Some(BlockFlow::Process) => process_gap,
                None => 0.0,
            };
            if gap > 0.0 {
                column = column.with_child(Empty::new().with_size(vec2f(0.0, gap)).finish());
            }
            let mut calls = build_tool_call_rows(
                &self.tool_calls,
                self.plan.as_ref(),
                &self.tool_fold,
                &self.tool_hover,
                &self.sub_agents,
                &self.sub_agent_model,
                self.spinner_phase,
                self.knowledge_work,
                self.animations,
                self.work_summary.as_deref(),
                self.work_started_at.as_deref(),
                self.work_finished_at.as_deref(),
                self.turn_running,
                self.live_chain_label.as_deref(),
                self.live_chain_elapsed,
                &self.on_action,
                app,
            );
            if user && content_max.is_finite() {
                calls = ConstrainedBox::new(calls)
                    .with_max_width(content_max)
                    .finish();
            }
            column = column.with_child(calls);
        }

        // DSH's user message is a right-aligned bubble, not a pane-wide band:
        // its stack is capped at `min(content-width * 0.702, 82%)`, its surface
        // is the bubble token, and its 20 px radius carries the 10 × 16 inset.
        // The agent's own reply (and the tool rows above it) stays flat prose:
        // no fill, no border, no radius, at the transcript's full width.
        let content = column.finish();

        let band_padding = self.band_padding.unwrap_or_else(|| {
            EdgeInsets::new(
                chat_typography::BAND_PADDING_X,
                chat_typography::BAND_PADDING_Y,
                chat_typography::BAND_PADDING_X,
                chat_typography::BAND_PADDING_Y,
            )
        });
        let band = Container::new(content).with_padding(band_padding);
        // A user message with attachments draws them ABOVE its text bubble
        // (never inside it): photos as rounded photo frames, non-image files
        // as icon+basename tags. An attachment-only message has no bubble body
        // at all: the attachments are the message.
        let photos = (self.role == ChatRole::User
            && !parent_message
            && !self.photo_attachments.is_empty())
        .then(|| {
            PhotoGrid::new(
                self.photo_attachments.clone(),
                self.on_open_photo.clone(),
            )
            .finish()
        });
        let files = (self.role == ChatRole::User
            && !parent_message
            && !self.file_attachments.is_empty())
        .then(|| {
            let mut row = FileAttachmentRow::new(
                self.file_attachments
                    .iter()
                    .cloned()
                    .enumerate()
                    .map(|(index, path)| (index, path))
                    .collect(),
                None,
            )
            .with_plain_at_rest(true);
            if let Some(callback) = self.on_action.clone() {
                row = row.with_on_click(move |path| {
                    (callback.borrow_mut())(ChatAction::OpenFile(path));
                });
            }
            row.finish()
        });
        let attachments = match (photos, files) {
            (None, None) => None,
            (Some(photos), None) => Some(photos),
            (None, Some(files)) => Some(files),
            (Some(photos), Some(files)) => Some(
                Flex::column()
                    .with_main_axis_size(MainAxisSize::Min)
                    .with_cross_axis_alignment(CrossAxisAlignment::End)
                    .with_child(photos)
                    .with_child(Empty::new().with_size(vec2f(0.0, 8.0)).finish())
                    .with_child(files)
                    .finish(),
            ),
        }
        .map(|attachments| RightAlignedBubble::new(attachments).finish());
        let has_bubble_content = !self.fragments.is_empty()
            || self.origin_header.is_some()
            || has_chain_call
            || self.turn_running;
        let bubble: Box<dyn Element> = match self.role {
            ChatRole::User if parent_message => self.build_parent_message_card(band, app),
            ChatRole::User => {
                // Goble's `SurfaceRaised` is its neutral raised surface — the
                // equivalent of DSH's dark `--dsw-specific-bubble`
                // (neutral-bluish-850). Keeping it a theme token means the
                // light and preset palettes follow it too.
                let bubble = band
                    .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
                    .with_corner_radius(chat_typography::USER_BUBBLE_RADIUS)
                    .finish();
                RightAlignedBubble::new(bubble).finish()
            }
            // Assistant and tool rows keep the full-width, flat band: the
            // padding is the transcript's own inset, not a surface.
            ChatRole::Assistant | ChatRole::Tool => band.finish(),
        };
        self.root = Some(match (attachments, has_bubble_content) {
            (Some(attachments), true) => Flex::column()
                .with_main_axis_size(MainAxisSize::Min)
                .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
                .with_child(attachments)
                .with_child(Empty::new().with_size(vec2f(0.0, 8.0)).finish())
                .with_child(bubble)
                .finish(),
            (Some(attachments), false) => attachments,
            (None, _) => bubble,
        });
    }

    /// The `Message from Parent Agent` card a sub-agent's first user row is
    /// drawn as: a bordered disclosure panel whose header folds the rich body
    /// (paragraphs, inline code chips, bold, numbered lists) the parent wrote.
    fn build_parent_message_card(
        &self,
        band: Container,
        app: &crate::elements::AppContext,
    ) -> Box<dyn Element> {
        let Some(key) = self.parent_message_key.clone() else {
            return band.finish();
        };
        let open = *self.card_fold.borrow().get(&key).unwrap_or(&true);
        let fold = self.card_fold.clone();
        let toggle_key = key.clone();
        let header = HoverRow::new(
            Flex::row()
                .with_main_axis_size(MainAxisSize::Max)
                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                .with_spacing(6.0)
                .with_child(
                    Icon::new(if open {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    })
                    .with_size(14.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
                )
                .with_child(
                    Text::new("Message from Parent Agent")
                        .with_theme_color(ColorToken::Text, app)
                        .with_font_family(chat_typography::chat_font(app))
                        .with_font_size(chat_typography::SMALL_SIZE)
                        .with_line_height(chat_typography::PILL_LH)
                        .with_weight(FontWeight::Medium)
                        .with_max_lines(1)
                        .finish(),
                )
                .finish(),
        )
        .with_padding(EdgeInsets::new(12.0, 8.0, 12.0, 8.0))
        .with_corner_radius(8.0)
        .with_quiet_hover()
        .with_on_click(move || {
            let mut folds = fold.borrow_mut();
            let entry = folds.entry(toggle_key.clone()).or_insert(true);
            *entry = !*entry;
        })
        .finish();
        let mut column = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_main_axis_size(MainAxisSize::Min)
            .with_child(header);
        if open {
            column = column
                .with_child(Divider::horizontal().finish())
                .with_child(band.finish());
        }
        Container::new(column.finish())
            .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
            .with_border(chat_typography::card_border(app))
            .with_corner_radius(10.0)
            .finish()
    }

    /// The muted Side Question origin row: branch mark, `Started during “…“`
    /// and the Show action at the trailing edge.
    fn build_origin_header(
        &self,
        text: &str,
        app: &crate::elements::AppContext,
        content_max: f32,
    ) -> Option<Box<dyn Element>> {
        let family = chat_typography::chat_font(app);
        // The header is one line: the provenance is measured against the space
        // the bubble leaves once the branch mark and the Show action have their
        // slots, then cut with an ellipsis there. It is never wrapped into a
        // second row, and Show is never starved of its width.
        let text_budget = (content_max - 92.0).max(80.0);
        let preview = truncate_with_ellipsis(
            &format!("Started during “{text}”"),
            chat_typography::ROW_SIZE,
            chat_typography::PILL_LH,
            text_budget,
        );
        let mut row = Flex::row()
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(6.0)
            .with_child(
                Icon::new("branch")
                    .with_size(13.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_child(
                // Cap the provenance text so it can never starve the Show
                // action of its slot, even in a narrow side panel.
                ConstrainedBox::new(
                    Text::new(preview)
                        .with_theme_color(ColorToken::Muted, app)
                        .with_font_family(family)
                        .with_font_size(chat_typography::ROW_SIZE)
                        .with_line_height(chat_typography::PILL_LH)
                        .with_max_lines(1)
                        .finish(),
                )
                .with_max_width(text_budget)
                .finish(),
            );
        if let Some(callback) = self.on_show_origin.clone() {
            let show = HoverRow::new(
                Text::new("Show")
                    .with_theme_color(ColorToken::Text, app)
                    .with_font_family(family)
                    .with_font_size(chat_typography::ROW_SIZE)
                    .with_line_height(chat_typography::PILL_LH)
                    .finish(),
            )
            .with_padding(EdgeInsets::new(5.0, 1.0, 5.0, 1.0))
            .with_corner_radius(5.0)
            .with_on_click(move || (callback.borrow_mut())())
            .finish();
            row = row.with_child(show);
        }
        Some(row.finish())
    }

    fn render_block(
        &self,
        block: &ChatBlock,
        app: &crate::elements::AppContext,
        lane: f32,
    ) -> Box<dyn Element> {
        match block {
            ChatBlock::Paragraph(spans) => {
                // Prose takes the Settings family through the one seam; an
                // inline code span keeps the mono family the span resolver
                // gave it, because DSH draws inline code with its code stack.
                // The user's own row is DSH's 14 / 22 bubble line; the agent's
                // prose is the 14 / 24 markdown base.
                let line_height = if self.role == ChatRole::User {
                    USER_MESSAGE_LINE_HEIGHT
                } else {
                    MESSAGE_LINE_HEIGHT
                };
                let family = chat_typography::chat_font(app);
                // A code chip's tint is mixed over the surface the message is
                // painted on, so the user's raised bubble and the assistant's
                // flat content need different bases for the same accent.
                let code_chip_background_color = crate::elements::code_chip_background(
                    app,
                    match self.role {
                        ChatRole::User => app.theme.color(ColorToken::SurfaceRaised),
                        ChatRole::Assistant | ChatRole::Tool => {
                            app.theme.color(ColorToken::ContentBg)
                        }
                    },
                );
                let text_spans = spans
                    .iter()
                    .map(|s| {
                        let span =
                            to_text_span(s, app, &self.on_action, code_chip_background_color);
                        if matches!(s.style, InlineStyle::Code) {
                            span
                        } else {
                            span.with_family(family)
                        }
                    })
                    .collect();
                self.recorded(InlineText::new(text_spans))
                    .with_font_size(MESSAGE_FONT_SIZE)
                    .with_line_height(line_height)
                    .with_fit_content(self.role == ChatRole::User)
                    .finish()
            }
            ChatBlock::Heading { level, text } => {
                // DSH's markdown heading ladder: 21/30, 19/28, 18/26, 14/24,
                // the first three bold and h4 semibold.
                let (font_size, line_height, weight) = match level {
                    1 => (
                        chat_typography::H1_SIZE,
                        chat_typography::H1_LH,
                        FontWeight::Bold,
                    ),
                    2 => (
                        chat_typography::H2_SIZE,
                        chat_typography::H2_LH,
                        FontWeight::Bold,
                    ),
                    3 => (
                        chat_typography::H3_SIZE,
                        chat_typography::H3_LH,
                        FontWeight::Bold,
                    ),
                    _ => (
                        chat_typography::H4_SIZE,
                        chat_typography::H4_LH,
                        FontWeight::SemiBold,
                    ),
                };
                self.recorded_text(
                    Text::new(text.clone())
                        .with_theme_color(ColorToken::Text, app)
                        .with_font_family(chat_typography::chat_font(app))
                        .with_font_size(font_size)
                        .with_line_height(line_height)
                        .with_weight(weight),
                )
                .finish()
            }
            ChatBlock::CodeBlock { lang, code } => super::code_card::build_code_card(
                app,
                lang.as_deref(),
                code,
                &self.on_action,
                self.text_selection.as_ref(),
            ),
            ChatBlock::Ansi { text } => {
                // Coloured output is prose. The escapes pick the glyph colours
                // and the transcript's own surface stays behind them, so the
                // block reads as a coloured paragraph rather than a code panel.
                // A terminal line is already complete, so each line is its own
                // flow; the column keeps them one under the other without the
                // blank line a hard break inside one flow would leave.
                let mut column =
                    Flex::column().with_cross_axis_alignment(CrossAxisAlignment::Stretch);
                for line in crate::elements::chat_content::ansi::parse(text) {
                    let spans: Vec<TextSpan> = line
                        .into_iter()
                        .map(|run| {
                            // A run with no foreground keeps the theme's text
                            // colour, exactly as a reset returns a terminal to
                            // its default.
                            let mut span = TextSpan::plain(run.text)
                                .with_family(chat_typography::chat_font(app));
                            if let Some(color) = run.color {
                                span = span.with_color(color);
                            }
                            span.with_weight(if run.bold {
                                FontWeight::Bold
                            } else {
                                FontWeight::Regular
                            })
                            .with_italic(run.italic)
                            .with_underline(run.underline)
                            .with_strikeout(run.strikeout)
                        })
                        .collect();
                    column = column.with_child(
                        self.recorded(InlineText::new(spans))
                            .with_font_size(MESSAGE_FONT_SIZE)
                            .with_line_height(MESSAGE_LINE_HEIGHT)
                            .finish(),
                    );
                }
                column.finish()
            }
            ChatBlock::List { items, start } => self.render_list(items, *start, app, lane),
            // A quote is an indent plus a rail, not a rounded box.
            ChatBlock::BlockQuote(inner) => QuoteRail::new(
                self.render_blocks(inner, app, lane),
                app.theme.spacing_px(SpacingToken::Md),
            )
            .finish(),
            ChatBlock::Table { header, rows } => self.render_table(header, rows, app, lane),
            ChatBlock::Rule => Divider::horizontal().finish(),
            // A notice is DSH's compaction-marker row: one quiet
            // process-sized line, no band behind it.
            ChatBlock::Notice { text } => self
                .recorded_text(
                    Text::new(text.clone())
                        .with_color(chat_typography::chat_ink_quiet(app))
                        .with_font_family(chat_typography::chat_font(app))
                        .with_font_size(chat_typography::ROW_SIZE)
                        .with_line_height(chat_typography::ROW_LH),
                )
                .finish(),
            ChatBlock::Image { alt, url } => {
                let target = resolve_image_target(url);
                let action = target.action();
                match lookup_image(&target, app) {
                    ImageLookup::Ready(decoded) => {
                        let on_action = self.on_action.clone();
                        let click = action.clone();
                        let image = ChatImage::new(decoded, self.role == ChatRole::User, app);
                        // The picture is the hit target: a local file opens in a
                        // file pane, a remote URL through the guarded opener. The
                        // caption below stays inert prose.
                        let image = Chip::flat(image.finish())
                            .with_on_click(move || {
                                if let Some(cb) = on_action.as_ref() {
                                    (cb.borrow_mut())(click.clone());
                                }
                            })
                            .finish();
                        let caption = (!alt.trim().is_empty()).then(|| {
                            Text::new(alt.clone())
                                .with_color(chat_typography::chat_ink_quiet(app))
                                .with_font_family(chat_typography::chat_font(app))
                                .with_font_size(chat_typography::SMALL_SIZE)
                                .with_line_height(chat_typography::SMALL_LH)
                                .finish()
                        });
                        return ImageFigure::new(image, caption).finish();
                    }
                    ImageLookup::Pending => {
                        let on_action = self.on_action.clone();
                        let click = action.clone();
                        let image = ImageLoading::chat(self.role == ChatRole::User, app);
                        let image = Chip::flat(image.finish())
                            .with_on_click(move || {
                                if let Some(cb) = on_action.as_ref() {
                                    (cb.borrow_mut())(click.clone());
                                }
                            })
                            .finish();
                        let caption = (!alt.trim().is_empty()).then(|| {
                            Text::new(alt.clone())
                                .with_color(chat_typography::chat_ink_quiet(app))
                                .with_font_family(chat_typography::chat_font(app))
                                .with_font_size(chat_typography::SMALL_SIZE)
                                .with_line_height(chat_typography::SMALL_LH)
                                .finish()
                        });
                        return ImageFigure::new(image, caption).finish();
                    }
                    ImageLookup::Failed(_) | ImageLookup::Remote => {}
                }
                // No local bytes to draw (a network URL, an unsupported file,
                // a failed decode): the alt text is the honest fallback. It
                // still opens the same target a decoded image would.
                let on_action = self.on_action.clone();
                Chip::new(
                    Text::new(alt.clone())
                        .with_theme_color(ColorToken::Accent, app)
                        .finish(),
                )
                .with_on_click(move || {
                    if let Some(cb) = on_action.as_ref() {
                        (cb.borrow_mut())(action.clone());
                    }
                })
                .finish()
            }
            ChatBlock::Action { label, payload } => {
                let on_action = self.on_action.clone();
                let payload = payload.clone();
                Chip::new(
                    Text::new(label.clone())
                        .with_theme_color(ColorToken::Accent, app)
                        .finish(),
                )
                .with_on_click(move || {
                    if let Some(cb) = on_action.as_ref() {
                        (cb.borrow_mut())(payload.clone());
                    }
                })
                .finish()
            }
            // A reasoning block never paints, even nested in another block.
            ChatBlock::Reasoning { .. } => Empty::new().finish(),
            ChatBlock::Terminal(data) => self.terminal_plumbing().element(data),
            ChatBlock::Questions(card) => self.render_questions_card(card, app),
            ChatBlock::TerminalCommand(card) => self.render_terminal_command_card(card, app),
            ChatBlock::WorkThread(thread) => self.render_work_thread(thread, app),
        }
    }

    /// Render a nested block stack (a blockquote's or list item's content) in a
    /// column so it keeps its paragraph structure.
    fn render_blocks(
        &self,
        blocks: &[ChatBlock],
        app: &crate::elements::AppContext,
        lane: f32,
    ) -> Box<dyn Element> {
        // DSH's assistant block gap is 16 px; the nested stacks (a quote's or a
        // list item's blocks) keep it, so paragraphs stay distinct.
        let spacing = chat_typography::block_gap(app);
        let mut column = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(spacing);
        for block in blocks {
            column = column.with_child(self.render_block(block, app, lane));
        }
        column.finish()
    }

    fn render_list(
        &self,
        items: &[ListItem],
        start: Option<u64>,
        app: &crate::elements::AppContext,
        lane: f32,
    ) -> Box<dyn Element> {
        let spacing = app.theme.spacing_px(SpacingToken::Sm);
        let mut column = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(spacing / 2.0);
        for (i, item) in items.iter().enumerate() {
            let marker = match start {
                Some(first) => format!("{}. ", first + i as u64),
                None => match item.checked {
                    Some(true) => "☑ ".to_string(),
                    Some(false) => "☐ ".to_string(),
                    None => "• ".to_string(),
                },
            };
            let content = self.render_blocks(
                &group_fragments_into_blocks(&item.content),
                app,
                (lane - 18.0).max(0.0),
            );
            // The row claims the width it was given and the item's content
            // takes what the marker leaves, so its paragraphs wrap at the
            // pane's edge. A content-sized row measures the text unbounded and
            // draws a long item past the panel.
            let row = Flex::row()
                .with_main_axis_size(MainAxisSize::Max)
                .with_cross_axis_alignment(CrossAxisAlignment::Start)
                .with_spacing(2.0)
                .with_child(
                    self.recorded_text(
                        Text::new(marker)
                            // Bullets read in the body ink, a touch heavier
                            // than the list text; ordered numbers stay quiet.
                            .with_color(if start.is_some() {
                                chat_typography::chat_ink_quiet(app)
                            } else {
                                app.theme.color(ColorToken::Text)
                            })
                            .with_weight(FontWeight::SemiBold)
                            .with_font_family(chat_typography::chat_font(app))
                            .with_font_size(chat_typography::BODY_SIZE)
                            .with_line_height(chat_typography::BODY_LH),
                    )
                    .finish(),
                )
                .with_child(Expanded::new(content).with_flex(1.0).finish())
                .finish();
            column = column.with_child(row);
        }
        column.finish()
    }

    fn render_table(
        &self,
        header: &[String],
        rows: &[Vec<String>],
        app: &crate::elements::AppContext,
        lane: f32,
    ) -> Box<dyn Element> {
        let spacing = app.theme.spacing_px(SpacingToken::Sm);
        let widths = table_column_widths(header, rows, spacing, lane, app);
        let grid = TableGrid::new(spacing);
        let mut column = Flex::column().with_cross_axis_alignment(CrossAxisAlignment::Stretch);
        // 944: the header row carries its own raised fill; the body rows keep
        // the normal background. The fill is painted by the card behind the
        // scrolling header, so its top corners stay inside the card radius
        // even when the columns are scrolled sideways.
        let (header_row, header_height) = grid.measured_header(grid.row(
            self.render_table_row(header, true, &widths, &grid, app),
            !rows.is_empty(),
        ));
        column = column.with_child(header_row);
        for (index, row) in rows.iter().enumerate() {
            column = column.with_child(grid.row(
                self.render_table_row(row, false, &widths, &grid, app),
                index + 1 < rows.len(),
            ));
        }
        let table = column.finish();
        let table_width: f32 = widths.iter().sum();

        // One horizontal viewport inside the table. The grid is laid out at
        // the width its columns ask for; when that is wider than the lane the
        // viewport clips it and takes the wheel, so the transcript itself never
        // scrolls sideways. The track, the thumb and the two edge fades are the
        // viewport's own affordances, drawn only while there is somewhere to
        // scroll.
        let scroll = Scrollable::new(
            ConstrainedBox::new(table).with_width(table_width).finish(),
            Axis::Horizontal,
        )
        .with_state(table_scroll_state(header, rows))
        .with_scrollbar(true)
        .with_edge_fades(true)
        .finish();
        let card = grid.card(
            scroll,
            Some((header_height, app.theme.color(ColorToken::SurfaceRaised))),
            app,
        );

        // The table's footer: one copy control at the trailing edge, under the
        // grid, holding the rows as CSV. A paste into a spreadsheet wants the
        // data, not the drawn rules.
        let csv = table_csv(header, rows);
        let on_action = self.on_action.clone();
        let copy = TopbarButton::new(
            Icon::new("copy")
                .with_size(14.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .with_size(22.0)
        .with_on_click(move || {
            if let Some(cb) = on_action.as_ref() {
                (cb.borrow_mut())(ChatAction::CopyText(csv.clone()));
            }
        })
        .finish();
        let footer = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_main_axis_alignment(MainAxisAlignment::End)
            .with_child(copy)
            .finish();

        Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(2.0)
            .with_child(card)
            .with_child(footer)
            .finish()
    }

    fn render_table_row(
        &self,
        cells: &[String],
        header: bool,
        widths: &[f32],
        grid: &TableGrid,
        app: &crate::elements::AppContext,
    ) -> Vec<TableCell> {
        // The row splits the grid's explicit width by the column widths. Every
        // column is at least as wide as its longest cell asks for, so a cell
        // stays on one line and the rows keep one height whether the table fits
        // or scrolls.
        widths
            .iter()
            .enumerate()
            .map(|(index, width)| {
                let text = cells.get(index).cloned().unwrap_or_default();
                let span = crate::elements::TextSpan::plain(text)
                    .with_color(app.theme.color(ColorToken::Text))
                    .with_family(chat_typography::chat_font(app))
                    .with_weight(if header {
                        // DSH's table head is the 500 weight; `Medium` is the
                        // bundled Roboto's closest static weight.
                        FontWeight::Medium
                    } else {
                        FontWeight::Regular
                    });
                let cell = self
                    .recorded(
                        InlineText::new(vec![span])
                            .with_font_size(chat_typography::BODY_SIZE)
                            .with_line_height(chat_typography::BODY_LH),
                    )
                    .finish();
                grid.cell(cell, *width)
            })
            .collect()
    }

    /// The questions card: a 1 px-border card on the chat background. The
    /// header says how many questions it holds; opening it draws each question
    /// in bold over its muted description, with a 1 px rule between questions.
    fn render_questions_card(
        &self,
        card: &QuestionsCard,
        app: &crate::elements::AppContext,
    ) -> Box<dyn Element> {
        // Pending cards open on their options. An answered card is its header
        // plus the one muted answer line: it has no body to open, so the old
        // prompt, the recommended description and the unchosen options are never
        // drawn again.
        let answered = card.questions.iter().any(|question| {
            question
                .answer
                .as_deref()
                .is_some_and(|a| !a.trim().is_empty())
        });
        let open = !answered && self.card_open(&card.key, true);
        let count = card.len();
        let title = if count == 1 {
            "1 question".to_string()
        } else {
            format!("{count} questions")
        };
        let mut header_row = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(8.0)
            .with_child(
                Icon::new("side-question")
                    .with_size(15.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_child(
                Text::new(title)
                    .with_font_family(chat_typography::chat_font(app))
                    .with_font_size(13.0)
                    .with_line_height(20.0 / 13.0)
                    .with_weight(FontWeight::Medium)
                    .with_theme_color(ColorToken::Text, app)
                    .with_max_lines(1)
                    .finish(),
            )
            .with_child(Expanded::new(Empty::new().finish()).finish());
        // An answered card has no body, so the disclosure chevron would promise
        // one. A pending card keeps it and opens on its options.
        if !answered {
            header_row = header_row.with_child(chevron(open, 13.0, app));
        }
        let mut header = HoverRow::new(header_row.finish())
            .with_padding(EdgeInsets::new(CARD_PAD_X, 10.0, CARD_PAD_X, 10.0));
        if !answered {
            header =
                header.with_on_click(card_toggle(self.card_fold.clone(), card.key.clone(), true));
        }
        let header = header.finish();

        // 951/952: the answered card restores the question itself. Each
        // question is a bold primary line followed by its chosen answer in a
        // readable muted line; an unanswered question keeps its option rows.
        let mut body = Flex::column().with_cross_axis_alignment(CrossAxisAlignment::Stretch);
        if answered {
            for (index, question) in card.questions.iter().enumerate() {
                if index > 0 {
                    body = body.with_child(Divider::horizontal().with_thickness(1.0).finish());
                }
                body = body.with_child(answered_question_row(question, app));
            }
        } else if open {
            for (index, question) in card.questions.iter().enumerate() {
                if index > 0 {
                    body = body.with_child(Divider::horizontal().with_thickness(1.0).finish());
                }
                body = body.with_child(question_row(question, app));
            }
        }
        let mut card_column = Flex::column().with_cross_axis_alignment(CrossAxisAlignment::Stretch);
        card_column = card_column.with_child(header);
        if answered {
            card_column =
                card_column.with_child(Divider::horizontal().with_thickness(1.0).finish());
            card_column = card_column.with_child(body.finish());
        } else if open {
            card_column =
                card_column.with_child(Divider::horizontal().with_thickness(1.0).finish());
            card_column = card_column.with_child(body.finish());
        }
        card_shell(card_column.finish(), app)
    }

    /// A terminal command card: the command line in the header, its output in
    /// a monospace, vertically scrollable body under a 1 px rule.
    fn render_terminal_command_card(
        &self,
        card: &TerminalCommandCard,
        app: &crate::elements::AppContext,
    ) -> Box<dyn Element> {
        let open = self.card_open(&card.key, false);
        // The command line is the card's header: one clipped mono line, no
        // tool-type glyph and no section caption. Its output follows directly
        // beneath the header rule.
        let command_line = clipped_line(
            Text::new(card.command.clone())
                .with_font_family(FontFamily::Mono)
                .with_font_size(12.0)
                .with_line_height(18.0 / 12.0)
                .with_theme_color(ColorToken::Text, app)
                .with_max_lines(1)
                .finish(),
            18.0,
        );
        let header = HoverRow::new(
            Flex::row()
                .with_main_axis_size(MainAxisSize::Max)
                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                .with_spacing(8.0)
                .with_child(Expanded::new(command_line).finish())
                .with_child(chevron(open, 13.0, app))
                .finish(),
        )
        .with_padding(EdgeInsets::new(CARD_PAD_X, 9.0, CARD_PAD_X, 9.0))
        .with_on_click(card_toggle(self.card_fold.clone(), card.key.clone(), false))
        .finish();

        let mut card_column = Flex::column().with_cross_axis_alignment(CrossAxisAlignment::Stretch);
        card_column = card_column.with_child(header);
        if open {
            card_column =
                card_column.with_child(Divider::horizontal().with_thickness(1.0).finish());
            if !card.is_empty() {
                card_column = card_column.with_child(command_output(card, app));
            }
        }
        card_shell(card_column.finish(), app)
    }

    /// The work-thread block: the collapsed "Worked for X › n/m steps" row is
    /// always drawn; opening it reveals the bordered step checklist.
    fn render_work_thread(
        &self,
        thread: &WorkThread,
        app: &crate::elements::AppContext,
    ) -> Box<dyn Element> {
        let open = self.card_open(&thread.key, false);
        let done = thread.done_count();
        let total = thread.total();
        let header = HoverRow::new(
            Flex::row()
                .with_main_axis_size(MainAxisSize::Max)
                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                .with_spacing(7.0)
                .with_child(
                    Text::new(format!("Worked for {}", thread.elapsed))
                        .with_font_family(chat_typography::chat_font(app))
                        .with_font_size(14.0)
                        .with_line_height(22.0 / 14.0)
                        .with_theme_color(ColorToken::Muted, app)
                        .finish(),
                )
                .with_child(chevron(open, 12.0, app))
                .with_child(
                    Icon::new(if thread.is_running() {
                        "status-running"
                    } else {
                        "check"
                    })
                    .with_size(15.0)
                    .with_theme_color(ColorToken::Text, app)
                    .finish(),
                )
                .with_child(
                    Text::new(format!("{done}/{total} steps"))
                        .with_font_family(chat_typography::chat_font(app))
                        .with_font_size(14.0)
                        .with_line_height(22.0 / 14.0)
                        .with_weight(FontWeight::Medium)
                        .with_theme_color(ColorToken::Text, app)
                        .finish(),
                )
                .with_child(Expanded::new(Empty::new().finish()).finish())
                .finish(),
        )
        .with_padding(EdgeInsets::new(0.0, 4.0, 0.0, 4.0))
        .with_on_click(card_toggle(
            self.card_fold.clone(),
            thread.key.clone(),
            false,
        ))
        .finish();

        let mut column = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(6.0)
            .with_child(header);
        if open {
            let mut steps = Flex::column().with_cross_axis_alignment(CrossAxisAlignment::Stretch);
            for (index, step) in thread.steps.iter().enumerate() {
                if index > 0 {
                    steps = steps.with_child(Divider::horizontal().with_thickness(1.0).finish());
                }
                steps = steps.with_child(work_step_row(step, app));
            }
            let checklist = Scrollable::new(steps.finish(), Axis::Vertical)
                .with_state(card_scroll_state(&thread.key))
                .with_fit_content(true)
                .finish();
            column = column.with_child(card_shell(
                ConstrainedBox::new(checklist)
                    .with_max_height(CARD_MAX_STEPS_HEIGHT)
                    .finish(),
                app,
            ));
        }
        column.finish()
    }

    /// Whether a card is open. The app-owned map wins; an absent entry keeps
    /// the card's own default (questions open, a command and the work thread
    /// closed).
    fn card_open(&self, key: &str, default: bool) -> bool {
        self.card_fold.borrow().get(key).copied().unwrap_or(default)
    }
}

/// The horizontal padding of a card's header and body.
const CARD_PAD_X: f32 = 14.0;
/// How tall a command card's output may grow before it scrolls.
const CARD_MAX_OUTPUT_HEIGHT: f32 = 220.0;
/// How tall a work thread's checklist may grow before it scrolls.
const CARD_MAX_STEPS_HEIGHT: f32 = 300.0;
/// The smallest readable table column; the content wants at least this much.
const TABLE_MIN_COLUMN_WIDTH: f32 = 64.0;
/// The room a table cell keeps around its text, on top of the grid's own
/// padding, so a column never crowds the rule beside it.
const TABLE_COLUMN_SLACK: f32 = 10.0;

/// The table's column widths in points. Every column starts at its longest
/// cell's measured width (content-aware, with a readable floor). When the
/// columns fit the lane they grow proportionally to fill it exactly, so a
/// 3-column table uses the transcript's full content width with no scroll;
/// when they do not, their natural widths overflow evenly and the viewport
/// scrolls.
fn table_column_widths(
    header: &[String],
    rows: &[Vec<String>],
    spacing: f32,
    lane: f32,
    app: &crate::elements::AppContext,
) -> Vec<f32> {
    let columns = header
        .len()
        .max(rows.iter().map(Vec::len).max().unwrap_or(0));
    let family = chat_typography::chat_font(app);
    // The cell's own 12 px sides (24 total) plus a little slack.
    let _ = spacing;
    let padding = 24.0 + TABLE_COLUMN_SLACK;
    let mut widths: Vec<f32> = (0..columns)
        .map(|index| {
            let header_width = header
                .get(index)
                .map(|text| {
                    crate::platform::text_atlas::advance_width(
                        text,
                        chat_typography::BODY_SIZE,
                        FontWeight::Medium,
                        family,
                        false,
                    )
                })
                .unwrap_or(0.0);
            let body_width = rows
                .iter()
                .filter_map(|row| row.get(index))
                .map(|text| {
                    crate::platform::text_atlas::advance_width(
                        text,
                        chat_typography::BODY_SIZE,
                        FontWeight::Regular,
                        family,
                        false,
                    )
                })
                .fold(0.0, f32::max);
            (header_width.max(body_width) + padding).max(TABLE_MIN_COLUMN_WIDTH)
        })
        .collect();
    let natural: f32 = widths.iter().sum();
    if lane.is_finite() && lane > 0.0 && natural > 0.0 && natural < lane {
        let scale = lane / natural;
        for width in &mut widths {
            *width *= scale;
        }
    }
    widths
}

/// The one scroll state a table keeps, keyed by its own content. The element
/// tree is rebuilt every frame, so the offset has to live somewhere that
/// outlives the instance; a table has no app-owned key, and its header and
/// rows are its identity. Bounded like the expanded-body memo so a long
/// conversation cannot grow it without limit.
fn table_scroll_state(header: &[String], rows: &[Vec<String>]) -> Rc<RefCell<ScrollState>> {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    header.hash(&mut hasher);
    rows.hash(&mut hasher);
    let key = hasher.finish();
    thread_local! {
        static TABLE_SCROLL: RefCell<Vec<(u64, Rc<RefCell<ScrollState>>)>> =
            RefCell::new(Vec::new());
    }
    TABLE_SCROLL.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some((_, state)) = cache.iter().find(|(cached, _)| *cached == key) {
            return Rc::clone(state);
        }
        let state = Rc::new(RefCell::new(ScrollState::default()));
        if cache.len() >= 32 {
            cache.remove(0);
        }
        cache.push((key, Rc::clone(&state)));
        state
    })
}

/// The scroll state of an expanded card body (a command's output), keyed by the
/// card's own key.
fn card_scroll_state(key: &str) -> Rc<RefCell<ScrollState>> {
    thread_local! {
        static CARD_SCROLL: RefCell<Vec<(String, Rc<RefCell<ScrollState>>)>> =
            RefCell::new(Vec::new());
    }
    CARD_SCROLL.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some((_, state)) = cache.iter().find(|(cached, _)| cached == key) {
            return Rc::clone(state);
        }
        let state = Rc::new(RefCell::new(ScrollState::default()));
        if cache.len() >= 32 {
            cache.remove(0);
        }
        cache.push((key.to_string(), Rc::clone(&state)));
        state
    })
}

/// The one-click fold a card header toggles in the app-owned map.
fn card_toggle(
    fold: Rc<RefCell<HashMap<String, bool>>>,
    key: String,
    default_open: bool,
) -> impl FnMut() + 'static {
    move || {
        let mut fold = fold.borrow_mut();
        let next = !fold.get(&key).copied().unwrap_or(default_open);
        fold.insert(key.clone(), next);
    }
}

fn chevron(open: bool, size: f32, app: &crate::elements::AppContext) -> Box<dyn Element> {
    Icon::new(if open {
        "chevron-down"
    } else {
        "chevron-right"
    })
    .with_size(size)
    .with_theme_color(ColorToken::Muted, app)
    .finish()
}

/// The card casing the reference draws: the chat's own background, a 1 px
/// border and the card radius — no raised fill.
fn card_shell(content: Box<dyn Element>, app: &crate::elements::AppContext) -> Box<dyn Element> {
    Container::new(content)
        .with_background(Fill::Solid(app.theme.color(ColorToken::Bg)))
        .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
        .with_corner_radius(10.0)
        .finish()
}

/// 951/952: the answered question keeps its question text (bold primary) and
/// draws the chosen answer directly below in the readable muted body size. An
/// unanswered question in the same chain keeps its option rows.
fn answered_question_row(
    question: &crate::elements::chat_content::Question,
    app: &crate::elements::AppContext,
) -> Box<dyn Element> {
    let family = chat_typography::chat_font(app);
    let mut column = Flex::column().with_cross_axis_alignment(CrossAxisAlignment::Stretch);
    column = column.with_child(
        InlineText::new(vec![TextSpan::plain(question.question.clone())
            .with_color(app.theme.color(ColorToken::Text))
            .with_family(family)
            .with_weight(FontWeight::Bold)])
        .with_font_size(14.0)
        .with_line_height(22.0 / 14.0)
        .finish(),
    );
    column = column.with_child(Empty::new().with_size(vec2f(0.0, 4.0)).finish());
    if let Some(answer) = question.answer.as_deref().filter(|a| !a.trim().is_empty()) {
        column = column.with_child(
            Text::new(answer.to_string())
                .with_font_family(family)
                .with_font_size(14.0)
                .with_line_height(22.0 / 14.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        );
    } else if !question.options.is_empty() {
        for (index, option) in question.options.iter().enumerate() {
            if index > 0 {
                column = column.with_child(Divider::horizontal().with_thickness(1.0).finish());
            }
            column = column.with_child(
                Padding::new(
                    Text::new(format!("{}. {}", index + 1, option))
                        .with_font_family(family)
                        .with_font_size(12.0)
                        .with_line_height(18.0 / 12.0)
                        .with_color(chat_typography::chat_ink_quiet(app))
                        .finish(),
                    EdgeInsets::new(0.0, 6.0, 0.0, 6.0),
                )
                .finish(),
            );
        }
    }
    Padding::new(
        column.finish(),
        EdgeInsets::new(CARD_PAD_X, 12.0, CARD_PAD_X, 12.0),
    )
    .finish()
}

fn question_row(
    question: &crate::elements::chat_content::Question,
    app: &crate::elements::AppContext,
) -> Box<dyn Element> {
    let family = chat_typography::chat_font(app);
    let mut column = Flex::column().with_cross_axis_alignment(CrossAxisAlignment::Stretch);
    column = column.with_child(
        InlineText::new(vec![TextSpan::plain(question.question.clone())
            .with_color(app.theme.color(ColorToken::Text))
            .with_family(family)
            .with_weight(FontWeight::Bold)])
        .with_font_size(14.0)
        .with_line_height(22.0 / 14.0)
        .finish(),
    );
    if !question.description.trim().is_empty() {
        column = column.with_child(Empty::new().with_size(vec2f(0.0, 4.0)).finish());
        column = column.with_child(
            InlineText::new(vec![TextSpan::plain(question.description.clone())
                .with_color(chat_typography::chat_ink_quiet(app))
                .with_family(family)])
            .with_font_size(12.0)
            .with_line_height(18.0 / 12.0)
            .finish(),
        );
    }
    if !question.options.is_empty() {
        column = column.with_child(Empty::new().with_size(vec2f(0.0, 8.0)).finish());
        // The expanded reference view keeps every option: it is the full
        // question the user can review, while the default answered card shows
        // only the header and the muted answer line.
        for (index, option) in question.options.iter().enumerate() {
            if index > 0 {
                column = column.with_child(Divider::horizontal().with_thickness(1.0).finish());
            }
            column = column.with_child(
                Padding::new(
                    Text::new(format!("{}. {}", index + 1, option))
                        .with_font_family(family)
                        .with_font_size(12.0)
                        .with_line_height(18.0 / 12.0)
                        .with_color(chat_typography::chat_ink_quiet(app))
                        .finish(),
                    EdgeInsets::new(0.0, 6.0, 0.0, 6.0),
                )
                .finish(),
            );
        }
    }
    Padding::new(
        column.finish(),
        EdgeInsets::new(CARD_PAD_X, 12.0, CARD_PAD_X, 12.0),
    )
    .finish()
}

fn command_output(
    card: &TerminalCommandCard,
    app: &crate::elements::AppContext,
) -> Box<dyn Element> {
    let mut output = Flex::column().with_cross_axis_alignment(CrossAxisAlignment::Stretch);
    for line in card.output.lines() {
        output = output.with_child(
            InlineText::new(vec![TextSpan::plain(line.to_string())
                .with_color(chat_typography::chat_ink_quiet(app))
                .with_family(FontFamily::Mono)])
            .with_font_size(12.0)
            .with_line_height(18.0 / 12.0)
            .finish(),
        );
    }
    let scroll = Scrollable::new(output.finish(), Axis::Vertical)
        .with_state(card_scroll_state(&format!("{}:output", card.key)))
        .with_fit_content(true)
        .finish();
    Padding::new(
        ConstrainedBox::new(scroll)
            .with_max_height(CARD_MAX_OUTPUT_HEIGHT)
            .finish(),
        EdgeInsets::new(CARD_PAD_X, 10.0, CARD_PAD_X, 10.0),
    )
    .finish()
}

/// One checklist row: the status mark and its text.
fn work_step_row(step: &WorkStep, app: &crate::elements::AppContext) -> Box<dyn Element> {
    let color = match step.status {
        WorkStepStatus::Done => chat_typography::chat_ink_quiet(app),
        WorkStepStatus::Active | WorkStepStatus::Pending => app.theme.color(ColorToken::Text),
    };
    Padding::new(
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(12.0)
            .with_child(StepMark::new(step.status, app).finish())
            .with_child(
                Expanded::new(
                    InlineText::new(vec![TextSpan::plain(step.text.clone())
                        .with_color(color)
                        .with_family(chat_typography::chat_font(app))])
                    .with_font_size(14.0)
                    .with_line_height(22.0 / 14.0)
                    .finish(),
                )
                .finish(),
            )
            .finish(),
        EdgeInsets::new(CARD_PAD_X, 3.0, CARD_PAD_X, 3.0),
    )
    .finish()
}

/// The status mark beside a checklist row: a check in a circle for a done step,
/// the two progress bars for the active one, and an empty circle while pending.
struct StepMark {
    status: WorkStepStatus,
    color: ColorU,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl StepMark {
    const SIZE: f32 = 16.0;

    fn new(status: WorkStepStatus, app: &crate::elements::AppContext) -> Self {
        Self {
            status,
            color: app.theme.color(ColorToken::Muted),
            size: None,
            origin: None,
        }
    }

    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for StepMark {
    fn layout(
        &mut self,
        _constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &crate::elements::AppContext,
    ) -> Vector2F {
        let size = vec2f(Self::SIZE, Self::SIZE);
        self.size = Some(size);
        size
    }

    fn paint(
        &mut self,
        origin: Vector2F,
        ctx: &mut PaintContext,
        _app: &crate::elements::AppContext,
    ) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };
        let circle = crate::geometry::rectf(origin.x + 0.5, origin.y + 0.5, 15.0, 15.0);
        renderer.stroke_rect(circle, self.color, 1.0, 7.5);
        match self.status {
            WorkStepStatus::Done => {
                renderer.draw_icon(origin + vec2f(4.0, 4.0), "check", 8.0, self.color);
            }
            WorkStepStatus::Active => {
                renderer.fill_rect(
                    crate::geometry::rectf(origin.x + 5.0, origin.y + 5.0, 2.0, 6.0),
                    self.color,
                );
                renderer.fill_rect(
                    crate::geometry::rectf(origin.x + 9.0, origin.y + 5.0, 2.0, 6.0),
                    self.color,
                );
            }
            WorkStepStatus::Pending => {}
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

/// The rows of a table as CSV: the header first, then one line per body row,
/// every row padded to the widest one. A field is quoted only when it carries
/// a comma, a quote or a line break, and its quotes are doubled.
fn table_csv(header: &[String], rows: &[Vec<String>]) -> String {
    let width = std::iter::once(header.len())
        .chain(rows.iter().map(Vec::len))
        .max()
        .unwrap_or(0);
    let mut out = String::new();
    let mut first = true;
    for row in std::iter::once(header).chain(rows.iter().map(|row| row.as_slice())) {
        if !first {
            out.push('\n');
        }
        first = false;
        for column in 0..width {
            if column > 0 {
                out.push(',');
            }
            let cell = row.get(column).map(String::as_str).unwrap_or("");
            if cell.contains(|c: char| matches!(c, ',' | '"' | '\n' | '\r')) {
                out.push('"');
                for glyph in cell.chars() {
                    if glyph == '"' {
                        out.push('"');
                    }
                    out.push(glyph);
                }
                out.push('"');
            } else {
                out.push_str(cell);
            }
        }
    }
    out
}

impl Element for ChatMessageBubble {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &crate::elements::AppContext,
    ) -> Vector2F {
        self.rebuild(app, constraint.max.x);
        let size = self.root.as_mut().unwrap().layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }

    fn paint(
        &mut self,
        origin: Vector2F,
        ctx: &mut PaintContext,
        app: &crate::elements::AppContext,
    ) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        self.root.as_mut().unwrap().paint(origin, ctx, app);
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    fn dispatch_event(
        &mut self,
        event: &DispatchedEvent,
        ctx: &mut crate::elements::EventContext,
        app: &crate::elements::AppContext,
    ) -> bool {
        self.root
            .as_mut()
            .map(|root| root.dispatch_event(event, ctx, app))
            .unwrap_or(false)
    }
}
