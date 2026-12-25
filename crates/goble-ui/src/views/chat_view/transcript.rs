use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use crate::elements::chat_content::{
    changed_files_for_message, ChatAction, ChatFragmentKind, ChatMessage, ChatRole,
    RunningWorkSummary,
};
use crate::elements::chat_content::{tool_fold_key, ToolDisplayMode};
use crate::elements::chat_message_bubble::{
    live_activity_label, tool_fold_targets, ToolFoldTarget,
};
use crate::elements::chat_typography;
use crate::elements::credential_card::CredentialRequest;
use crate::elements::popover;
use crate::elements::terminal_block::{terminal_filter_bar, TerminalFilter};
use crate::elements::{
    command_approval_card, slash_menu_open, Align, Alignment, AppContext, AppMark, AskUserCard,
    ContextUsage,
    Axis, Border, Button, ButtonVariant, ChatComposer, ChatMessageBubble, CommandApprovalState,
    ConstrainedBox, Container, ContentLane, CredentialCard, CrossAxisAlignment, Divider, EdgeFade,
    EdgeInsets, Element, Empty, Expanded, Fill, Flex, HistoryLoadStatus, HoverRow, Icon,
    MainAxisAlignment, MainAxisSize, MemoizedElement, ModelMenu, Padding, Point,
    photo_lightbox, QueuedMessagesCard, QuickActionButton, RunningIndicator, ScrollState,
    Scrollable, SlashMenu, Spacer, Stack, Text, Tooltip, TooltipPosition, TurnActivity, TurnStatus,
    TurnStatusFooter, CREDENTIAL_CARD_MAX_WIDTH,
};
use crate::geometry::{rectf, vec2f, Vector2F};
use crate::platform::text_atlas::FontWeight;
use crate::theme::{ColorToken, FontFamily, SpacingToken};

use super::artifact_card::build_artifact_card;
use super::changed_files_card::build_changed_files_card;
use super::composer_overlay::ComposerOverlay;
use super::sticky::StickyTurn;
use super::usage_popover::{usage_scroll, with_panel_shadow};
use super::ChatView;

/// What the whole-transcript filter bar's field says when it is empty.
const TRANSCRIPT_FILTER_PLACEHOLDER: &str = "Filter terminal output";

/// Cap on the empty state's frame. A pane wider than this keeps the box
/// readable instead of stretching it across the whole window.
pub(super) const EMPTY_FRAME_MAX_WIDTH: f32 = 720.0;

/// How close to the loaded page's top edge the wheel must bring the reader
/// before the transcript asks for older history.
pub(super) const HISTORY_EDGE_THRESHOLD: f32 = 96.0;

/// The free space above the first user message's bubble — or above the photo
/// frame(s) that belong to that message when it carries attachments. It is a
/// fixed breathing room at the top of the conversation, never repeated for
/// later user messages or the agent's first reply.
pub(super) const FIRST_USER_TOP_GAP: f32 = 50.0;

/// How far the frame's border is mixed from the pane background toward the
/// theme's border, so the box reads as a soft edge rather than a hard rule.
const EMPTY_FRAME_BORDER_MIX: f32 = 0.45;

/// Group a token count in threes, so a long conversation's totals stay
/// readable (`1234567` reads as `1,234,567`).
fn group_digits(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// A compact token count, DSH's `formatTokens`: `517`, `12.3K`, `517K`,
/// `1.2M` — one decimal below a hundred units, whole numbers at or above it.
pub(super) fn compact_tokens(value: u64) -> String {
    fn scaled(candidate: f64) -> String {
        if candidate >= 100.0 {
            return format!("{}", candidate.round() as u64);
        }
        let rounded = (candidate * 10.0).round() / 10.0;
        if rounded.fract().abs() < f64::EPSILON {
            format!("{}", rounded as u64)
        } else {
            format!("{rounded:.1}")
        }
    }
    if value < 1_000 {
        return value.to_string();
    }
    if value < 1_000_000 {
        return format!("{}K", scaled(value as f64 / 1_000.0));
    }
    format!("{}M", scaled(value as f64 / 1_000_000.0))
}

/// The cache-hit share of the prompt side, DSH's `formatCacheHitPercent` with
/// one decimal place: nearest 0.1% with ties up, and never a 100% reading for
/// a partial hit (`units >= 1000` while some input missed the cache caps at
/// `99.9`, which understates by less than a tenth of a percent rather than
/// claiming a full hit).
///
/// `None` when the provider reported no prompt tokens at all: there is no
/// share to state. A `cached` of `Some(0)` is a *reported* miss and reads
/// `0%`; only `None` (unknown) omits the row.
pub(super) fn cache_hit_percent(cached: u64, input: u64) -> Option<String> {
    if input == 0 {
        return None;
    }
    let cached = cached.min(input);
    let missed = input.saturating_sub(cached);
    if missed == 0 {
        return Some("100".to_string());
    }
    let units = (cached as u128 * 2000 + input as u128) / (2 * input as u128);
    if units >= 1_000 {
        return Some("99.9".to_string());
    }
    let whole = units / 10;
    let tenths = units % 10;
    if tenths == 0 {
        Some(format!("{whole}%"))
    } else {
        Some(format!("{whole}.{tenths}%"))
    }
}

/// One label/value row of the usage popover: the app's standard two-column
/// detail grid, with a hover band like every other popover row. The label sits
/// at the leading edge and the exact count, in the mono face, at the trailing
/// one, so every value lines up in the same column.
fn usage_row_mono(
    app: &AppContext,
    label: &str,
    value: String,
    emphasis: bool,
) -> Box<dyn Element> {
    let row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(16.0)
        .with_child(
            Text::new(label)
                .with_theme_color(ColorToken::Muted, app)
                .with_font_family(chat_typography::chat_font(app))
                .with_font_size(12.0)
                .with_line_height(18.0 / 12.0)
                .finish(),
        )
        .with_child(
            Text::new(value)
                .with_theme_color(
                    if emphasis {
                        ColorToken::Text
                    } else {
                        ColorToken::Muted
                    },
                    app,
                )
                .with_font_family(FontFamily::Mono)
                .with_font_size(12.0)
                .with_line_height(18.0 / 12.0)
                .with_weight(if emphasis {
                    FontWeight::Medium
                } else {
                    FontWeight::Regular
                })
                .finish(),
        )
        .finish();
    HoverRow::new(row)
        .with_padding(EdgeInsets::new(
            popover::ROW_PADDING_X,
            popover::ROW_PADDING_Y,
            popover::ROW_PADDING_X,
            popover::ROW_PADDING_Y,
        ))
        .with_corner_radius(popover::ROW_RADIUS)
        .with_hover_token(ColorToken::SurfaceRaised)
        .finish()
}

/// A section heading inside the usage card ("Last call"), with the shared
/// popover's quiet rule above it and its section-label type.
fn usage_section_heading(app: &AppContext, title: &str) -> Box<dyn Element> {
    Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(
            Padding::new(
                Divider::horizontal().finish(),
                EdgeInsets::new(0.0, 8.0, 0.0, 6.0),
            )
            .finish(),
        )
        .with_child(
            Padding::new(
                Text::new(title)
                    .with_theme_color(ColorToken::Muted, app)
                    .with_font_family(chat_typography::chat_font(app))
                    .with_font_size(12.0)
                    .with_line_height(18.0 / 12.0)
                    .with_weight(FontWeight::Medium)
                    .finish(),
                EdgeInsets::new(0.0, 0.0, 0.0, 4.0),
            )
            .finish(),
        )
        .finish()
}

/// A turn's finish time as the OS-local hour and minute (`14:32`). The store
/// writes RFC3339 UTC; the footer shows it in the reader's own clock, the same
/// clock the sidebar and the welcome greeting use. `None` when the row carries
/// no parseable timestamp, so the footer never invents a time.
pub(super) fn local_clock(raw: &str) -> Option<String> {
    let at = chrono::DateTime::parse_from_rfc3339(raw).ok()?;
    Some(at.with_timezone(&chrono::Local).format("%H:%M").to_string())
}

/// The short form of a failed turn's reason: the first non-empty line, with a
/// provider's JSON body reduced to the message it carries, then capped so a
/// long error cannot take over the transcript. The full message stays
/// available to the caller's tooltip.
fn brief_failure(message: &str) -> String {
    const MAX_CHARS: usize = 180;
    const MESSAGE_KEY: &str = "\"message\":\"";
    let first = message
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("The turn ended without a reply.");
    // A provider error is often `<prefix>: 400 Bad Request {"error":{...}}`.
    // Keep the prefix and the message it names, and drop the rest of the body.
    let condensed = match (first.find('{'), first.find(MESSAGE_KEY)) {
        (Some(brace), Some(at)) if at > brace => {
            let value: String = first[at + MESSAGE_KEY.len()..]
                .chars()
                .take_while(|ch| *ch != '"')
                .collect();
            let head = first[..brace]
                .trim_end_matches(|ch: char| ch == ':' || ch == ' ')
                .trim_end();
            format!("{head} — {}", value.replace("\\n", " "))
        }
        _ => first.to_string(),
    };
    if condensed.chars().count() <= MAX_CHARS {
        return condensed;
    }
    let mut shortened: String = condensed.chars().take(MAX_CHARS - 1).collect();
    shortened.push('…');
    shortened
}

/// The block that closes a failed turn: the heading and the brief reason.
///
/// The reason has no line cap: it wraps to whatever width the transcript gives
/// it, and the block's height follows the wrapped text, so a narrow pane reads
/// the whole brief instead of clipping it. The full provider message stays on
/// the tooltip.
fn failure_block(error: &str, app: &AppContext) -> Box<dyn Element> {
    let sm = app.theme.spacing_px(SpacingToken::Sm);
    let md = app.theme.spacing_px(SpacingToken::Md);
    let family = chat_typography::chat_font(app);
    // DSH's turn-failure row: 13 / 20, the title semibold in the error ink and
    // the reason in the secondary ink. Goble keeps its raised band (the
    // DSH-style dot column would restructure the transcript for no type gain).
    let reason = Tooltip::new(
        Text::new(brief_failure(error))
            .with_color(chat_typography::chat_ink_quiet(app))
            .with_font_family(family)
            .with_font_size(chat_typography::ROW_SIZE)
            .with_line_height(chat_typography::ROW_TIGHT_LH)
            .finish(),
        error.to_string(),
    )
    .with_position(TooltipPosition::Above)
    .finish();
    Container::new(
        // Stretch, so the reason is measured against the transcript's width
        // and wraps there. A start-aligned column hands its children an
        // unbounded width, which is what let the line run past the pane.
        Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(sm)
            .with_child(
                Text::new("Agent turn failed")
                    .with_theme_color(ColorToken::Error, app)
                    .with_font_family(family)
                    .with_font_size(chat_typography::ROW_SIZE)
                    .with_line_height(chat_typography::ROW_TIGHT_LH)
                    .with_weight(FontWeight::SemiBold)
                    .finish(),
            )
            .with_child(reason)
            .finish(),
    )
    .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
    .with_padding(EdgeInsets::uniform(md))
    .finish()
}

#[cfg(test)]
mod failure_tests {
    use super::{brief_failure, failure_block};
    use crate::elements::{AppContext, LayoutContext, SizeConstraint};
    use crate::geometry::vec2f;

    #[test]
    fn a_provider_error_keeps_its_prefix_and_message() {
        let error = "LLM request failed: 400 Bad Request {\"error\":{\"message\":\"The reasoning_content in the assistant message is not supported\"}}";
        assert_eq!(
            brief_failure(error),
            "LLM request failed: 400 Bad Request — The reasoning_content in the assistant message is not supported"
        );
    }

    #[test]
    fn a_plain_error_is_its_first_line_and_a_long_one_is_capped() {
        assert_eq!(
            brief_failure("\n  network unreachable  \nmore"),
            "network unreachable"
        );
        let long = "x".repeat(400);
        let brief = brief_failure(&long);
        assert_eq!(brief.chars().count(), 180);
        assert!(brief.ends_with('…'));
    }

    /// The reason is not clipped at a fixed number of lines: a narrow block
    /// wraps it and grows, and a wide one is shorter.
    #[test]
    fn the_reason_wraps_to_the_width_it_is_given() {
        let app = AppContext::default();
        let error = "LLM request failed: 400 Bad Request {\"error\":{\"message\":\"The reasoning_content in the assistant message is not supported by this model\"}}";
        let mut narrow = failure_block(error, &app);
        let narrow_size = narrow.layout(
            SizeConstraint::loose(vec2f(280.0, 4000.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut wide = failure_block(error, &app);
        let wide_size = wide.layout(
            SizeConstraint::loose(vec2f(900.0, 4000.0)),
            &mut LayoutContext::default(),
            &app,
        );
        assert!(
            narrow_size.y > wide_size.y,
            "the block grows with the wrapped reason: {narrow_size:?} against {wide_size:?}"
        );
        assert!(
            narrow_size.y > 14.4 * 3.0,
            "the narrow block is taller than the two-line clip it replaced: {narrow_size:?}"
        );
        assert_eq!(
            narrow_size.x, 280.0,
            "the block takes the width it is given"
        );
    }
}

/// 356: one rail entry per turn section, computed from the transcript.
#[derive(Clone, Debug)]
struct TurnMarker {
    label: String,
}

fn turn_text(message: &ChatMessage) -> String {
    for fragment in &message.fragments {
        let text = match &fragment.kind {
            ChatFragmentKind::Text(text)
            | ChatFragmentKind::Bold(text)
            | ChatFragmentKind::Italic(text)
            | ChatFragmentKind::BoldItalic(text)
            | ChatFragmentKind::Code(text)
            | ChatFragmentKind::Heading { text, .. } => text,
            _ => continue,
        };
        let text = text.trim();
        if !text.is_empty() {
            return text.chars().take(64).collect();
        }
    }
    "Untitled turn".to_string()
}

/// Append the readable prose a fragment carries; non-prose surfaces (tool
/// cards, reasoning, terminal blocks) are not part of the copied summary.
fn append_fragment_plain_text(kind: &ChatFragmentKind, out: &mut String) {
    match kind {
        ChatFragmentKind::Text(text)
        | ChatFragmentKind::Bold(text)
        | ChatFragmentKind::Italic(text)
        | ChatFragmentKind::BoldItalic(text)
        | ChatFragmentKind::Code(text)
        | ChatFragmentKind::Ansi(text)
        | ChatFragmentKind::Heading { text, .. } => out.push_str(text),
        ChatFragmentKind::CodeBlock { code, .. } => {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(code);
        }
        ChatFragmentKind::Link { label, url } => {
            if label.trim().is_empty() {
                out.push_str(url);
            } else {
                out.push_str(label);
            }
        }
        ChatFragmentKind::List { items, start } => {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            for (index, item) in items.iter().enumerate() {
                let marker = match start {
                    Some(first) => format!("{}. ", first + index as u64),
                    None => "- ".to_string(),
                };
                out.push_str(&marker);
                for fragment in &item.content {
                    append_fragment_plain_text(&fragment.kind, out);
                }
                out.push('\n');
            }
            while out.ends_with('\n') {
                out.pop();
            }
        }
        ChatFragmentKind::BlockQuote(content) => {
            let mut inner = String::new();
            for fragment in content {
                append_fragment_plain_text(&fragment.kind, &mut inner);
            }
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            for line in inner.lines() {
                out.push_str("> ");
                out.push_str(line);
                out.push('\n');
            }
            while out.ends_with('\n') {
                out.pop();
            }
        }
        ChatFragmentKind::Table { header, rows } => {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&header.join(" | "));
            for row in rows {
                out.push('\n');
                out.push_str(&row.join(" | "));
            }
        }
        ChatFragmentKind::Rule => {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str("---");
        }
        ChatFragmentKind::Image { alt, .. } => out.push_str(alt),
        ChatFragmentKind::LineBreak => out.push('\n'),
        ChatFragmentKind::Action { label, .. } => out.push_str(label),
        ChatFragmentKind::Terminal(_)
        | ChatFragmentKind::Reasoning { .. }
        | ChatFragmentKind::Notice(_)
        | ChatFragmentKind::Questions(_)
        | ChatFragmentKind::TerminalCommand(_)
        | ChatFragmentKind::WorkThread(_) => {}
    }
}

fn message_plain_text(message: &ChatMessage) -> String {
    let mut out = String::new();
    for fragment in &message.fragments {
        append_fragment_plain_text(&fragment.kind, &mut out);
    }
    out.trim().to_string()
}

/// The natural-language text the footer's Copy control puts on the clipboard:
/// the completed turn's reply, followed by a readable list of the files it
/// changed (never raw JSON). `None` when the turn has neither words nor a
/// changed file to describe.
fn footer_copy_summary(messages: &[ChatMessage]) -> Option<String> {
    let turn_start = messages
        .iter()
        .rposition(|message| message.role == ChatRole::User)
        .map(|index| index + 1)
        .unwrap_or(0);
    let turn_messages: Vec<&ChatMessage> = messages
        .iter()
        .skip(turn_start)
        .filter(|message| message.role == ChatRole::Assistant)
        .collect();
    let reply_parts: Vec<String> = turn_messages
        .iter()
        .map(|message| message_plain_text(message))
        .filter(|text| !text.is_empty())
        .collect();
    let mut changed: std::collections::BTreeMap<String, crate::elements::chat_content::ChangedFile> =
        std::collections::BTreeMap::new();
    for message in turn_messages.iter().rev() {
        if let Some(summary) = changed_files_for_message(message) {
            for file in summary.files {
                changed.entry(file.path.clone()).or_insert(file);
            }
        }
    }
    let mut sections = Vec::new();
    if !reply_parts.is_empty() {
        sections.push(reply_parts.join("\n\n"));
    }
    if !changed.is_empty() {
        let mut lines = vec![format!(
            "Changed files ({}):",
            changed.len()
        )];
        for file in changed.values() {
            let verb = match file.status {
                'A' => "added",
                'D' => "deleted",
                _ => "modified",
            };
            lines.push(format!(
                "- {} ({}, +{} -{})",
                file.path, verb, file.added, file.removed
            ));
        }
        sections.push(lines.join("\n"));
    }
    let summary = sections.join("\n\n");
    (!summary.is_empty()).then_some(summary)
}

/// One subtle icon control in the conversation footer: a 14 px glyph on a
/// 28 pt row, with the hover band grown by 6 px around it so the glyph itself
/// starts on the text column's left edge.
fn footer_icon_button(
    app: &AppContext,
    icon: &'static str,
    tooltip: String,
    click: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
) -> Box<dyn Element> {
    let glyph = Padding::new(
        Icon::new(icon)
            .with_size(chat_typography::PILL_ICON)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
        EdgeInsets::new(0.0, 3.0, 0.0, 3.0),
    )
    .finish();
    let mut row = HoverRow::new(glyph)
        .with_padding(EdgeInsets::new(0.0, 4.0, 0.0, 4.0))
        .with_hover_inset(EdgeInsets::new(6.0, 0.0, 6.0, 0.0))
        .with_corner_radius(app.theme.radius_px());
    if let Some(callback) = click {
        row = row.with_on_click(move || (callback.borrow_mut())());
    }
    Tooltip::new(row.finish(), tooltip)
        .with_position(TooltipPosition::Above)
        .finish()
}

/// 444/448: one marker per real user turn; the rail gets no synthetic dots.
fn turn_markers(messages: &[ChatMessage]) -> Vec<TurnMarker> {
    messages
        .iter()
        .filter(|message| message.role == ChatRole::User)
        .map(|message| TurnMarker {
            label: turn_text(message),
        })
        .collect()
}

/// Where one turn row was painted, in window coordinates.
#[derive(Clone, Copy, Debug, Default)]
struct TurnGeometry {
    top: f32,
    height: f32,
}

type TurnSlot = Rc<RefCell<Option<TurnGeometry>>>;

/// Records one message row's painted top so the host's reveal request can
/// scroll that row into view on the next frame. The host owns the cell, so the
/// geometry survives the per-frame element rebuild.
struct RevealProbe {
    child: Box<dyn Element>,
    top: Rc<RefCell<Option<f32>>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl RevealProbe {
    fn new(child: Box<dyn Element>, top: Rc<RefCell<Option<f32>>>) -> Self {
        Self {
            child,
            top,
            size: None,
            origin: None,
        }
    }
}

impl Element for RevealProbe {
    fn layout(
        &mut self,
        constraint: crate::elements::SizeConstraint,
        ctx: &mut crate::elements::LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = self.child.layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }

    fn paint(
        &mut self,
        origin: Vector2F,
        ctx: &mut crate::elements::PaintContext,
        app: &AppContext,
    ) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        *self.top.borrow_mut() = Some(origin.y);
        self.child.paint(origin, ctx, app);
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    fn dispatch_event(
        &mut self,
        event: &crate::event::DispatchedEvent,
        ctx: &mut crate::elements::EventContext,
        app: &AppContext,
    ) -> bool {
        self.child.dispatch_event(event, ctx, app)
    }
}

/// 448: records a turn row's real painted bounds for the rail.
struct TurnProbe {
    child: Box<dyn Element>,
    slot: TurnSlot,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl TurnProbe {
    fn new(child: Box<dyn Element>, slot: TurnSlot) -> Self {
        Self {
            child,
            slot,
            size: None,
            origin: None,
        }
    }
}

impl Element for TurnProbe {
    fn layout(
        &mut self,
        constraint: crate::elements::SizeConstraint,
        ctx: &mut crate::elements::LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = self.child.layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }

    fn paint(
        &mut self,
        origin: Vector2F,
        ctx: &mut crate::elements::PaintContext,
        app: &AppContext,
    ) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        if let Some(size) = self.size {
            *self.slot.borrow_mut() = Some(TurnGeometry {
                top: origin.y,
                height: size.y,
            });
        }
        self.child.paint(origin, ctx, app);
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    fn dispatch_event(
        &mut self,
        event: &crate::event::DispatchedEvent,
        ctx: &mut crate::elements::EventContext,
        app: &AppContext,
    ) -> bool {
        self.child.dispatch_event(event, ctx, app)
    }
}

/// The transcript's left scroll rail: one indicator per actual turn, placed by
/// the turn row's real painted offset. The latest/active turn is a longer
/// segment; hover names it, click scrolls to it.
struct ScrollDotsRail {
    scroll: Rc<RefCell<ScrollState>>,
    labels: Vec<String>,
    slots: Vec<TurnSlot>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

const DOT_SIZE: f32 = 3.0;
const DOT_GAP: f32 = 12.0;
/// The active/latest turn's longer segment.
const LONG_SEGMENT: f32 = 18.0;
const RAIL_WIDTH: f32 = 3.0;
/// Keep the rail inside the transcript lane rather than over the sidebar.
const RAIL_INSET: f32 = 40.0;
const RAIL_HOVER_GAP: f32 = 14.0;
const HOVER_CARD_WIDTH: f32 = 260.0;
const HOVER_CARD_HEIGHT: f32 = 24.0;
/// Below either of these the left scroll rail is not drawn at all.
const RAIL_MIN_WIDTH: f32 = 620.0;
const RAIL_MIN_HEIGHT: f32 = 340.0;

impl ScrollDotsRail {
    fn new(
        scroll: Rc<RefCell<ScrollState>>,
        markers: Vec<TurnMarker>,
        slots: Vec<TurnSlot>,
    ) -> Self {
        Self {
            scroll,
            labels: markers.into_iter().map(|m| m.label).collect(),
            slots,
            size: None,
            origin: None,
        }
    }

    fn count(&self) -> usize {
        self.labels.len().min(self.slots.len())
    }

    /// The plotted fraction of each turn, from its real painted offset and the
    /// current scroll. Markers are normalised between the first and last turn
    /// so a short or long transcript uses the rail the same way.
    fn fractions(&self) -> Vec<f32> {
        let offset = self.scroll.borrow().offset();
        let mut raw: Vec<f32> = self
            .slots
            .iter()
            .take(self.count())
            .filter_map(|slot| slot.borrow().map(|geometry| geometry.top + offset))
            .collect();
        let first = raw.first().copied().unwrap_or(0.0);
        for value in &mut raw {
            *value = (*value - first).max(0.0);
        }
        let span = raw.last().copied().unwrap_or(0.0).max(1.0);
        raw.into_iter()
            .map(|value| (value / span).clamp(0.0, 1.0))
            .collect()
    }

    fn marker_y(&self, fraction: f32) -> f32 {
        let height = self.size.map(|size| size.y).unwrap_or(0.0);
        let top = (height * 0.20).max(24.0);
        let bottom = (height * 0.80).min(height - 24.0);
        top + (bottom - top).max(0.0) * fraction
    }

    fn long_index(&self) -> Option<usize> {
        let count = self.count();
        (count > 0).then_some(count - 1)
    }

    /// 446/448: with many turns the tail becomes one longer segment for the
    /// most recent turns instead of squeezing every one into a dot.
    fn tail_group(&self) -> Option<(usize, usize)> {
        let count = self.count();
        (count > 8).then(|| (count - 3, count))
    }

    fn group_label(&self, range: (usize, usize)) -> String {
        let (start, end) = range;
        let first = self.labels.get(start).map(String::as_str).unwrap_or("Turn");
        let last = self
            .labels
            .get(end.saturating_sub(1))
            .map(String::as_str)
            .unwrap_or("Turn");
        format!("{} turns · {} – {}", end - start, first, last)
    }

    fn hovered_indicator(&self, ctx: &crate::elements::PaintContext) -> Option<usize> {
        if !ctx.cursor_inside {
            return None;
        }
        let origin = self.origin?;
        let rail_x = origin.x() + RAIL_INSET;
        if ctx.cursor_position.x < rail_x - 4.0
            || ctx.cursor_position.x > rail_x + RAIL_WIDTH + RAIL_HOVER_GAP
        {
            return None;
        }
        let fractions = self.fractions();
        if let Some((start, end)) = self.tail_group() {
            if start < fractions.len() && end <= fractions.len() {
                let top = origin.y() + self.marker_y(fractions[start]);
                let bottom = origin.y() + self.marker_y(fractions[end - 1]);
                if ctx.cursor_position.y >= top - DOT_GAP
                    && ctx.cursor_position.y <= bottom + DOT_GAP
                {
                    return Some(start);
                }
                let mut best = None;
                let mut distance = DOT_GAP;
                for (index, fraction) in fractions.iter().take(start).enumerate() {
                    let center = origin.y() + self.marker_y(*fraction);
                    let candidate = (ctx.cursor_position.y - center).abs();
                    if candidate <= distance {
                        distance = candidate;
                        best = Some(index);
                    }
                }
                return best;
            }
        }
        let mut best = None;
        let mut distance = DOT_GAP;
        for (index, fraction) in fractions.iter().enumerate() {
            let center = origin.y() + self.marker_y(*fraction);
            let candidate = (ctx.cursor_position.y - center).abs();
            if candidate <= distance {
                distance = candidate;
                best = Some(index);
            }
        }
        best
    }

    fn active_indicator(&self, fractions: &[f32]) -> Option<usize> {
        if fractions.is_empty() {
            return None;
        }
        let scroll = self.scroll.borrow();
        let max = scroll.max_offset().max(1.0);
        let current = (scroll.offset() / max).clamp(0.0, 1.0);
        let mut best = 0;
        let mut distance = f32::INFINITY;
        for (index, fraction) in fractions.iter().enumerate() {
            let delta = (current - fraction).abs();
            if delta < distance {
                distance = delta;
                best = index;
            }
        }
        Some(best)
    }

    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for ScrollDotsRail {
    fn layout(
        &mut self,
        constraint: crate::elements::SizeConstraint,
        _ctx: &mut crate::elements::LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        self.size = Some(constraint.max);
        constraint.max
    }

    fn paint(
        &mut self,
        origin: Vector2F,
        ctx: &mut crate::elements::PaintContext,
        app: &AppContext,
    ) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size else { return };
        if size.x < RAIL_MIN_WIDTH || size.y < RAIL_MIN_HEIGHT || self.count() == 0 {
            return;
        }
        let fractions = self.fractions();
        if fractions.is_empty() {
            return;
        }
        let hovered = self.hovered_indicator(ctx);
        let active = self.active_indicator(&fractions);
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };
        let muted = app.theme.color(ColorToken::Muted);
        let ink = app.theme.color(ColorToken::Text);
        let x = origin.x + RAIL_INSET;
        let group = self.tail_group();
        let long = self.long_index();
        for index in 0..self.count() {
            if group.is_some_and(|(start, _)| index >= start) {
                continue;
            }
            let y = origin.y + self.marker_y(fractions[index]);
            let is_active = active == Some(index);
            let is_hovered = hovered == Some(index);
            let color = if is_active || is_hovered { ink } else { muted };
            if group.is_none() && Some(index) == long {
                renderer.fill_rounded_rect(
                    rectf(x, y - LONG_SEGMENT / 2.0, RAIL_WIDTH, LONG_SEGMENT),
                    color,
                    RAIL_WIDTH / 2.0,
                );
            } else {
                renderer.fill_rounded_rect(
                    rectf(x, y - DOT_SIZE / 2.0, DOT_SIZE, DOT_SIZE),
                    color,
                    DOT_SIZE / 2.0,
                );
            }
        }
        if let Some((start, end)) = group {
            if end <= fractions.len() {
                let top = origin.y + self.marker_y(fractions[start]);
                let bottom = origin.y + self.marker_y(fractions[end - 1]);
                let active = active.is_some_and(|index| index >= start && index < end);
                let is_hovered = hovered == Some(start);
                let color = if active || is_hovered { ink } else { muted };
                renderer.fill_rounded_rect(
                    rectf(
                        x,
                        top - DOT_SIZE / 2.0,
                        RAIL_WIDTH,
                        (bottom - top) + LONG_SEGMENT,
                    ),
                    color,
                    RAIL_WIDTH / 2.0,
                );
            }
        }
        if let Some(index) = hovered {
            let label = if let Some(group) = self.tail_group() {
                if index == group.0 {
                    self.group_label(group)
                } else {
                    self.labels
                        .get(index)
                        .map(String::as_str)
                        .unwrap_or("Turn")
                        .to_string()
                }
            } else {
                self.labels
                    .get(index)
                    .map(String::as_str)
                    .unwrap_or("Turn")
                    .to_string()
            };
            let anchor_y = origin.y + self.marker_y(fractions[index]);
            let card = rectf(
                x + RAIL_WIDTH + 8.0,
                anchor_y - HOVER_CARD_HEIGHT / 2.0,
                HOVER_CARD_WIDTH,
                HOVER_CARD_HEIGHT,
            );
            renderer.fill_rounded_rect(card, app.theme.color(ColorToken::SurfaceRaised), 6.0);
            renderer.stroke_rect(card, app.theme.color(ColorToken::Border), 1.0, 6.0);
            renderer.draw_text_with_font(
                vec2f(card.min_x() + 8.0, card.min_y() + 5.0),
                &label,
                11.0,
                app.theme.color(ColorToken::Text),
                card.width() - 16.0,
                14.0,
                FontWeight::Regular,
                FontFamily::System,
                false,
            );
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
        event: &crate::event::DispatchedEvent,
        _ctx: &mut crate::elements::EventContext,
        _app: &AppContext,
    ) -> bool {
        let Some(size) = self.size else { return false };
        if size.x < RAIL_MIN_WIDTH || size.y < RAIL_MIN_HEIGHT {
            return false;
        }
        if let crate::event::DispatchedEvent::MouseDown { position, .. } = event {
            if let Some(origin) = self.origin {
                if (position.x - (origin.x() + RAIL_INSET)).abs() < RAIL_WIDTH + RAIL_HOVER_GAP {
                    let fractions = self.fractions();
                    if let Some((start, end)) = self.tail_group() {
                        if end <= fractions.len() {
                            let top = origin.y() + self.marker_y(fractions[start]);
                            let bottom = origin.y() + self.marker_y(fractions[end - 1]);
                            if position.y >= top - DOT_GAP && position.y <= bottom + DOT_GAP {
                                self.scroll_to(fractions[start]);
                                return true;
                            }
                        }
                    }
                    for (index, fraction) in fractions.iter().enumerate() {
                        if self.tail_group().is_some_and(|(start, _)| index >= start) {
                            continue;
                        }
                        let y = origin.y() + self.marker_y(*fraction);
                        let hit = if self.tail_group().is_none() && Some(index) == self.long_index()
                        {
                            LONG_SEGMENT / 2.0
                        } else {
                            DOT_GAP / 2.0
                        };
                        if (position.y - y).abs() <= hit {
                            self.scroll_to(*fraction);
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
}

impl ScrollDotsRail {
    fn scroll_to(&self, fraction: f32) {
        let current = self.scroll.borrow().offset();
        let max = self.scroll.borrow().max_offset();
        let target = max * fraction.clamp(0.0, 1.0);
        self.scroll.borrow_mut().scroll_by(target - current);
    }
}

/// A stable hash of the fold maps a message row reads. A fold is a user
/// action, so it must invalidate exactly the rows that consult it; the maps
/// are small (the loaded page's folded rows), and an order-independent XOR
/// keeps the hash stable across HashMap iteration order.
fn fold_signature(
    tool_fold: &HashMap<String, ToolDisplayMode>,
    card_fold: &HashMap<String, bool>,
) -> u64 {
    let mut acc = 0u64;
    for (key, mode) in tool_fold {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        key.hash(&mut hasher);
        (*mode as u8).hash(&mut hasher);
        acc ^= hasher.finish();
    }
    for (key, open) in card_fold {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        key.hash(&mut hasher);
        open.hash(&mut hasher);
        acc ^= hasher.finish().rotate_left(17);
    }
    acc
}

/// The row cache signature for one message: its parsed revision plus the fold
/// maps. Streaming appends one delta, which changes only that row's revision.
fn row_signature(
    message: &ChatMessage,
    fold: u64,
    live_turn: bool,
    live_label: Option<&str>,
) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    message.role.hash(&mut hasher);
    message.revision.hash(&mut hasher);
    if let Some(id) = &message.id {
        id.hash(&mut hasher);
    }
    message.timestamp.hash(&mut hasher);
    live_turn.hash(&mut hasher);
    // The live chain's first row owns both its phase words and its clock:
    // re-minting the signature once a second keeps the timer current between
    // tool events, and the label keeps a phase change in the same second
    // visible without rebuilding any settled row.
    live_label.hash(&mut hasher);
    if live_turn {
        chrono::Utc::now().timestamp().hash(&mut hasher);
    }
    fold.hash(&mut hasher);
    hasher.finish()
}

/// The groups of messages that belong to one turn: a new turn starts at every
/// user message, with any rows before the first user message forming their own
/// prelude batch. The key is the turn's first message id (or `prelude`), which
/// is what the app's fold map stores.
fn turn_batches(messages: &[ChatMessage]) -> Vec<(String, usize, usize)> {
    let mut batches: Vec<(String, usize, usize)> = Vec::new();
    for (index, message) in messages.iter().enumerate() {
        if message.role == ChatRole::User {
            let key = message
                .id
                .clone()
                .unwrap_or_else(|| format!("turn-{index}-{}", message.revision));
            batches.push((key, index, index));
        } else if let Some(last) = batches.last_mut() {
            last.2 = index;
        } else {
            batches.push(("prelude".to_string(), index, index));
        }
    }
    batches
}

/// The transcript's top-edge history sentinel: the affordance that loads older
/// pages, the in-flight spinner row, and the retry row after a failure. It is
/// the first row of the scrolling content, so it only appears once the reader
/// reaches the top of the loaded page.
fn history_edge_row(
    app: &AppContext,
    status: HistoryLoadStatus,
    has_more: bool,
    on_load_older: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
) -> Option<Box<dyn Element>> {
    if !has_more && status == HistoryLoadStatus::Idle {
        return None;
    }
    let family = chat_typography::chat_font(app);
    let (label, caption) = match status {
        HistoryLoadStatus::Loading => ("Loading earlier messages…", None),
        HistoryLoadStatus::Error => (
            "Couldn't load earlier messages",
            Some("Check the connection and retry"),
        ),
        HistoryLoadStatus::Idle => ("Load earlier messages", None),
    };
    let mut column = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(app.theme.spacing_px(SpacingToken::Xs))
        .with_child(
            Text::new(label)
                .with_color(chat_typography::chat_ink_quiet(app))
                .with_font_family(family)
                .with_font_size(chat_typography::SMALL_SIZE)
                .with_line_height(chat_typography::ROW_LH)
                .finish(),
        );
    if let Some(caption) = caption {
        column = column.with_child(
            Text::new(caption)
                .with_color(chat_typography::chat_ink_quiet(app))
                .with_font_family(family)
                .with_font_size(chat_typography::SMALL_SIZE)
                .finish(),
        );
    }
    if status != HistoryLoadStatus::Loading {
        if let Some(callback) = on_load_older {
            column = column.with_child(
                Button::new(
                    Text::new(if status == HistoryLoadStatus::Error {
                        "Retry"
                    } else {
                        "Load"
                    })
                    .with_theme_color(ColorToken::Accent, app)
                    .with_font_family(family)
                    .with_font_size(chat_typography::SMALL_SIZE)
                    .finish(),
                )
                .with_variant(ButtonVariant::Ghost)
                .with_on_click(move || (callback.borrow_mut())())
                .finish(),
            );
        }
    }
    Some(
        Container::new(column.finish())
            .with_padding(EdgeInsets::new(0.0, 8.0, 0.0, 8.0))
            .finish(),
    )
}

/// One folded completed turn: a compact batch row that states how many
/// messages it holds and offers to open them. The app owns the fold map, so
/// the row only flips its entry; the next frame draws the full turn.
fn folded_turn_row(
    app: &AppContext,
    key: &str,
    messages: usize,
    turn_fold: Rc<RefCell<HashMap<String, bool>>>,
) -> Box<dyn Element> {
    let family = chat_typography::chat_font(app);
    let key = key.to_string();
    let label = if messages == 1 {
        "1 message in this completed turn".to_string()
    } else {
        format!("{messages} messages in this completed turn")
    };
    let open = Rc::clone(&turn_fold);
    let button = Button::new(
        Text::new("Show")
            .with_theme_color(ColorToken::Accent, app)
            .with_font_family(family)
            .with_font_size(chat_typography::SMALL_SIZE)
            .finish(),
    )
    .with_variant(ButtonVariant::Ghost)
    .with_on_click(move || {
        open.borrow_mut().insert(key.clone(), false);
    })
    .finish();
    Container::new(
        Flex::row()
            .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_child(
                Text::new(label)
                    .with_color(chat_typography::chat_ink_quiet(app))
                    .with_font_family(family)
                    .with_font_size(chat_typography::SMALL_SIZE)
                    .finish(),
            )
            .with_child(button)
            .finish(),
    )
    .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
    .with_padding(EdgeInsets::new(12.0, 6.0, 12.0, 6.0))
    .finish()
}

/// Whether the pane's turn has produced anything the transcript can see after
/// the newest user prompt. The chain's first row is the placeholder for a turn
/// that has not: its first tool call joins the same chain and its first answer
/// fragment (the final reply) replaces the empty turn, so the row never waits
/// for a tool event that may never come.
fn turn_has_visible_output(messages: &[ChatMessage]) -> bool {
    let Some(prompt) = messages
        .iter()
        .rposition(|message| message.role == ChatRole::User)
    else {
        return true;
    };
    messages[prompt + 1..].iter().any(|message| {
        message.role == ChatRole::Assistant
            && (!message.tool_calls.is_empty()
                || message.plan.is_some()
                || message
                    .fragments
                    .iter()
                    .any(|fragment| !matches!(fragment.kind, ChatFragmentKind::Reasoning { .. })))
    })
}

/// The busy turn's live phase words and observed age (`Thinking`,
/// `Reading files`, `Running tests`, `Responding`). A wait on the user
/// (approval or question) or on a sub-agent child has its own surface, so it
/// names no chain phase.
fn live_phase_state(status: &TurnStatus) -> Option<(String, Option<std::time::Duration>)> {
    let TurnStatus::Busy {
        activity, elapsed, ..
    } = status
    else {
        return None;
    };
    live_activity_label(activity).map(|label| (label, *elapsed))
}

/// The chain's first-row state, when the busy turn has not drawn a tool call or
/// an answer yet. Once a call or answer exists the chain's own row carries the
/// live state; the first-row placeholder is no longer drawn.
fn live_chain_state(
    messages: &[ChatMessage],
    status: &TurnStatus,
) -> Option<(String, Option<std::time::Duration>)> {
    let phase = live_phase_state(status)?;
    if turn_has_visible_output(messages) {
        return None;
    }
    Some(phase)
}

impl ChatView {
    /// Whether this transcript is drawing a live chain surface, which keeps
    /// the shimmer turning until the answer settles.
    pub(super) fn has_live_chain_row(&self) -> bool {
        live_phase_state(&self.turn_status).is_some()
    }

    /// The slash-command list, when the draft the composer holds is a command:
    /// the items the host filtered for that draft, anchored above the composer
    /// on the frame's last-painted layer (see
    /// [`ComposerOverlay`](super::composer_overlay::ComposerOverlay)). `None`
    /// when the draft is not a command (or Escape put the list away), so a
    /// closed list takes no space at all.
    fn slash_menu(&self) -> Option<Box<dyn Element>> {
        // The approval card owns the keyboard while it waits, so the command
        // list has no query to follow and draws nothing.
        if self.composer_proposal.is_some() {
            return None;
        }
        if !slash_menu_open(
            &self.composer_value.borrow(),
            *self.composer_slash_dismissed.borrow(),
        ) {
            return None;
        }
        let mut menu = SlashMenu::new(
            self.composer_slash_items.clone(),
            self.composer_slash_index.clone(),
        )
        .with_scroll(self.composer_slash_scroll.clone());
        // The card is one of the window's menus: it dismisses any other menu
        // when it opens, an outside press closes it, and the pointer over it
        // belongs to it (see `OpenMenus`). The view's own dismissal is the
        // shared flag the composer keys off.
        let dismissed = self.composer_slash_dismissed.clone();
        let slash_close: crate::elements::MenuClose =
            Rc::new(RefCell::new(move || *dismissed.borrow_mut() = true));
        menu = menu.with_menu("composer.slash", slash_close);
        if let Some(cb) = self.on_composer_slash_move.clone() {
            menu = menu.with_on_move(move |index| (cb.borrow_mut())(index));
        }
        if let Some(cb) = self.on_composer_slash_accept.clone() {
            menu = menu.with_on_accept(move |index| (cb.borrow_mut())(index));
        }
        Some(menu.finish())
    }

    /// The models the pane can run, when the composer's model control opened
    /// them: the same band the command list is drawn in, in the same slot over
    /// the input, so the two read as one list that the draft's commands win
    /// (see [`Self::slash_menu`] and the slot rule in `rebuild`). `None` while
    /// it is closed, so a closed list takes no space at all.
    fn model_menu(&self) -> Option<Box<dyn Element>> {
        if self.composer_proposal.is_some() {
            return None;
        }
        if !*self.composer_model_menu_open.borrow() {
            return None;
        }
        let accept = self.on_select_model_item.clone()?;
        let open = self.composer_model_menu_open.clone();
        let mut menu = ModelMenu::new(
            self.composer_model_items.clone(),
            self.composer_model_index.clone(),
        );
        // Same open-menu contract as the slash card. This flat list is the
        // legacy band: it is itself a menu with a single selection, so an
        // outside press closes it and opening it closes any other menu.
        let menu_open = self.composer_model_menu_open.clone();
        let model_close: crate::elements::MenuClose =
            Rc::new(RefCell::new(move || *menu_open.borrow_mut() = false));
        menu = menu
            .with_menu("composer.model.list", model_close)
            .with_on_accept(move |index| {
                *open.borrow_mut() = false;
                (accept.borrow_mut())(index);
            });
        // The pointer moves the same selection the arrow keys do (the composer
        // routes those), so the highlight is the row either one would take.
        let index = self.composer_model_index.clone();
        let len = self.composer_model_items.len();
        menu = menu.with_on_move(move |row| {
            *index.borrow_mut() = row.min(len.saturating_sub(1));
        });
        Some(menu.finish())
    }

    /// The tray the composer's model control opens: the models the pane can run,
    /// grouped under the harness that owns each one, and the thinking levels of
    /// the highlighted model.
    ///
    /// It is a band in the same slot as the command list (see [`Self::slash_menu`]
    /// and the slot rule in `rebuild`), so the two never stack. The tray holds
    /// none of its own state: what it lists, which rows the arrows are on and
    /// whether it is up all come from the host handle the control toggled.
    fn model_tray(&self) -> Option<Box<dyn Element>> {
        if self.composer_proposal.is_some() {
            return None;
        }
        let tray = self.composer_model_tray.as_ref()?;
        tray.band()
    }

    /// What a pane with nothing in its transcript shows: the title and the
    /// invitation, centered in a rounded bordered frame.
    ///
    /// The frame spans the pane minus a margin on each side (capped at
    /// [`EMPTY_FRAME_MAX_WIDTH`]) and sits a third of the free height above the
    /// composer, which is where the reference tool's welcome box puts it.
    fn build_empty_state(&self, app: &AppContext) -> Box<dyn Element> {
        let spacing = app.theme.spacing_px(SpacingToken::Sm);
        let title = self
            .empty_title
            .clone()
            .unwrap_or_else(Self::welcome_greeting);
        // The welcome does not carry a subtitle; only a custom empty state
        // (the cloud agent) may add one.
        let subtitle = self.empty_subtitle.clone();

        let window = app.window_size.get();
        let available = self.empty_available.unwrap_or(window);
        // A known window with a zero-width available area (a maximized side
        // panel, a very narrow pane) is still "known": it must hide, not show.
        let known = window.x > 0.0 && window.y > 0.0;
        // Not enough width for the greeting: drop the text. Not enough height:
        // drop the text and the mark.
        let show_text = !known || (available.x >= 320.0 && available.y >= 360.0);
        let show_logo = !known || (available.x >= 180.0 && available.y >= 540.0);
        let mut content = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(spacing);
        if let Some(icon) = self.empty_icon {
            if show_text {
                content = content.with_child(
                    Icon::new(icon)
                        .with_size(28.0)
                        .with_theme_color(ColorToken::Muted, app)
                        .finish(),
                );
            }
        } else if show_logo {
            // A faint watermark, no frame: the welcome surface is the page
            // itself, like the reference desktop.
            content = content.with_child(AppMark::faded_octopus(125.0).finish());
        }
        if show_text {
            content = content.with_child(
                Padding::new(
                    // Bound the greeting so it wraps to a second line on a
                    // narrow pane instead of measuring its full natural width.
                    ConstrainedBox::new(
                        Text::new(title)
                            .with_theme_color(ColorToken::Text, app)
                            .with_font_size(24.0)
                            .with_weight(FontWeight::Medium)
                            .with_max_lines(2)
                            .finish(),
                    )
                    .with_max_width(560.0)
                    .finish(),
                    EdgeInsets::new(0.0, 18.0, 0.0, 0.0),
                )
                .finish(),
            );
        }
        if let Some(subtitle) = subtitle.filter(|_| show_text) {
            content = content.with_child(
                ConstrainedBox::new(
                    Text::new(subtitle)
                        .with_theme_color(ColorToken::Muted, app)
                        .with_font_size(13.0)
                        .with_max_lines(2)
                        .finish(),
                )
                .with_max_width(560.0)
                .finish(),
            );
        }
        // Keep the mark + greeting from being squeezed out when the pane is
        // short: the block holds its own minimum height. No panel behind it:
        // the welcome is the page itself.
        let content = content.finish();
        let content = if show_text || show_logo {
            ConstrainedBox::new(content).with_min_height(168.0).finish()
        } else {
            content
        };

        // No border, no card: the mark and words sit on the conversation page,
        // a third down from the chrome, with the composer owning the bottom.
        Flex::column()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_child(Spacer::new().with_flex(1.0).finish())
            .with_child(
                Flex::row()
                    .with_main_axis_size(MainAxisSize::Max)
                    .with_main_axis_alignment(MainAxisAlignment::Center)
                    .with_child(content)
                    .finish(),
            )
            .with_child(Spacer::new().with_flex(1.15).finish())
            .finish()
    }

    /// A time-of-day greeting for the welcome surface: the OS local clock picks
    /// the phrase, and the OS user name makes it personal when one is available.
    fn welcome_greeting() -> String {
        use chrono::{Datelike, Timelike};
        let now = chrono::Local::now();
        let name = std::env::var("USER")
            .ok()
            .map(|user| {
                let user = user.split('.').next().unwrap_or(&user);
                let mut chars = user.chars();
                match chars.next() {
                    Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                    None => String::new(),
                }
            })
            .filter(|name| !name.is_empty() && name != "Root");
        let who = name.map(|name| format!(" {name}")).unwrap_or_default();
        let weekend = matches!(now.weekday(), chrono::Weekday::Sat | chrono::Weekday::Sun);
        let friday = now.weekday() == chrono::Weekday::Fri;
        match now.hour() {
            5..=11 => format!("Good morning{who}. What should we build today?"),
            12..=16 if friday => format!("Hey{who}. What are we shipping before the weekend?"),
            12..=16 => format!("Hey{who}. What should we build this afternoon?"),
            17..=21 if weekend => format!("Evening{who}. What are we building this weekend?"),
            17..=21 => format!("Evening{who}. What should we ship tonight?"),
            _ => format!("Still up{who}? What are we building?"),
        }
    }

    /// Whether the closing running-work summary belongs at the end of the
    /// transcript this frame.
    ///
    /// It is the newest item only while the main thread is idle and the last
    /// thing said is not an unanswered prompt. A running turn hides it (its
    /// live chain owns the tail already); a message that arrives later hides it
    /// until that message is answered and the conversation is idle again. The
    /// list itself is never emptied here: the work stays alive, the row is just
    /// not drawn.
    fn running_summary_visible(&self) -> bool {
        if matches!(self.turn_status, TurnStatus::Busy { .. }) {
            return false;
        }
        !matches!(
            self.messages.last().map(|message| message.role),
            Some(ChatRole::User)
        )
    }

    /// The conversation's own footer, at the end of its transcript: a left-aligned
    /// row of subtle icon controls — Copy, Branch — and the muted finish time.
    ///
    /// The row lives inside the assistant text column (the same 16 px band
    /// inset as the reply above it), spans that column's width, and keeps every
    /// item on the same left edge with no trailing spacer. Copy puts a readable
    /// summary of the completed turn's reply and changed files on the clipboard;
    /// the branch glyph reflects the pane's workspace branch and forks a new
    /// conversation from it when the host supports that action; the timeout is
    /// the last stored turn row's local finish hour. Token accounting is gone
    /// from this footer entirely.
    fn build_conversation_footer(&self, app: &AppContext) -> Option<Box<dyn Element>> {
        if self.messages.is_empty() {
            return None;
        }
        // A turn that is still in flight — including one suspended on a
        // command decision — has no closing copy/branch/time row yet: the
        // completed turn is what those read, not a stream still in progress.
        let in_flight = self.turn_status.is_in_flight() || self.composer_proposal.is_some();
        let finished = !in_flight;
        let copy_summary = finished
            .then(|| footer_copy_summary(&self.messages))
            .flatten();
        let has_copy = copy_summary.as_ref().is_some_and(|summary| !summary.is_empty());
        // The closing row names the branch the turn ran on, never a made-up
        // stand-in: no branch label in this pane, no branch glyph.
        let branch_label = self
            .composer_branch_label
            .as_deref()
            .map(str::trim)
            .filter(|label| !label.is_empty())
            .map(str::to_string);
        let has_branch = finished && branch_label.is_some();
        let has_insert = self.on_insert_into_main.is_some();
        // The finish time is the last stored turn row's own local hour; no
        // row, no time. It waits with the other completed-turn affordances.
        let finished_clock = finished
            .then(|| {
                self.messages
                    .iter()
                    .rev()
                    .find_map(|message| {
                        message
                            .timestamp
                            .as_deref()
                            .or(message.work_finished_at.as_deref())
                    })
                    .and_then(local_clock)
            })
            .flatten();
        // The live work summary closes the transcript while anything is still
        // running, independent of the completed-turn footer below it. It takes
        // no row at all once the list is empty and the popover is closed, so a
        // finished run makes it disappear on the next frame; while the popover
        // is open it keeps a settled row so the empty list can be seen.
        let summary_visible = self.running_summary_visible();
        let mut summary_open = *self.running_work_open.borrow();
        // Hiding the row is presentational: the work itself is untouched, and
        // the terminal rail / history still opens it. A popover cannot outlive
        // the trigger it hangs from, so a hidden summary closes it.
        if !summary_visible && summary_open {
            *self.running_work_open.borrow_mut() = false;
            summary_open = false;
        }
        let summary =
            (summary_visible && (!self.running_work.is_empty() || summary_open)).then(|| {
                RunningWorkSummary::new(
                    self.running_work.clone(),
                    self.running_work_open.clone(),
                    self.running_work_overlay.clone(),
                    self.on_open_running_work.clone(),
                    self.on_stop_running_work.clone(),
                    self.spinner_phase,
                    self.animations,
                    app,
                )
                .finish()
            });
        let has_row = has_copy || has_branch || has_insert || finished_clock.is_some();
        if summary.is_none() && !has_row {
            return None;
        }
        let sm = app.theme.spacing_px(SpacingToken::Sm);
        let md = app.theme.spacing_px(SpacingToken::Md);
        let mut row = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_main_axis_alignment(MainAxisAlignment::Start)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(sm);

        if has_copy {
            let copy_text = copy_summary.clone().unwrap_or_default();
            let copy_click: Option<Rc<RefCell<dyn FnMut() + 'static>>> =
                self.on_action.as_ref().map(|callback| {
                    let callback = Rc::clone(callback);
                    let text = copy_text.clone();
                    Rc::new(RefCell::new(move || {
                        (callback.borrow_mut())(ChatAction::CopyText(text.clone()));
                    })) as Rc<RefCell<dyn FnMut() + 'static>>
                });
            row = row.with_child(footer_icon_button(
                app,
                "copy",
                "Copy reply summary and changed files".to_string(),
                copy_click,
            ));
        }

        if has_branch {
            let branch = branch_label.clone().unwrap_or_default();
            if let Some(cb) = self.on_fork.clone() {
                let click: Option<Rc<RefCell<dyn FnMut() + 'static>>> =
                    Some(Rc::new(RefCell::new(move || (cb.borrow_mut())())));
                row = row.with_child(footer_icon_button(
                    app,
                    "branch",
                    format!("Start a new conversation from branch {branch}"),
                    click,
                ));
            } else {
                let click: Option<Rc<RefCell<dyn FnMut() + 'static>>> =
                    self.on_action.as_ref().map(|callback| {
                        let callback = Rc::clone(callback);
                        let branch = branch.clone();
                        Rc::new(RefCell::new(move || {
                            (callback.borrow_mut())(ChatAction::CopyText(branch.clone()));
                        })) as Rc<RefCell<dyn FnMut() + 'static>>
                    });
                let tooltip = if click.is_some() {
                    format!("Copy branch name: {branch}")
                } else {
                    format!("Branch: {branch}")
                };
                row = row.with_child(footer_icon_button(app, "branch", tooltip, click));
            }
        }

        if let Some(cb) = self.on_insert_into_main.clone() {
            // The side question's way into the main thread: a footer action at
            // the end of the side transcript.
            let insert = HoverRow::new(
                Flex::row()
                    .with_spacing(4.0)
                    .with_cross_axis_alignment(CrossAxisAlignment::Center)
                    .with_child(
                        Icon::new("side-question")
                            .with_size(chat_typography::PILL_ICON)
                            .with_theme_color(ColorToken::Muted, app)
                            .finish(),
                    )
                    .with_child(
                        Text::new("Insert into main conversation".to_string())
                            .with_theme_color(ColorToken::Muted, app)
                            .with_font_family(chat_typography::chat_font(app))
                            .with_font_size(chat_typography::SMALL_SIZE)
                            .with_line_height(chat_typography::PILL_LH)
                            .with_max_lines(1)
                            .finish(),
                    )
                    .finish(),
            )
            .with_padding(EdgeInsets::new(6.0, 4.0, 6.0, 4.0))
            .with_hover_inset(EdgeInsets::new(2.0, 0.0, 2.0, 0.0))
            .with_corner_radius(app.theme.radius_px())
            .with_on_click(move || (cb.borrow_mut())())
            .finish();
            row = row.with_child(
                Tooltip::new(
                    insert,
                    "Insert this side question into the main conversation",
                )
                .with_position(TooltipPosition::Above)
                .finish(),
            );
        }

        if let Some(finished) = finished_clock {
            row = row.with_child(
                Text::new(finished)
                    .with_theme_color(ColorToken::Muted, app)
                    .with_font_family(chat_typography::chat_font(app))
                    .with_font_size(chat_typography::SMALL_SIZE)
                    .with_line_height(chat_typography::PILL_LH)
                    .with_max_lines(1)
                    .finish(),
            );
        }

        // The completed-turn row spans the assistant text column, not the full
        // pane and not a pill around its controls: the 16 px horizontal inset
        // matches the reply band above it, and `MainAxisSize::Max` makes the
        // row exactly as wide as that text column.
        let row = Padding::new(
            row.finish(),
            EdgeInsets::new(chat_typography::BAND_PADDING_X, 0.0, chat_typography::BAND_PADDING_X, 0.0),
        )
        .finish();
        // The room the transcript keeps under its own last row belongs to this
        // row, since it is what the anchored content ends on: without it the
        // affordances are pressed onto the input card, which reads as
        // the input's chrome rather than as the tail of the message above them.
        let mut footer = Flex::column()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(2.0);
        if let Some(summary) = summary {
            footer = footer.with_child(summary);
        }
        if has_row {
            footer = footer.with_child(row);
        }
        Some(Padding::new(footer.finish(), EdgeInsets::new(0.0, 0.0, 0.0, md)).finish())
    }

    /// The details panel the footer pill once opened, DSH's stat-dialog anatomy:
    /// a 16pt casing, a 12/18 section heading with the exact headline on the
    /// right, the hairline under it, then the label/value grid with tabular
    /// mono values. Session totals and the latest reported call are separate
    /// sections; anything the host does not report is `—`, never a zero.
    /// Kept behind `allow(dead_code)` while the footer no longer shows usage.
    #[allow(dead_code)]
    fn build_usage_panel(&self, app: &AppContext) -> Box<dyn Element> {
        let usage = &self.usage;
        let total = usage.total();
        let title = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(16.0)
            .with_child(
                Flex::row()
                    .with_cross_axis_alignment(CrossAxisAlignment::Center)
                    .with_spacing(6.0)
                    .with_child(
                        Icon::new("database")
                            .with_size(14.0)
                            .with_theme_color(ColorToken::Muted, app)
                            .finish(),
                    )
                    .with_child(
                        Text::new("Session usage")
                            .with_theme_color(ColorToken::Text, app)
                            .with_font_family(chat_typography::chat_font(app))
                            .with_font_size(14.0)
                            .with_line_height(20.0 / 14.0)
                            .with_weight(FontWeight::Medium)
                            .finish(),
                    )
                    .finish(),
            )
            .with_child(
                Text::new(group_digits(total))
                    .with_theme_color(ColorToken::Text, app)
                    .with_font_family(FontFamily::Mono)
                    .with_font_size(14.0)
                    .with_line_height(20.0 / 14.0)
                    .with_weight(FontWeight::Medium)
                    .finish(),
            )
            .finish();

        let rule = Padding::new(
            Divider::horizontal().finish(),
            EdgeInsets::new(0.0, 8.0, 0.0, 10.0),
        )
        .finish();

        let mut rows = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(6.0);
        rows = rows.with_child(usage_row_mono(
            app,
            "Model",
            self.composer_model_label
                .clone()
                .filter(|label| !label.trim().is_empty())
                .unwrap_or_else(|| "—".to_string()),
            false,
        ));

        // Context: the latest call's prompt against the model's window. Both
        // halves are required for a share; without the configured window the
        // number is honestly unknown (the host does not report it).
        let context = match (self.usage_last_call, self.usage_context_window) {
            (Some(last), Some(window)) if window > 0 => {
                let used = last.input.min(window);
                let percent = used as f64 / window as f64 * 100.0;
                format!(
                    "{} / {} · {:.1}%",
                    compact_tokens(used),
                    compact_tokens(window),
                    percent
                )
            }
            _ => "—".to_string(),
        };
        rows = rows.with_child(usage_row_mono(app, "Context", context, false));
        rows = rows.with_child(usage_row_mono(
            app,
            "Calls",
            if self.usage_calls == 0 {
                "—".to_string()
            } else {
                group_digits(self.usage_calls)
            },
            false,
        ));

        if let Some(cached) = usage.cached {
            if usage.input > 0 {
                if let Some(percent) = cache_hit_percent(cached, usage.input) {
                    rows = rows.with_child(usage_row_mono(app, "Cache hit", percent, false));
                }
            }
            rows = rows.with_child(usage_row_mono(
                app,
                "Input (uncached)",
                group_digits(usage.input.saturating_sub(cached)),
                false,
            ));
            rows = rows.with_child(usage_row_mono(
                app,
                "Cache read",
                group_digits(cached),
                false,
            ));
        } else {
            rows = rows.with_child(usage_row_mono(
                app,
                "Input",
                group_digits(usage.input),
                false,
            ));
        }
        rows = rows.with_child(usage_row_mono(
            app,
            "Output",
            group_digits(usage.output),
            false,
        ));
        rows = rows.with_child(usage_row_mono(
            app,
            "Session total",
            group_digits(total),
            true,
        ));

        if let Some(last) = self.usage_last_call {
            rows = rows.with_child(
                Padding::new(
                    Flex::column()
                        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
                        .with_child(usage_section_heading(app, "Last call"))
                        .with_child(usage_row_mono(
                            app,
                            "Input",
                            group_digits(last.input),
                            false,
                        ))
                        .with_child(usage_row_mono(
                            app,
                            "Cached",
                            last.cached
                                .map(group_digits)
                                .unwrap_or_else(|| "—".to_string()),
                            false,
                        ))
                        .with_child(usage_row_mono(
                            app,
                            "Output",
                            group_digits(last.output),
                            false,
                        ))
                        .with_child(usage_row_mono(
                            app,
                            "Total",
                            group_digits(last.total()),
                            true,
                        ))
                        .finish(),
                    EdgeInsets::new(0.0, 8.0, 0.0, 0.0),
                )
                .finish(),
            );
        }

        let note = if self.usage_calls == 0 {
            "No model call has reported usage yet."
        } else if self.usage_context_window.is_none() {
            "Counts are reported per model call; per-turn attribution and the context window are not reported by this host."
        } else {
            "Counts are reported per model call; per-turn attribution is not reported by this host."
        };
        let note = Text::new(note)
            .with_theme_color(ColorToken::Muted, app)
            .with_font_family(chat_typography::chat_font(app))
            .with_font_size(12.0)
            .with_line_height(18.0 / 12.0)
            .finish();

        // 1403: the app-standard popover casing, the same one the model and
        // approval popovers draw: the raised `Surface` fill, the 1 px border,
        // the shared 12 pt radius and padding, and the soft drop shadow. The
        // rows are the standard popover rows, so hovering one bands exactly as
        // it does in those menus.
        // The title and its rule are pinned; only the numbers and the footnote
        // below them scroll, so a short window never hides what the card is or
        // clips its top row.
        let header = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_child(title)
            .with_child(rule)
            .finish();
        let body = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_child(rows.finish())
            .with_child(Padding::new(note, EdgeInsets::new(0.0, 12.0, 0.0, 0.0)).finish())
            .finish();
        let scroll = Scrollable::new(body, Axis::Vertical)
            .with_state(usage_scroll())
            .with_fit_content(true)
            .finish();
        let content = crate::elements::PinnedScrollBody::new(header, scroll).finish();
        let panel = Container::new(content)
            .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
            .with_border(
                Border::all(popover::BORDER).with_border_color(app.theme.color(ColorToken::Border)),
            )
            .with_corner_radius(popover::RADIUS)
            .with_padding(EdgeInsets::uniform(popover::PADDING))
            .finish();
        with_panel_shadow(panel)
    }

    /// Whether the transcript contains at least one terminal output block (so
    /// the whole-transcript filter is worth showing).
    fn has_terminal_blocks(&self) -> bool {
        self.messages.iter().any(|m| {
            m.fragments
                .iter()
                .any(|f| matches!(f.kind, ChatFragmentKind::Terminal(_)))
        })
    }

    /// How many of the transcript's terminal lines the wired whole-transcript
    /// filter keeps, and how many there are — what its bar counts. A fragment
    /// that draws no lines contributes nothing.
    fn terminal_line_counts(&self, filter: &TerminalFilter) -> (usize, usize) {
        let mut matched = 0;
        let mut total = 0;
        for message in self.messages.iter() {
            for fragment in &message.fragments {
                let ChatFragmentKind::Terminal(data) = &fragment.kind else {
                    continue;
                };
                total += data.lines.len();
                matched += data
                    .lines
                    .iter()
                    .filter(|line| filter.matches(line.kind, &line.text))
                    .count();
            }
        }
        (matched, total)
    }

    /// The whole-transcript filter bar, drawn over the transcript while the
    /// wired filter is open. `None` when no filter is wired up or the user has
    /// not raised one, so a closed bar takes no space at all.
    fn build_global_filter_bar(&self, app: &AppContext) -> Option<Box<dyn Element>> {
        let filter = self.global_terminal_filter.clone()?;
        if !filter.is_open() {
            return None;
        }
        let (matched, total) = self.terminal_line_counts(&filter);
        Some(
            Container::new(terminal_filter_bar(
                &filter,
                TRANSCRIPT_FILTER_PLACEHOLDER,
                matched,
                total,
                app,
            ))
            .with_padding(EdgeInsets::new(0.0, 0.0, 4.0, 0.0))
            .finish(),
        )
    }

    /// Rebuild the tree. `header_height` is the height the pane's topbar took
    /// this frame; the column reserves it so the transcript cannot run under
    /// the floating bar.
    pub(super) fn rebuild(&mut self, app: &AppContext, header_height: f32) {
        let spacing = app.theme.spacing_px(SpacingToken::Md);
        // This frame's overlay is built below (when the draft is a command).
        // Clear the previous frame's panel now, so a dismissed list can never
        // keep taking pointer events through the view's dispatch.
        *self.composer_slash_overlay.borrow_mut() = Default::default();
        self.running_work_overlay.borrow_mut().begin_frame();

        // The pane's chrome is its own full-width band, OUTSIDE the content
        // lane: the topbar (the height the floating bar takes) and the work
        // dock under it. The bar's band paints flush with the pane's slot and
        // the dock's band spans the pane; only the text and cards inside them
        // are bounded to the conversation column, which the lane below meters.
        let mut chrome = Flex::column().with_cross_axis_alignment(CrossAxisAlignment::Stretch);
        let mut has_chrome = false;
        if header_height > 0.0 && self.header.is_some() {
            chrome = chrome.with_child(
                Empty::new()
                    .with_size(Vector2F::new(0.0, header_height))
                    .finish(),
            );
            has_chrome = true;
        }

        // The pane's work dock sits directly under the bar and above the
        // conversation: it is chrome around the transcript, so it takes the
        // slot the header reserved rather than scrolling with the messages. It
        // spans the pane's full width; its cards are bounded to the lane.
        if let Some(dock) = self.work_dock.take() {
            chrome = chrome.with_child(dock);
            has_chrome = true;
        }
        let chrome: Option<Box<dyn Element>> = has_chrome.then(|| chrome.finish());

        // The conversation column under the chrome: the transcript, the input
        // and the rows between them. The `md` gap below the chrome is the
        // content's own top padding, so the lane's background carries it.
        let mut column = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_main_axis_size(MainAxisSize::Max)
            .with_spacing(spacing);

        let turn_slots: Vec<TurnSlot> = self
            .messages
            .iter()
            .filter(|message| message.role == ChatRole::User)
            .map(|_| Rc::new(RefCell::new(None)))
            .collect();
        let message_area: Box<dyn Element> = if self.messages.is_empty()
            && self.pending_ask.is_none()
            && self.composer_proposal.is_none()
            && self.turn_error.is_none()
            // A notice replaces the plain welcome box (the pane's state is the
            // thing to read). A landing is the pane's own surface, so it keeps
            // the box and the notice leads it — the cloud agent says where it
            // will run and what it is about to start.
            && (self.notice.is_none() || self.empty_icon.is_some())
        {
            // The empty state claims the remaining height itself, so the
            // composer stays pinned to the bottom of the window.
            let landing = self.build_empty_state(app);
            match self.notice.take() {
                Some(notice) => Flex::column()
                    .with_main_axis_size(MainAxisSize::Max)
                    .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
                    .with_child(notice)
                    .with_child(Expanded::new(landing).finish())
                    .finish(),
                None => landing,
            }
        } else {
            let mut message_column = Flex::column()
                .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
                .with_spacing(spacing);
            // Whether any row (sentinel, notice, earlier message, closing card)
            // already sits above the row being added. The first user message
            // measures its breathing room from that previous row's bottom.
            let mut message_column_has_child = false;
            // The top-edge sentinel scrolls with the content and is the first
            // row of the loaded page, so it is reachable exactly by reaching
            // the start of history.
            if let Some(edge) = history_edge_row(
                app,
                self.history_status,
                self.history_has_more,
                self.on_load_older.clone(),
            ) {
                message_column = message_column.with_child(edge);
                message_column_has_child = true;
            }
            // An inline notice (e.g. "No API key configured") leads the
            // transcript instead of floating over the app as a dialog.
            if let Some(notice) = self.notice.take() {
                message_column = message_column.with_child(notice);
                message_column_has_child = true;
            }
            // The rows the sticky turn header reads: the latest user message and
            // the next prompt after it, recorded as they paint.
            let sticky = StickyTurn::for_messages(&self.messages);
            let forward = fold_signature(&self.tool_fold.borrow(), &self.card_fold.borrow());
            // The live chain's first row: the busy turn's current phase and
            // observed age. It is drawn inside the running assistant bubble
            // (or a placeholder bubble when no assistant row exists yet), so
            // starting the chain never moves the transcript.
            let live_phase = live_phase_state(&self.turn_status);
            let live_chain = live_chain_state(&self.messages, &self.turn_status);
            let last_assistant = self
                .messages
                .iter()
                .rposition(|message| message.role == ChatRole::Assistant);
            let newest_user = self
                .messages
                .iter()
                .rposition(|message| message.role == ChatRole::User);
            // A new turn's live tool/thinking rows belong only to an assistant
            // row AFTER the newest user prompt, or to a fresh placeholder row
            // appended after that prompt. A previous turn's assistant row sits
            // above the newest prompt and must never host the new turn's live
            // phase. Without any user prompt (a prelude-only transcript) the
            // newest assistant row is all there is.
            let live_assistant = match newest_user {
                Some(prompt) => last_assistant.filter(|&index| index > prompt),
                None => last_assistant,
            };
            let active_prompt = newest_user;
            let mut live_chain_drawn = false;
            let build_bubble = |message: &ChatMessage,
                                live_turn: bool,
                                live: Option<(&str, Option<std::time::Duration>)>|
             -> Box<dyn Element> {
                let on_action = self.on_action.clone();
                let fragments = message.fragments.clone();
                // A credential request is drawn as its own inline card below
                // the row, not as a tool row: the call is the card's data, so
                // leaving it in the chain would ask twice for the same thing.
                let visible_calls: Vec<_> = message
                    .tool_calls
                    .iter()
                    .filter(|call| CredentialRequest::from_tool_call(call).is_none())
                    .cloned()
                    .collect();
                let mut bubble = ChatMessageBubble::new(message.role, fragments)
                    .with_tool_calls(visible_calls)
                    .with_plan(message.plan.clone())
                    .with_turn_running(live_turn)
                    .with_terminal_filters(self.terminal_filters.clone())
                    .with_reasoning_expanded(self.reasoning_expanded.clone())
                    .with_card_fold(self.card_fold.clone())
                    .with_tool_fold(self.tool_fold.clone())
                    .with_tool_hover(self.tool_hover.clone())
                    .with_sub_agents(self.sub_agents.clone())
                    .with_sub_agent_model(self.sub_agent_model.clone())
                    .with_spinner_phase(self.spinner_phase)
                    .with_knowledge_work(self.knowledge_work)
                    .with_animations(self.animations)
                    .with_work_summary(message.work_summary.clone())
                    .with_work_span(
                        message.work_started_at.clone(),
                        message.work_finished_at.clone(),
                    )
                    .with_live_chain(
                        live.map(|(label, _)| label.to_string()),
                        live.and_then(|(_, elapsed)| elapsed),
                    )
                    .with_global_terminal_filter(self.global_terminal_filter.clone())
                    .with_on_copy_terminal(self.on_copy_terminal.clone())
                    .with_on_action(move |action| {
                        if let Some(cb) = on_action.as_ref() {
                            (cb.borrow_mut())(action);
                        }
                    });
                if let Some(open) = self.on_open_artifact.clone() {}
                if self.transcript_selection.is_some() {
                    bubble = bubble.with_text_selection(self.text_recording.clone());
                }
                if message.role == ChatRole::User {
                    if !message.photo_attachments.is_empty() {
                        let preview = self.photo_preview.clone();
                        bubble = bubble
                            .with_photo_attachments(message.photo_attachments.clone())
                            .with_on_open_photo(move |path| {
                                *preview.borrow_mut() = Some(path);
                            });
                    }
                    if message.parent_message {
                        let key = message
                            .id
                            .as_deref()
                            .map(|id| format!("subagent-parent:{id}"))
                            .unwrap_or_else(|| "subagent-parent:first".to_string());
                        bubble = bubble.with_parent_message_card(key);
                    } else if let (Some(origin), Some(callback)) =
                        (self.side_origin.clone(), self.on_show_origin.clone())
                    {
                        bubble =
                            bubble.with_origin_header(origin, move || (callback.borrow_mut())());
                    }
                }
                bubble.finish()
            };
            // Batch completed turns: the fold map is app-owned, and a folded
            // turn is one compact row instead of every message it holds. The
            // newest turn is always drawn: it is the one being read or streamed.
            let batches = turn_batches(&self.messages);
            let last_batch = batches.len().saturating_sub(1);
            // The live turn is the turn whose assistant row is the newest one,
            // not necessarily the turn opened by the newest user message. A
            // message can arrive while the previous turn's chain is still
            // running (a queued prompt delivered by another client, a steer, a
            // re-read that lands a new prompt mid-chain): that message belongs
            // after the chain that preceded it, so the live phase stays on the
            // assistant row above it and no placeholder is appended below it.
            let busy = matches!(self.turn_status, TurnStatus::Busy { .. });
            let live_batch = if busy {
                live_assistant
                    .or(active_prompt)
                    .and_then(|index| batches.iter().position(|(_, _, end)| *end >= index))
                    .unwrap_or(last_batch)
            } else {
                last_batch
            };
            // A prompt whose live turn has no assistant row yet draws the
            // chain's first row right after that prompt, before any newer user
            // message that arrived while the turn was still working.
            let placeholder_after = if busy && live_assistant.is_none() && live_phase.is_some() {
                active_prompt
            } else {
                None
            };
            // The one row that owns the extra breathing room at the top of the
            // transcript: the first user message the pane draws. Its padding is
            // measured from the viewport top when it opens the content, or from
            // the preceding row's bottom when a sentinel/notice/prelude leads.
            let first_user_index = self
                .messages
                .iter()
                .position(|message| message.role == ChatRole::User);
            let first_user_gap = |has_row_above: bool| {
                if has_row_above {
                    (FIRST_USER_TOP_GAP - spacing).max(0.0)
                } else {
                    FIRST_USER_TOP_GAP
                }
            };
            let folds = self.turn_fold.borrow().clone();
            let mut retained_keys = std::collections::HashSet::new();
            let mut turn_index = 0usize;
            for (batch_index, (key, start, end)) in batches.iter().enumerate() {
                let folded = batch_index < last_batch && folds.get(key).copied().unwrap_or(false);
                if folded {
                    let first_user_here = first_user_index
                        .is_some_and(|index| (*start..=*end).contains(&index));
                    let mut row = folded_turn_row(
                        app,
                        key,
                        end - start + 1,
                        self.turn_fold.clone(),
                    );
                    if first_user_here {
                        row = Padding::new(
                            row,
                            EdgeInsets::new(
                                0.0,
                                first_user_gap(message_column_has_child),
                                0.0,
                                0.0,
                            ),
                        )
                        .finish();
                    }
                    turn_index += self.messages[*start..=*end]
                        .iter()
                        .filter(|message| message.role == ChatRole::User)
                        .count();
                    message_column = message_column.with_child(row);
                    message_column_has_child = true;
                    continue;
                }
                for index in *start..=*end {
                    let message = &self.messages[index];
                    let row_key = message
                        .id
                        .clone()
                        .unwrap_or_else(|| format!("anon-{index}-{}", message.revision));
                    retained_keys.insert(row_key.clone());
                    let live_turn =
                        message.role == ChatRole::Assistant && batch_index == live_batch && busy;
                    // The live phase rides the newest assistant row of the live
                    // turn; a later user message must not drag the running
                    // chain's own row below itself.
                    let live = if Some(index) == live_assistant && live_phase.is_some() {
                        live_phase
                            .as_ref()
                            .map(|(label, elapsed)| (label.as_str(), *elapsed))
                    } else {
                        None
                    };
                    if live.is_some() {
                        live_chain_drawn = true;
                    }
                    let signature =
                        row_signature(message, forward, live_turn, live.map(|(label, _)| label));
                    let bubble: Box<dyn Element> = match &self.row_cache {
                        Some(cache) => {
                            let element = cache.borrow_mut().element_scoped(
                                self.row_cache_scope,
                                &row_key,
                                signature,
                                || build_bubble(message, live_turn, live),
                            );
                            MemoizedElement::new(element).finish()
                        }
                        None => build_bubble(message, live_turn, live),
                    };
                    let mut bubble = bubble;
                    // The reveal sits outside the row cache: the target can
                    // change between frames, and its probe must be mounted on
                    // the frame that is about to paint the row.
                    if let Some(reveal) = self.reveal.as_ref() {
                        if message.id.as_deref() == Some(reveal.message_id.as_str()) {
                            bubble = RevealProbe::new(bubble, reveal.geometry.clone()).finish();
                        }
                    }
                    if message.role == ChatRole::User {
                        if let Some(slot) = turn_slots.get(turn_index).cloned() {
                            bubble = TurnProbe::new(bubble, slot).finish();
                        }
                        turn_index += 1;
                    }
                    if Some(index) == first_user_index {
                        bubble = Padding::new(
                            bubble,
                            EdgeInsets::new(
                                0.0,
                                first_user_gap(message_column_has_child),
                                0.0,
                                0.0,
                            ),
                        )
                        .finish();
                    }
                    message_column = message_column.with_child(sticky.probe(index, bubble));
                    message_column_has_child = true;
                    // A credential request is an inline card under the row
                    // that made it: left aligned, content-sized and capped at
                    // the reference's card width, never the chat/composer
                    // width. The app's stored credentials decide whether it
                    // still asks or already shows its done state.
                    let focus = self.credential_focus.borrow().clone();
                    for request in credential_requests_for(message) {
                        let satisfied = request.is_satisfied(&self.credential_environment);
                        let focused = focus.as_deref() == Some(request.id.as_str());
                        let mut card = CredentialCard::new(request.clone(), satisfied)
                            .with_focused(focused)
                            .with_keys_enabled(self.pane_active && !self.composer_focused);
                        if !satisfied {
                            if let Some(callback) = self.on_credential_action.clone() {
                                let action = request.action();
                                card = card.with_on_action(move || {
                                    (callback.borrow_mut())(action.clone())
                                });
                            }
                        }
                        let card = ConstrainedBox::new(card.finish())
                            .with_max_width(CREDENTIAL_CARD_MAX_WIDTH)
                            .finish();
                        message_column = message_column.with_child(
                            Align::new(card).with_alignment(Alignment::TopLeft).finish(),
                        );
                        message_column_has_child = true;
                    }
                    if placeholder_after == Some(index) && !live_chain_drawn {
                        if let Some((label, elapsed)) = live_chain.as_ref() {
                            let placeholder = ChatMessage::new(ChatRole::Assistant, Vec::new());
                            message_column = message_column.with_child(build_bubble(
                                &placeholder,
                                true,
                                Some((label.as_str(), *elapsed)),
                            ));
                            message_column_has_child = true;
                            live_chain_drawn = true;
                        }
                    }
                }
            }
            if let Some(cache) = &self.row_cache {
                cache
                    .borrow_mut()
                    .retain_scoped(self.row_cache_scope, &retained_keys);
            }
            // A prompt whose turn has not drawn an assistant row yet still
            // gets the chain's first row: a placeholder assistant bubble with
            // the live phase and clock, drawn in the same place the tools will
            // appear. It is not cached; the next event replaces it, and the
            // chain never waits for a tool to acknowledge the send.
            if placeholder_after.is_none() {
                if let Some((label, elapsed)) = live_chain.as_ref() {
                    if !live_chain_drawn {
                        let placeholder = ChatMessage::new(ChatRole::Assistant, Vec::new());
                        message_column = message_column.with_child(build_bubble(
                            &placeholder,
                            true,
                            Some((label.as_str(), *elapsed)),
                        ));
                    }
                }
            }
            // DSH closes a completed assistant turn with its artifact card
            // (when this turn wrote a `.goble` document) directly above its
            // changed-files card. Both read only the last assistant turn: an
            // artifact or diff from an earlier turn is never redrawn here, and
            // a running turn has no closing cards yet.
            if !matches!(self.turn_status, TurnStatus::Busy { .. }) {
                // The closing cards belong to the WHOLE completed turn, not
                // only its last assistant message: tool calls are compressed
                // into one "Worked for …" row earlier in the turn, while the
                // final answer is the last assistant message. Summarise every
                // assistant message after the turn's user prompt, newest first
                // for the artifact order the Artifacts list uses.
                let turn_start = self
                    .messages
                    .iter()
                    .rposition(|message| message.role == ChatRole::User)
                    .map(|index| index + 1)
                    .unwrap_or(0);
                let turn_messages: Vec<&ChatMessage> = self
                    .messages
                    .iter()
                    .skip(turn_start)
                    .filter(|message| message.role == ChatRole::Assistant)
                    .collect();
                let turn_artifacts: Vec<_> = turn_messages
                    .iter()
                    .rev()
                    .flat_map(|message| message.artifacts.iter().cloned())
                    .collect();
                let summary = turn_messages
                    .iter()
                    .rev()
                    .find_map(|message| changed_files_for_message(message))
                    .filter(|summary| !summary.is_empty());
                let mut closing =
                    Flex::column().with_cross_axis_alignment(CrossAxisAlignment::Stretch);
                let mut has_closing = false;
                // The card is drawn even on a host that has not wired an
                // opener (a standalone transcript); its click is then inert
                // rather than the card silently disappearing.
                let on_open = self.on_open_artifact.clone().unwrap_or_else(|| {
                    Rc::new(RefCell::new(|_: String| {})) as Rc<RefCell<dyn FnMut(String)>>
                });
                for artifact in &turn_artifacts {
                    closing =
                        closing.with_child(build_artifact_card(app, artifact, Rc::clone(&on_open)));
                    has_closing = true;
                }
                if let (Some(summary), Some(on_review)) = (summary, self.on_review_changes.clone())
                {
                    let on_open = self.on_open_changed_file.clone().unwrap_or_else(|| {
                        Rc::new(RefCell::new(|_: String| {})) as Rc<RefCell<dyn FnMut(String)>>
                    });
                    closing = closing.with_child(build_changed_files_card(
                        app,
                        &summary,
                        self.changed_files_open.clone(),
                        on_review,
                        on_open,
                    ));
                    has_closing = true;
                }
                if has_closing {
                    closing = closing.with_spacing(8.0);
                    message_column = message_column.with_child(
                        // The closing cards share the composer's column width:
                        // no extra side inset beyond the content lane.
                        closing.finish(),
                    );
                }
            }
            // A failed turn says why under the messages it belongs to. The
            // inbox names the conversation; the transcript carries the reason,
            // where the user is already looking when the agent goes quiet.
            if let Some(error) = self.turn_error.clone() {
                message_column = message_column.with_child(failure_block(&error, app));
            }
            // The conversation's own footer closes the transcript: copy the
            // reply summary, fork from the branch, and show the finish time.
            if let Some(footer) = self.build_conversation_footer(app) {
                message_column = message_column.with_child(footer);
            }
            // A pending ask sits inline at the end of the transcript (warp-new
            // model) so it scrolls with the conversation rather than pinning to
            // the bottom of the window.
            if let Some(ask) = &self.pending_ask {
                // The rich input is not built while the question waits, so the
                // panel is the pane's only typing surface and always holds the
                // keys — whatever focus the composer had before it arrived.
                let mut card = AskUserCard::from_ui(ask);
                if let Some(cb) = self.on_answer_ask.clone() {
                    card = card.with_on_answer(move |resp, cred| (cb.borrow_mut())(resp, cred));
                }
                if let Some(cb) = self.on_skip_ask.clone() {
                    card = card.with_on_skip(move || (cb.borrow_mut())());
                }
                message_column = message_column.with_child(card.finish());
            }
            // A command the harness is waiting on closes the agent's output:
            // the turn stays suspended until Run or Reject, and the decision is
            // made where the command would run. The card scrolls with the
            // transcript, so a long command or a list of variants is read like
            // any other output instead of growing the input.
            if let Some(proposal) = self.composer_proposal.clone() {
                let state = CommandApprovalState {
                    selection: self.composer_proposal_selection.clone(),
                    scroll: self.composer_proposal_scroll.clone(),
                    editor_scroll: self.composer_proposal_editor_scroll.clone(),
                    draft: self.composer_proposal_draft.clone(),
                    caret: self.composer_proposal_caret.clone(),
                    // The rich input is not built while the card waits, so the
                    // card is the pane's only typing surface and always holds
                    // the keys.
                    editing: self.composer_proposal_editing.clone(),
                    follow_up: self.composer_proposal_follow_up.clone(),
                    follow_up_caret: self.composer_proposal_follow_up_caret.clone(),
                    follow_up_scroll: self.composer_proposal_follow_up_scroll.clone(),
                    follow_up_focused: self.composer_proposal_follow_up_focused.clone(),
                    field_focused: true,
                };
                message_column = message_column.with_child(command_approval_card(
                    &proposal,
                    &state,
                    self.on_command_decision.clone(),
                    app,
                ));
            }
            // The transcript scrolls (clipped to the viewport, wheel handled)
            // and tails the stream: the state is app-owned, so new content
            // follows the bottom until the user scrolls up, and their
            // scrollback position is held while it streams. A conversation
            // shorter than the pane is flushed to the end of it, so the last
            // message sits on the input (warp-new) instead of leaving the gap
            // between it and the input on screen.
            // The reader reaching the loaded page's top edge asks the app for
            // the next older page. The app owns the debounce and the request
            // status; the view only says the wheel arrived at the edge.
            let near_top: Option<Rc<RefCell<dyn FnMut(f32, f32)>>> =
                self.on_load_older.clone().map(|load| {
                    let status = self.history_status;
                    let has_more = self.history_has_more;
                    Rc::new(RefCell::new(move |offset: f32, _max: f32| {
                        if has_more && status.can_request() && offset <= HISTORY_EDGE_THRESHOLD {
                            (load.borrow_mut())();
                        }
                    })) as Rc<RefCell<dyn FnMut(f32, f32)>>
                });
            let mut transcript_view = Scrollable::new(
                Padding::new(
                    message_column.finish(),
                    EdgeInsets::new(15.0, 0.0, 15.0, 0.0),
                )
                .finish(),
                Axis::Vertical,
            )
            .with_state(self.scroll.clone())
            .with_bottom_anchor(true);
            if let Some(callback) = near_top {
                transcript_view = transcript_view.with_on_scroll(callback);
            }
            let transcript = transcript_view.finish();
            // The surface records what its text elements painted and draws the
            // selection over them; it is also the box the pointer is read
            // against, so a press outside the transcript clears the selection.
            let transcript = match &self.transcript_selection {
                Some(selection) => super::surface::TranscriptSurface::new(
                    transcript,
                    self.text_recording.clone(),
                    Rc::clone(selection),
                    self.transcript_viewport.clone(),
                )
                .finish(),
                None => transcript,
            };
            // The latest user message pins to the transcript's top edge while
            // its own bubble is above it (grok-build's sticky turn), and stays
            // for the whole turn it opens. The header is an overlay of the
            // transcript's stack, so it covers the top strip instead of taking
            // a row from the scrolling content.
            // The latest user message is no longer pinned under the topbar:
            // it scrolls with the transcript and leaves the visible area with
            // its own bubble.
            //
            // Both chat edge treatments are the one shared `EdgeFade`, over
            // the transcript and under the composer: the top band dissolves
            // scrolled content under the titlebar, and the bottom band does the
            // same immediately above the floating composer card. They are
            // overlays of the transcript's own stack, so they span the chat
            // column (never the sidebars/side panel), paint above the rows but
            // below the composer and popovers, and pass every pointer/wheel
            // event straight through. A short or empty conversation publishes
            // no scroll range, so neither band is drawn.
            let fade_color = app.theme.color(ColorToken::ContentBg);
            let transcript: Box<dyn Element> = Stack::new()
                .with_children(vec![transcript])
                .with_overlay(
                    EdgeFade::top(fade_color)
                        .with_scroll_state(self.scroll.clone())
                        .finish(),
                    Vector2F::zero(),
                )
                .with_overlay(
                    EdgeFade::bottom(fade_color)
                        .with_scroll_state(self.scroll.clone())
                        .finish(),
                    Vector2F::zero(),
                )
                .finish();
            let _ = &sticky;
            if self.has_terminal_blocks() {
                if let Some(bar) = self.build_global_filter_bar(app) {
                    // The filter bar is content-sized, the transcript takes the
                    // rest: the column must claim the height it was given, or
                    // the inner `Expanded` is laid out unbounded and reports
                    // the whole transcript's height, pushing the composer below
                    // the pane whenever the conversation is long.
                    Flex::column()
                        .with_main_axis_size(MainAxisSize::Max)
                        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
                        .with_child(bar)
                        .with_child(Expanded::new(transcript).finish())
                        .finish()
                } else {
                    transcript
                }
            } else {
                transcript
            }
        };
        // The transcript consumes the remaining space so the composer pins to
        // the bottom of the chat view.
        column = column.with_child(Expanded::new(message_area).finish());

        if !self.messages.is_empty() && !self.quick_actions.is_empty() {
            let mut row = Flex::row()
                .with_main_axis_alignment(MainAxisAlignment::Start)
                .with_spacing(app.theme.spacing_px(SpacingToken::Sm));
            for (label, cb) in &self.quick_actions {
                let cb = cb.clone();
                row = row.with_child(
                    QuickActionButton::new(label.clone(), move || (cb.borrow_mut())()).finish(),
                );
            }
            column = column.with_child(row.finish());
        }

        let current_value = self.composer_value.borrow().clone();
        let composer_value_for_change = self.composer_value.clone();
        let composer_value = self.composer_value.clone();
        let composer_value_cmd = self.composer_value.clone();
        let composer_value_cloud = self.composer_value.clone();
        let on_send = self.on_send.clone();
        let on_cmd_enter = self.on_cmd_enter.clone();
        let on_send_to_cloud = self.on_send_to_cloud.clone();
        let on_composer_change = self.on_composer_change.clone();
        let mut composer = ChatComposer::new()
            .with_value(current_value)
            // The files the attach control picked: one chip per file, over the
            // editor they belong to.
            .with_attachments(self.composer_attachments.clone())
            // A queued Side Question rides above the input as the tinted blue
            // chip; the composer's footer below is left exactly as it was.
            .with_queued_insert(self.queued_insert.clone())
            // A waiting command hides the input below, so this focus state
            // only describes the composer while the pane is free to type.
            .with_focused(self.composer_focused)
            // The narrow half of a full-width side panel rests as the floating
            // mini until it is focused. A sent turn leaves the not-focused mini
            // extended with its context/tool chips, which is why the extended
            // strip follows the transcript's own emptiness rather than the
            // host's context-row arbitration (that row retires after the first
            // message).
            .with_mini_composer(self.mini_composer)
            // The MAIN chat composer's own not-focused resting pill. It is
            // independent of the side panel's mini: only the main view sets
            // this flag, and it never draws while the input is focused.
            .with_compact_rest(self.composer_compact_rest)
            .with_mini_extended(!self.messages.is_empty())
            .with_mini_context(self.context_row && !self.messages.is_empty())
            .with_queued_prompt_present(!self.queued_messages.is_empty())
            .with_caret(self.composer_caret.clone())
            .with_anchor(self.composer_anchor.clone())
            .with_photo_focus(self.composer_photo_focus.clone())
            .with_enter_submits(self.composer_enter_submits)
            // While a turn is in flight the status row above the input carries
            // the one Stop control; an idle input keeps it in its action row.
            .with_stop_visible(self.composer_stop_visible || self.turn_status.is_in_flight())
            // The rich input is one card on both surfaces, and the owner's
            // instruction row is a fixed line **under** it, right-aligned. A
            // terminal pane's bar is built from this same widget in this same
            // order, so switching a pane between the shell and its agent view
            // moves nothing but the text in the editor.
            //
            // The Pie-style context row (environment / folder / branch) only
            // introduces a conversation that has not started: it is drawn over
            // the editor while the transcript is empty and retires as soon as
            // the first message exists. Everything else about the composer —
            // editor, attach, model, effort, footer and hints — is
            // the same rich card in both states.
            .with_context_above_editor(self.context_row && self.messages.is_empty())
            // The agent bar is the pane's bottom surface, like the shell bar:
            // it spans the pane instead of carrying a gutter of its own, so
            // both surfaces space the input the same way.
            .with_edge_to_edge(true)
            .with_on_change(move |text| {
                *composer_value_for_change.borrow_mut() = text.clone();
                if let Some(cb) = on_composer_change.as_ref() {
                    (cb.borrow_mut())(text);
                }
            })
            .with_on_send(move |text| {
                *composer_value.borrow_mut() = String::new();
                if let Some(cb) = on_send.as_ref() {
                    (cb.borrow_mut())(text);
                }
            })
            .with_on_cmd_enter(move |text| {
                *composer_value_cmd.borrow_mut() = String::new();
                if let Some(cb) = on_cmd_enter.as_ref() {
                    (cb.borrow_mut())(text);
                }
            })
            .with_on_send_to_cloud(move |text| {
                *composer_value_cloud.borrow_mut() = String::new();
                if let Some(cb) = on_send_to_cloud.as_ref() {
                    (cb.borrow_mut())(text);
                }
            });
        if let Some(placeholder) = self.composer_placeholder.clone() {
            composer = composer.with_placeholder(placeholder);
        }
        if let Some(callback) = self.on_dismiss_queued_insert.clone() {
            composer = composer.with_on_dismiss_queued_insert(move || (callback.borrow_mut())());
        }
        // The main input sits a few pixels lower than the shared card's
        // standard gutter (owner: the chat composer should come down while the
        // footer row and the lane stay exactly where they are). A caller that
        // wants the standard card passes the shared gutter back.
        composer = composer.with_bottom_gutter(self.composer_bottom_gutter);
        // The pane's instructions are the composer's own fixed row under the
        // card, aligned to its trailing edge: they can never change the card's
        // height, and the view no longer stacks a separate strip above it.
        if !self.composer_hints.is_empty() {
            composer = composer.with_hints(self.composer_hints.clone());
        }
        // The attach (`+`) card's app-owned open flag and highlight, so the
        // card survives the per-frame rebuild.
        if let Some(open) = self.composer_attach_menu_open.clone() {
            composer = composer.with_attach_menu_open(open);
        }
        if let Some(highlight) = self.composer_attach_menu_highlight.clone() {
            composer = composer.with_attach_menu_highlight(highlight);
        }
        if let Some(label) = self.composer_model_label.clone() {
            composer = composer.with_model_label(label);
        }
        if let Some(label) = self.composer_dir_label.clone() {
            composer = composer.with_dir_label(label);
        }
        // The host a bound shell session is on, named over the editor with the
        // directory and branch it belongs beside (S2). A local session draws
        // nothing, the same as everywhere else.
        if let Some(session) = self.composer_ssh_session.clone() {
            composer = composer.with_ssh_session(Some(session));
        }
        if let Some(label) = self.composer_harness_label.clone() {
            composer = composer.with_harness_label(label);
        }
        if let Some(icon) = self.composer_harness_icon {
            composer = composer.with_harness_icon(icon);
        }
        if let Some(harness) = self.composer_agent_harness {
            composer = composer.with_agent_harness(harness);
        }
        if let Some(label) = self.composer_branch_label.clone() {
            composer = composer.with_branch_label(label);
        }
        if let Some(diff) = self.composer_diff.clone() {
            composer = composer
                .with_diff_menu(diff, self.composer_diff_menu_open.clone())
                .with_diff_menu_scroll(self.composer_diff_menu_scroll.clone());
            if let Some(open) = self.on_composer_diff_open.clone() {
                composer = composer.with_diff_open(move |file| (open.borrow_mut())(file));
            }
        }
        if let Some(cb) = self.on_composer_focus_change.clone() {
            composer = composer.with_on_focus_change(move |focused| (cb.borrow_mut())(focused));
        }
        if let Some(cb) = self.on_attach.clone() {
            composer = composer.with_on_attach(move || (cb.borrow_mut())());
        }
        if let Some(cb) = self.on_remove_composer_attachment.clone() {
            composer = composer.with_on_remove_attachment(move |index| (cb.borrow_mut())(index));
        }
        if let Some(cb) = self.on_voice.clone() {
            composer = composer.with_on_voice(move || (cb.borrow_mut())());
        }
        if let Some(cb) = self.on_select_model.clone() {
            composer = composer.with_on_select_model(move || (cb.borrow_mut())());
        }
        if let Some(cb) = self.on_stop.clone() {
            composer = composer.with_on_stop(move || (cb.borrow_mut())());
        }
        if let Some(mode) = self.composer_approval_mode {
            composer = composer
                .with_approval_mode(mode)
                .with_approval_menu_open(self.composer_approval_menu_open.clone())
                .with_approval_menu_highlight(self.composer_approval_menu_highlight.clone());
            if let Some(cb) = self.on_select_approval_mode.clone() {
                composer =
                    composer.with_on_select_approval_mode(move |mode| (cb.borrow_mut())(mode));
            }
            // An empty/new conversation draws no ring: the indicator appears
            // only once the conversation has content, and both the main and
            // side-panel composers read this same transcript state.
            if self.context_indicator && !self.messages.is_empty() {
                let usage = self.context_usage.unwrap_or_else(|| {
                    ContextUsage::new(
                        self.usage_last_call
                            .map(|usage| usage.input)
                            .unwrap_or(0),
                        self.usage_context_window,
                        None,
                    )
                });
                composer = composer
                    .with_context_usage(usage)
                    .with_context_menu_open(self.context_menu_open.clone());
            }
        }
        if let Some(proposal) = self.composer_proposal.clone() {
            composer = composer
                .with_proposal(proposal)
                .with_proposal_selection(self.composer_proposal_selection.clone());
        }
        if let Some(cb) = self.on_command_decision.clone() {
            composer = composer.with_on_decision(move |outcome| (cb.borrow_mut())(outcome));
        }
        if let Some(cb) = self.on_select_model_item.clone() {
            composer = composer
                .with_model_menu(
                    self.composer_model_items.clone(),
                    self.composer_model_menu_open.clone(),
                    move |idx| (cb.borrow_mut())(idx),
                )
                .with_model_menu_index(self.composer_model_index.clone());
        }
        if let Some(cb) = self.on_select_harness_item.clone() {
            composer = composer.with_harness_menu(
                self.composer_harness_items.clone(),
                self.composer_harness_menu_open.clone(),
                move |idx| (cb.borrow_mut())(idx),
            );
            if let (Some(index), Some(highlight), Some(keyboard)) = (
                self.composer_harness_submenu_index.clone(),
                self.composer_harness_submenu_highlight.clone(),
                self.composer_harness_submenu_keyboard.clone(),
            ) {
                composer = composer.with_harness_submenu_state(index, highlight, keyboard);
            }
        }
        if let Some(cb) = self.on_select_dir_item.clone() {
            composer = composer.with_dir_menu(
                self.composer_dir_items.clone(),
                self.composer_dir_menu_open.clone(),
                move |idx| (cb.borrow_mut())(idx),
            );
            composer = composer.with_dir_menu_scroll(self.composer_dir_menu_scroll.clone());
            composer = composer.with_dir_menu_highlight(self.composer_dir_menu_highlight.clone());
        }
        if let Some(cb) = self.on_select_branch_item.clone() {
            composer = composer
                .with_branch_menu(
                    self.composer_branch_items.clone(),
                    self.composer_branch_menu_open.clone(),
                    move |idx| (cb.borrow_mut())(idx),
                )
                .with_branch_menu_highlight(self.composer_branch_menu_highlight.clone());
        }
        // The column tray the model control opens: the composer toggles it from
        // its footer and routes its keys, the band above the input draws it.
        if let Some(tray) = self.composer_model_tray.clone() {
            composer = composer.with_model_tray(tray);
        }
        // The slash-command menu: the draft is its query, so the host hands the
        // view the commands it matches and the view keeps the editor focused.
        composer = composer.with_slash_menu(
            self.composer_slash_items.clone(),
            self.composer_slash_index.clone(),
            self.composer_slash_dismissed.clone(),
        );
        if let Some(cb) = self.on_composer_slash_move.clone() {
            composer = composer.with_on_slash_move(move |index| (cb.borrow_mut())(index));
        }
        if let Some(cb) = self.on_composer_slash_accept.clone() {
            composer = composer.with_on_slash_accept(move |index| (cb.borrow_mut())(index));
        }
        if let Some(cb) = self.on_composer_slash_dismiss.clone() {
            composer = composer.with_on_slash_dismiss(move || (cb.borrow_mut())());
        }
        // Modal editing, when the user turned it on: the pane's own mode state
        // and the app's system clipboard for the `"+`/`"*` registers.
        if let Some(vim) = self.composer_vim.clone() {
            composer = composer.with_vim(vim);
        }
        // The clipboard is handed over whether or not modal editing is on: the
        // composer's own copy, cut and paste read it, and the vim registers are
        // the same handle when it is.
        if let Some(clipboard) = self.composer_clipboard.clone() {
            composer = composer.with_clipboard(clipboard);
        }
        let composer = composer.finish();
        // The rich input is a floating card, so it takes no rule of its own: it
        // is a content-sized child (not flex-grown) pinned to the bottom of the
        // pane, its textarea grows with the draft (capped) and the row under it
        // (the model) hugs the bottom, leaving the message transcript most of
        // the height. A read-only transcript (a sub-agent's child view) drops
        // it — the input belongs to another conversation.
        //
        // The pane's instructions are the strip above the input, the last row
        // of the content: they name the gestures the input under them answers,
        // and warp-new keeps them off the input's own rows. The build draws both
        // bands — the draft's commands, the model tray and the flat model list —
        // over the whole input block, above the strip: one slot, which the
        // draft's own command list holds while the draft is a command, the way
        // grok-build puts them over the prompt and not over the pane.
        if self.show_composer {
            // A card waiting on the user — a command to approve, or a question
            // to answer — puts its keys first: the command list, the
            // instruction strip and the rich input all stay away, so the card
            // is the pane's only typing surface. The turn-status row (with its
            // Stop) stays, because the turn is still in flight.
            let waiting = self.composer_proposal.is_some() || self.pending_ask.is_some();
            // The live turn-status row takes the instruction strip's old slot
            // while a turn is in flight — the waiting text is what the bar is
            // doing, and the row also carries the turn's Stop. An idle pane
            // pays no status height: the composer's own fixed row under the
            // card carries the hints now.
            // The turn-status row above the card is gone: its text was not
            // used, and Stop now lives in the composer's own footer while the
            // turn is in flight.
            // The command list is the one band that no longer takes a row in
            // this column. It is an overlay anchored above the composer: the
            // `ComposerOverlay` lays the composer out exactly as the closed
            // column does and queues the panel on the frame's last-painted
            // layer, so opening it neither shrinks the transcript nor moves the
            // composer (or the caret inside it). The model tray / flat list keep
            // their in-flow slot, and the draft's command list still wins it.
            let slash_panel = if waiting { None } else { self.slash_menu() };
            if !waiting && slash_panel.is_none() {
                if let Some(menu) = self.model_tray().or_else(|| self.model_menu()) {
                    column = column.with_child(menu);
                }
            }
            // The queued-messages card is the second anchored panel, directly
            // above the composer and taking its exact side edges: the queue is
            // an overlay too, so sending the first queued prompt does not move
            // the composer or reflow the transcript under it. The host owns
            // the collapse per conversation and every row action; the view
            // only draws the card.
            let compact_rest = self.composer_compact_rest
                && !self.composer_focused
                && !waiting
                && self.composer_value.borrow().is_empty()
                && self.composer_attachments.is_empty();
            let queue_panel = if self.queued_messages.is_empty() {
                None
            } else {
                let mut card = QueuedMessagesCard::new(self.queued_messages.clone())
                    .with_expanded(!self.queued_messages_collapsed)
                    .with_hover(Rc::clone(&self.queued_messages_hover))
                    .with_focus(Rc::clone(&self.queued_messages_focus));
                if let Some(callback) = self.on_toggle_queued_collapsed.clone() {
                    card = card.with_on_toggle(move || (callback.borrow_mut())());
                }
                if let Some(callback) = self.on_send_queued.clone() {
                    card = card.with_on_send(move |index| (callback.borrow_mut())(index));
                }
                if let Some(callback) = self.on_edit_queued.clone() {
                    card = card.with_on_edit(move |index| (callback.borrow_mut())(index));
                }
                if let Some(callback) = self.on_delete_queued.clone() {
                    card = card.with_on_delete(move |index| (callback.borrow_mut())(index));
                }
                Some(card.finish())
            };
            // No rule between the content and the card: the floating rich
            // input is the pane's bottom surface and the content simply ends
            // above it (the column's own `md` spacing is the only gap). The
            // shell pane's bar keeps its rule, where the shell's output and
            // the input are two surfaces of the same terminal.
            //
            // A waiting command or question hides the whole input: the card
            // above is the pane's only typing surface until the decision or
            // the answer settles it. The turn-status row stays as the mark
            // that the turn is suspended.
            if !waiting {
                // The draft's command list and the queued card are both
                // anchored panels over the input, stacked bottom-up: the queue
                // sits on the composer, the command list above it. Both ride
                // the frame's last-painted layer, so opening or closing either
                // leaves the composer rect and the transcript layout untouched.
                let has_panels = slash_panel.is_some() || queue_panel.is_some();
                let composer: Box<dyn Element> = if has_panels {
                    let mut overlay = ComposerOverlay::new(composer, None)
                        // The panels hang off the composer card by the shared
                        // popover gap, with the card's exact left/right edges.
                        .with_gap(popover::GAP)
                        .with_anchor_inset(crate::elements::COMPOSER_CARD_GUTTER)
                        .with_shared_state(self.composer_slash_overlay.clone());
                    if compact_rest {
                        overlay = overlay.with_anchored_width(
                            crate::elements::chat_composer::COMPACT_COMPOSER_MAX_PILL_WIDTH,
                        );
                    }
                    if let Some(panel) = queue_panel {
                        overlay = overlay.with_panel(panel);
                    }
                    if let Some(panel) = slash_panel {
                        overlay = overlay.with_panel(panel);
                    }
                    overlay.finish()
                } else {
                    composer
                };
                column = column.with_child(composer);
            }
        }

        // No outer padding: the content column and the composer fill the lane's
        // column and the composer pins flush to the bottom of the pane. The
        // `md` gap the chrome used to contribute to the column is this
        // container's own top padding, so the lane's background covers it too.
        let content: Box<dyn Element> = Container::new(column.finish())
            .with_background(Fill::Solid(app.theme.color(ColorToken::ContentBg)))
            .with_padding(EdgeInsets::new(
                0.0,
                if chrome.is_some() { spacing } else { 0.0 },
                0.0,
                0.0,
            ))
            .finish();
        // The pane's content column is what the content lane meters: the
        // transcript, the notice bands, the hint strip and the rich input are
        // centred inside the pane's own width, with the invisible draggable
        // edges at its sides. The chrome band above the lane — the pane's
        // topbar and its work dock — is outside it and spans the whole pane;
        // the lane starts below the chrome, so no lane handle covers the bar.
        let content: Box<dyn Element> = if self.content_lane {
            let mut lane = ContentLane::new(content)
                .with_preference(self.content_lane_pref)
                .with_dragging(self.content_lane_dragging)
                .with_drag_edge(self.content_lane_drag_edge);
            if let Some(cb) = self.on_content_lane_drag_start.clone() {
                lane = lane.with_on_drag_start(move |pointer_x, edge, base_width, column| {
                    (cb.borrow_mut())(pointer_x, edge, base_width, column)
                });
            }
            if let Some(cb) = self.on_content_lane_drag_move.clone() {
                lane = lane.with_on_drag_move(move |pointer_x| (cb.borrow_mut())(pointer_x));
            }
            if let Some(cb) = self.on_content_lane_drag_end.clone() {
                lane = lane.with_on_drag_end(move || (cb.borrow_mut())());
            }
            lane.finish()
        } else {
            content
        };
        // The left turn-dots rail is disabled for now (owner request); the
        // transcript keeps its full width and the rail stays in the codebase
        // for when it is re-enabled.
        let content: Box<dyn Element> = content;
        // The pane's tree: the full-width chrome band above the laned content
        // column. The chrome takes its own height (the bar's reserved height
        // and the dock's own); the lane fills the rest.
        let body: Box<dyn Element> = match chrome {
            Some(chrome) => Flex::column()
                .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
                .with_main_axis_size(MainAxisSize::Max)
                .with_child(chrome)
                .with_child(Expanded::new(content).finish())
                .finish(),
            None => content,
        };
        // The header floats above the transcript on its own layer: the tray the
        // dots open hangs over the messages below the bar, and an in-flow child
        // would be painted over by them. It is NOT inside the lane: it is laid
        // out with the full pane constraint and spans the whole pane, so it
        // never resizes with the content. The chrome above reserves the bar's
        // height (`header_height`), so the transcript still starts under it.
        let mut root = match self.header.take() {
            Some(header) => Stack::new()
                .with_children(vec![body])
                .with_overlay(header, Vector2F::zero())
                .finish(),
            None => body,
        };
        // The enlarged transcript photo preview sits on top of the whole pane
        // as a modal backdrop; its X, Escape and backdrop click close it.
        if let Some(path) = self.photo_preview.borrow().clone() {
            let close_cell = self.photo_preview.clone();
            let close = Rc::new(RefCell::new(move || {
                *close_cell.borrow_mut() = None;
            })) as Rc<RefCell<dyn FnMut()>>;
            let overlay = photo_lightbox(&path, app, close);
            root = Stack::new()
                .with_children(vec![root])
                .with_overlay(overlay, Vector2F::zero())
                .finish();
        }
        self.root = Some(root);
    }

    /// Advance every tool call in the transcript to the next fold. The
    /// transcript has no entry selection yet, so `e` advances them all; the
    /// header click is the per-call arm of the same toggle.
    pub(super) fn advance_tool_folds(&mut self) {
        let mut fold = self.tool_fold.borrow_mut();
        for message in self.messages.iter() {
            for (index, call) in message.tool_calls.iter().enumerate() {
                let key = tool_fold_key(call, index);
                let current = fold
                    .get(&key)
                    .copied()
                    .unwrap_or(call.default_display_mode());
                fold.insert(key, current.next());
            }
        }
    }

    /// Open the last folded row of the transcript: grok-build's Right arrow
    /// (`Action::Expand`), pointed at the newest row that can still open.
    ///
    /// The transcript tails the stream, so the row the user is looking at is
    /// the last one: a tool run folds into its aggregated header and opens on
    /// the first press, a member call that is still collapsed opens next, and
    /// a thinking row that already finished opens after that. Returns whether
    /// anything changed, so the host can tell an expansion from an idle key.
    pub(super) fn expand_latest_fold(&mut self) -> bool {
        let mut fold = self.tool_fold.borrow_mut();
        for message in self.messages.iter().rev() {
            let targets = tool_fold_targets(
                &message.tool_calls,
                &*fold,
                message.work_started_at.is_some() || message.work_summary.is_some(),
            );
            for target in targets.into_iter().rev() {
                match target {
                    ToolFoldTarget::Group { key, .. } => {
                        if fold.get(&key).copied() != Some(ToolDisplayMode::Expanded) {
                            fold.insert(key, ToolDisplayMode::Expanded);
                            return true;
                        }
                    }
                    ToolFoldTarget::Call { key, index } => {
                        let current = fold
                            .get(&key)
                            .copied()
                            .unwrap_or_else(|| message.tool_calls[index].default_display_mode());
                        if current != ToolDisplayMode::Expanded {
                            fold.insert(key, ToolDisplayMode::Expanded);
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    /// Close the last open row of the transcript: grok-build's Left arrow
    /// (`Action::Collapse`). It mirrors [`Self::expand_latest_fold`], so the two
    /// keys walk the same rows.
    pub(super) fn collapse_latest_fold(&mut self) -> bool {
        let mut fold = self.tool_fold.borrow_mut();
        for message in self.messages.iter().rev() {
            let targets = tool_fold_targets(
                &message.tool_calls,
                &*fold,
                message.work_started_at.is_some() || message.work_summary.is_some(),
            );
            for target in targets.into_iter().rev() {
                match target {
                    ToolFoldTarget::Group { key, .. } => {
                        if fold.get(&key).copied() == Some(ToolDisplayMode::Expanded) {
                            fold.insert(key, ToolDisplayMode::Collapsed);
                            return true;
                        }
                    }
                    ToolFoldTarget::Call { key, index } => {
                        let current = fold
                            .get(&key)
                            .copied()
                            .unwrap_or_else(|| message.tool_calls[index].default_display_mode());
                        if current != ToolDisplayMode::Collapsed {
                            fold.insert(key, ToolDisplayMode::Collapsed);
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
}

/// Every credential-request call on one message, in call order. Only the
/// request tool yields a card; ordinary calls are left to the tool row.
pub(super) fn credential_requests_for(message: &ChatMessage) -> Vec<CredentialRequest> {
    message
        .tool_calls
        .iter()
        .filter_map(CredentialRequest::from_tool_call)
        .collect()
}

#[cfg(test)]
mod rail_tests {
    use super::*;
    use crate::elements::ChatFragment;

    fn user(text: &str) -> ChatMessage {
        ChatMessage::new(ChatRole::User, vec![ChatFragment::text(text)])
    }

    fn assistant(text: &str) -> ChatMessage {
        ChatMessage::new(ChatRole::Assistant, vec![ChatFragment::text(text)])
    }

    /// 444/445/448: zero turns → zero markers; N user turns → N markers.
    #[test]
    fn the_rail_has_exactly_one_marker_per_real_user_turn() {
        assert!(turn_markers(&[]).is_empty());
        assert!(turn_markers(&[assistant("hello")]).is_empty());
        let messages = vec![
            user("first prompt"),
            assistant("reply"),
            user("second prompt"),
            assistant("reply"),
            user("third prompt"),
        ];
        let markers = turn_markers(&messages);
        assert_eq!(markers.len(), 3);
        assert_eq!(markers[0].label, "first prompt");
        assert_eq!(markers[2].label, "third prompt");
    }

    /// 446: marker fractions come from the painted turn offsets, not fixed
    /// scroll slots; the latest turn is the long segment and the active marker
    /// follows the scroll position.
    #[test]
    fn the_rail_plots_painted_turn_offsets_and_marks_the_active_turn() {
        let slots: Vec<TurnSlot> = (0..3)
            .map(|index| {
                Rc::new(RefCell::new(Some(TurnGeometry {
                    top: 100.0 + index as f32 * 200.0,
                    height: 80.0,
                })))
            })
            .collect();
        let mut rail = ScrollDotsRail::new(
            Rc::new(RefCell::new(ScrollState::default())),
            turn_markers(&[user("a"), user("b"), user("c")]),
            slots,
        );
        rail.size = Some(vec2f(800.0, 600.0));
        let fractions = rail.fractions();
        assert_eq!(fractions, vec![0.0, 0.5, 1.0]);
        assert_eq!(rail.long_index(), Some(2));
        assert_eq!(rail.active_indicator(&fractions), Some(0));
        assert!(rail.marker_y(1.0) > rail.marker_y(0.0));
    }

    /// 446/448: a long transcript groups its tail turns under one segment.
    #[test]
    fn many_turns_group_the_tail_under_one_long_segment() {
        let turns: Vec<ChatMessage> = (0..10)
            .map(|index| user(&format!("turn {index}")))
            .collect();
        let slots: Vec<TurnSlot> = (0..10)
            .map(|index| {
                Rc::new(RefCell::new(Some(TurnGeometry {
                    top: 100.0 + index as f32 * 80.0,
                    height: 60.0,
                })))
            })
            .collect();
        let mut rail = ScrollDotsRail::new(
            Rc::new(RefCell::new(ScrollState::default())),
            turn_markers(&turns),
            slots,
        );
        rail.size = Some(vec2f(800.0, 600.0));
        assert_eq!(rail.tail_group(), Some((7, 10)));
        let label = rail.group_label((7, 10));
        assert!(label.starts_with("3 turns · turn 7"), "{label}");
        assert!(label.ends_with("turn 9"), "{label}");
    }
}
