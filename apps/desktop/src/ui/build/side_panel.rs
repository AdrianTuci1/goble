use std::cell::RefCell;
use std::rc::Rc;

use goble_ui::elements::interactive::contains;
use goble_ui::elements::{
    AppContext, Element, EventContext, LayoutContext, PaintContext, Point, SizeConstraint,
};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::{rectf, RectF, Vector2F};
use goble_ui::platform::CursorKind;
use goble_ui::theme::ColorToken;
use goble_ui::vec2f;

/// The invisible grab band centred on the shared main/side-panel boundary:
/// four points on each side, like the sidebar's resize band.
const SIDE_SPLIT_HANDLE_HALF: f32 = 4.0;
/// Each card keeps at least this width when the content area is wide enough to
/// give both sides their minimum.
const SIDE_SPLIT_MIN_CARD_WIDTH: f32 = 320.0;
/// The ratio range the split can be dragged to, before the per-card minimum is
/// applied for the current content width.
const SIDE_SPLIT_MIN_RATIO: f32 = 0.25;
const SIDE_SPLIT_MAX_RATIO: f32 = 0.75;

/// Resolve the side panel's share of `content_width`, with the width-aware
/// minimum applied on top of the `0.25..=0.75` ratio range.
pub(crate) fn resolved_side_split_ratio(ratio: f32, content_width: f32) -> f32 {
    let ratio = if ratio.is_finite() { ratio } else { 0.5 }
        .clamp(SIDE_SPLIT_MIN_RATIO, SIDE_SPLIT_MAX_RATIO);
    if !content_width.is_finite() || content_width <= 0.0 {
        return ratio;
    }
    // When both cards can keep the minimum, bound the ratio so neither can be
    // dragged below it. On a content area too narrow for both, the ratio range
    // above is the only bound.
    if content_width >= 2.0 * SIDE_SPLIT_MIN_CARD_WIDTH {
        let min_ratio = SIDE_SPLIT_MIN_CARD_WIDTH / content_width;
        ratio.clamp(min_ratio, 1.0 - min_ratio)
    } else {
        ratio
    }
}

/// The floating mini composer belongs to the FULLSCREEN side panel, not to a
/// narrow main pane. The panel expands over the workspace surface (the
/// maximized-side-panel mode) and the composer overlays the panel content; the
/// main composer keeps its normal card whenever the main pane is visible.
/// [`panel_composer::fullscreen_panel_composer_visible`] owns the exact
/// condition (open, maximized, content tab rather than the Agent tab).

type SideSplitMoveHandler = Option<Rc<RefCell<dyn FnMut(f32)>>>;
type SideSplitEndHandler = Option<Rc<RefCell<dyn FnMut()>>>;

/// The main card and the right side panel side by side, at widths derived from
/// the measured content width and `ratio` (not two equal `Expanded` halves),
/// with both cards filling the row's whole height. The shared boundary carries
/// an invisible resize band; no rule or gutter is painted there, so the two
/// cards' own casings remain the only edge.
pub(crate) struct SideSplitLayout {
    main: Box<dyn Element>,
    panel: Box<dyn Element>,
    ratio: f32,
    /// The live `0..=1` fraction of the committed split share, used by the
    /// side panel's opening/closing animation. `1` is the settled open width.
    side_fraction: f32,
    dragging: bool,
    on_drag_start: Option<Rc<RefCell<dyn FnMut()>>>,
    on_drag_move: SideSplitMoveHandler,
    on_drag_end: SideSplitEndHandler,
    size: Option<Vector2F>,
    origin: Option<Point>,
    main_width: f32,
}

impl SideSplitLayout {
    pub(super) fn new(main: Box<dyn Element>, panel: Box<dyn Element>, ratio: f32) -> Self {
        Self {
            main,
            panel,
            ratio,
            side_fraction: 1.0,
            dragging: false,
            on_drag_start: None,
            on_drag_move: None,
            on_drag_end: None,
            size: None,
            origin: None,
            main_width: 0.0,
        }
    }

    /// Scale the side panel's committed share by the live animation fraction:
    /// `0` is fully closed, `1` is the width the split ratio gives it.
    pub(super) fn with_side_fraction(mut self, fraction: f32) -> Self {
        self.side_fraction = fraction.clamp(0.0, 1.0);
        self
    }

    pub(super) fn with_dragging(mut self, dragging: bool) -> Self {
        self.dragging = dragging;
        self
    }

    pub(super) fn with_on_drag_start<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_drag_start = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub(super) fn with_on_drag_move<F: FnMut(f32) + 'static>(mut self, callback: F) -> Self {
        self.on_drag_move = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub(super) fn with_on_drag_end<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_drag_end = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub(super) fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }

    /// The resize band, in absolute window coordinates, centred on the shared
    /// boundary so it is four points either side of it.
    fn handle_bounds(&self) -> Option<RectF> {
        let origin = self.origin?;
        let size = self.size?;
        Some(rectf(
            origin.x() + self.main_width - SIDE_SPLIT_HANDLE_HALF,
            origin.y(),
            SIDE_SPLIT_HANDLE_HALF * 2.0,
            size.y,
        ))
    }

    /// Resolve a pointer x to a side-panel ratio of the measured content
    /// width, clamped to the ratio range and the two cards' minimum widths.
    fn ratio_at(&self, pointer_x: f32) -> f32 {
        let Some(origin) = self.origin else {
            return self.ratio;
        };
        let Some(size) = self.size else {
            return self.ratio;
        };
        if size.x <= 0.0 {
            return self.ratio;
        }
        // The boundary sits at `origin.x + size.x * (1 - side_ratio)`: the
        // side panel is the trailing half. A pointer dragging right must
        // therefore shrink the side share so the boundary follows the cursor.
        resolved_side_split_ratio(1.0 - (pointer_x - origin.x()) / size.x, size.x)
    }

    fn request_cursor(&self, ctx: &PaintContext, app: &AppContext) {
        let over_handle = ctx.cursor_inside
            && self
                .handle_bounds()
                .is_some_and(|bounds| contains(bounds, ctx.cursor_position));
        // `CursorKind` has the platform's horizontal resize arrow (`EwResize`,
        // the col-resize cursor); there is no separate `ColResize` variant.
        if self.dragging || over_handle {
            app.window_control.set_cursor(CursorKind::EwResize);
        }
    }
}

impl Element for SideSplitLayout {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let width = constraint.max.x.max(0.0);
        let height = constraint.max.y.max(0.0);
        let side_width = width * resolved_side_split_ratio(self.ratio, width) * self.side_fraction;
        let main_width = (width - side_width).max(0.0);
        // Tight constraints on both axes: the two cards share one top and one
        // bottom edge and fill the row, so neither casing has vertical padding
        // the other lacks.
        let _ = self.main.layout(
            SizeConstraint::new(vec2f(main_width, height), vec2f(main_width, height)),
            ctx,
            app,
        );
        let _ = self.panel.layout(
            SizeConstraint::new(vec2f(side_width, height), vec2f(side_width, height)),
            ctx,
            app,
        );
        self.main_width = main_width;
        let size = vec2f(width, height);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        // The panels are flat: no spacing, no casing. The shell's surface is
        // drawn around both; the only separation between them is the one
        // hairline painted over their shared edge below.
        self.main.paint(origin, ctx, app);
        self.panel
            .paint(origin + vec2f(self.main_width, 0.0), ctx, app);
        if let (Some(renderer), Some(size)) = (ctx.renderer.as_mut(), self.size) {
            renderer.fill_rect(
                rectf(origin.x + self.main_width, origin.y, 1.0, size.y),
                app.theme.color(ColorToken::Border),
            );
        }
        // Requested after the children paint, so the resize cursor wins over
        // any cursor a child asked for inside the band.
        self.request_cursor(ctx, app);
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
        app: &AppContext,
    ) -> bool {
        // While dragging, consume move/up even when the pointer is over the
        // main card or the panel content beyond the band.
        if self.dragging {
            match event {
                DispatchedEvent::MouseMove { position } => {
                    let ratio = self.ratio_at(position.x);
                    if let Some(cb) = &self.on_drag_move {
                        (cb.borrow_mut())(ratio);
                    }
                    return true;
                }
                DispatchedEvent::MouseUp { .. } => {
                    if let Some(cb) = &self.on_drag_end {
                        (cb.borrow_mut())();
                    }
                    self.dragging = false;
                    return true;
                }
                _ => {}
            }
        }
        // Start a drag when the pointer grabs the shared boundary's band.
        if let DispatchedEvent::MouseDown { position, .. } = event {
            if let Some(bounds) = self.handle_bounds() {
                if contains(bounds, *position) {
                    if let Some(cb) = &self.on_drag_start {
                        (cb.borrow_mut())();
                    }
                    // Also live in this element, so a release before the next
                    // rebuild still ends the gesture.
                    self.dragging = true;
                    return true;
                }
            }
        }
        if self.main.dispatch_event(event, ctx, app) {
            return true;
        }
        self.panel.dispatch_event(event, ctx, app)
    }
}
