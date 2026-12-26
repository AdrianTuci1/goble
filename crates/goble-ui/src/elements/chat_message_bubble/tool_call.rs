use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use super::plan_card::{build_plan_rows, build_plan_status_mark, plan_progress_label};
use super::shimmer::shimmer_if;
use super::tool_block_gesture::ToolBlockGesture;
use crate::color::ColorU;
use crate::elements::chat_content::{
    tool_fold_key, ChatAction, ChatPlan, InlineSpan as ModelSpan, InlineStyle, SubAgentRow,
    ToolCall, ToolDisplayMode,
};
use crate::elements::chat_typography;
use crate::elements::{
    attachment_basename, file_icon_name, resolve_inline_span, Chip, ConstrainedBox, Container,
    CrossAxisAlignment, EdgeInsets, Element, Empty, EventContext, Expanded, FileTypeIcon, Fill,
    Flex, HoverRow, Icon, InlineText, LayoutContext, MainAxisSize, Padding, PaintContext, Point,
    SizeConstraint, Text, TextSpan, Tooltip, TooltipPosition, TurnActivity, SPINNER_FRAMES,
};
use crate::event::DispatchedEvent;
use crate::geometry::{rectf, vec2f, RectF, Vector2F};
use crate::platform::text_atlas::FontWeight;
use crate::theme::{ColorToken, FontFamily, SpacingToken};
use chrono::{DateTime, Utc};
use goble_core::harness::{one_line, tool_display_name, tool_row, ToolCallStatus, ToolKind};

/// The prefix the app-owned fold map uses for a folded run, so a group's fold
/// state never collides with the call that anchors the run.
const VERB_GROUP_KEY_PREFIX: &str = "verb-group:";

/// The app-owned fold key for a run's "Worked for …" parent. It is anchored by
/// the run's first call, exactly as a group's key is, so the parent's open
/// state survives the per-frame rebuild.
const WORK_RUN_KEY_PREFIX: &str = "work-run:";

/// A tool row's text size: the body text's 14 px, one step up from DSH's 13 px
/// process-row tier, and its 24 px line. A sub-agent's card reads at the same
/// size; only its controls are a step smaller.
pub(super) const TOOL_ROW_FONT_SIZE: f32 = chat_typography::BODY_SIZE;
/// The line height of a tool row's words, so the row keeps the body's 24 px
/// rhythm at the larger size.
pub(super) const TOOL_ROW_LINE_HEIGHT: f32 = chat_typography::BODY_LH;

/// A sub-agent card's controls. grok-build draws a sub-agent as a single small
/// status line with an animated bullet and its control targets at the row's far
/// edge, so the card reads as chrome over the reply rather than as another
/// command the agent ran.
const SUB_AGENT_CONTROL_SIZE: f32 = 12.0;

/// Resolve a model [`ModelSpan`] (text + style) into a renderable [`TextSpan`]
/// using the current theme colors. A link span also carries a click handler, so
/// the painted run is the live action target rather than only styled text.
pub(super) fn to_text_span(
    span: &ModelSpan,
    app: &crate::elements::AppContext,
    on_action: &Option<Rc<RefCell<dyn FnMut(ChatAction) + 'static>>>,
    code_chip_background_color: crate::color::ColorU,
) -> TextSpan {
    let text = span.text.clone();
    let (bold, italic) = match &span.style {
        InlineStyle::Plain => (false, false),
        InlineStyle::Bold => (true, false),
        InlineStyle::Italic => (false, true),
        InlineStyle::BoldItalic => (true, true),
        InlineStyle::Code | InlineStyle::Link(_) => (false, false),
    };
    let is_code = matches!(span.style, InlineStyle::Code);
    let is_link = matches!(span.style, InlineStyle::Link(_));
    // Inline code that names a workspace file is a file mention tag: real
    // file-type icon + basename only, plain at rest and chip-shaped under the
    // pointer/focus. The full path stays in its accessibility label for screen
    // readers, never in a visible tooltip; the raw mention (including any
    // `:line` suffix) rides the click action so the app opens the file at the
    // mentioned position.
    if is_code {
        if let Some(mention) = crate::elements::chat_content::inline_code_file_mention(&text) {
            let label = attachment_basename(mention.path);
            let icon = file_icon_name(&label);
            let mut mention_span = TextSpan::plain(label)
                .with_family(chat_typography::chat_font(app))
                .with_color(
                    span.color
                        .unwrap_or_else(|| app.theme.color(ColorToken::Text)),
                )
                .with_weight(if bold {
                    FontWeight::Bold
                } else {
                    FontWeight::Regular
                })
                .with_italic(italic)
                .with_file_icon(icon)
                .with_file_path(mention.raw.to_string());
            if let Some(on_action) = on_action.clone() {
                let target = mention.open_target();
                mention_span = mention_span.with_on_click(move || {
                    (on_action.borrow_mut())(ChatAction::OpenFile(target.clone()));
                });
            }
            return mention_span;
        }
    }
    let mut resolved = resolve_inline_span(text.clone(), bold, italic, is_code, is_link, app);
    if is_code {
        // The tint belongs to the surface the bubble is drawn on: the user's
        // raised bubble or the assistant's content background. The resolver
        // supplies the assistant default; the caller hands in the real one,
        // and the ink is made readable against that actual fill.
        resolved = resolved
            .with_background(code_chip_background_color)
            .with_color(crate::elements::accent::readable_accent(
                app,
                code_chip_background_color,
            ));
    }
    // A run that named its own colour keeps it in every style: the marker is
    // the source's statement, so it overrides the theme's text, accent or code
    // colour.
    if let Some(color) = span.color {
        resolved = resolved.with_color(color);
    }
    // A link keeps its own ink and underline-free run; DSH does not prefix a
    // destination with a glyph.

    let InlineStyle::Link(url) = &span.style else {
        return resolved;
    };
    let on_action = on_action.clone();
    let url = url.clone();
    resolved.with_on_click(move || {
        if let Some(cb) = on_action.as_ref() {
            (cb.borrow_mut())(ChatAction::OpenUrl(url.clone()));
        }
    })
}

/// The room a tool row's hover card takes around its words. The row's layout
/// does not move: only the painted band grows, so the text stays on the prose
/// column and the highlight reads as a small card around it.
fn tool_row_hover_inset() -> EdgeInsets {
    // The band sits a couple of pixels higher than the row box, so the row's
    // text reads centred inside it (the text's optical centre is above the
    // box's centre).
    EdgeInsets::new(6.0, 4.0, 6.0, 0.0)
}

/// The tool ACTION's one line: short verb + at most one short subject. The line
/// is measured once and painted at a fixed height; when it cannot fit the
/// chip's width it is clipped on the RIGHT, never wrapped or spilled.
///
/// The contract every row keeps (documented in `docs/design/chat-components.md`):
/// - the ACTION names what happened, not the payload: `Read file lib.rs`,
///   `Edited file panes.rs +3 −1`, `Ran tests`, `Listed files in projects/x`,
///   `Searched TODO`, `Fetched example.com`, `Plan`;
/// - a file family draws its coloured file-type icon and basename. It cannot
///   expand in chat: no chevron, no inline body, and a click opens the file in
///   the side panel. An inspect row reveals a hover-only line-range chip; a
///   modified row keeps its `+A −D` chip beside the name;
/// - every other subject is one host or first token — never a full path,
///   argument object, command or result;
/// - the EXPANDED detail below a non-file row owns the full
///   path/arguments/command, the output/diff/content, stderr, exit code and
///   status.
pub(super) const TOOL_ACTION_HEIGHT: f32 = TOOL_ROW_FONT_SIZE * TOOL_ROW_LINE_HEIGHT;

/// One tool call parsed for the ACTION line. `line()` is the string the
/// render tests and the mapping table share; the row draws a file family's verb
/// and name as two runs with the file's icon between them.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ToolAction {
    kind: ToolKind,
    /// The file-type icon a file family draws next to its basename. Every
    /// non-file family leaves this `None`, so no tool glyph leads a row.
    file_icon: Option<&'static str>,
    verb: String,
    subject: String,
    /// A complete natural-language phrase for a row that cannot be spelled as
    /// `verb subject` (shell commands). The expanded body still carries the
    /// full command line, so the action names what the command did instead of
    /// repeating its argv.
    natural: Option<String>,
}

impl ToolAction {
    fn line(&self) -> String {
        if let Some(natural) = &self.natural {
            return natural.clone();
        }
        if self.subject.is_empty() {
            self.verb.clone()
        } else {
            format!("{} {}", self.verb, self.subject)
        }
    }
}

/// A one-line, right-clipped text box.
///
/// The child is laid out with an unbounded width so [`InlineText`] stays on one
/// line (it never wraps), then painted under a clip. The box reports the
/// smaller of the child's measured width and the width the row allocated, so a
/// following chevron sits immediately after the visible text instead of at the
/// far edge; when the text is longer than the slice, the reported width is the
/// slice and the chevron follows the clipped text. It reports a fixed height
/// whatever the child measured, so a long action cannot grow its row; hover and
/// the expanded body are separate states that never change this height.
struct ActionClip {
    child: Option<Box<dyn Element>>,
    height: f32,
    /// Whether the box shrinks to its content's measured width. A `.fill()` box
    /// keeps the row's whole slice, which a command header uses to hold its
    /// controls at the trailing edge.
    fit_content: bool,
    width: f32,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl ActionClip {
    fn new(child: Box<dyn Element>) -> Self {
        Self::sized(child, TOOL_ACTION_HEIGHT, true)
    }

    /// A one-line clip that fills the width it is given; the child is clipped
    /// on the right at the row's edge. The caller reserves any trailing control
    /// through the flex layout.
    fn fill(child: Box<dyn Element>, height: f32) -> Self {
        Self::sized(child, height, false)
    }

    fn sized(child: Box<dyn Element>, height: f32, fit_content: bool) -> Self {
        Self {
            child: Some(child),
            height,
            fit_content,
            width: 0.0,
            size: None,
            origin: None,
        }
    }

    fn clip_rect(&self) -> Option<RectF> {
        let origin = self.origin?;
        let size = self.size?;
        Some(rectf(origin.x(), origin.y(), size.x, size.y))
    }
}

impl Element for ActionClip {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &crate::elements::AppContext,
    ) -> Vector2F {
        let available = if constraint.max.x.is_finite() {
            constraint.max.x.max(0.0)
        } else {
            0.0
        };
        // Unbounded width: the action must never wrap. The clip does the
        // fitting, so the child's own measured width is what a following
        // chevron follows.
        let child_width = if let Some(child) = self.child.as_mut() {
            child
                .layout(
                    SizeConstraint::loose(vec2f(f32::INFINITY, self.height)),
                    ctx,
                    app,
                )
                .x
        } else {
            0.0
        };
        self.width = if self.fit_content {
            available.min(child_width)
        } else {
            available
        };
        let size = vec2f(self.width, self.height);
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
        let Some(clip) = self.clip_rect() else {
            return;
        };
        // Always clip, even at zero width: an ACTION in a crushed slot must
        // paint nothing rather than spill from under its chip.
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.clip_rect(clip);
        }
        if let Some(child) = self.child.as_mut() {
            child.paint(origin, ctx, app);
        }
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.pop_clip();
        }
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
        ctx: &mut EventContext,
        app: &crate::elements::AppContext,
    ) -> bool {
        self.child
            .as_mut()
            .is_some_and(|child| child.dispatch_event(event, ctx, app))
    }
}

/// A child that reserves its place but paints only while its row owns the
/// pointer. The app's hover cell is written by the row's paint before the row
/// content paints, so reading it here reveals the chip on the same frame the
/// pointer enters — no stale one-frame build and no layout shift.
struct HoverReveal {
    child: Box<dyn Element>,
    hover: Rc<RefCell<Option<String>>>,
    key: String,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl HoverReveal {
    fn new(child: Box<dyn Element>, hover: Rc<RefCell<Option<String>>>, key: String) -> Self {
        Self {
            child,
            hover,
            key,
            size: None,
            origin: None,
        }
    }
}

impl Element for HoverReveal {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &crate::elements::AppContext,
    ) -> Vector2F {
        let size = self.child.layout(constraint, ctx, app);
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
        if self.hover.borrow().as_deref() == Some(self.key.as_str()) {
            self.child.paint(origin, ctx, app);
        }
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
        ctx: &mut EventContext,
        app: &crate::elements::AppContext,
    ) -> bool {
        self.child.dispatch_event(event, ctx, app)
    }
}

/// The first whitespace-delimited token of a search/query subject.
fn action_token(text: &str) -> String {
    text.trim()
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .trim_matches(|character| {
            matches!(
                character,
                '"' | '\'' | '`' | '\u{201c}' | '\u{201d}' | '\u{2018}' | '\u{2019}'
            )
        })
        .to_string()
}

/// The host of a URL, without its scheme, userinfo, port or path.
fn action_host(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?.split(':').next()?;
    if host.is_empty() {
        None
    } else {
        Some(host.to_string())
    }
}

/// The basename of a path: what a file ACTION names, never the directories.
fn action_basename(path: &str) -> String {
    path.rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or(path)
        .to_string()
}

/// The path a call's arguments name, when they carry one.
fn call_file_path(call: &ToolCall) -> Option<String> {
    let arguments: serde_json::Value = serde_json::from_str(&call.arguments).ok()?;
    argument_str(&arguments, "path")
        .or_else(|| argument_str(&arguments, "file_path"))
        .map(str::to_string)
}

/// The per-tool ACTION mapping. This is the single table the row and the design
/// documentation share; it reads the same parsed family [`tool_row`] uses, so a
/// skill read stays a skill and an unclaimed tool keeps its own name.
fn tool_action(call: &ToolCall, running: bool) -> ToolAction {
    if ChatPlan::is_plan_tool(&call.name) {
        return ToolAction {
            kind: ToolKind::Other,
            file_icon: None,
            verb: "Plan".to_string(),
            subject: String::new(),
            natural: None,
        };
    }
    let arguments: serde_json::Value =
        serde_json::from_str(&call.arguments).unwrap_or(serde_json::Value::Null);
    let parsed = tool_row(&call.name, &arguments, call.result.as_deref());
    let kind = parsed.kind;
    let path = call_file_path(call).unwrap_or_default();
    // A file family draws the file's own type icon next to its basename. Every
    // other family draws no icon at all: no tool-type glyph leads a row.
    let file_icon = matches!(
        kind,
        ToolKind::Read | ToolKind::Create | ToolKind::Edit | ToolKind::Delete
    )
    .then(|| file_icon_name(&path));
    let verb = match kind {
        ToolKind::Read if running => "Reading file",
        ToolKind::Read => "Read file",
        ToolKind::Skill if running => "Reading skill",
        ToolKind::Skill => "Read skill",
        ToolKind::Create | ToolKind::Edit if running => "Editing file",
        ToolKind::Create | ToolKind::Edit => "Edited file",
        ToolKind::Delete if running => "Deleting file",
        ToolKind::Delete => "Deleted file",
        ToolKind::Execute if running => "Running command",
        ToolKind::Execute => "Ran command",
        ToolKind::Search if running => "Searching",
        ToolKind::Search => "Searched",
        ToolKind::WebSearch if running => "Searching web",
        ToolKind::WebSearch => "Searched web",
        ToolKind::WebFetch if running => "Fetching",
        ToolKind::WebFetch => "Fetched",
        ToolKind::List if running => "Listing",
        ToolKind::List => "Listed",
        ToolKind::MemorySearch if running => "Searching memory",
        ToolKind::MemorySearch => "Searched memory",
        ToolKind::SearchTools if running => "Searching tools",
        ToolKind::SearchTools => "Searched tools",
        ToolKind::UseTool if running => "Calling tool",
        ToolKind::UseTool => "Called tool",
        ToolKind::Ask if running => "Asking",
        ToolKind::Ask => "Asked",
        ToolKind::SubAgent => "Agent",
        ToolKind::Other => "Tool",
    };
    let verb = if kind == ToolKind::Other {
        tool_display_name(&call.name)
    } else {
        verb.to_string()
    };
    let subject = match kind {
        // A file row names itself with the file: the verb, the file's own type
        // icon and its basename. The full path, diff and content belong to the
        // side-panel tab the row opens.
        ToolKind::Read | ToolKind::Create | ToolKind::Edit | ToolKind::Delete => {
            action_basename(&path)
        }
        ToolKind::List | ToolKind::Skill => String::new(),
        ToolKind::Execute => {
            let line = goble_core::harness::display_command_line(&arguments);
            if line.is_empty() {
                parsed.subject.clone()
            } else {
                line
            }
        }
        ToolKind::Search => {
            let pattern = argument_str(&arguments, "pattern")
                .or_else(|| argument_str(&arguments, "query"))
                .unwrap_or(parsed.subject.as_str());
            action_token(pattern)
        }
        ToolKind::WebSearch | ToolKind::MemorySearch | ToolKind::SearchTools => {
            action_token(argument_str(&arguments, "query").unwrap_or(parsed.subject.as_str()))
        }
        ToolKind::WebFetch => {
            let url = argument_str(&arguments, "url").unwrap_or(parsed.subject.as_str());
            action_host(url).unwrap_or_else(|| action_token(url))
        }
        ToolKind::UseTool => action_token(&parsed.subject),
        ToolKind::Ask => action_token(&parsed.subject),
        ToolKind::SubAgent => action_token(&parsed.subject),
        ToolKind::Other => {
            let first = parsed.detail.trim();
            if first.is_empty() {
                // The tool's own name is already the verb; drawing it again as
                // the subject would repeat it (`ls · ls`).
                String::new()
            } else {
                action_token(first)
            }
        }
    };
    let natural = (kind == ToolKind::Execute)
        .then(|| natural_command_label(&subject, running));
    ToolAction {
        kind,
        file_icon,
        verb,
        subject,
        natural,
    }
}

/// The ACTION line a call draws, exposed to the render tests so the per-tool
/// mapping is asserted against the same builder the transcript uses.
#[cfg(test)]
pub(super) fn action_line_for(call: &ToolCall, running: bool) -> String {
    tool_action(call, running).line()
}

/// A process-row run: the Settings family, so both a row's words and its
/// glyphs follow the theme family.
fn row_span(text: String, color: ColorU, app: &crate::elements::AppContext) -> TextSpan {
    TextSpan::plain(text)
        .with_color(color)
        .with_family(chat_typography::chat_font(app))
}

/// The disclosure glyph is set at the row's font size: its tight SVG geometry
/// then fills that square, so the arrow reads at the text's own scale instead
/// of as a tiny mark in a larger box. The glyph is centred by its geometry, so
/// no usage adds a paint offset.
/// The chevron sits a little under the text size: its glyph fills the square,
/// so drawing it at 1.0× the font made it read larger than the label.
pub(super) const DISCLOSURE_CHEVRON_SIZE: f32 = TOOL_ROW_FONT_SIZE * 0.75;

/// The state a disclosure chevron reports. Direction follows the segment
/// (right closed, down open); the ink follows what the segment is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChevronState {
    Running,
    Expanded,
    Collapsed,
    Completed,
}

impl ChevronState {
    fn of(open: bool, running: bool, complete: bool) -> Self {
        if open {
            Self::Expanded
        } else if running {
            Self::Running
        } else if complete {
            Self::Completed
        } else {
            Self::Collapsed
        }
    }

    fn direction(self) -> &'static str {
        match self {
            Self::Expanded => "chevron-down",
            Self::Running | Self::Collapsed | Self::Completed => "chevron-right",
        }
    }

    fn ink(self, app: &crate::elements::AppContext) -> ColorU {
        // The chevron only states open/closed/running; a tool row has no
        // failed state, so it never takes an error ink.
        match self {
            Self::Expanded | Self::Running => chat_typography::chat_ink(app),
            Self::Collapsed | Self::Completed => app.theme.color(ColorToken::Muted),
        }
    }
}

/// The one disclosure glyph every process row shares: direction from the fold,
/// ink from the segment state. Its SVG is tight to the arrow and centred in the
/// icon square, so it needs no paint-time offset at any size. The caller owns
/// the gap before it (`with_spacing`) and can place it in a `Container` for the
/// row's own inset.
fn disclosure_chevron(
    open: bool,
    running: bool,
    complete: bool,
    app: &crate::elements::AppContext,
) -> Box<dyn Element> {
    let state = ChevronState::of(open, running, complete);
    Icon::new(state.direction())
        .with_size(DISCLOSURE_CHEVRON_SIZE)
        .with_color(state.ink(app))
        .finish()
}

/// The buckets a chain's header summarises, using grok-build's vocabulary. A
/// chain folds every tool family except a spawn and a question: a spawn draws
/// the child it started — its description and status line — and a question is
/// waiting on the user, so both render their own rows and end the chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VerbGroupKind {
    File,
    Skill,
    Search,
    Dir,
    WebFetch,
    WebSearch,
    MemorySearch,
    IntegrationSearch,
    Command,
    EditFile,
    McpCall,
}

impl VerbGroupKind {
    /// The verb the run's header uses: present tense while any member runs,
    /// past tense once the run is still.
    fn verb(self, running: bool) -> &'static str {
        let (past, present) = match self {
            Self::File | Self::Skill => ("Read", "Reading"),
            Self::Search | Self::WebSearch | Self::MemorySearch | Self::IntegrationSearch => {
                ("Searched", "Searching")
            }
            Self::Dir => ("Listed", "Listing"),
            Self::WebFetch => ("Fetched", "Fetching"),
            Self::Command => ("Ran", "Running"),
            Self::EditFile => ("Edited", "Editing"),
            Self::McpCall => ("Called", "Calling"),
        };
        if running {
            present
        } else {
            past
        }
    }

    /// The noun, pluralized by the bucket's count.
    fn noun(self, count: usize) -> &'static str {
        let (one, many) = match self {
            Self::File | Self::EditFile => ("file", "files"),
            Self::Skill => ("skill", "skills"),
            Self::Search => ("pattern", "patterns"),
            Self::Dir => ("dir", "dirs"),
            Self::WebFetch | Self::WebSearch => ("website", "websites"),
            Self::MemorySearch => ("memory", "memories"),
            Self::IntegrationSearch | Self::McpCall => ("MCP tool", "MCP tools"),
            Self::Command => ("command", "commands"),
        };
        if count == 1 {
            one
        } else {
            many
        }
    }

    /// Whether the bucket totals a diffstat beside its count.
    fn is_edit(self) -> bool {
        self == Self::EditFile
    }
}

/// One call's place in a run, grok-build's [`RunStep`]: a folded call anchors
/// and counts; a call the user opened keeps its own rows and stays transparent;
/// anything else ends the run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RunStep {
    Member(VerbGroupKind),
    Transparent(VerbGroupKind),
    Break,
}

/// Classify one call for a run walk. The group a call belongs to comes from the
/// same parse the row uses, so a skill read buckets as a skill and a plain read
/// as a file. A call's own fold decides membership: collapsed calls are what a
/// run folds, and a call the user opened is transparent exactly as it is in
/// grok-build, so opening a member never dissolves its group.
fn run_step(call: &ToolCall, mode: ToolDisplayMode) -> RunStep {
    let Some(kind) = verb_group_kind(call) else {
        return RunStep::Break;
    };
    if mode == ToolDisplayMode::Collapsed {
        RunStep::Member(kind)
    } else {
        RunStep::Transparent(kind)
    }
}

/// The bucket a call joins, read from the row's parsed family. Every family has
/// a bucket except a spawn (whose row carries the child) and a question (which
/// is waiting on the user): those end the chain and draw their own row.
fn verb_group_kind(call: &ToolCall) -> Option<VerbGroupKind> {
    let arguments: serde_json::Value =
        serde_json::from_str(&call.arguments).unwrap_or(serde_json::Value::Null);
    let row = tool_row(&call.name, &arguments, call.result.as_deref());
    match row.kind {
        ToolKind::Read => Some(VerbGroupKind::File),
        ToolKind::Skill => Some(VerbGroupKind::Skill),
        ToolKind::List => Some(VerbGroupKind::Dir),
        ToolKind::Search => Some(VerbGroupKind::Search),
        ToolKind::WebFetch => Some(VerbGroupKind::WebFetch),
        ToolKind::WebSearch => Some(VerbGroupKind::WebSearch),
        ToolKind::MemorySearch => Some(VerbGroupKind::MemorySearch),
        ToolKind::SearchTools => Some(VerbGroupKind::IntegrationSearch),
        ToolKind::Execute => Some(VerbGroupKind::Command),
        ToolKind::Create | ToolKind::Delete | ToolKind::Edit => Some(VerbGroupKind::EditFile),
        ToolKind::UseTool => Some(VerbGroupKind::McpCall),
        // A call no family claims draws its own row: folding it would trade
        // the only name it has for a count.
        ToolKind::SubAgent | ToolKind::Ask | ToolKind::Other => None,
    }
}

/// Whether a member is still running.
fn member_running(call: &ToolCall) -> bool {
    matches!(
        call.status,
        ToolCallStatus::Pending | ToolCallStatus::Running
    )
}

/// The app-owned fold key a phase group stores its open state under. Mirroring
/// the run's key prefix keeps a phase's state from colliding with the call
/// that anchors it.
const PHASE_GROUP_KEY_PREFIX: &str = "phase-group:";

/// A phase of a tool run: the contiguous stretch of calls that do the same
/// broad kind of work. L2 draws one disclosure row per phase and L3 draws the
/// calls inside it, so a long run reads `Explored …` / `Ran commands` /
/// `Edited files` before any individual tool row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PhaseKind {
    Explore,
    Command,
    Edit,
    Web,
    Tool,
    Agent,
    Question,
}

impl PhaseKind {
    /// Parse a call's phase from the same row every other tool decision reads.
    fn of(call: &ToolCall) -> Self {
        let arguments: serde_json::Value =
            serde_json::from_str(&call.arguments).unwrap_or(serde_json::Value::Null);
        match tool_row(&call.name, &arguments, call.result.as_deref()).kind {
            ToolKind::Read
            | ToolKind::Skill
            | ToolKind::List
            | ToolKind::Search
            | ToolKind::MemorySearch
            | ToolKind::SearchTools => Self::Explore,
            ToolKind::Execute => Self::Command,
            ToolKind::Create | ToolKind::Edit | ToolKind::Delete => Self::Edit,
            ToolKind::WebFetch | ToolKind::WebSearch => Self::Web,
            ToolKind::UseTool | ToolKind::Other => Self::Tool,
            ToolKind::SubAgent => Self::Agent,
            ToolKind::Ask => Self::Question,
        }
    }

    /// The live header's phrase for the action this phase names. The language
    /// is deliberately the modern harness' own: a reader sees what the agent is
    /// doing, not the name of a tool.
    fn action(self) -> &'static str {
        match self {
            Self::Explore => "Exploring files…",
            Self::Command => "Running commands…",
            Self::Edit => "Editing files…",
            Self::Web => "Browsing the web…",
            Self::Tool => "Calling tools…",
            Self::Agent => "Coordinating subagents…",
            Self::Question => "Waiting for your action…",
        }
    }
}

/// One contiguous phase of a run. `start..end` indexes the message's visible
/// calls, so a call's own fold key still matches its position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PhaseSpan {
    kind: PhaseKind,
    start: usize,
    end: usize,
}

impl PhaseSpan {
    fn calls<'a>(&self, calls: &'a [ToolCall]) -> &'a [ToolCall] {
        &calls[self.start..self.end]
    }
}

/// Split a run into contiguous phases. A phase ends when the broad kind of
/// work changes; an agent or a question is its own phase, so the child card and
/// the waiting prompt never hide behind a tool count.
fn phase_spans(calls: &[ToolCall]) -> Vec<PhaseSpan> {
    let mut spans: Vec<PhaseSpan> = Vec::new();
    for (index, call) in calls.iter().enumerate() {
        let kind = PhaseKind::of(call);
        match spans.last_mut() {
            Some(last) if last.kind == kind => last.end = index + 1,
            _ => spans.push(PhaseSpan {
                kind,
                start: index,
                end: index + 1,
            }),
        }
    }
    spans
}

/// The app-owned key of the phase anchored by its first call. The key is stable
/// while that call is, so the phase's open state survives the per-frame rebuild.
fn phase_key(calls: &[ToolCall], start: usize) -> String {
    format!(
        "{PHASE_GROUP_KEY_PREFIX}{}",
        tool_fold_key(&calls[start], start)
    )
}

fn phase_open(fold: &Rc<RefCell<HashMap<String, ToolDisplayMode>>>, key: &str) -> bool {
    fold.borrow().get(key).copied() == Some(ToolDisplayMode::Expanded)
}

fn phase_running(calls: &[ToolCall]) -> bool {
    calls.iter().any(member_running)
}

/// The current action the live header follows: the phase of the newest call
/// that is still running, or `None` between calls while the model composes the
/// next one. Re-derived every frame, so a tool switch changes the header on the
/// event that carries it.
fn current_action(calls: &[ToolCall]) -> Option<PhaseKind> {
    calls
        .iter()
        .rev()
        .find(|call| member_running(call))
        .map(PhaseKind::of)
}

/// The verb one phase bucket renders. The phase vocabulary is broader than a
/// single tool row's: a read is `Explored`, an edit is `Edited`.
fn phase_verb(kind: VerbGroupKind, running: bool) -> &'static str {
    let (past, present) = match kind {
        VerbGroupKind::File | VerbGroupKind::Skill => ("Explored", "Exploring"),
        VerbGroupKind::Search
        | VerbGroupKind::WebSearch
        | VerbGroupKind::MemorySearch
        | VerbGroupKind::IntegrationSearch => ("Searched", "Searching"),
        VerbGroupKind::Dir => ("Listed", "Listing"),
        VerbGroupKind::WebFetch => ("Fetched", "Fetching"),
        VerbGroupKind::Command => ("Ran", "Running"),
        VerbGroupKind::EditFile => ("Edited", "Editing"),
        VerbGroupKind::McpCall => ("Called", "Calling"),
    };
    if running {
        present
    } else {
        past
    }
}

/// The L2 line: the phase's own calls summarised in one combined sentence,
/// with edits carrying their ` +A/-D` diffstat. A non-zero exit is still an
/// ordinary row, so no failed suffix or error colour is appended.
fn phase_label(calls: &[ToolCall], running: bool) -> String {
    // Count each tool family in first-appearance order, exactly as the old
    // chain header did, so a phase that read two files and searched one
    // pattern reads `Explored 2 files, searched 1 pattern`.
    let mut buckets: Vec<(VerbGroupKind, usize, usize, usize)> = Vec::new();
    for call in calls {
        let Some(kind) = verb_group_kind(call) else {
            continue;
        };
        let (added, removed) = if kind.is_edit() {
            call_diff_totals(call)
        } else {
            (0, 0)
        };
        match buckets.iter_mut().find(|(bucket, ..)| *bucket == kind) {
            Some((_, count, bucket_added, bucket_removed)) => {
                *count += 1;
                *bucket_added += added;
                *bucket_removed += removed;
            }
            None => buckets.push((kind, 1, added, removed)),
        }
    }
    let mut parts: Vec<String> = Vec::new();
    for (index, (kind, count, added, removed)) in buckets.into_iter().enumerate() {
        let mut part = format!(
            "{} {} {}",
            phase_verb(kind, running),
            count,
            kind.noun(count)
        );
        if kind.is_edit() && added + removed > 0 {
            part.push_str(&format!(" +{added}/-{removed}"));
        }
        if index > 0 {
            // The first verb leads the line; the continuation reads as a
            // sentence rather than a second heading.
            if let Some(first) = part.get(0..1) {
                let lowered = first.to_lowercase();
                part.replace_range(0..1, &lowered);
            }
        }
        parts.push(part);
    }
    if parts.is_empty() {
        "Used tools".to_string()
    } else {
        parts.join(", ")
    }
}

/// The L1 row's words. A completed run states the observed span; a running one
/// follows the newest live action and keeps the clock in the same line.
/// The short, natural-language label the live tool chain shows for a turn
/// activity. It is the same vocabulary the call rows use (`Thinking`,
/// `Reading files`, `Running tests`), never a raw command line or path, so the
/// chain's first row can update in place as the agent moves between tools.
///
/// A wait on the user or a child is not the pane's own work: those phases draw
/// their own card/row, so they return `None` and the chain keeps the last
/// observed action.
pub(crate) fn live_activity_label(activity: &TurnActivity) -> Option<String> {
    match activity {
        TurnActivity::Thinking | TurnActivity::WaitingForResponse => Some("Thinking".to_string()),
        TurnActivity::Responding => Some("Responding".to_string()),
        TurnActivity::Tool { name, arguments } => {
            let call = ToolCall {
                id: String::new(),
                name: name.clone(),
                arguments: arguments.clone(),
                status: ToolCallStatus::Running,
                result: None,
                diff: None,
                auto_approved_sensitive: false,
            };
            Some(natural_action(&tool_action(&call, true), true))
        }
        TurnActivity::WaitingOnApproval
        | TurnActivity::WaitingOnQuestion
        | TurnActivity::WaitingOnSubAgent { .. } => None,
    }
}

/// Split a shell command line into words, keeping quoted strings together and
/// stopping a pipeline/chain at its first control operator (the action names
/// the first command, while the expanded body keeps the whole line).
fn shell_words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for ch in line.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' && quote != Some('\'') {
            escaped = true;
            continue;
        }
        match quote {
            Some(q) => {
                if ch == q {
                    quote = None;
                } else {
                    current.push(ch);
                }
            }
            None => match ch {
                '\'' | '"' => quote = Some(ch),
                ' ' | '\t' | '\n' => {
                    if !current.is_empty() {
                        words.push(std::mem::take(&mut current));
                    }
                }
                ';' | '|' | '&' => {
                    if !current.is_empty() {
                        words.push(std::mem::take(&mut current));
                    }
                    break;
                }
                _ => current.push(ch),
            },
        }
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

fn command_program(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

fn is_env_assignment(word: &str) -> bool {
    let Some((name, _)) = word.split_once('=') else {
        return false;
    };
    !name.is_empty()
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        && !name.starts_with(|ch: char| ch.is_ascii_digit())
}

fn is_redirect(word: &str) -> bool {
    word.starts_with('>') || word.starts_with('<')
}

/// Positional arguments of a command: flags, their values for the common
/// value-taking options, and redirections are skipped.
fn command_positionals(args: &[String]) -> Vec<&str> {
    let mut out = Vec::new();
    let mut skip_next = false;
    for arg in args {
        if skip_next {
            skip_next = false;
            continue;
        }
        if arg == "--" {
            continue;
        }
        if arg.starts_with('-') {
            if matches!(
                arg.as_str(),
                "-e" | "-f" | "-m" | "-A" | "-B" | "-C" | "-g" | "--glob" | "--include"
                    | "--exclude" | "--max-count" | "-n" | "-k" | "-t" | "-d"
            ) {
                skip_next = true;
            }
            continue;
        }
        if is_redirect(arg) {
            skip_next = true;
            continue;
        }
        out.push(arg.as_str());
    }
    out
}

fn pick_phrase(running: bool, present: &str, past: &str) -> String {
    if running {
        present.to_string()
    } else {
        past.to_string()
    }
}

fn short_pattern(pattern: &str) -> String {
    let trimmed = pattern.trim();
    let mut chars = trimmed.chars();
    let short: String = chars.by_ref().take(32).collect();
    if chars.next().is_some() {
        format!("{short}…")
    } else {
        short
    }
}

fn url_host(text: &str) -> Option<String> {
    let rest = text
        .split("://")
        .nth(1)
        .unwrap_or(text)
        .trim_start_matches("//");
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    (!host.is_empty()).then(|| host.trim_start_matches("www.").to_string())
}

/// One command row's natural-language action. The row says what the command
/// did (`Listed files in projects/learning`, `Checked the working directory`,
/// `Ran tests`) instead of repeating its argv; an unrecognised program still
/// names the program it ran (`Ran python3`), and the expanded body owns the
/// exact command line.
fn natural_command_label(command: &str, running: bool) -> String {
    let words = shell_words(command.trim());
    let mut index = 0;
    while index < words.len() {
        let word = words[index].as_str();
        if is_env_assignment(word)
            || matches!(
                word,
                "sudo" | "env" | "time" | "nohup" | "exec" | "nice" | "stdbuf"
            )
        {
            index += 1;
            continue;
        }
        break;
    }
    let Some(program_word) = words.get(index) else {
        return pick_phrase(running, "Running a command", "Ran a command");
    };
    let program = command_program(program_word).to_lowercase();
    let args = &words[index + 1..];
    let positionals = command_positionals(args);
    let first_positional = positionals.first().copied().unwrap_or("");
    let last_positional = positionals.last().copied().unwrap_or("");
    let has_flag = |flag: &str| args.iter().any(|arg| arg == flag || arg.starts_with(&format!("{flag}=")));
    let subcommand = args
        .iter()
        .find(|arg| !arg.starts_with('-') && !is_redirect(arg))
        .map(String::as_str)
        .unwrap_or("");

    match program.as_str() {
        "pwd" => pick_phrase(
            running,
            "Checking the working directory",
            "Checked the working directory",
        ),
        "ls" | "dir" | "tree" => {
            let dirs: Vec<&str> = positionals
                .iter()
                .filter(|arg| **arg != ".")
                .copied()
                .collect();
            let target = match dirs.len() {
                0 => String::new(),
                1 => format!(" in {}", dirs[0]),
                n => format!(" in {n} folders"),
            };
            pick_phrase(
                running,
                &format!("Listing files{target}"),
                &format!("Listed files{target}"),
            )
        }
        "find" => {
            let name_pattern = args
                .windows(2)
                .find(|pair| pair[0] == "-name" || pair[0] == "-iname")
                .map(|pair| pair[1].as_str());
            if let Some(pattern) = name_pattern {
                pick_phrase(
                    running,
                    &format!("Searching for files matching {pattern}"),
                    &format!("Found files matching {pattern}"),
                )
            } else {
                let target = positionals
                    .first()
                    .copied()
                    .filter(|target| *target != ".")
                    .map(|target| format!(" in {target}"))
                    .unwrap_or_default();
                pick_phrase(
                    running,
                    &format!("Searching for files{target}"),
                    &format!("Found files{target}"),
                )
            }
        }
        "cat" | "head" | "tail" | "less" | "more" | "bat" | "nl" => {
            let files: Vec<&str> = positionals;
            match files.as_slice() {
                [] => pick_phrase(running, "Reading a file", "Read a file"),
                [file] => pick_phrase(
                    running,
                    &format!("Reading {file}"),
                    &format!("Read {file}"),
                ),
                files => pick_phrase(
                    running,
                    &format!("Reading {} files", files.len()),
                    &format!("Read {} files", files.len()),
                ),
            }
        }
        "sed" | "awk" => {
            let files: Vec<&str> = positionals
                .iter()
                .skip(1)
                .copied()
                .filter(|arg| !is_redirect(arg))
                .collect();
            let file = files.first().copied().unwrap_or("");
            let editing = has_flag("-i") || args.iter().any(|arg| arg.starts_with("-i"));
            let (present, past) = if editing {
                if file.is_empty() {
                    ("Editing a file".to_string(), "Edited a file".to_string())
                } else {
                    (format!("Editing {file}"), format!("Edited {file}"))
                }
            } else if file.is_empty() {
                ("Reading a file".to_string(), "Read a file".to_string())
            } else {
                (format!("Reading {file}"), format!("Read {file}"))
            };
            pick_phrase(running, &present, &past)
        }
        "rg" | "grep" | "egrep" | "fgrep" | "ag" | "ack" => {
            let explicit_pattern = args
                .iter()
                .position(|arg| arg == "-e" || arg == "--regexp")
                .and_then(|position| args.get(position + 1))
                .map(String::as_str);
            let pattern = explicit_pattern.unwrap_or(first_positional);
            let scopes: Vec<&str> = if explicit_pattern.is_some() {
                positionals.clone()
            } else {
                positionals.iter().skip(1).copied().collect()
            };
            let scope = match scopes.len() {
                0 => String::new(),
                1 => format!(" in {}", scopes[0]),
                n => format!(" in {n} files"),
            };
            if pattern.is_empty() {
                pick_phrase(running, "Searching files", "Searched files")
            } else {
                let short = short_pattern(pattern);
                pick_phrase(
                    running,
                    &format!("Searching for {short}{scope}"),
                    &format!("Searched for {short}{scope}"),
                )
            }
        }
        "git" => {
            let git_args = &args[1.min(args.len())..];
            let git_positionals = command_positionals(git_args);
            match subcommand {
                "status" => pick_phrase(running, "Checking git status", "Checked git status"),
                "diff" => pick_phrase(running, "Reviewing the changes", "Reviewed the changes"),
                "log" => pick_phrase(running, "Checking git history", "Checked git history"),
                "show" => pick_phrase(running, "Inspecting a commit", "Inspected a commit"),
                "add" => pick_phrase(running, "Staging changes", "Staged changes"),
                "commit" => pick_phrase(running, "Committing changes", "Committed changes"),
                "push" => pick_phrase(running, "Pushing changes", "Pushed changes"),
                "pull" => pick_phrase(running, "Pulling changes", "Pulled changes"),
                "fetch" => pick_phrase(running, "Fetching changes", "Fetched changes"),
                "checkout" | "switch" => {
                    let target = git_positionals.first().copied().unwrap_or("");
                    if target.is_empty() {
                        pick_phrase(running, "Switching branches", "Switched branches")
                    } else {
                        pick_phrase(
                            running,
                            &format!("Switching to {target}"),
                            &format!("Switched to {target}"),
                        )
                    }
                }
                "branch" => {
                    if git_args.iter().any(|arg| arg == "-d" || arg == "-D" || arg == "--delete") {
                        pick_phrase(running, "Deleting a branch", "Deleted a branch")
                    } else if git_positionals.is_empty() {
                        pick_phrase(running, "Listing branches", "Listed branches")
                    } else {
                        pick_phrase(
                            running,
                            &format!("Creating branch {}", git_positionals[0]),
                            &format!("Created branch {}", git_positionals[0]),
                        )
                    }
                }
                "stash" => pick_phrase(running, "Stashing changes", "Stashed changes"),
                "rm" => pick_phrase(running, "Removing tracked files", "Removed tracked files"),
                "mv" => pick_phrase(running, "Moving tracked files", "Moved tracked files"),
                "restore" => pick_phrase(running, "Restoring files", "Restored files"),
                "reset" => pick_phrase(running, "Resetting changes", "Reset changes"),
                "clean" => pick_phrase(running, "Cleaning untracked files", "Cleaned untracked files"),
                "grep" => {
                    let pattern = git_positionals.first().copied().unwrap_or("");
                    if pattern.is_empty() {
                        pick_phrase(running, "Searching git history", "Searched git history")
                    } else {
                        let short = short_pattern(pattern);
                        pick_phrase(
                            running,
                            &format!("Searching for {short}"),
                            &format!("Searched for {short}"),
                        )
                    }
                }
                "remote" => pick_phrase(running, "Checking git remotes", "Checked git remotes"),
                other if !other.is_empty() => pick_phrase(
                    running,
                    &format!("Running git {other}"),
                    &format!("Ran git {other}"),
                ),
                _ => pick_phrase(running, "Running git", "Ran git"),
            }
        }
        "cargo" => {
            let sub = args
                .iter()
                .find(|arg| !arg.starts_with('-') && !arg.starts_with('+'))
                .map(String::as_str)
                .unwrap_or("");
            match sub {
                "test" | "nextest" => pick_phrase(running, "Running tests", "Ran tests"),
                "build" => pick_phrase(running, "Building the project", "Built the project"),
                "check" => pick_phrase(running, "Checking the build", "Checked the build"),
                "clippy" => pick_phrase(running, "Linting the code", "Linted the code"),
                "fmt" => pick_phrase(running, "Formatting the code", "Formatted the code"),
                "run" => pick_phrase(running, "Starting the app", "Started the app"),
                "doc" => pick_phrase(running, "Building the docs", "Built the docs"),
                "clean" => pick_phrase(running, "Cleaning the build", "Cleaned the build"),
                "add" | "install" | "fetch" | "update" => {
                    pick_phrase(running, "Updating dependencies", "Updated dependencies")
                }
                other if !other.is_empty() => pick_phrase(
                    running,
                    &format!("Running cargo {other}"),
                    &format!("Ran cargo {other}"),
                ),
                _ => pick_phrase(running, "Running cargo", "Ran cargo"),
            }
        }
        "npm" | "pnpm" | "yarn" | "bun" => {
            let scripts = format!("{program}_scripts");
            let _ = scripts;
            let first = args
                .iter()
                .find(|arg| !arg.starts_with('-') && !is_redirect(arg))
                .map(String::as_str)
                .unwrap_or("");
            let next = args
                .iter()
                .position(|arg| arg == first)
                .and_then(|position| args.get(position + 1))
                .map(String::as_str)
                .unwrap_or("");
            let task = if first == "run" { next } else { first };
            match task {
                "test" => pick_phrase(running, "Running tests", "Ran tests"),
                "build" => pick_phrase(running, "Building the project", "Built the project"),
                "lint" => pick_phrase(running, "Linting the code", "Linted the code"),
                "dev" | "start" => pick_phrase(running, "Starting the app", "Started the app"),
                "format" | "prettier" => {
                    pick_phrase(running, "Formatting the code", "Formatted the code")
                }
                "install" | "i" | "add" => {
                    pick_phrase(running, "Installing dependencies", "Installed dependencies")
                }
                "exec" | "dlx" | "x" if !next.is_empty() => pick_phrase(
                    running,
                    &format!("Running {next}"),
                    &format!("Ran {next}"),
                ),
                other if !other.is_empty() => pick_phrase(
                    running,
                    &format!("Running the {other} script"),
                    &format!("Ran the {other} script"),
                ),
                _ => pick_phrase(running, "Running a package script", "Ran a package script"),
            }
        }
        "pytest" | "vitest" | "jest" | "mocha" | "playwright" | "cypress" => {
            pick_phrase(running, "Running tests", "Ran tests")
        }
        "go" => match subcommand {
            "test" => pick_phrase(running, "Running tests", "Ran tests"),
            "build" => pick_phrase(running, "Building the project", "Built the project"),
            "run" => pick_phrase(running, "Starting the app", "Started the app"),
            "mod" => pick_phrase(running, "Updating Go dependencies", "Updated Go dependencies"),
            other if !other.is_empty() => pick_phrase(
                running,
                &format!("Running go {other}"),
                &format!("Ran go {other}"),
            ),
            _ => pick_phrase(running, "Running go", "Ran go"),
        },
        "dotnet" => match subcommand {
            "test" => pick_phrase(running, "Running tests", "Ran tests"),
            "build" => pick_phrase(running, "Building the project", "Built the project"),
            other if !other.is_empty() => pick_phrase(
                running,
                &format!("Running dotnet {other}"),
                &format!("Ran dotnet {other}"),
            ),
            _ => pick_phrase(running, "Running dotnet", "Ran dotnet"),
        },
        "make" => {
            if positionals.iter().any(|arg| arg.contains("test")) {
                pick_phrase(running, "Running tests", "Ran tests")
            } else {
                pick_phrase(running, "Building the project", "Built the project")
            }
        }
        "tsc" => pick_phrase(running, "Checking types", "Checked types"),
        "eslint" | "ruff" | "stylelint" => pick_phrase(running, "Linting the code", "Linted the code"),
        "rustfmt" | "prettier" | "black" | "gofmt" => {
            pick_phrase(running, "Formatting the code", "Formatted the code")
        }
        "mkdir" => {
            let target = last_positional;
            if target.is_empty() {
                pick_phrase(running, "Creating a folder", "Created a folder")
            } else {
                pick_phrase(
                    running,
                    &format!("Creating folder {target}"),
                    &format!("Created folder {target}"),
                )
            }
        }
        "touch" => {
            let target = last_positional;
            if target.is_empty() {
                pick_phrase(running, "Creating a file", "Created a file")
            } else {
                pick_phrase(
                    running,
                    &format!("Creating file {target}"),
                    &format!("Created file {target}"),
                )
            }
        }
        "rm" | "rmdir" | "unlink" => {
            let target = last_positional;
            let count = positionals.len();
            if count == 0 {
                pick_phrase(running, "Removing a file", "Removed a file")
            } else if count == 1 {
                pick_phrase(
                    running,
                    &format!("Removing {target}"),
                    &format!("Removed {target}"),
                )
            } else {
                pick_phrase(
                    running,
                    &format!("Removing {count} files"),
                    &format!("Removed {count} files"),
                )
            }
        }
        "cp" => {
            let (source, dest) = (first_positional, last_positional);
            if positionals.len() >= 2 {
                pick_phrase(
                    running,
                    &format!("Copying {source} to {dest}"),
                    &format!("Copied {source} to {dest}"),
                )
            } else {
                pick_phrase(running, "Copying files", "Copied files")
            }
        }
        "mv" => {
            let (source, dest) = (first_positional, last_positional);
            if positionals.len() >= 2 {
                pick_phrase(
                    running,
                    &format!("Moving {source} to {dest}"),
                    &format!("Moved {source} to {dest}"),
                )
            } else {
                pick_phrase(running, "Moving files", "Moved files")
            }
        }
        "chmod" | "chown" => {
            let target = last_positional;
            if target.is_empty() {
                pick_phrase(running, "Changing permissions", "Changed file permissions")
            } else {
                pick_phrase(
                    running,
                    &format!("Changing permissions on {target}"),
                    &format!("Changed permissions on {target}"),
                )
            }
        }
        "curl" | "wget" | "http" => {
            let host = positionals
                .iter()
                .find_map(|arg| url_host(arg))
                .map(|host| format!(" from {host}"))
                .unwrap_or_default();
            pick_phrase(
                running,
                &format!("Fetching data{host}"),
                &format!("Fetched data{host}"),
            )
        }
        "echo" | "printf" => {
            let text = positionals.join(" ");
            if text.is_empty() {
                pick_phrase(running, "Printing text", "Printed text")
            } else {
                pick_phrase(
                    running,
                    &format!("Printing {text}"),
                    &format!("Printed {text}"),
                )
            }
        }
        "which" | "whereis" | "type" => {
            if first_positional.is_empty() {
                pick_phrase(running, "Checking for a tool", "Checked for a tool")
            } else {
                pick_phrase(
                    running,
                    &format!("Checking for {first_positional}"),
                    &format!("Checked for {first_positional}"),
                )
            }
        }
        "command" => {
            if args.first().map(|arg| arg == "-v" || arg == "-V").unwrap_or(false) {
                let tool = args.get(1).map(String::as_str).unwrap_or("");
                pick_phrase(
                    running,
                    &format!("Checking for {tool}"),
                    &format!("Checked for {tool}"),
                )
            } else {
                pick_phrase(running, "Running a command", "Ran a command")
            }
        }
        "cd" => {
            let target = first_positional;
            if target.is_empty() {
                pick_phrase(running, "Changing directory", "Changed directory")
            } else {
                pick_phrase(
                    running,
                    &format!("Changing directory to {target}"),
                    &format!("Changed directory to {target}"),
                )
            }
        }
        "export" => pick_phrase(
            running,
            "Updating environment variables",
            "Updated environment variables",
        ),
        "env" | "printenv" => pick_phrase(
            running,
            "Checking environment variables",
            "Checked environment variables",
        ),
        "source" | "." => {
            let target = first_positional;
            if target.is_empty() {
                pick_phrase(running, "Loading a script", "Loaded a script")
            } else {
                pick_phrase(
                    running,
                    &format!("Loading {target}"),
                    &format!("Loaded {target}"),
                )
            }
        }
        "open" | "xdg-open" => {
            let target = last_positional;
            if target.is_empty() {
                pick_phrase(running, "Opening a file", "Opened a file")
            } else {
                pick_phrase(
                    running,
                    &format!("Opening {target}"),
                    &format!("Opened {target}"),
                )
            }
        }
        "python" | "python3" | "node" | "ruby" | "perl" | "php" => {
            if args.iter().any(|arg| arg == "-c" || arg == "-e") {
                pick_phrase(
                    running,
                    &format!("Running {program} code"),
                    &format!("Ran {program} code"),
                )
            } else if first_positional.is_empty() {
                pick_phrase(
                    running,
                    &format!("Running {program}"),
                    &format!("Ran {program}"),
                )
            } else {
                pick_phrase(
                    running,
                    &format!("Running {first_positional}"),
                    &format!("Ran {first_positional}"),
                )
            }
        }
        "sleep" => pick_phrase(running, "Waiting", "Waited"),
        "kill" | "pkill" | "killall" => {
            pick_phrase(running, "Stopping a process", "Stopped a process")
        }
        "ps" | "top" | "htop" => pick_phrase(
            running,
            "Checking running processes",
            "Checked running processes",
        ),
        "df" | "du" => pick_phrase(running, "Checking disk usage", "Checked disk usage"),
        "free" => pick_phrase(running, "Checking memory usage", "Checked memory usage"),
        "uname" | "sw_vers" | "system_profiler" => {
            pick_phrase(running, "Checking the system", "Checked the system")
        }
        "whoami" | "id" => pick_phrase(running, "Checking the current user", "Checked the current user"),
        "date" => pick_phrase(running, "Checking the date", "Checked the date"),
        "history" => pick_phrase(running, "Checking command history", "Checked command history"),
        "man" => {
            let tool = first_positional;
            if tool.is_empty() {
                pick_phrase(running, "Reading a manual", "Read a manual")
            } else {
                pick_phrase(
                    running,
                    &format!("Reading the manual for {tool}"),
                    &format!("Read the manual for {tool}"),
                )
            }
        }
        "ssh" => {
            let host = first_positional;
            if host.is_empty() {
                pick_phrase(running, "Connecting over SSH", "Connected over SSH")
            } else {
                pick_phrase(
                    running,
                    &format!("Connecting to {host}"),
                    &format!("Connected to {host}"),
                )
            }
        }
        "scp" | "rsync" => {
            let dest = last_positional;
            if dest.is_empty() {
                pick_phrase(running, "Copying files", "Copied files")
            } else {
                pick_phrase(
                    running,
                    &format!("Copying files to {dest}"),
                    &format!("Copied files to {dest}"),
                )
            }
        }
        "gh" => match subcommand {
            "pr" | "issue" | "run" | "release" | "workflow" => pick_phrase(
                running,
                &format!("Checking GitHub {subcommand}"),
                &format!("Checked GitHub {subcommand}"),
            ),
            other if !other.is_empty() => pick_phrase(
                running,
                &format!("Running gh {other}"),
                &format!("Ran gh {other}"),
            ),
            _ => pick_phrase(running, "Running gh", "Ran gh"),
        },
        "docker" => match subcommand {
            "ps" => pick_phrase(running, "Listing containers", "Listed containers"),
            "build" => pick_phrase(running, "Building the image", "Built the image"),
            "compose" => pick_phrase(running, "Managing containers", "Managed containers"),
            "logs" => pick_phrase(running, "Reading container logs", "Read container logs"),
            other if !other.is_empty() => pick_phrase(
                running,
                &format!("Running docker {other}"),
                &format!("Ran docker {other}"),
            ),
            _ => pick_phrase(running, "Running docker", "Ran docker"),
        },
        "tar" | "zip" | "unzip" | "gzip" | "gunzip" => {
            pick_phrase(running, "Working with archives", "Worked with archives")
        }
        "wc" => pick_phrase(running, "Counting lines", "Counted lines"),
        "sort" | "uniq" => pick_phrase(running, "Processing text", "Processed text"),
        "jq" => pick_phrase(running, "Reading JSON", "Read JSON"),
        "xcodebuild" | "gradle" | "mvn" => {
            if positionals.iter().any(|arg| arg.contains("test")) {
                pick_phrase(running, "Running tests", "Ran tests")
            } else {
                pick_phrase(running, "Building the project", "Built the project")
            }
        }
        "ffmpeg" | "convert" | "magick" | "sips" => {
            pick_phrase(running, "Processing media", "Processed media")
        }
        _ => pick_phrase(
            running,
            &format!("Running {program}"),
            &format!("Ran {program}"),
        ),
    }
}

/// The live chain's clock in the same words as a settled run (`12s`, `1m 04s`),
/// used when the host observed an elapsed time but not a stored start stamp.
fn live_duration_label(elapsed: Option<Duration>) -> Option<String> {
    elapsed.map(|elapsed| format_work_duration(elapsed.as_secs() as i64))
}

/// A short, natural-language name for the current activity. The compact header
/// never shows a command line, path or arguments: three or four words at most.
fn natural_action(action: &ToolAction, running: bool) -> String {
    let present = |verb: &str, noun: &str| format!("{verb} {noun}");
    match action.kind {
        ToolKind::Execute => {
            let command = action.subject.to_lowercase();
            let words = if command.contains("test") {
                ("Running", "tests")
            } else if command.contains("build")
                || command.contains("cargo check")
                || command.contains("compile")
            {
                ("Checking", "the build")
            } else if command.contains("diff")
                || command.contains("review")
                || command.contains("status")
            {
                ("Reviewing", "changes")
            } else if command.contains("install")
                || command.contains("npm i")
                || command.contains("pnpm i")
            {
                ("Installing", "dependencies")
            } else {
                ("Running", "commands")
            };
            if running {
                present(words.0, words.1)
            } else {
                let past = match words.0 {
                    "Running" => "Ran",
                    "Checking" => "Checked",
                    "Reviewing" => "Reviewed",
                    "Installing" => "Installed",
                    other => other,
                };
                present(past, words.1)
            }
        }
        ToolKind::Read | ToolKind::Skill => if running {
            "Reading files"
        } else {
            "Read files"
        }
        .to_string(),
        ToolKind::Create | ToolKind::Edit | ToolKind::Delete => if running {
            "Editing files"
        } else {
            "Edited files"
        }
        .to_string(),
        ToolKind::Search | ToolKind::WebSearch | ToolKind::MemorySearch | ToolKind::SearchTools => {
            if running {
                "Searching files"
            } else {
                "Searched files"
            }
            .to_string()
        }
        ToolKind::WebFetch => if running {
            "Fetching pages"
        } else {
            "Fetched pages"
        }
        .to_string(),
        ToolKind::List => if running {
            "Listing files"
        } else {
            "Listed files"
        }
        .to_string(),
        ToolKind::UseTool => "Using tools".to_string(),
        ToolKind::Ask => if running {
            "Asking a question"
        } else {
            "Asked a question"
        }
        .to_string(),
        ToolKind::SubAgent => "Coordinating agents".to_string(),
        ToolKind::Other if action.verb == "Plan" => "Planning".to_string(),
        ToolKind::Other => if running {
            "Using a tool"
        } else {
            "Used a tool"
        }
        .to_string(),
    }
}

fn work_run_label(
    started_at: Option<&str>,
    finished_at: Option<&str>,
    running: bool,
    calls: &[ToolCall],
    live_label: Option<&str>,
    live_elapsed: Option<Duration>,
) -> String {
    // The row follows the newest call that is actually executing. Between
    // calls the pane's live phase (`Thinking`, `Responding`) owns the words,
    // so the same first row changes from `Thinking` to `Reading files` to
    // `Running tests` instead of waiting for a tool or pinning a status row.
    // Without a host-supplied phase, a live run falls back to its last call's
    // action (the standalone-bubble contract).
    let running_call = calls.iter().rev().find(|call| member_running(call));
    let action = if running {
        running_call
            .map(|call| natural_action(&tool_action(call, true), true))
            .filter(|action| !action.is_empty())
            .or_else(|| live_label.map(str::to_string))
            .or_else(|| {
                if live_label.is_none() {
                    calls
                        .last()
                        .map(|call| natural_action(&tool_action(call, false), false))
                } else {
                    None
                }
            })
    } else {
        calls
            .last()
            .map(|call| natural_action(&tool_action(call, false), false))
            .filter(|action| !action.is_empty())
    };
    // A run the store timestamped reads as the span it took once it settled:
    // the parent names the work, not the last action it happened to end on.
    if !running && started_at.is_some() {
        return work_parent_label(started_at, finished_at, false);
    }
    let action = action.unwrap_or_default();
    let duration = if running {
        started_at
            .and_then(parse_timestamp)
            .map(|started| {
                let elapsed = Utc::now().signed_duration_since(started);
                format_work_duration(elapsed.num_seconds())
            })
            .or_else(|| live_duration_label(live_elapsed))
    } else {
        started_at.and_then(parse_timestamp).map(|started| {
            let finished = finished_at.and_then(parse_timestamp).unwrap_or(started);
            format_work_duration(finished.signed_duration_since(started).num_seconds().max(0))
        })
    };
    let duration = duration.unwrap_or_default();
    match (action.is_empty(), duration.is_empty()) {
        (false, false) => format!("{action} {duration}"),
        (false, true) => action,
        (true, false) => duration,
        (true, true) if running => "Thinking".to_string(),
        (true, true) => "Worked".to_string(),
    }
}

/// The run's parent-row clock. A finished run states the span it observed; a
/// running one states the live age of its start. A span the store could not
/// timestamp states only the verb.
fn work_parent_label(started_at: Option<&str>, finished_at: Option<&str>, running: bool) -> String {
    let started = started_at.and_then(parse_timestamp);
    if running {
        return match started {
            Some(started) => {
                let elapsed = Utc::now().signed_duration_since(started);
                format!(
                    "Working for {}",
                    format_work_duration(elapsed.num_seconds())
                )
            }
            None => "Working…".to_string(),
        };
    }
    let Some(started) = started else {
        return "Worked".to_string();
    };
    let finished = finished_at.and_then(parse_timestamp).unwrap_or(started);
    let elapsed = finished.signed_duration_since(started).num_seconds().max(0);
    format!("Worked for {}", format_work_duration(elapsed))
}

fn parse_timestamp(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value.trim())
        .ok()
        .map(|time| time.with_timezone(&Utc))
}

/// A run's duration in the transcript's words: `38s`, `2m 14s`, `1h 04m`.
/// A zero-length span states the smallest readable unit rather than `0s`.
fn format_work_duration(seconds: i64) -> String {
    let secs = seconds.max(1);
    if secs < 60 {
        return format!("{secs}s");
    }
    let (minutes, seconds) = (secs / 60, secs % 60);
    if minutes < 60 {
        return format!("{minutes}m {seconds:02}s");
    }
    format!("{}h {:02}m", minutes / 60, minutes % 60)
}

/// The app-owned key of the one "Worked for …" parent that owns a message's
/// whole tool run. A plan-only run is anchored by the plan's own key, so its
/// open state survives every per-frame rebuild too.
fn work_run_key(calls: &[ToolCall], plan: Option<&ChatPlan>) -> String {
    let anchor = plan
        .map(|plan| plan.key.clone())
        .or_else(|| calls.first().map(|call| tool_fold_key(call, 0)))
        .unwrap_or_default();
    format!("{WORK_RUN_KEY_PREFIX}{anchor}")
}

/// Whether the run's parent is open. The parent has two states; anything but
/// `Expanded` is folded.
fn work_run_open(fold: &Rc<RefCell<HashMap<String, ToolDisplayMode>>>, key: &str) -> bool {
    fold.borrow().get(key).copied() == Some(ToolDisplayMode::Expanded)
}

/// One bucket of a chain's label: how many calls of a kind it holds, the
/// distinct websites a web search reached, and the lines its edits touched.
#[derive(Default)]
struct ChainBucket {
    kind: Option<VerbGroupKind>,
    calls: usize,
    sources: std::collections::HashSet<String>,
    added: usize,
    removed: usize,
}

/// The lines a recorded diff added and removed.
fn diff_totals(diff: &str) -> (usize, usize) {
    let mut added = 0usize;
    let mut removed = 0usize;
    for hunk in crate::elements::parse_unified_diff(diff) {
        added += hunk.added();
        removed += hunk.removed();
    }
    (added, removed)
}

/// The lines a call's change touched: its recorded diff when the harness
/// carried one, else the diffstat the call's own arguments imply. The parse
/// reads a replace's old and new text into the row's ` +A/-R` detail, which is
/// the same count a recorded diff would state.
pub(super) fn call_diff_totals(call: &ToolCall) -> (usize, usize) {
    if let Some(diff) = call.diff.as_deref() {
        let totals = diff_totals(diff);
        if totals.0 + totals.1 > 0 {
            return totals;
        }
    }
    let arguments: serde_json::Value =
        serde_json::from_str(&call.arguments).unwrap_or(serde_json::Value::Null);
    parse_diffstat(&tool_row(&call.name, &arguments, call.result.as_deref()).detail)
        .unwrap_or((0, 0))
}

/// Read a row's ` +A/-R` detail back into its two counts.
fn parse_diffstat(detail: &str) -> Option<(usize, usize)> {
    let rest = detail.split('+').nth(1)?;
    let (added, removed) = rest.split_once('/')?;
    let removed = removed.strip_prefix('-')?;
    Some((added.trim().parse().ok()?, removed.trim().parse().ok()?))
}

/// The aggregated label a folded chain draws: buckets in first-appearance order,
/// each `Verb N noun` and an edit bucket's ` +A/-R` diffstat. Running flips
/// every bucket's tense, as one flag for the chain rather than per member. A
/// non-zero exit stays an ordinary row, so there is no failed suffix.
fn verb_group_label(
    calls: &[ToolCall],
    start: usize,
    fold: &Rc<RefCell<HashMap<String, ToolDisplayMode>>>,
) -> (String, bool) {
    let mut buckets: Vec<ChainBucket> = Vec::new();
    let mut running = false;
    for (offset, call) in calls.iter().enumerate() {
        let index = start + offset;
        let key = tool_fold_key(call, index);
        let mode = fold
            .borrow()
            .get(&key)
            .copied()
            .unwrap_or_else(|| call.default_display_mode());
        let RunStep::Member(kind) = run_step(call, mode) else {
            continue;
        };
        running |= member_running(call);
        let position = buckets
            .iter()
            .position(|bucket| bucket.kind == Some(kind))
            .unwrap_or_else(|| {
                buckets.push(ChainBucket {
                    kind: Some(kind),
                    ..ChainBucket::default()
                });
                buckets.len() - 1
            });
        let Some(bucket) = buckets.get_mut(position) else {
            continue;
        };
        bucket.calls += 1;
        if kind == VerbGroupKind::WebSearch {
            if let Some(result) = call.result.as_deref() {
                bucket
                    .sources
                    .extend(goble_core::harness::web_search_sources(result));
            }
        }
        if kind.is_edit() {
            let (added, removed) = call_diff_totals(call);
            bucket.added += added;
            bucket.removed += removed;
        }
    }
    let mut label = String::new();
    for (index, bucket) in buckets.iter().enumerate() {
        let Some(kind) = bucket.kind else {
            continue;
        };
        let count = if kind == VerbGroupKind::WebSearch && !bucket.sources.is_empty() {
            bucket.sources.len()
        } else {
            bucket.calls
        };
        if index > 0 {
            label.push_str(", ");
        }
        label.push_str(kind.verb(running));
        label.push(' ');
        label.push_str(&count.to_string());
        label.push(' ');
        label.push_str(kind.noun(count));
        if kind.is_edit() && bucket.added + bucket.removed > 0 {
            label.push_str(&format!(" +{}/-{}", bucket.added, bucket.removed));
        }
    }
    (label, running)
}

/// The app-owned key of the run anchored by `calls[start]`, stable while the
/// run's first call is: the group's fold survives the per-frame rebuild exactly
/// as a call's own fold does.
fn verb_group_key(calls: &[ToolCall], start: usize) -> String {
    format!(
        "{VERB_GROUP_KEY_PREFIX}{}",
        tool_fold_key(&calls[start], start)
    )
}

/// Whether a run is open. The group has two states — folded into its header, or
/// opened to its member rows — so anything but `Expanded` is folded.
fn verb_group_open(fold: &Rc<RefCell<HashMap<String, ToolDisplayMode>>>, key: &str) -> bool {
    fold.borrow().get(key).copied() == Some(ToolDisplayMode::Expanded)
}

/// The callback a double click on a block runs: the fold goes back to
/// `Collapsed`, never on to the next state. The two presses of the gesture run
/// the block's own click first, so what this closes is the section the presses
/// left open.
fn collapse_on_double_click(
    fold: &Rc<RefCell<HashMap<String, ToolDisplayMode>>>,
    key: String,
) -> impl FnMut() + 'static {
    let fold = fold.clone();
    move || {
        fold.borrow_mut()
            .insert(key.clone(), ToolDisplayMode::Collapsed);
    }
}

/// One foldable row of a tool sequence, in display order: a whole verb run
/// under its aggregated header, or a call that stands on its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ToolFoldTarget {
    Group {
        key: String,
        start: usize,
        end: usize,
    },
    Call {
        key: String,
        index: usize,
    },
}

/// The foldable rows [`build_tool_call_rows`] draws, in the order it draws
/// them. The transcript's arrow keys use this to find the last row they can
/// open or close without duplicating the run walk.
pub(crate) fn tool_fold_targets(
    tool_calls: &[ToolCall],
    fold: &HashMap<String, ToolDisplayMode>,
    work_run: bool,
) -> Vec<ToolFoldTarget> {
    if work_run && !tool_calls.is_empty() {
        let plan = ChatPlan::from_tool_calls(tool_calls);
        let key = work_run_key(tool_calls, plan.as_ref());
        let open = fold.get(&key).copied() == Some(ToolDisplayMode::Expanded);
        let mut targets = vec![ToolFoldTarget::Group {
            key,
            start: 0,
            end: tool_calls.len(),
        }];
        if open {
            // The opened run draws its phase rows. Each phase is its own
            // disclosure, and only an open phase exposes its calls to the
            // arrow keys.
            for phase in phase_spans(tool_calls) {
                let key = phase_key(tool_calls, phase.start);
                let phase_is_open = fold.get(&key).copied() == Some(ToolDisplayMode::Expanded);
                targets.push(ToolFoldTarget::Group {
                    key,
                    start: phase.start,
                    end: phase.end,
                });
                if phase_is_open {
                    for index in phase.start..phase.end {
                        let call = &tool_calls[index];
                        targets.push(ToolFoldTarget::Call {
                            key: tool_fold_key(call, index),
                            index,
                        });
                    }
                }
            }
        }
        return targets;
    }
    let mode_of = |index: usize| {
        let key = tool_fold_key(&tool_calls[index], index);
        fold.get(&key)
            .copied()
            .unwrap_or_else(|| tool_calls[index].default_display_mode())
    };
    let mut targets = Vec::new();
    let mut index = 0usize;
    while index < tool_calls.len() {
        if !matches!(
            run_step(&tool_calls[index], mode_of(index)),
            RunStep::Member(_)
        ) {
            let key = tool_fold_key(&tool_calls[index], index);
            targets.push(ToolFoldTarget::Call { key, index });
            index += 1;
            continue;
        }
        let start = index;
        let mut end = start + 1;
        let mut stop = start + 1;
        while stop < tool_calls.len() {
            match run_step(&tool_calls[stop], mode_of(stop)) {
                RunStep::Member(_) => end = stop + 1,
                RunStep::Transparent(_) => {}
                RunStep::Break => break,
            }
            stop += 1;
        }
        let group_key = verb_group_key(tool_calls, start);
        let open = fold.get(&group_key).copied() == Some(ToolDisplayMode::Expanded);
        targets.push(ToolFoldTarget::Group {
            key: group_key,
            start,
            end,
        });
        // An open run draws its member rows, so they are foldable rows of the
        // transcript too. They follow the header in display order: Right opens
        // the newest member after the run, and Left closes the members before
        // it closes the run back to its header.
        if open {
            for member in start..end {
                targets.push(ToolFoldTarget::Call {
                    key: tool_fold_key(&tool_calls[member], member),
                    index: member,
                });
            }
        }
        index = end.max(start + 1);
    }
    targets
}

/// The chain's header: its aggregated label behind a dotted diamond, and no
/// band behind it. A closed chain reads quiet; the pointer or an open chain
/// turns it white and swaps the diamond for the arrow. A tool run has no
/// failed suffix or error colour. A click opens or folds the whole chain. The
/// run is delimited by its aggregated header, not by punctuation inside its
/// words.
fn verb_group_header(
    label: &str,
    running: bool,
    shimmers: bool,
    spinner_phase: f32,
    animations: bool,
    key: &str,
    fold: &Rc<RefCell<HashMap<String, ToolDisplayMode>>>,
    hover: &Rc<RefCell<Option<String>>>,
    app: &crate::elements::AppContext,
) -> Box<dyn Element> {
    let open = verb_group_open(fold, key);
    let hovered = hover.borrow().as_deref() == Some(key);
    // Selected reads primary; at rest the row stays in the quiet ink. The
    // pointer adds no band of its own, only the brighter ink.
    let base = if open || hovered {
        chat_typography::chat_ink(app)
    } else {
        app.theme.color(ColorToken::Muted)
    };
    // DSH's disclosure row: plain words at 13 / 24 in the quiet ink (hover /
    // open reads primary). The group carries no glyph, only the chevron the
    // expanded body reveals through its rows.
    let spans = vec![row_span(label.to_string(), base, app)];
    let words = shimmer_if(
        InlineText::new(spans)
            .with_font_size(TOOL_ROW_FONT_SIZE)
            .with_line_height(TOOL_ROW_LINE_HEIGHT)
            .with_fit_content(true)
            .finish(),
        shimmers,
        spinner_phase,
        animations,
    );
    // DSH's disclosure: the aggregated run is the one tool row with a small
    // trailing chevron (right closed, down open). A member call is plain text.
    let chevron = crate::elements::Container::new(disclosure_chevron(open, running, !running, app))
        .with_padding(crate::elements::EdgeInsets::uniform(0.0))
        .finish();
    let row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(6.0)
        // Not `Expanded`: the clip must report the text's own width so the
        // chevron can sit immediately after it, while the row itself still
        // fills the available width through `MainAxisSize::Max`.
        .with_child(ActionClip::new(words).finish())
        .with_child(chevron)
        .finish();
    let row = ConstrainedBox::new(row)
        .with_height(TOOL_ACTION_HEIGHT)
        .finish();

    let toggle = fold.clone();
    let key = key.to_string();
    let close_key = key.clone();
    HoverRow::new(row)
        .with_corner_radius(6.0)
        .with_hover_token(ColorToken::SurfaceRaised)
        .with_hover_inset(tool_row_hover_inset())
        .with_hover_key(hover.clone(), key.clone())
        .with_on_click(move || {
            let mut folds = toggle.borrow_mut();
            let open = folds.get(&key).copied() == Some(ToolDisplayMode::Expanded);
            folds.insert(
                key.clone(),
                if open {
                    ToolDisplayMode::Collapsed
                } else {
                    ToolDisplayMode::Expanded
                },
            );
        })
        // A double click folds the chain back to its header however the two presses
        // before it left the fold: the run closes, it does not walk on.
        .with_on_double_click(collapse_on_double_click(fold, close_key))
        .finish()
}

/// One call drawn on its own: its header and the body its own fold calls for.
/// `chain_open` is true for a member of a chain the user opened, which draws
/// its label white whatever the member's own fold is.
#[allow(clippy::too_many_arguments)]
fn single_call_column(
    call: &ToolCall,
    index: usize,
    chain_open: bool,
    shimmers: bool,
    fold: &Rc<RefCell<HashMap<String, ToolDisplayMode>>>,
    hover: &Rc<RefCell<Option<String>>>,
    sub_agents: &HashMap<String, SubAgentRow>,
    sub_agent_model: &str,
    spinner_phase: f32,
    animations: bool,
    on_action: &Option<Rc<RefCell<dyn FnMut(ChatAction) + 'static>>>,
    app: &crate::elements::AppContext,
) -> (Box<dyn Element>, bool) {
    let key = tool_fold_key(call, index);
    let fallback = call.default_display_mode();
    // The record S4 holds for the child a call spawned, found by the call's
    // own id (`parent_call_id` is the spawn call's id). It exists only for a
    // sub-agent-shaped call, so one lookup serves the row.
    let record = sub_agents.get(&call.id);
    // A child's card is not a fold: grok-build's sub-agent block is always
    // collapsed, and the card's own controls are what enter and stop the
    // child. A stale fold entry is ignored rather than opening a body the card
    // no longer has.
    //
    // A file tool row is not a fold either: it opens the file in the side
    // panel, never an inline body. Ignoring a stale expanded entry keeps an
    // older persisted fold from resurrecting the detail card here.
    let file_action = file_action_kind(call);
    let mode = if record.is_some() || file_action.is_some() {
        ToolDisplayMode::Collapsed
    } else {
        fold.borrow().get(&key).copied().unwrap_or(fallback)
    };
    let header = tool_call_header(
        call,
        &key,
        fallback,
        mode,
        chain_open,
        fold,
        hover,
        record,
        sub_agent_model,
        spinner_phase,
        animations,
        shimmers,
        on_action,
        app,
    );
    // Stretch, so the header and the body are measured at the transcript's
    // width: a long command or path wraps inside the pane instead of running
    // past its right edge.
    let mut call_column = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        // DSH's expanded body sits 4 px under the row that names it.
        .with_spacing(4.0)
        .with_child(header);

    if record.is_none() && file_action.is_none() && mode != ToolDisplayMode::Collapsed {
        // The expanded detail is a separate area under the ACTION: request,
        // content, stderr and status, each in its own block and scroll. It
        // never widens or grows the action row above it.
        if let Some(body) = super::tool_body::tool_detail_card(&key, call, mode, on_action, app) {
            call_column = call_column.with_child(body);
        }
    }
    let call_column = call_column.finish();
    // Only a call drawn inside an opened cluster sits under the cluster's row;
    // a standalone call and its body share the prose column.
    let call_column = if chain_open {
        Padding::new(
            call_column,
            EdgeInsets::new(chat_typography::BODY_INDENT, 0.0, 0.0, 0.0),
        )
        .finish()
    } else {
        call_column
    };
    (call_column, mode == ToolDisplayMode::Collapsed)
}

/// One message's whole tool run, drawn as the modern harness' three levels.
///
/// L1 is the one `Working for …` / `Worked for …` row that owns the whole run.
/// It is collapsed by default, whether the turn is live or settled: the reader
/// opens it to see the work. L2 draws one disclosure per contiguous phase of
/// work (`Explored …`, `Ran commands`, `Edited files`), so a long sequence is
/// read before its individual calls are. L3 draws the calls of a phase, each
/// with its own body fold. Opening or closing any level touches only that level;
/// the L1 words are recomputed from the newest live call, so the header follows
/// the current action while the turn runs.
///
/// Knowledge Work keeps the same parent but draws the stored natural-language
/// summary instead of the phases and calls. Both modes read the same record —
/// switching layouts only changes this drawing.
#[allow(clippy::too_many_arguments)]
fn build_work_run_rows(
    tool_calls: &[ToolCall],
    plan: Option<&ChatPlan>,
    fold: &Rc<RefCell<HashMap<String, ToolDisplayMode>>>,
    hover: &Rc<RefCell<Option<String>>>,
    sub_agents: &HashMap<String, SubAgentRow>,
    sub_agent_model: &str,
    spinner_phase: f32,
    knowledge_work: bool,
    animations: bool,
    work_summary: Option<&str>,
    work_started_at: Option<&str>,
    work_finished_at: Option<&str>,
    turn_running: bool,
    live_label: Option<&str>,
    live_elapsed: Option<Duration>,
    on_action: &Option<Rc<RefCell<dyn FnMut(ChatAction) + 'static>>>,
    app: &crate::elements::AppContext,
) -> Box<dyn Element> {
    // A live turn is running even between individual calls, because the model
    // may be writing the next one. The work row's default stays folded in both
    // states: compression is the reader's choice, not a completion effect.
    let running = turn_running || tool_calls.iter().any(member_running);
    let key = work_run_key(tool_calls, plan);
    let open = !knowledge_work && work_run_open(fold, &key);
    let label = if knowledge_work {
        work_summary
            .map(str::to_string)
            .unwrap_or_else(|| work_parent_label(work_started_at, work_finished_at, running))
    } else if tool_calls.is_empty() {
        // A plan-only turn has no action to name; the parent row states the
        // run itself (`Working for 9m` / `Worked for 9m`) beside the plan's
        // progress.
        work_parent_label(work_started_at, work_finished_at, running)
    } else {
        work_run_label(
            work_started_at,
            work_finished_at,
            running,
            tool_calls,
            live_label,
            live_elapsed,
        )
    };
    let header = work_run_header(
        &label,
        running,
        running,
        open,
        knowledge_work,
        plan,
        &key,
        fold,
        hover,
        spinner_phase,
        animations,
        app,
    );
    if knowledge_work {
        return header;
    }
    let mut column = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(2.0)
        .with_child(header);
    if open {
        // The plan is the first thing the run unfolds: its header is the run's
        // header, and the rows have no title or description of their own. The
        // card is a sibling of that header, not a nested tool body, so it keeps
        // the header's left edge instead of taking the body indent.
        if let Some(plan) = plan {
            column = column.with_child(
                Padding::new(
                    build_plan_rows(plan, app),
                    EdgeInsets::new(0.0, 2.0, 0.0, 2.0),
                )
                .finish(),
            );
        }
        let phases = phase_spans(tool_calls);
        let last_phase = phases.len().saturating_sub(1);
        for (phase_index, phase) in phases.iter().enumerate() {
            let calls = phase.calls(tool_calls);
            let phase_key = phase_key(tool_calls, phase.start);
            let phase_is_open = phase_open(fold, &phase_key);
            let phase_is_running = phase_running(calls);
            let phase_label = phase_label(calls, phase_is_running);
            // Shimmer belongs to the first element (the run header above) and
            // to the last element only while it is still in progress. A closed
            // final phase is represented by its own header; an open one by its
            // final call row.
            let phase_shimmers = phase_index == last_phase && !phase_is_open && phase_is_running;
            column = column.with_child(phase_group_header(
                &phase_label,
                phase_is_running,
                phase_shimmers,
                phase_is_open,
                &phase_key,
                fold,
                hover,
                spinner_phase,
                animations,
                app,
            ));
            if !phase_is_open {
                continue;
            }
            for index in phase.start..phase.end {
                let call = &tool_calls[index];
                let call_shimmers =
                    phase_index == last_phase && index + 1 == phase.end && member_running(call);
                let (element, _) = single_call_column(
                    call,
                    index,
                    false,
                    call_shimmers,
                    fold,
                    hover,
                    sub_agents,
                    sub_agent_model,
                    spinner_phase,
                    animations,
                    on_action,
                    app,
                );
                // L3 sits one more step in than its phase row. The wrapper is
                // outside the call column so an opened body keeps the same
                // indent as the row that names it.
                column = column.with_child(
                    Padding::new(
                        element,
                        EdgeInsets::new(chat_typography::BODY_INDENT * 2.0, 0.0, 0.0, 0.0),
                    )
                    .finish(),
                );
            }
        }
    } else {
        // A spawned child's Started row is never hidden by the work run's
        // default fold: starting a subagent is a transcript event the reader
        // must see without opening the run. Every other member keeps the
        // run's folded compression.
        for (index, call) in tool_calls.iter().enumerate() {
            if sub_agents.contains_key(&call.id) {
                let (element, _) = single_call_column(
                    call,
                    index,
                    false,
                    false,
                    fold,
                    hover,
                    sub_agents,
                    sub_agent_model,
                    spinner_phase,
                    animations,
                    on_action,
                    app,
                );
                column = column.with_child(element);
            }
        }
    }
    column.finish()
}

/// The L2 phase row: one disclosure per grouped phase, with its own fold state
/// independent of the L1 run and of every call's body.
#[allow(clippy::too_many_arguments)]
fn phase_group_header(
    label: &str,
    running: bool,
    shimmers: bool,
    open: bool,
    key: &str,
    fold: &Rc<RefCell<HashMap<String, ToolDisplayMode>>>,
    hover: &Rc<RefCell<Option<String>>>,
    spinner_phase: f32,
    animations: bool,
    app: &crate::elements::AppContext,
) -> Box<dyn Element> {
    let ink = if open {
        chat_typography::chat_ink(app)
    } else {
        app.theme.color(ColorToken::Muted)
    };
    let words = shimmer_if(
        InlineText::new(vec![row_span(label.to_string(), ink, app)])
            .with_font_size(TOOL_ROW_FONT_SIZE)
            .with_line_height(TOOL_ROW_LINE_HEIGHT)
            .with_fit_content(true)
            .finish(),
        shimmers,
        spinner_phase,
        animations,
    );
    let chevron = crate::elements::Container::new(disclosure_chevron(open, running, !running, app))
        .with_padding(crate::elements::EdgeInsets::uniform(0.0))
        .finish();
    let row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(6.0)
        // Not `Expanded`: the clip must report the text's own width so the
        // chevron can sit immediately after it, while the row itself still
        // fills the available width through `MainAxisSize::Max`.
        .with_child(ActionClip::new(words).finish())
        .with_child(chevron)
        .finish();
    let row = ConstrainedBox::new(row)
        .with_height(TOOL_ACTION_HEIGHT)
        .finish();
    let toggle = fold.clone();
    let toggle_key = key.to_string();
    let close_key = key.to_string();
    let header = HoverRow::new(row)
        .with_corner_radius(6.0)
        .with_hover_token(ColorToken::SurfaceRaised)
        .with_hover_inset(tool_row_hover_inset())
        .with_hover_key(hover.clone(), key.to_string())
        .with_on_click(move || {
            let mut folds = toggle.borrow_mut();
            let open = folds.get(&toggle_key).copied() == Some(ToolDisplayMode::Expanded);
            folds.insert(
                toggle_key.clone(),
                if open {
                    ToolDisplayMode::Collapsed
                } else {
                    ToolDisplayMode::Expanded
                },
            );
        })
        .with_on_double_click(collapse_on_double_click(fold, close_key))
        .finish();
    Padding::new(
        header,
        EdgeInsets::new(chat_typography::BODY_INDENT, 0.0, 0.0, 0.0),
    )
    .finish()
}

/// The parent row's own words. The disclosure chevron exists only when there
/// are children to open; the Knowledge Work summary is a plain statement.
#[allow(clippy::too_many_arguments)]
fn work_run_header(
    label: &str,
    running: bool,
    shimmers: bool,
    open: bool,
    knowledge_work: bool,
    plan: Option<&ChatPlan>,
    key: &str,
    fold: &Rc<RefCell<HashMap<String, ToolDisplayMode>>>,
    hover: &Rc<RefCell<Option<String>>>,
    spinner_phase: f32,
    animations: bool,
    app: &crate::elements::AppContext,
) -> Box<dyn Element> {
    let ink = if knowledge_work {
        chat_typography::chat_ink_quiet(app)
    } else {
        app.theme.color(ColorToken::Muted)
    };
    let words = shimmer_if(
        InlineText::new(vec![row_span(label.to_string(), ink, app)])
            .with_font_size(TOOL_ROW_FONT_SIZE)
            .with_line_height(TOOL_ROW_LINE_HEIGHT)
            .with_fit_content(true)
            .finish(),
        shimmers,
        spinner_phase,
        animations,
    );
    let mut row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(6.0)
        // Not `Expanded`: the clip must report the text's own width so the
        // chevron can sit immediately after it, while the row itself still
        // fills the available width through `MainAxisSize::Max`.
        .with_child(ActionClip::new(words).finish());
    if !knowledge_work {
        row = row.with_child(
            crate::elements::Container::new(disclosure_chevron(open, running, !running, app))
                .with_padding(crate::elements::EdgeInsets::uniform(0.0))
                .finish(),
        );
        if let Some(plan) = plan {
            // The progress is part of the chain header, so it stays readable
            // when the run is collapsed: `Worked for 9m › ◐ 3/4 steps`.
            row = row
                .with_child(build_plan_status_mark(plan, app))
                .with_child(
                    Text::new(plan_progress_label(plan))
                        .with_font_family(chat_typography::chat_font(app))
                        .with_font_size(TOOL_ROW_FONT_SIZE)
                        .with_line_height(TOOL_ROW_LINE_HEIGHT)
                        .with_weight(FontWeight::Medium)
                        .with_theme_color(ColorToken::Text, app)
                        .finish(),
                );
        }
    }
    let row = row.finish();
    let row = ConstrainedBox::new(row)
        .with_height(TOOL_ACTION_HEIGHT)
        .finish();
    if knowledge_work {
        return row;
    }
    let toggle = fold.clone();
    let toggle_key = key.to_string();
    HoverRow::new(row)
        .with_corner_radius(6.0)
        .with_hover_token(ColorToken::SurfaceRaised)
        .with_hover_inset(tool_row_hover_inset())
        .with_hover_key(hover.clone(), key.to_string())
        .with_on_click(move || {
            let mut folds = toggle.borrow_mut();
            let open = folds.get(&toggle_key).copied() == Some(ToolDisplayMode::Expanded);
            folds.insert(
                toggle_key.clone(),
                if open {
                    ToolDisplayMode::Collapsed
                } else {
                    ToolDisplayMode::Expanded
                },
            );
        })
        .finish()
}

/// The first, still-empty row of a live tool chain: one compact header with
/// the current phase (or the executing tool) and the turn's elapsed time.
///
/// It is the same row the run keeps once its first call lands, so starting the
/// chain does not jump the transcript: the words change in place from
/// `Thinking` to `Reading files` to `Running tests`, the clock stays in the
/// same line, and the row stays where the tools will appear instead of being
/// pinned to the chat's bottom.
pub(super) fn build_live_chain_row(
    label: &str,
    elapsed: Option<Duration>,
    spinner_phase: f32,
    animations: bool,
    app: &crate::elements::AppContext,
) -> Box<dyn Element> {
    let label = match live_duration_label(elapsed) {
        Some(duration) => format!("{label} {duration}"),
        None => label.to_string(),
    };
    let ink = app.theme.color(ColorToken::Muted);
    let words = shimmer_if(
        InlineText::new(vec![row_span(label, ink, app)])
            .with_font_size(TOOL_ROW_FONT_SIZE)
            .with_line_height(TOOL_ROW_LINE_HEIGHT)
            .with_fit_content(true)
            .finish(),
        true,
        spinner_phase,
        animations,
    );
    let row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(6.0)
        .with_child(ActionClip::new(words).finish())
        .finish();
    ConstrainedBox::new(row)
        .with_height(TOOL_ACTION_HEIGHT)
        .finish()
}

/// Tool invocations drawn as inline rows in the pager idiom: a status mark and
/// the tool on the first row, then the body its own definition calls for.
/// Nothing is wrapped in a border, a box or a card, and a call never carries a
/// terminal block — an agent's call is part of its reply, so its output is
/// drawn continuously under its own row. A block, with its header, copy button
/// and filter, belongs to a command the user ran, which the pane draws.
///
/// Each call carries the three-state fold (`Collapsed -> Truncated -> Expanded`)
/// its shape starts in; the state lives in the app-owned `fold` map so it
/// survives the per-frame rebuild, and clicking the header advances it.
///
/// Consecutive folded calls stack into one chain, exactly as grok-build folds
/// them: `◈ Ran 3 commands, Read 2 files, Edited 1 file +12/-3`. The chain opens
/// with its aggregated header, and no rail is drawn beside its rows. A spawn and
/// a question end the chain and keep their own rows. Opening the chain shows its
/// members, and a member the user opened stays visible without splitting it.
pub(super) fn build_tool_call_rows(
    tool_calls: &[ToolCall],
    plan: Option<&ChatPlan>,
    fold: &Rc<RefCell<HashMap<String, ToolDisplayMode>>>,
    hover: &Rc<RefCell<Option<String>>>,
    sub_agents: &HashMap<String, SubAgentRow>,
    sub_agent_model: &str,
    spinner_phase: f32,
    knowledge_work: bool,
    animations: bool,
    work_summary: Option<&str>,
    work_started_at: Option<&str>,
    work_finished_at: Option<&str>,
    turn_running: bool,
    live_label: Option<&str>,
    live_elapsed: Option<Duration>,
    on_action: &Option<Rc<RefCell<dyn FnMut(ChatAction) + 'static>>>,
    app: &crate::elements::AppContext,
) -> Box<dyn Element> {
    // A plan call is the plan card's source, not a tool row: drawing it here
    // would show the same work twice. The plan is the run's first content,
    // under the same header that states its progress.
    let visible: Vec<ToolCall> = tool_calls
        .iter()
        .filter(|call| !ChatPlan::is_plan_tool(&call.name))
        .cloned()
        .collect();
    let tool_calls: &[ToolCall] = &visible;
    // A live turn always uses the three-level run, even before the first
    // persisted row stamps a span: the compact header is the live surface, and
    // "Working…" is honest when the app has not observed the start yet. A plan
    // always opens the run, even when its only call was the plan update.
    if plan.is_some()
        || (!tool_calls.is_empty()
            && (work_started_at.is_some() || work_summary.is_some() || turn_running))
    {
        return build_work_run_rows(
            tool_calls,
            plan,
            fold,
            hover,
            sub_agents,
            sub_agent_model,
            spinner_phase,
            knowledge_work,
            animations,
            work_summary,
            work_started_at,
            work_finished_at,
            turn_running,
            live_label,
            live_elapsed,
            on_action,
            app,
        );
    }
    let spacing = app.theme.spacing_px(SpacingToken::Sm);
    let mut column = Flex::column().with_cross_axis_alignment(CrossAxisAlignment::Stretch);
    // The gap between two rows is a child rather than the column's own spacing,
    // because it is not the same for every pair: two consecutive collapsed rows
    // touch, and every other pair keeps the block's gap.
    let mut previous_was_collapsed: Option<bool> = None;
    let mut push = |mut column: Flex, element: Box<dyn Element>, collapsed: bool| {
        if let Some(previous) = previous_was_collapsed {
            if !previous || !collapsed {
                column = column.with_child(Empty::new().with_size(vec2f(0.0, spacing)).finish());
            }
        }
        previous_was_collapsed = Some(collapsed);
        column.with_child(element)
    };

    let mut index = 0usize;
    let mut rendered_any = false;
    while index < tool_calls.len() {
        let key = tool_fold_key(&tool_calls[index], index);
        let mode = fold
            .borrow()
            .get(&key)
            .copied()
            .unwrap_or_else(|| tool_calls[index].default_display_mode());
        // A transparent call — one the user opened — cannot anchor a run; it
        // keeps its own rows, and the next folded call starts a fresh run.
        if !matches!(run_step(&tool_calls[index], mode), RunStep::Member(_)) {
            let is_first = !rendered_any;
            let is_last = index + 1 == tool_calls.len();
            let call_shimmers = member_running(&tool_calls[index]) && (is_first || is_last);
            let (element, collapsed) = single_call_column(
                &tool_calls[index],
                index,
                false,
                call_shimmers,
                fold,
                hover,
                sub_agents,
                sub_agent_model,
                spinner_phase,
                animations,
                on_action,
                app,
            );
            // A double click anywhere in the block closes it again. The block
            // draws no frame: an open body is its own selected read, a
            // collapsed one changes only under the pointer.
            let element = ToolBlockGesture::new(element)
                .with_on_double_click(collapse_on_double_click(fold, key))
                .finish();
            column = push(column, element, collapsed);
            rendered_any = true;
            index += 1;
            continue;
        }

        // Walk forward to the last folded member, exactly as `scan_run_forward`:
        // a transparent member inside the span is claimed but does not extend
        // it, so a trailing opened call stays outside the run.
        let start = index;
        let mut end = start + 1;
        let mut stop = start + 1;
        while stop < tool_calls.len() {
            let key = tool_fold_key(&tool_calls[stop], stop);
            let mode = fold
                .borrow()
                .get(&key)
                .copied()
                .unwrap_or_else(|| tool_calls[stop].default_display_mode());
            match run_step(&tool_calls[stop], mode) {
                RunStep::Member(_) => {
                    end = stop + 1;
                }
                RunStep::Transparent(_) => {}
                RunStep::Break => break,
            }
            stop += 1;
        }

        let group_key = verb_group_key(tool_calls, start);
        let open = verb_group_open(fold, &group_key);
        let (label, running) = verb_group_label(&tool_calls[start..end], start, fold);
        // The run's gesture is attached per segment rather than around the whole
        // run: a member the user opened is a block of its own, so a double click
        // inside it closes the member rather than the run. `segment` gathers the
        // piece being drawn — the header and the folded members beside it — and
        // is flushed into `blocks` whenever an opened member interrupts it.
        let is_first = !rendered_any;
        let is_last_group = end >= tool_calls.len() && !open;
        let header_shimmers = running && (is_first || is_last_group);
        let mut blocks: Vec<Box<dyn Element>> = Vec::new();
        let mut segment = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(2.0)
            .with_child(verb_group_header(
                &label,
                running,
                header_shimmers,
                spinner_phase,
                animations,
                &group_key,
                fold,
                hover,
                app,
            ));
        // The header is what the first segment always holds, so it is never
        // empty; a segment started after an opened member is, until a folded
        // member lands in it.
        let mut segment_empty = false;
        // Folded, a run shows only its header — except for a member the user
        // already opened, which grok-build keeps on screen and transparent.
        // Opened, every member is drawn, its own fold deciding its body.
        for member in start..end {
            let member_key = tool_fold_key(&tool_calls[member], member);
            let member_mode = fold
                .borrow()
                .get(&member_key)
                .copied()
                .unwrap_or_else(|| tool_calls[member].default_display_mode());
            if !open && member_mode == ToolDisplayMode::Collapsed {
                continue;
            }
            let member_shimmers = open
                && end >= tool_calls.len()
                && member + 1 == end
                && member_running(&tool_calls[member]);
            let (element, collapsed) = single_call_column(
                &tool_calls[member],
                member,
                open,
                member_shimmers,
                fold,
                hover,
                sub_agents,
                sub_agent_model,
                spinner_phase,
                animations,
                on_action,
                app,
            );
            if collapsed {
                segment = segment.with_child(element);
                segment_empty = false;
                continue;
            }
            // An opened member is its own block: the run's gesture covers only
            // the header and the folded members beside it, the member's own
            // gesture covers its header and its body, and the next piece of the
            // run starts a segment of its own.
            if !segment_empty {
                blocks.push(
                    ToolBlockGesture::new(segment.finish())
                        .with_on_double_click(collapse_on_double_click(fold, group_key.clone()))
                        .finish(),
                );
            }
            segment = Flex::column()
                .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
                .with_spacing(2.0);
            segment_empty = true;
            blocks.push(
                ToolBlockGesture::new(element)
                    .with_on_double_click(collapse_on_double_click(fold, member_key))
                    .finish(),
            );
        }
        if !segment_empty {
            blocks.push(
                ToolBlockGesture::new(segment.finish())
                    .with_on_double_click(collapse_on_double_click(fold, group_key.clone()))
                    .finish(),
            );
        }
        // The run carries one gesture over its rows and draws no frame: the
        // label carries no punctuation of its own.
        let mut group = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(2.0);
        for block in blocks {
            group = group.with_child(block);
        }
        column = push(column, group.finish(), !open);
        rendered_any = true;
        index = end.max(start + 1);
    }
    column.finish()
}

/// The title a spawned child's row names after `Started`: the description its
/// parent gave it, or its type when the description is empty.
fn sub_agent_title(record: &SubAgentRow) -> String {
    let description = one_line(&record.description);
    if description.trim().is_empty() {
        one_line(&record.subagent_type)
    } else {
        description
    }
}

/// The spinner glyph a running child's row draws for `phase`. The frames are
/// the ones the pane's dock and the turn footer use, so every live mark in the
/// app turns together.
fn spinner_frame(phase: f32) -> &'static str {
    let count = SPINNER_FRAMES.len();
    let index = (phase.rem_euclid(1.0) * count as f32) as usize;
    SPINNER_FRAMES[index.min(count - 1)]
}

/// The status mark an ended child's started row settles into: a check for a
/// completed child, and a quiet block for a failure or cancellation. There is
/// no failed mark on a tool row.
fn sub_agent_result_mark(record: &SubAgentRow) -> (&'static str, ColorToken) {
    match record.status {
        super::super::chat_content::SubAgentRowStatus::Completed => ("✓", ColorToken::Success),
        super::super::chat_content::SubAgentRowStatus::Failed
        | super::super::chat_content::SubAgentRowStatus::Cancelled => ("■", ColorToken::Muted),
        super::super::chat_content::SubAgentRowStatus::Running => ("◐", ColorToken::Warning),
    }
}

/// A one-line, right-clipped mono line at a fixed height. The expanded command
/// header uses it so a long command never wraps or spills into its output.
pub(super) fn clipped_line(child: Box<dyn Element>, height: f32) -> Box<dyn Element> {
    ActionClip::fill(child, height).finish()
}

/// The file family a call belongs to, when it is one of the rows that name a
/// file. A skill read and a directory listing stay out: the first is named by
/// its skill and the second is not a file the side panel opens.
fn file_action_kind(call: &ToolCall) -> Option<ToolKind> {
    let arguments: serde_json::Value =
        serde_json::from_str(&call.arguments).unwrap_or(serde_json::Value::Null);
    match tool_row(&call.name, &arguments, call.result.as_deref()).kind {
        kind @ (ToolKind::Read | ToolKind::Create | ToolKind::Edit | ToolKind::Delete) => {
            Some(kind)
        }
        _ => None,
    }
}

/// The file's own coloured type icon, drawn immediately before its basename.
/// It is the only glyph a file ACTION carries; no tool-type glyph leads a row.
fn file_action_icon(name: &'static str) -> Box<dyn Element> {
    // The icon and the two text runs are children of the same cross-centred
    // row, so the icon takes the text's whole 24 pt line box and puts its
    // visible ink on the line's optical centre. Centring a 14 pt square in the
    // line box instead leaves the glyph two points low (the label's cap-height
    // centre is above the box's centre), and the miss grows with row height.
    FileTypeIcon::new(name)
        .with_size(TOOL_ROW_FONT_SIZE)
        .with_line_box(
            TOOL_ROW_FONT_SIZE * TOOL_ROW_LINE_HEIGHT,
            chat_typography::text_optical_centre(TOOL_ROW_FONT_SIZE),
        )
        .finish()
}

/// The absolute lines an inspect call read, when its result is addressable:
/// `#12–48` in the chip, or `#12` for a single-line read. A call whose result
/// carries no usable line information draws no chip rather than an invented
/// range.
fn inspect_line_range(call: &ToolCall) -> Option<(usize, usize)> {
    if file_action_kind(call) != Some(ToolKind::Read) {
        return None;
    }
    let arguments: serde_json::Value = serde_json::from_str(&call.arguments).ok()?;
    let excerpt = super::read_excerpt::read_excerpt(&arguments, call)?;
    let lines = excerpt.lines.len();
    (lines > 0).then(|| (excerpt.base_line, excerpt.base_line + lines - 1))
}

/// How far a compact chip's own 11 pt mono baseline sits below the 14 pt row
/// text's baseline when both boxes are centred in the 24 pt row. The mono line
/// box is shorter, so its baseline lands two points low; the chip reserves
/// twice that below itself, which lifts the cross-centred box by the same two
/// points and puts both runs on one baseline without changing the row height.
const CHIP_BASELINE_LIFT: f32 = 2.0;

/// A compact chip in the row's meta type: the fill is the selected step, so it
/// stays legible over the row's raised hover band in both themes.
fn compact_chip(spans: Vec<TextSpan>, app: &crate::elements::AppContext) -> Box<dyn Element> {
    let chip = Container::new(
        InlineText::new(spans)
            .with_font_size(chat_typography::CODE_SIZE)
            .with_line_height(chat_typography::CODE_SMALL_LH)
            .with_fit_content(true)
            .finish(),
    )
    .with_background(Fill::Solid(app.theme.color(ColorToken::Selected)))
    .with_corner_radius(6.0)
    .with_padding(EdgeInsets::new(5.0, 1.0, 5.0, 1.0))
    .finish();
    Padding::new(
        chip,
        EdgeInsets::new(0.0, 0.0, 0.0, CHIP_BASELINE_LIFT * 2.0),
    )
    .finish()
}

fn chip_span(text: String, color: ColorU) -> TextSpan {
    TextSpan::plain(text)
        .with_color(color)
        .with_family(FontFamily::Mono)
}

/// The hover-only `#first–last` chip an inspect row shows at its trailing edge.
fn line_range_chip(
    first: usize,
    last: usize,
    app: &crate::elements::AppContext,
) -> Box<dyn Element> {
    let label = if first == last {
        format!("#{first}")
    } else {
        format!("#{first}\u{2013}{last}")
    };
    compact_chip(
        vec![chip_span(label, app.theme.color(ColorToken::Muted))],
        app,
    )
}

/// The `+added −removed` chip a modified row carries next to its name. The
/// counts are the same lines the expanded diff and the run header total; the
/// chip only makes each file's own change visible in the compact row.
fn changed_chip(call: &ToolCall, app: &crate::elements::AppContext) -> Option<Box<dyn Element>> {
    let (added, removed) = call_diff_totals(call);
    if added == 0 && removed == 0 {
        return None;
    }
    Some(compact_chip(
        vec![
            chip_span(format!("+{added}"), app.theme.color(ColorToken::Success)),
            chip_span(" ".to_string(), app.theme.color(ColorToken::Muted)),
            chip_span(
                format!("\u{2212}{removed}"),
                app.theme.color(ColorToken::Error),
            ),
        ],
        app,
    ))
}

/// The call's fold toggle, shared by the row and its disclosure chevron.
fn toggle_call_fold(
    fold: &Rc<RefCell<HashMap<String, ToolDisplayMode>>>,
    key: &str,
    fallback: ToolDisplayMode,
) -> impl FnMut() + 'static {
    let fold = fold.clone();
    let key = key.to_string();
    move || {
        let mut folds = fold.borrow_mut();
        let current = folds.get(&key).copied().unwrap_or(fallback);
        folds.insert(key.clone(), current.next());
    }
}

/// The tooltip / accessible label the one allowed tool-row adornment carries:
/// a shield shown only when a sensitive command was auto-approved and ran
/// without asking the user.
pub(super) const SENSITIVE_AUTO_RUN_SHIELD_TOOLTIP: &str =
    "Auto-ran a sensitive command without asking";

/// The shield's size and vertical placement. It shares the action text's
/// 24 pt line box and sits on the text's optical centre, so the inline mark
/// reads on the same baseline rather than low in the row.
const SENSITIVE_SHIELD_SIZE: f32 = TOOL_ROW_FONT_SIZE * 0.86;

struct ToolRowShield {
    size: f32,
    line_height: f32,
    optical_centre: f32,
    color: ColorU,
    layout_size: Option<Vector2F>,
    origin: Option<Point>,
}

impl ToolRowShield {
    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for ToolRowShield {
    fn layout(
        &mut self,
        _constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &crate::elements::AppContext,
    ) -> Vector2F {
        let size = vec2f(self.size, self.line_height);
        self.layout_size = Some(size);
        size
    }

    fn paint(
        &mut self,
        origin: Vector2F,
        ctx: &mut PaintContext,
        _app: &crate::elements::AppContext,
    ) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.draw_icon(
                origin + vec2f(0.0, self.optical_centre - self.size / 2.0),
                "shield-alert",
                self.size,
                self.color,
            );
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.layout_size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

/// The one adornment a tool row may carry: a muted shield immediately after
/// the action text for a sensitive command that auto approval ran anyway.
fn sensitive_auto_run_shield(app: &crate::elements::AppContext) -> Box<dyn Element> {
    let icon = ToolRowShield {
        size: SENSITIVE_SHIELD_SIZE,
        line_height: TOOL_ACTION_HEIGHT,
        optical_centre: chat_typography::text_optical_centre(TOOL_ROW_FONT_SIZE),
        color: app.theme.color(ColorToken::Muted),
        layout_size: None,
        origin: None,
    }
    .finish();
    Tooltip::new(icon, SENSITIVE_AUTO_RUN_SHIELD_TOOLTIP)
        .with_position(TooltipPosition::Above)
        .finish()
}

/// The tool ACTION: one fixed-height row with the short verb and, for file
/// families, the file's own type icon and basename. A file row cannot expand
/// in chat, so it draws no chevron: an inspect row reveals its line-range chip
/// under the pointer, a modified row keeps its `+A −D` chip beside the name,
/// and a click opens the file in the side panel. Every other family keeps its
/// fold chevron after the visible text.
#[allow(clippy::too_many_arguments)]
fn tool_action_header(
    call: &ToolCall,
    action: &ToolAction,
    key: &str,
    fallback: ToolDisplayMode,
    mode: ToolDisplayMode,
    chain_open: bool,
    running: bool,
    shimmers: bool,
    fold: &Rc<RefCell<HashMap<String, ToolDisplayMode>>>,
    hover: &Rc<RefCell<Option<String>>>,
    spinner_phase: f32,
    animations: bool,
    on_action: &Option<Rc<RefCell<dyn FnMut(ChatAction) + 'static>>>,
    app: &crate::elements::AppContext,
) -> Box<dyn Element> {
    let hovered = hover.borrow().as_deref() == Some(key);
    let active = chain_open || hovered || mode != ToolDisplayMode::Collapsed;
    // A non-zero exit (or any call-level failure) draws as an ordinary row:
    // no red ink, no failed mark, no error sentence. The only allowed
    // adornment is the sensitive auto-run shield below.
    let ink = if active {
        chat_typography::chat_ink(app)
    } else {
        chat_typography::chat_ink_quiet(app)
    };
    let text_run = |text: String| {
        InlineText::new(vec![row_span(text, ink, app)])
            .with_font_size(TOOL_ROW_FONT_SIZE)
            .with_line_height(TOOL_ROW_LINE_HEIGHT)
            .with_fit_content(true)
            .finish()
    };
    let is_file_action = matches!(
        action.kind,
        ToolKind::Read | ToolKind::Create | ToolKind::Edit | ToolKind::Delete
    );
    // A file family draws its verb, its coloured type icon and the basename;
    // every other family is one plain text run with no glyph before it.
    let words: Box<dyn Element> = match action.file_icon {
        Some(icon) if !action.subject.is_empty() => Flex::row()
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(6.0)
            .with_child(text_run(action.verb.clone()))
            .with_child(file_action_icon(icon))
            .with_child(text_run(action.subject.clone()))
            .finish(),
        _ => text_run(action.line()),
    };
    let words = shimmer_if(words, shimmers, spinner_phase, animations);
    let mut row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(6.0);
    if is_file_action {
        // The line-range chip belongs at the row's trailing edge and exists
        // only under the pointer. It reserves its slot, so the name clips
        // against the same edge in both states and nothing moves on hover.
        if let Some((first, last)) = inspect_line_range(call) {
            row = row
                .with_child(
                    Expanded::new(ActionClip::fill(words, TOOL_ACTION_HEIGHT).finish())
                        .with_flex(1.0)
                        .finish(),
                )
                .with_child(
                    HoverReveal::new(
                        line_range_chip(first, last, app),
                        hover.clone(),
                        key.to_string(),
                    )
                    .finish(),
                );
        } else {
            row = row.with_child(ActionClip::new(words).finish());
        }
        if matches!(
            action.kind,
            ToolKind::Create | ToolKind::Edit | ToolKind::Delete
        ) {
            if let Some(chip) = changed_chip(call, app) {
                row = row.with_child(chip);
            }
        }
    } else {
        let chevron = Chip::flat(disclosure_chevron(
            mode != ToolDisplayMode::Collapsed,
            running,
            !running,
            app,
        ))
        .with_on_click(toggle_call_fold(fold, key, fallback))
        .finish();
        // Not `Expanded`: the clip must report the text's own width so the
        // shield (when present) and the chevron can sit immediately after the
        // action text, while the row itself still fills the available width
        // through `MainAxisSize::Max`.
        row = row.with_child(ActionClip::new(words).finish());
        if call.auto_approved_sensitive {
            row = row.with_child(sensitive_auto_run_shield(app));
        }
        row = row.with_child(chevron);
    }
    let row = row.finish();
    // The fixed 24 pt box is what keeps the row from growing for a long
    // action, hovering, or opening its detail underneath.
    let row = ConstrainedBox::new(row)
        .with_height(TOOL_ACTION_HEIGHT)
        .finish();
    if is_file_action {
        file_row_with_path(call, row, hover, key, on_action)
    } else {
        HoverRow::new(row)
            .with_corner_radius(6.0)
            .with_hover_token(ColorToken::SurfaceRaised)
            .with_hover_inset(tool_row_hover_inset())
            .with_hover_key(hover.clone(), key.to_string())
            .with_on_click(toggle_call_fold(fold, key, fallback))
            .finish()
    }
}

/// Wrap a file ACTION in its hover row: the whole row is a card and a click
/// opens the argument's path in the side panel. A file row has no fold, so it
/// never toggles the expanded body.
fn file_row_with_path(
    call: &ToolCall,
    row: Box<dyn Element>,
    hover: &Rc<RefCell<Option<String>>>,
    key: &str,
    on_action: &Option<Rc<RefCell<dyn FnMut(ChatAction) + 'static>>>,
) -> Box<dyn Element> {
    let mut hover_row = HoverRow::new(row)
        .with_corner_radius(6.0)
        .with_hover_token(ColorToken::SurfaceRaised)
        .with_hover_inset(tool_row_hover_inset())
        .with_hover_key(hover.clone(), key.to_string());
    if let Some((path, callback)) = call_file_path(call).zip(on_action.clone()) {
        hover_row = hover_row.with_on_click(move || {
            (callback.borrow_mut())(ChatAction::OpenFile(path.clone()));
        });
    }
    hover_row.finish()
}

/// The row a call draws: its ACTION contract in one fixed line (short verb; at
/// most one short subject for a non-file family), with the full detail — a
/// file's path and content included — left to the expanded body underneath. A
/// spawn still draws the child's own card.
pub(super) fn tool_call_header(
    call: &ToolCall,
    key: &str,
    fallback: ToolDisplayMode,
    mode: ToolDisplayMode,
    chain_open: bool,
    fold: &Rc<RefCell<HashMap<String, ToolDisplayMode>>>,
    hover: &Rc<RefCell<Option<String>>>,
    sub_agent: Option<&SubAgentRow>,
    sub_agent_model: &str,
    spinner_phase: f32,
    animations: bool,
    shimmers: bool,
    on_action: &Option<Rc<RefCell<dyn FnMut(ChatAction) + 'static>>>,
    app: &crate::elements::AppContext,
) -> Box<dyn Element> {
    let running = member_running(call);
    if let Some(record) = sub_agent {
        // The card reads the child's own record: its mark turns while the
        // child runs, and its controls are the two gestures the pane's dock
        // makes — enter the child, and stop it.
        return sub_agent_card(
            record,
            sub_agent_model,
            spinner_phase,
            animations,
            on_action,
            app,
        );
    }
    let action = tool_action(call, running);
    let mut header = tool_action_header(
        call,
        &action,
        key,
        fallback,
        mode,
        chain_open,
        running,
        shimmers,
        fold,
        hover,
        spinner_phase,
        animations,
        on_action,
        app,
    );
    // A file row has no fold body, so it has no double-click-to-collapse
    // gesture either; its single click opens the file.
    if file_action_kind(call).is_none() {
        header = ToolBlockGesture::new(header)
            .with_on_double_click(collapse_on_double_click(fold, key.to_string()))
            .finish();
    }
    header
}

/// A spawned child's card, in grok-build's shape: one small line whose leading
/// mark turns while the child runs and settles into its status colour once it
/// ends, with the control that enters the child and, while it runs, the one
/// that stops it. A click anywhere on the line enters the child, the way
/// grok-build's selected sub-agent block opens its takeover.
fn sub_agent_card(
    record: &SubAgentRow,
    _model: &str,
    spinner_phase: f32,
    _animations: bool,
    on_action: &Option<Rc<RefCell<dyn FnMut(ChatAction) + 'static>>>,
    app: &crate::elements::AppContext,
) -> Box<dyn Element> {
    let running = record.is_running();
    // The parent transcript's row: `Started <mark> <title>`. While the child
    // runs the mark is one frame of the shared spinner; once it ends the mark
    // settles into a check or a quiet block and the row states the terminal
    // phrase. A click anywhere on the line opens the child's tab.
    let quiet = chat_typography::chat_ink_quiet(app);
    let (mark, mark_token) = if running {
        (spinner_frame(spinner_phase), ColorToken::Warning)
    } else {
        sub_agent_result_mark(record)
    };
    let spans = vec![
        row_span("Started ".to_string(), quiet, app),
        row_span(mark.to_string(), app.theme.color(mark_token), app),
        row_span(format!(" {}", sub_agent_title(record)), quiet, app),
    ];
    // The mark alone carries the settled state; no ` · completed in 43s` word
    // follows the title.
    let line = InlineText::new(spans)
        .with_font_size(chat_typography::ROW_SIZE)
        .with_line_height(chat_typography::ROW_LH)
        .finish();
    let sm = app.theme.spacing_px(SpacingToken::Sm);
    let mut row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(sm)
        .with_child(Expanded::new(line).with_flex(1.0).finish());
    let child_id = record.child_id.clone();
    if !child_id.is_empty() {
        row = row.with_child(sub_agent_control(
            "arrow-up",
            ColorToken::Muted,
            ChatAction::OpenSubAgent(child_id.clone()),
            on_action,
            app,
        ));
        if running {
            row = row.with_child(sub_agent_control(
                "x-close",
                ColorToken::Muted,
                ChatAction::StopSubAgent(child_id.clone()),
                on_action,
                app,
            ));
        }
    }
    let row = row.finish();
    let Some(callback) = on_action.as_ref().filter(|_| !child_id.is_empty()) else {
        return row;
    };
    let callback = callback.clone();
    HoverRow::new(row)
        .with_quiet_hover()
        .with_on_click(move || {
            (callback.borrow_mut())(ChatAction::OpenSubAgent(child_id.clone()));
        })
        .finish()
}

/// One of a card's two icon controls: a bare hit target around the glyph,
/// firing the chat action with the child it belongs to.
fn sub_agent_control(
    icon: &'static str,
    token: ColorToken,
    action: ChatAction,
    on_action: &Option<Rc<RefCell<dyn FnMut(ChatAction) + 'static>>>,
    app: &crate::elements::AppContext,
) -> Box<dyn Element> {
    let mut chip = Chip::flat(
        Icon::new(icon)
            .with_size(SUB_AGENT_CONTROL_SIZE)
            .with_theme_color(token, app)
            .finish(),
    );
    if let Some(callback) = on_action {
        let callback = callback.clone();
        chip = chip.with_on_click(move || (callback.borrow_mut())(action.clone()));
    }
    chip.finish()
}

/// One body row of a tool call: mono, at the tool row's size.
pub(super) fn tool_body_row(
    text: impl Into<String>,
    color: ColorToken,
    app: &crate::elements::AppContext,
) -> Box<dyn Element> {
    // Inline flow, like the header: a long command or path breaks at the
    // transcript's width, and an over-wide token breaks inside it. DSH draws a
    // tool body with the code stack at 11 / 16.
    InlineText::new(vec![TextSpan::plain(text.into())
        .with_color(app.theme.color(color))
        .with_family(FontFamily::Mono)])
    .with_font_size(chat_typography::CODE_SIZE)
    .with_line_height(chat_typography::CODE_SMALL_LH)
    .finish()
}

/// A body row drawn from styled runs rather than one colour: a command's output
/// line, whose runs carry the colours the terminal resolved. It sits on the same
/// band the read excerpt's lines do, so every tool body reads as one surface
/// inside the reply.
pub(super) fn tool_body_span_row(
    spans: Vec<TextSpan>,
    _app: &crate::elements::AppContext,
) -> Box<dyn Element> {
    // The one card the caller wraps the body in owns the surface, so a run
    // carries no band of its own; only the runs' terminal colours differ.
    InlineText::new(spans)
        .with_font_size(chat_typography::CODE_SIZE)
        .with_line_height(chat_typography::CODE_SMALL_LH)
        .finish()
}

/// A string argument, when the call carries one.
pub(super) fn argument_str<'a>(arguments: &'a serde_json::Value, key: &str) -> Option<&'a str> {
    arguments.get(key).and_then(|value| value.as_str())
}
