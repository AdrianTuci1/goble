//! The Chat Layout context indicator: an empty circular ring with a progress
//! arc. It is a reading, never a label — no text, percentage or tooltip — and
//! sits beside the composer's access-mode control while the Appearance →
//! Chat Layout option is enabled.
//!
//! The renderer has no arc primitive, so the ring follows the same approach as
//! [`RunningIndicator`](crate::elements::RunningIndicator): the track is a
//! circle stroked with the shared rounded-rect SDF and the progress arc is a
//! run of small round segments along the circumference, starting at twelve
//! o'clock and sweeping clockwise. The centre stays empty in every state.

use std::cell::RefCell;
use std::rc::Rc;

use crate::color::ColorU;
use crate::elements::chat_typography::chat_font;
use crate::elements::popover;
use crate::elements::{
    interactive::contains, AppContext, Axis, Border, Container, CrossAxisAlignment, EdgeInsets,
    Element, Empty, EventContext, Fill, Flex, LayoutContext, MainAxisAlignment, MainAxisSize,
    MenuClose, MenuId, MenuPointer, Padding, PaintContext, Point, ScrollState, Scrollable,
    SizeConstraint, Text,
};
use crate::event::DispatchedEvent;
use crate::geometry::{rectf, vec2f, RectF, Vector2F};
use crate::platform::text_atlas::FontWeight;
use crate::render::Renderer;
use crate::theme::ColorToken;
use goble_core::llm::ContextBreakdown;

/// The ring's diameter in logical points. It matches the 14 pt glyphs of the
/// composer's surrounding pills, so the footer reads as one optical size, and
/// the row's centre alignment keeps its optical centre on their line.
pub const CONTEXT_RING_SIZE: f32 = 14.0;

/// The ring's stroke thickness in logical points.
pub const CONTEXT_RING_STROKE: f32 = 1.5;

/// The extra press-target padding around the ring, in logical points. The
/// painted ring stays 14 pt; the hit target grows by 6 pt on every side so a
/// press near the small ring still toggles its popover.
pub const CONTEXT_RING_HIT_PAD: f32 = 6.0;

/// Expand a rectangle by `pad` on every side, for hit-testing only.
fn expand_hit_rect(rect: RectF, pad: f32) -> RectF {
    rectf(
        rect.min_x() - pad,
        rect.min_y() - pad,
        rect.width() + pad * 2.0,
        rect.height() + pad * 2.0,
    )
}

/// The track's opacity over the composer surface. It is visible in both dark
/// and light themes without competing with the progress arc.
const TRACK_ALPHA: u8 = 84;

/// How far along the ring the context window is, as a `0..=1` fraction.
///
/// The latest reported model call's prompt input is the context in use; the
/// model's configured window is the whole. Either half being unknown (no call
/// reported yet, or no configured context window) is honestly zero progress —
/// the empty ring — never an invented percentage.
pub fn context_usage_fraction(last_input: Option<u64>, context_window: Option<u64>) -> f32 {
    let (Some(used), Some(window)) = (last_input, context_window) else {
        return 0.0;
    };
    if window == 0 {
        return 0.0;
    }
    (used.min(window) as f32 / window as f32).clamp(0.0, 1.0)
}

/// An empty circle ring with a progress arc/segment in the accent colour.
pub struct ContextRing {
    progress: f32,
    size: f32,
    stroke: f32,
    /// The ink of the unfilled track and of the progress arc. `None` uses the
    /// theme's muted ink for the track and its live accent for the arc.
    track: Option<ColorToken>,
    progress_color: Option<ColorToken>,
    size_cache: Option<Vector2F>,
    origin: Option<Point>,
}

impl ContextRing {
    /// A ring showing `progress`, clamped to `0..=1`.
    pub fn new(progress: f32) -> Self {
        Self {
            progress: if progress.is_finite() {
                progress.clamp(0.0, 1.0)
            } else {
                0.0
            },
            size: CONTEXT_RING_SIZE,
            stroke: CONTEXT_RING_STROKE,
            track: None,
            progress_color: None,
            size_cache: None,
            origin: None,
        }
    }

    pub fn with_size(mut self, size: f32) -> Self {
        self.size = size.max(0.0);
        self
    }

    pub fn with_stroke(mut self, stroke: f32) -> Self {
        self.stroke = stroke.max(0.0);
        self
    }

    pub fn with_track_color(mut self, color: ColorToken) -> Self {
        self.track = Some(color);
        self
    }

    pub fn with_progress_color(mut self, color: ColorToken) -> Self {
        self.progress_color = Some(color);
        self
    }

    pub fn progress(&self) -> f32 {
        self.progress
    }

    pub fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for ContextRing {
    fn layout(
        &mut self,
        _constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        let size = vec2f(self.size, self.size);
        self.size_cache = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size_cache else { return };
        if size.x <= 0.0 || size.y <= 0.0 {
            return;
        }
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };
        let track_color = self
            .track
            .map(|token| app.theme.color(token))
            .unwrap_or_else(|| {
                let muted = app.theme.color(ColorToken::Muted);
                ColorU::new(muted.r, muted.g, muted.b, TRACK_ALPHA)
            });
        let progress_color = self
            .progress_color
            .map(|token| app.theme.color(token))
            .unwrap_or_else(|| app.theme.live_accent());
        paint_context_ring(
            renderer,
            origin,
            size,
            self.stroke,
            self.progress,
            track_color,
            progress_color,
        );
    }

    fn size(&self) -> Option<Vector2F> {
        self.size_cache
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

/// Paint the empty track ring and its progress arc at `origin`. Shared so the
/// element's tests and previews paint exactly the same geometry.
pub(crate) fn paint_context_ring(
    renderer: &mut Renderer,
    origin: Vector2F,
    size: Vector2F,
    stroke: f32,
    progress: f32,
    track_color: ColorU,
    progress_color: ColorU,
) {
    if size.x <= 0.0 || size.y <= 0.0 || stroke <= 0.0 {
        return;
    }
    let diameter = size.x.min(size.y);
    let stroke = stroke.min(diameter / 2.0);
    let box_size = vec2f(diameter, diameter);
    let rect = rectf(origin.x, origin.y, box_size.x, box_size.y);
    // The track is the full empty circle: stroked just inside the box's edge,
    // leaving the centre transparent.
    renderer.stroke_rect(rect, track_color, stroke, diameter / 2.0);
    let progress = if progress.is_finite() {
        progress.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if progress <= 0.0 {
        return;
    }
    if progress >= 1.0 {
        renderer.stroke_rect(rect, progress_color, stroke, diameter / 2.0);
        return;
    }
    // A full ring is drawn as a full stroke; a partial one sweeps clockwise
    // from twelve o'clock as overlapping round segments along the stroke's
    // centreline. The step is well under the cap diameter so the arc is
    // continuous at both 1x and 2x.
    let centre = vec2f(origin.x + diameter / 2.0, origin.y + diameter / 2.0);
    let radius = (diameter - stroke) / 2.0;
    if radius <= 0.0 {
        return;
    }
    let sweep = std::f32::consts::TAU * progress;
    let arc_len = radius * sweep;
    let step = (stroke * 0.35).max(0.25);
    let steps = (arc_len / step).ceil().max(2.0) as usize;
    let start = -std::f32::consts::FRAC_PI_2;
    for index in 0..=steps {
        let angle = start + sweep * index as f32 / steps as f32;
        let cx = centre.x + radius * angle.cos();
        let cy = centre.y + radius * angle.sin();
        renderer.fill_rounded_rect(
            rectf(cx - stroke / 2.0, cy - stroke / 2.0, stroke, stroke),
            progress_color,
            stroke / 2.0,
        );
    }
}

/// The context-usage popover's natural width, matching the reference card
/// (`min(264px, 100vw - 24px)`).
pub const CONTEXT_PANEL_WIDTH: f32 = 264.0;
/// The narrowest the popover shrinks to on a narrow composer.
pub const CONTEXT_PANEL_MIN_WIDTH: f32 = 200.0;
/// The fallback ceiling when the host did not publish a window size.
pub const CONTEXT_PANEL_MAX_HEIGHT: f32 = 320.0;
/// The shared popover hairline padding.
const CONTEXT_PANEL_PADDING: f32 = 12.0;
/// The gap under the header before the bar and under the bar before the rows.
const CONTEXT_BAR_TOP_GAP: f32 = 10.0;
const CONTEXT_BAR_BOTTOM_GAP: f32 = 12.0;
/// The thin progress bar's height.
const CONTEXT_BAR_HEIGHT: f32 = 4.0;
/// The gap between two adjacent bar segments.
const CONTEXT_BAR_SEGMENT_GAP: f32 = 1.0;
/// The reference's chart tints for the three breakdown buckets (DSH's
/// `--dsw-alias-chart-system`, `-tools` and `-messages`). They stay legible on
/// both the dark and light raised popover surfaces.
pub const CONTEXT_SYSTEM_COLOR: ColorU = ColorU::new(0xAD, 0xB2, 0xB8, 255);
pub const CONTEXT_TOOLS_COLOR: ColorU = ColorU::new(0xA7, 0x8B, 0xFA, 255);
pub const CONTEXT_MESSAGES_COLOR: ColorU = ColorU::new(0x4D, 0x93, 0xF8, 255);
/// The menu id the ring's popover registers with the window's open-menu
/// registry, so outside presses and Escape dismiss it and it paints topmost.
pub const CONTEXT_USAGE_MENU_ID: MenuId = "composer.context_usage";

thread_local! {
    static CONTEXT_USAGE_SCROLL: Rc<RefCell<ScrollState>> =
        Rc::new(RefCell::new(ScrollState::default()));
}

fn context_scroll() -> Rc<RefCell<ScrollState>> {
    CONTEXT_USAGE_SCROLL.with(Rc::clone)
}

fn reset_context_scroll() {
    context_scroll().borrow_mut().reset();
}

/// A conversation's latest context reading: the provider-reported prompt size
/// for the latest call, the model's configured window and the request's
/// estimated composition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ContextUsage {
    /// Prompt tokens the provider reported for the latest model call.
    pub used_tokens: u64,
    /// The model's configured context window, when known.
    pub context_window: Option<u64>,
    /// Estimated system/tools/messages composition of that request.
    pub breakdown: Option<ContextBreakdown>,
}

impl ContextUsage {
    pub fn new(
        used_tokens: u64,
        context_window: Option<u64>,
        breakdown: Option<ContextBreakdown>,
    ) -> Self {
        Self {
            used_tokens,
            context_window,
            breakdown,
        }
    }

    /// The `0..=1` fraction of the window in use.
    pub fn fraction(&self) -> f32 {
        context_usage_fraction(Some(self.used_tokens), self.context_window)
    }

    /// The rounded percentage of the window in use, when both halves are known.
    pub fn percent(&self) -> Option<u32> {
        let window = self.context_window.filter(|window| *window > 0)?;
        let used = self.used_tokens.min(window);
        Some(((used as f64 / window as f64) * 100.0).round().clamp(0.0, 100.0) as u32)
    }
}

/// Format a token count the way the context panel reads: plain below 1K, one
/// decimal for small thousands (`6.1K`, `9.3K`), whole thousands for large
/// ones (`515K`, `718K`) and `M` above a million (`1M`).
pub fn format_context_tokens(value: u64) -> String {
    fn scaled(candidate: f64) -> String {
        if candidate >= 100.0 {
            format!("{:.0}", candidate)
        } else {
            let rounded = (candidate * 10.0).round() / 10.0;
            if (rounded - rounded.round()).abs() < 1e-9 {
                format!("{:.0}", rounded)
            } else {
                format!("{:.1}", rounded)
            }
        }
    }
    if value < 1_000 {
        value.to_string()
    } else if value < 1_000_000 {
        format!("{}K", scaled(value as f64 / 1_000.0))
    } else {
        format!("{}M", scaled(value as f64 / 1_000_000.0))
    }
}

/// The thin segmented progress bar inside the context popover. Each segment is
/// a `(color, fraction of the full bar width)` pair; the remainder stays the
/// quiet track.
struct ContextMeterBar {
    segments: Vec<(ColorU, f32)>,
    track: ColorU,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl ContextMeterBar {
    fn new(segments: Vec<(ColorU, f32)>, track: ColorU) -> Self {
        Self {
            segments,
            track,
            size: None,
            origin: None,
        }
    }

    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for ContextMeterBar {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        let width = if constraint.max.x.is_finite() {
            constraint.max.x
        } else {
            constraint.min.x
        }
        .max(0.0);
        let size = vec2f(width, CONTEXT_BAR_HEIGHT);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, _app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size else { return };
        if size.x <= 0.0 {
            return;
        }
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };
        renderer.fill_rounded_rect(
            rectf(origin.x, origin.y, size.x, size.y),
            self.track,
            size.y / 2.0,
        );
        let segments: Vec<(ColorU, f32)> = self
            .segments
            .iter()
            .copied()
            .filter(|(_, width)| *width > 0.0)
            .collect();
        let count = segments.len();
        if count == 0 {
            return;
        }
        let mut x = origin.x;
        for (index, (color, fraction)) in segments.into_iter().enumerate() {
            let raw = (size.x * fraction.clamp(0.0, 1.0)).min(size.x - (x - origin.x));
            if raw <= 0.0 {
                continue;
            }
            let width = raw.max(2.0).min((origin.x + size.x) - x);
            if width <= 0.0 {
                break;
            }
            renderer.fill_rounded_rect(
                rectf(x, origin.y, width, size.y),
                color,
                1.0,
            );
            x += width;
            if index + 1 < count {
                x += CONTEXT_BAR_SEGMENT_GAP;
            }
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

fn context_panel_text(
    app: &AppContext,
    text: String,
    token: ColorToken,
    weight: FontWeight,
) -> Box<dyn Element> {
    Text::new(text)
        .with_theme_color(token, app)
        .with_font_family(chat_font(app))
        .with_font_size(12.0)
        .with_line_height(20.0 / 12.0)
        .with_weight(weight)
        .with_max_lines(1)
        .finish()
}

/// The context popover's content: the headline (`68% of context used` and
/// `~718K / 1M`), the thin segmented bar and the three breakdown rows with
/// colour swatches.
fn build_context_panel(usage: &ContextUsage, app: &AppContext) -> Box<dyn Element> {
    let percent = usage.percent().unwrap_or(0);
    let window = usage.context_window.filter(|window| *window > 0);
    let headline = match window {
        Some(_) => format!("{percent}% of context used"),
        None => "Context usage".to_string(),
    };
    let figures = match window {
        Some(window) => format!(
            "~{} / {}",
            format_context_tokens(usage.used_tokens),
            format_context_tokens(window)
        ),
        None => format!("~{}", format_context_tokens(usage.used_tokens)),
    };
    let header = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(8.0)
        .with_child(context_panel_text(
            app,
            headline,
            ColorToken::Muted,
            FontWeight::Medium,
        ))
        .with_child(context_panel_text(
            app,
            figures,
            ColorToken::Text,
            FontWeight::Medium,
        ))
        .finish();

    let fraction = usage.fraction();
    let mut segments = Vec::new();
    if let Some(breakdown) = usage.breakdown {
        let total = breakdown.total();
        if total > 0 && fraction > 0.0 {
            for (tokens, color) in [
                (breakdown.system_tokens, CONTEXT_SYSTEM_COLOR),
                (breakdown.tools_tokens, CONTEXT_TOOLS_COLOR),
                (breakdown.message_tokens, CONTEXT_MESSAGES_COLOR),
            ] {
                if tokens == 0 {
                    continue;
                }
                segments.push((color, fraction * tokens as f32 / total as f32));
            }
        }
    }
    if segments.is_empty() && fraction > 0.0 {
        segments.push((app.theme.live_accent(), fraction));
    }
    let bar = Padding::new(
        ContextMeterBar::new(segments, app.theme.color(ColorToken::Selected)).finish(),
        EdgeInsets::new(0.0, CONTEXT_BAR_TOP_GAP, 0.0, CONTEXT_BAR_BOTTOM_GAP),
    )
    .finish();

    let mut column = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_main_axis_size(MainAxisSize::Min)
        .with_child(header)
        .with_child(bar);

    if let Some(breakdown) = usage.breakdown {
        let rows = [
            (
                "System prompt",
                breakdown.system_tokens,
                CONTEXT_SYSTEM_COLOR,
            ),
            ("Tool definitions", breakdown.tools_tokens, CONTEXT_TOOLS_COLOR),
            ("Messages", breakdown.message_tokens, CONTEXT_MESSAGES_COLOR),
        ];
        let mut list = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_main_axis_size(MainAxisSize::Min);
        for (label, tokens, color) in rows {
            let swatch = Container::new(Empty::new().with_size(vec2f(8.0, 8.0)).finish())
                .with_background(Fill::Solid(color))
                .with_corner_radius(2.0)
                .finish();
            let left = Flex::row()
                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                .with_spacing(6.0)
                .with_child(swatch)
                .with_child(context_panel_text(
                    app,
                    label.to_string(),
                    ColorToken::Muted,
                    FontWeight::Regular,
                ))
                .finish();
            let value = context_panel_text(
                app,
                format!("~{}", format_context_tokens(tokens)),
                ColorToken::Text,
                FontWeight::Regular,
            );
            let row = Flex::row()
                .with_main_axis_size(MainAxisSize::Max)
                .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                .with_spacing(12.0)
                .with_child(left)
                .with_child(value)
                .finish();
            list = list.with_child(
                Padding::new(row, EdgeInsets::new(0.0, 2.0, 0.0, 2.0)).finish(),
            );
        }
        column = column.with_child(list.finish());
    }

    let scroll = Scrollable::new(column.finish(), Axis::Vertical)
        .with_state(context_scroll())
        .with_fit_content(true)
        .finish();
    let panel = Container::new(scroll)
        .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
        .with_border(
            Border::all(popover::BORDER).with_border_color(app.theme.color(ColorToken::Border)),
        )
        .with_corner_radius(popover::RADIUS)
        .with_padding(EdgeInsets::uniform(CONTEXT_PANEL_PADDING))
        .finish();
    ContextPanelProxy::new(panel, context_scroll()).finish()
}

/// The popover casing's own soft drop shadow plus a small scroll router so a
/// short window can still wheel through the rows. It is shared with the
/// top-layer painter and reported as the open menu's pointer target.
struct ContextPanelProxy {
    inner: Box<dyn Element>,
    scroll: Rc<RefCell<ScrollState>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl ContextPanelProxy {
    fn new(inner: Box<dyn Element>, scroll: Rc<RefCell<ScrollState>>) -> Self {
        Self {
            inner,
            scroll,
            size: None,
            origin: None,
        }
    }

    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }

    fn paint_shadow(&self, renderer: &mut Renderer, bounds: RectF) {
        for (expand, alpha) in [(6.0, 24u8), (3.5, 38), (1.5, 52)] {
            renderer.fill_rounded_rect(
                rectf(
                    bounds.min_x() - expand,
                    bounds.min_y() - expand + 2.0,
                    bounds.width() + expand * 2.0,
                    bounds.height() + expand * 2.0 + 2.0,
                ),
                ColorU::new(0, 0, 0, alpha),
                popover::RADIUS + expand,
            );
        }
    }
}

impl Element for ContextPanelProxy {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = self.inner.layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        if let Some(renderer) = ctx.renderer.as_mut() {
            self.paint_shadow(
                renderer,
                rectf(
                    origin.x,
                    origin.y,
                    self.size.unwrap_or_default().x,
                    self.size.unwrap_or_default().y,
                ),
            );
        }
        self.inner.paint(origin, ctx, app);
    }

    fn dispatch_event(
        &mut self,
        event: &DispatchedEvent,
        _ctx: &mut EventContext,
        _app: &AppContext,
    ) -> bool {
        match event {
            DispatchedEvent::MouseDown { .. }
            | DispatchedEvent::MouseUp { .. }
            | DispatchedEvent::MouseMove { .. } => self.bounds().is_some(),
            DispatchedEvent::Scroll { delta, precise, .. } => {
                let mut state = self.scroll.borrow_mut();
                if state.is_smooth() {
                    state.scroll_by_smooth(-delta.y, *precise);
                } else {
                    state.scroll_by(-delta.y);
                }
                true
            }
            _ => self.inner.dispatch_event(event, _ctx, _app),
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

/// The last painted hit rectangles of the context ring and its popover, shared
/// with the composer so a press on the ring or its panel never blurs the
/// editor underneath before the popover handles it.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ContextPopoverHit {
    pub(crate) trigger: Option<RectF>,
    pub(crate) panel: Option<RectF>,
}

impl ContextPopoverHit {
    pub(crate) fn trigger_contains(&self, point: Vector2F) -> bool {
        self.trigger.is_some_and(|bounds| contains(bounds, point))
    }

    pub(crate) fn panel_contains(&self, point: Vector2F) -> bool {
        self.panel.is_some_and(|bounds| contains(bounds, point))
    }
}

/// The composer ring's click-open usage popover. The ring is the trigger; the
/// panel hangs above it (flipping below in a short pane), is queued on the
/// frame's highest layer and registers with the window's open-menu registry so
/// an outside press, Escape or opening another menu dismisses it.
pub struct ContextRingPopover {
    trigger: Box<dyn Element>,
    usage: ContextUsage,
    open: Rc<RefCell<bool>>,
    panel: Option<Rc<RefCell<Box<dyn Element>>>>,
    panel_size: Option<Vector2F>,
    panel_rect: Option<RectF>,
    hit: Rc<RefCell<ContextPopoverHit>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl ContextRingPopover {
    pub fn new(trigger: Box<dyn Element>, usage: ContextUsage, open: Rc<RefCell<bool>>) -> Self {
        Self {
            trigger,
            usage,
            open,
            panel: None,
            panel_size: None,
            panel_rect: None,
            hit: Rc::new(RefCell::new(ContextPopoverHit::default())),
            size: None,
            origin: None,
        }
    }

    /// Share the painted hit rectangles with the harness composer that owns
    /// this ring.
    pub(crate) fn with_hit_state(mut self, hit: Rc<RefCell<ContextPopoverHit>>) -> Self {
        self.hit = hit;
        self
    }

    pub(crate) fn hit_state(&self) -> Rc<RefCell<ContextPopoverHit>> {
        Rc::clone(&self.hit)
    }

    pub fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }

    fn trigger_bounds(&self) -> Option<RectF> {
        self.bounds()
            .map(|bounds| expand_hit_rect(bounds, CONTEXT_RING_HIT_PAD))
    }

    fn close(&mut self) {
        *self.open.borrow_mut() = false;
        self.panel_rect = None;
        reset_context_scroll();
    }

    #[cfg(test)]
    fn scroll_top_for_test(&self) -> f32 {
        let scroll = context_scroll();
        let state = scroll.borrow();
        state.max_offset()
    }

    fn close_handle(&self) -> MenuClose {
        let open = Rc::clone(&self.open);
        Rc::new(RefCell::new(move || {
            *open.borrow_mut() = false;
            reset_context_scroll();
        }))
    }
}

impl Element for ContextRingPopover {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let trigger_size = self.trigger.layout(constraint, ctx, app);
        self.size = Some(trigger_size);
        self.panel = None;
        self.panel_size = None;
        self.panel_rect = None;
        if *self.open.borrow() {
            let panel: Rc<RefCell<Box<dyn Element>>> =
                Rc::new(RefCell::new(build_context_panel(&self.usage, app)));
            let mut available = if constraint.max.x.is_finite() {
                constraint.max.x
            } else {
                CONTEXT_PANEL_WIDTH
            };
            let mut max_height = CONTEXT_PANEL_MAX_HEIGHT;
            if let Some(window) = app.window_size() {
                available = available.min((window.x - popover::EDGE_MARGIN * 2.0).max(0.0));
                max_height = max_height
                    .min(popover::max_height(window.y))
                    .min((window.y - popover::EDGE_MARGIN * 2.0).max(0.0));
            }
            let width = available
                .max(CONTEXT_PANEL_MIN_WIDTH.min(available))
                .min(CONTEXT_PANEL_WIDTH)
                .max(0.0);
            let panel_size = panel.borrow_mut().layout(
                SizeConstraint::new(vec2f(width, 0.0), vec2f(width, max_height)),
                ctx,
                app,
            );
            self.panel_size = Some(panel_size);
            self.panel = Some(panel);
        }
        trigger_size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        self.trigger.paint(origin, ctx, app);
        let trigger_size = self.size.unwrap_or_default();
        let trigger_rect = rectf(origin.x, origin.y, trigger_size.x, trigger_size.y);
        let trigger_hit_rect = expand_hit_rect(trigger_rect, CONTEXT_RING_HIT_PAD);
        {
            let mut hit = self.hit.borrow_mut();
            hit.trigger = Some(trigger_hit_rect);
        }
        if !*self.open.borrow() {
            self.panel_rect = None;
            self.hit.borrow_mut().panel = None;
            return;
        }
        let (Some(panel), Some(panel_size), Some(_trigger_size)) =
            (self.panel.as_ref(), self.panel_size, self.size)
        else {
            self.panel_rect = None;
            self.hit.borrow_mut().panel = None;
            return;
        };
        let gap = popover::GAP;
        let at = match app.window_size() {
            Some(window) => {
                let placed = popover::place_with_margin(
                    trigger_rect,
                    panel_size,
                    rectf(0.0, 0.0, window.x, window.y),
                    popover::PlacementSide::Above,
                    popover::PlacementAlign::Start,
                    gap,
                    popover::EDGE_MARGIN,
                );
                vec2f(placed.rect.min_x(), placed.rect.min_y())
            }
            None => {
                let mut at = vec2f(origin.x, origin.y - panel_size.y - gap);
                if at.y < popover::EDGE_MARGIN {
                    at.y = origin.y + trigger_size.y + gap;
                }
                at
            }
        };
        let panel_rect = rectf(at.x, at.y, panel_size.x, panel_size.y);
        self.panel_rect = Some(panel_rect);
        self.hit.borrow_mut().panel = Some(panel_rect);
        if app.open_menus.id() != Some(CONTEXT_USAGE_MENU_ID) {
            app.open_menus
                .open(CONTEXT_USAGE_MENU_ID, self.close_handle());
        }
        app.open_menus.report(
            CONTEXT_USAGE_MENU_ID,
            self.close_handle(),
            vec![panel_rect],
            MenuPointer::Paint,
        );
        app.open_menus
            .report_pointer_target(CONTEXT_USAGE_MENU_ID, Rc::clone(panel));
        app.open_menus
            .report_anchor(CONTEXT_USAGE_MENU_ID, trigger_hit_rect);
        app.hover_chips
            .borrow_mut()
            .push_top_shared(at, Rc::clone(panel));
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
        _ctx: &mut EventContext,
        _app: &AppContext,
    ) -> bool {
        let Some(trigger_bounds) = self.trigger_bounds() else {
            return false;
        };
        let position = match event {
            DispatchedEvent::MouseDown { position, .. }
            | DispatchedEvent::MouseUp { position, .. }
            | DispatchedEvent::MouseMove { position } => Some(*position),
            _ => None,
        };
        let inside_trigger = position.is_some_and(|point| contains(trigger_bounds, point));
        let inside_panel = position.is_some_and(|point| {
            self.panel_rect
                .is_some_and(|bounds| contains(bounds, point))
        });

        match event {
            DispatchedEvent::MouseDown { button, .. } if inside_trigger => {
                // Toggle on the press itself: the composer rebuilds every
                // frame, so waiting for the release loses the toggle when the
                // rebuilt element no longer remembers the press. The expanded
                // ring hit target also lets a press near the ring open it.
                if *button == crate::event::BUTTON_PRIMARY {
                    let now_open = !*self.open.borrow();
                    *self.open.borrow_mut() = now_open;
                    if !now_open {
                        self.panel_rect = None;
                        reset_context_scroll();
                    }
                    true
                } else {
                    false
                }
            }
            DispatchedEvent::MouseUp { button, .. } if inside_trigger => {
                // The press already toggled; consume its release so it never
                // falls through to the editor underneath.
                *button == crate::event::BUTTON_PRIMARY
            }
            DispatchedEvent::MouseDown { .. }
            | DispatchedEvent::MouseUp { .. }
            | DispatchedEvent::MouseMove { .. }
                if inside_panel =>
            {
                true
            }
            DispatchedEvent::MouseDown { button, .. } => {
                if *self.open.borrow() && *button == crate::event::BUTTON_PRIMARY {
                    self.close();
                }
                false
            }
            DispatchedEvent::MouseUp { .. } => false,
            DispatchedEvent::KeyDown { key, modifiers }
                if *self.open.borrow()
                    && key == "Escape"
                    && !modifiers.ctrl
                    && !modifiers.command
                    && !modifiers.alt =>
            {
                self.close();
                true
            }
            DispatchedEvent::Scroll {
                delta,
                precise,
                position,
            } if *self.open.borrow() => {
                let on_panel = position.is_none_or(|point| {
                    self.panel_rect
                        .is_some_and(|bounds| contains(bounds, point))
                });
                if !on_panel {
                    self.close();
                    return false;
                }
                let scroll = context_scroll();
                let mut state = scroll.borrow_mut();
                if state.is_smooth() {
                    state.scroll_by_smooth(-delta.y, *precise);
                } else {
                    state.scroll_by(-delta.y);
                }
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::vec2f;
    use crate::render::{RenderCommand, Renderer};
    use crate::theme::Theme;

    fn paint(progress: f32, theme: Theme) -> (Vec<RenderCommand>, AppContext) {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let mut ring: Box<dyn Element> = ContextRing::new(progress).finish();
        let size = ring.layout(
            SizeConstraint::loose(vec2f(100.0, 100.0)),
            &mut LayoutContext::default(),
            &app,
        );
        assert_eq!(size, vec2f(CONTEXT_RING_SIZE, CONTEXT_RING_SIZE));
        let mut ctx = PaintContext::new(Renderer::new());
        ring.paint(vec2f(10.0, 20.0), &mut ctx, &app);
        let commands = ctx
            .renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default();
        (commands, app)
    }

    fn strokes(commands: &[RenderCommand]) -> Vec<(crate::geometry::RectF, ColorU, f32, f32)> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::StrokeRect {
                    rect,
                    color,
                    width,
                    corner_radius,
                } => Some((*rect, *color, *width, *corner_radius)),
                _ => None,
            })
            .collect()
    }

    fn progress_segments(commands: &[RenderCommand]) -> Vec<crate::geometry::RectF> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect { rect, .. } => Some(*rect),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_empty_ring_is_a_centred_stroked_circle_with_no_text() {
        let (commands, _) = paint(0.0, Theme::dark());
        let track = strokes(&commands);
        assert_eq!(track.len(), 1, "only the empty track is stroked");
        let (rect, _, width, radius) = track[0];
        assert_eq!((rect.min_x(), rect.min_y()), (10.0, 20.0));
        assert_eq!(
            (rect.width(), rect.height()),
            (CONTEXT_RING_SIZE, CONTEXT_RING_SIZE)
        );
        assert_eq!(width, CONTEXT_RING_STROKE);
        assert_eq!(radius, CONTEXT_RING_SIZE / 2.0, "the track is a circle");
        assert!(progress_segments(&commands).is_empty());
        assert!(
            !commands
                .iter()
                .any(|command| matches!(command, RenderCommand::DrawText { .. })),
            "the ring never draws text or a percentage"
        );
    }

    #[test]
    fn progress_is_a_segment_along_the_ring_between_quarter_and_full() {
        let (quarter, _) = paint(0.25, Theme::dark());
        let (half, _) = paint(0.5, Theme::dark());
        let (full, _) = paint(1.0, Theme::dark());
        let quarter_len = progress_segments(&quarter).len();
        let half_len = progress_segments(&half).len();
        assert!(quarter_len >= 2, "a quarter still draws a visible arc");
        assert!(half_len > quarter_len, "half fills more of the ring");
        assert_eq!(strokes(&quarter).len(), 1, "the track is still stroked");
        assert_eq!(strokes(&half).len(), 1);
        assert_eq!(
            strokes(&full).len(),
            2,
            "a full ring is a second full stroke"
        );
        assert!(progress_segments(&full).is_empty());
        // The segments stay inside the ring's own 14 pt box.
        for rect in progress_segments(&half) {
            assert!(rect.min_x() >= 10.0 - 0.01 && rect.max_x() <= 24.0 + 0.01);
            assert!(rect.min_y() >= 20.0 - 0.01 && rect.max_y() <= 34.0 + 0.01);
        }
    }

    #[test]
    fn dark_and_light_draw_the_track_and_progress_in_their_own_inks() {
        for theme in [Theme::dark(), Theme::light()] {
            let (commands, app) = paint(0.6, theme);
            let track = strokes(&commands)[0];
            let segment = progress_segments(&commands)[0];
            let progress_color = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::FillRect { color, .. } => Some(*color),
                    _ => None,
                })
                .expect("a progress segment is painted");
            assert_ne!(track.1, progress_color, "track and arc are distinct inks");
            assert_eq!(progress_color, app.theme.live_accent());
            assert_ne!(
                progress_color,
                app.theme.color(ColorToken::Muted),
                "progress is not muted ink"
            );
            assert!((segment.width() - CONTEXT_RING_STROKE).abs() < 0.01);
        }
    }

    #[test]
    fn context_usage_fraction_is_honest_about_unknowns() {
        assert_eq!(context_usage_fraction(None, Some(100)), 0.0);
        assert_eq!(context_usage_fraction(Some(50), None), 0.0);
        assert_eq!(context_usage_fraction(Some(50), Some(0)), 0.0);
        assert_eq!(context_usage_fraction(Some(25), Some(100)), 0.25);
        assert_eq!(context_usage_fraction(Some(150), Some(100)), 1.0);
    }

    fn sample_usage() -> ContextUsage {
        ContextUsage::new(
            718_000,
            Some(1_048_576),
            Some(ContextBreakdown {
                system_tokens: 6_100,
                tools_tokens: 9_300,
                message_tokens: 515_000,
            }),
        )
    }

    fn paint_popover(
        theme: Theme,
        usage: ContextUsage,
        open: bool,
        window: Option<Vector2F>,
    ) -> (Vec<RenderCommand>, AppContext, Rc<RefCell<bool>>, Option<RectF>) {
        let mut app = AppContext {
            theme,
            ..AppContext::default()
        };
        if let Some(window) = window {
            app.set_window_size(window);
        }
        let flag = Rc::new(RefCell::new(open));
        let mut popover = ContextRingPopover::new(
            ContextRing::new(usage.fraction()).finish(),
            usage,
            flag.clone(),
        );
        let _ = popover.layout(
            SizeConstraint::loose(vec2f(720.0, 640.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        popover.paint(vec2f(300.0, 500.0), &mut ctx, &app);
        let mut layer = crate::elements::HoverChipLayer::new();
        let _ = layer.layout(
            SizeConstraint::loose(vec2f(720.0, 640.0)),
            &mut LayoutContext::default(),
            &app,
        );
        layer.paint(vec2f(0.0, 0.0), &mut ctx, &app);
        let commands = ctx
            .renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default();
        (commands, app, flag, popover.panel_rect)
    }

    fn texts(commands: &[RenderCommand]) -> Vec<String> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_context_popover_reads_the_reference_header_rows_and_proportions() {
        for theme in [Theme::dark(), Theme::light()] {
            let (commands, app, _flag, panel_rect) =
                paint_popover(theme.clone(), sample_usage(), true, Some(vec2f(800.0, 600.0)));
            let drawn = texts(&commands);
            assert!(
                drawn.iter().any(|text| text == "68% of context used"),
                "the exact headline is drawn in {}: {drawn:?}",
                theme.name
            );
            assert!(
                drawn.iter().any(|text| text == "~718K / 1M"),
                "the used/window figures are drawn in {}: {drawn:?}",
                theme.name
            );
            for label in ["System prompt", "Tool definitions", "Messages"] {
                assert!(
                    drawn.iter().any(|text| text == label),
                    "row {label:?} is drawn in {}: {drawn:?}",
                    theme.name
                );
            }
            for value in ["~6.1K", "~9.3K", "~515K"] {
                assert!(
                    drawn.iter().any(|text| text == value),
                    "row value {value:?} is drawn in {}: {drawn:?}",
                    theme.name
                );
            }

            // The bar has one colored slice per nonempty breakdown bucket, and
            // the same tints appear as the three review swatches.
            let mut bar_widths = Vec::new();
            for (tokens, color) in [
                (6_100u64, CONTEXT_SYSTEM_COLOR),
                (9_300, CONTEXT_TOOLS_COLOR),
                (515_000, CONTEXT_MESSAGES_COLOR),
            ] {
                let bar = commands
                    .iter()
                    .filter_map(|command| match command {
                        RenderCommand::FillRect {
                            rect, color: drawn, ..
                        } if *drawn == color && (rect.height() - CONTEXT_BAR_HEIGHT).abs() < 0.01 => {
                            Some(rect.width())
                        }
                        _ => None,
                    })
                    .next()
                    .unwrap_or_else(|| {
                        panic!("bar segment for {tokens} tokens is painted in {}", theme.name)
                    });
                bar_widths.push(bar);
            }
            assert!(
                bar_widths[0] > 0.0 && bar_widths[1] > 0.0 && bar_widths[2] > bar_widths[1],
                "messages dominate the composition bar ({})",
                theme.name
            );
            for color in [
                CONTEXT_SYSTEM_COLOR,
                CONTEXT_TOOLS_COLOR,
                CONTEXT_MESSAGES_COLOR,
            ] {
                let swatch = commands.iter().any(|command| match command {
                    RenderCommand::FillRect {
                        rect,
                        color: drawn,
                        corner_radius,
                    } if *drawn == color
                        && (rect.width() - 8.0).abs() < 0.01
                        && (rect.height() - 8.0).abs() < 0.01
                        && (*corner_radius - 2.0).abs() < 0.01 =>
                    {
                        true
                    }
                    _ => false,
                });
                assert!(swatch, "the breakdown has its colour swatch in {}", theme.name);
            }

            // The popover casing is the shared raised surface with the shared
            // border radius, and sits above the trigger.
            assert!(
                commands.iter().any(|command| matches!(
                    command,
                    RenderCommand::FillRect { rect, color, corner_radius }
                        if *color == app.theme.color(ColorToken::SurfaceRaised)
                            && (*corner_radius - popover::RADIUS).abs() < 0.01
                            && (rect.width() - CONTEXT_PANEL_WIDTH).abs() < 0.01
                )),
                "the panel uses the app-standard popover casing in {}",
                theme.name
            );
            let rect = panel_rect.expect("the open panel was placed");
            assert!(
                rect.max_y() <= 500.0 - popover::GAP + 0.01,
                "the panel anchors above the ring in {}: {rect:?}",
                theme.name
            );
        }
    }

    #[test]
    fn the_context_popover_proportions_follow_real_breakdown_shares_at_low_and_high_usage() {
        let breakdown = ContextBreakdown {
            system_tokens: 6_100,
            tools_tokens: 9_300,
            message_tokens: 515_000,
        };
        let low = ContextUsage::new(32_000, Some(128_000), Some(breakdown));
        let high = ContextUsage::new(118_000, Some(128_000), Some(breakdown));
        let bar_total = |usage: ContextUsage, theme: Theme| -> f32 {
            let (commands, _app, _flag, _rect) =
                paint_popover(theme, usage, true, Some(vec2f(800.0, 600.0)));
            commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::FillRect {
                        rect, color, ..
                    } if [
                        CONTEXT_SYSTEM_COLOR,
                        CONTEXT_TOOLS_COLOR,
                        CONTEXT_MESSAGES_COLOR,
                    ]
                    .contains(color)
                        && (rect.height() - CONTEXT_BAR_HEIGHT).abs() < 0.01 =>
                    {
                        Some(rect.width())
                    }
                    _ => None,
                })
                .sum()
        };
        for theme in [Theme::dark(), Theme::light()] {
            let low_width = bar_total(low, theme.clone());
            let high_width = bar_total(high, theme);
            assert!(
                high_width > low_width * 3.0,
                "the filled bar length follows occupancy: low {low_width}, high {high_width}"
            );
        }
        assert_eq!(format_context_tokens(32_000), "32K");
        assert_eq!(format_context_tokens(6_100), "6.1K");
        assert_eq!(format_context_tokens(9_300), "9.3K");
        assert_eq!(format_context_tokens(515_000), "515K");
        assert_eq!(format_context_tokens(1_048_576), "1M");
    }

    #[test]
    fn a_zero_usage_context_popover_draws_an_empty_bar_and_no_rows_without_a_breakdown() {
        let usage = ContextUsage::new(0, Some(128_000), None);
        let (commands, _app, _flag, _rect) =
            paint_popover(Theme::dark(), usage, true, Some(vec2f(800.0, 600.0)));
        let drawn = texts(&commands);
        assert!(drawn.iter().any(|text| text == "0% of context used"));
        assert!(drawn.iter().any(|text| text == "~0 / 128K"));
        assert!(!drawn.iter().any(|text| text == "System prompt"));
        let painted_segments = commands.iter().filter(|command| matches!(
            command,
            RenderCommand::FillRect { rect, color, .. }
                if *color == CONTEXT_SYSTEM_COLOR
                    || *color == CONTEXT_TOOLS_COLOR
                    || *color == CONTEXT_MESSAGES_COLOR
                    && (rect.height() - CONTEXT_BAR_HEIGHT).abs() < 0.01
        )).count();
        assert_eq!(painted_segments, 0, "an empty context draws no filled segment");
    }

    #[test]
    fn the_context_popover_toggles_closes_on_outside_press_and_escape() {
        let app = AppContext::default();
        let flag = Rc::new(RefCell::new(false));
        let mut popover = ContextRingPopover::new(
            ContextRing::new(sample_usage().fraction()).finish(),
            sample_usage(),
            flag.clone(),
        );
        let _ = popover.layout(
            SizeConstraint::loose(vec2f(720.0, 640.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        // Position the trigger at (300, 500); its 14 pt box centers at (307, 507)
        // and its expanded hit target reaches (294..320, 494..520).
        popover.paint(vec2f(300.0, 500.0), &mut ctx, &app);
        let mut event_ctx = EventContext;
        let trigger_at = vec2f(307.0, 507.0);
        let padded_edge = vec2f(307.0, 518.0);
        assert!(popover.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: trigger_at,
                button: crate::event::BUTTON_PRIMARY,
            },
            &mut event_ctx,
            &app
        ));
        assert!(
            *flag.borrow(),
            "the press itself opens the popover, before any release"
        );
        assert!(popover.dispatch_event(
            &DispatchedEvent::MouseUp {
                position: trigger_at,
                button: crate::event::BUTTON_PRIMARY,
            },
            &mut event_ctx,
            &app
        ));
        assert!(
            *flag.borrow(),
            "the release after a press is consumed without toggling closed"
        );

        // A press on the expanded ~6 pt pad outside the painted ring toggles
        // the same way, so the small ring is not the only hit target.
        assert!(popover.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: padded_edge,
                button: crate::event::BUTTON_PRIMARY,
            },
            &mut event_ctx,
            &app
        ));
        assert!(!*flag.borrow(), "the padded hit target toggles it closed");
        assert!(popover.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: padded_edge,
                button: crate::event::BUTTON_PRIMARY,
            },
            &mut event_ctx,
            &app
        ));
        assert!(*flag.borrow(), "and back open on another press");

        // Rebuild and paint with the panel open so its bounds exist.
        let relayout = |popover: &mut ContextRingPopover| {
            let _ = popover.layout(
                SizeConstraint::loose(vec2f(720.0, 640.0)),
                &mut LayoutContext::default(),
                &app,
            );
            let mut ctx = PaintContext::new(Renderer::new());
            popover.paint(vec2f(300.0, 500.0), &mut ctx, &app);
        };
        relayout(&mut popover);
        let panel = popover.panel_rect.expect("open panel rect");
        let inside_panel = vec2f(panel.min_x() + 10.0, panel.min_y() + 10.0);
        let inside_handled = popover.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: inside_panel,
                button: crate::event::BUTTON_PRIMARY,
            },
            &mut event_ctx,
            &app,
        );
        assert!(
            inside_handled && *flag.borrow(),
            "a press inside the panel is the panel's and keeps it open"
        );
        let escape_handled = popover.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "Escape".to_string(),
                modifiers: crate::event::ModifiersState::default(),
            },
            &mut event_ctx,
            &app,
        );
        assert!(
            escape_handled && !*flag.borrow(),
            "Escape closes the popover"
        );
        *flag.borrow_mut() = true;
        relayout(&mut popover);
        popover.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: vec2f(10.0, 10.0),
                button: crate::event::BUTTON_PRIMARY,
            },
            &mut event_ctx,
            &app,
        );
        assert!(!*flag.borrow(), "an outside primary press closes the popover");
    }

    #[test]
    fn a_short_window_caps_the_panel_and_a_wheel_scrolls_its_rows() {
        let mut app = AppContext::default();
        app.set_window_size(vec2f(400.0, 110.0));
        let usage = sample_usage();
        let flag = Rc::new(RefCell::new(true));
        let mut popover = ContextRingPopover::new(
            ContextRing::new(usage.fraction()).finish(),
            usage,
            flag.clone(),
        );
        let _ = popover.layout(
            SizeConstraint::loose(vec2f(360.0, 100.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        popover.paint(vec2f(40.0, 80.0), &mut ctx, &app);
        let panel = popover.panel_rect.expect("capped panel is placed");
        assert!(
            panel.height() <= 110.0 - popover::EDGE_MARGIN * 2.0 + 0.01,
            "the panel stays inside a short window: {panel:?}"
        );
        let c = popover.scroll_top_for_test();
        assert!(
            c > 0.0,
            "the panel's content overflows the capped viewport so it can scroll"
        );
        reset_context_scroll();
        let before = context_scroll().borrow().offset();
        let inside = vec2f(panel.min_x() + 10.0, panel.min_y() + 10.0);
        let handled = popover.dispatch_event(
            &DispatchedEvent::Scroll {
                delta: vec2f(0.0, -24.0),
                precise: false,
                position: Some(inside),
            },
            &mut EventContext,
            &app,
        );
        assert!(handled);
        let after = context_scroll().borrow().offset();
        assert!(
            after > before,
            "a wheel inside the panel scrolls its content: {before} -> {after}"
        );
        reset_context_scroll();
    }
}
