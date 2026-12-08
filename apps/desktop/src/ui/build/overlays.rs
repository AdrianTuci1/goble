use goble_ui::elements::{AppContext, Element, LayoutContext, PaintContext, Point, SizeConstraint};
use goble_ui::geometry::{vec2f, PointF, RectF, Size2F, Vector2F};
use goble_ui::theme::ColorToken;
use goble_ui::ColorU;

use super::helpers::{window_corner_radius, window_extent, WINDOW_BORDER_WIDTH};

/// The window's own neutral rule: 1 px around the edge, in the theme's
/// `Border`. The accent lives on the tabs (see
/// [`crate::ui::panes::build_slot_outline_layer`]), never on the window edge.
pub(crate) fn build_window_border(app: &AppContext, fullscreen: bool) -> Box<dyn Element> {
    WindowBorder {
        color: app.theme.color(ColorToken::Border),
        corner_radius: window_corner_radius(fullscreen),
        size: None,
        origin: None,
    }
    .finish()
}

/// The 1 px rule wrapping the whole window, warp-new's `unthemed_window_border`
/// (`app/src/root_view.rs:117-131`) and the themed stroke over the same edge
/// (`app/src/workspace/view.rs:1921`), in the theme's neutral `Border`.
///
/// It is drawn at the window's outer edge on every page — the workspace,
/// settings, the dashboards, first-run onboarding — because it is the topmost
/// overlay of [`build_ui`]'s stack. The panel does not wear an accent outline:
/// the selected pane is marked by its accent corner triangle instead, so the
/// window's own edge stays neutral — topbar included.
/// It is a decoration, not a surface: it takes up no layout room, and it answers
/// no event at all (the trait's default `dispatch_event` is `false`), so every
/// press, move, scroll and key passes through to whatever is drawn beneath it,
/// the 1 px band included.
///
/// `Renderer::stroke_rect` strokes *inside* the rectangle it is given (its
/// shader keeps the band between the edge and `width` inside it), so the rule
/// is drawn on the window's own rect and fills its outermost pixel: the line is
/// wholly visible inside the window, with nothing of it off screen.
struct WindowBorder {
    color: ColorU,
    corner_radius: f32,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

/// The window rule, drawn in the window's last layer (see
/// [`WindowBorder::paint`]).
struct WindowBorderPaint {
    rect: RectF,
    color: ColorU,
    corner_radius: f32,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl Element for WindowBorderPaint {
    fn paint(&mut self, _origin: Vector2F, ctx: &mut PaintContext, _app: &AppContext) {
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.stroke_rect(
                self.rect,
                self.color,
                WINDOW_BORDER_WIDTH,
                self.corner_radius,
            );
        }
    }

    fn layout(
        &mut self,
        _constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        self.size.unwrap_or(Vector2F::zero())
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

impl Element for WindowBorder {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        // The stack hands the root's constraint down, and that is the window.
        let size = vec2f(
            window_extent(constraint.max.x),
            window_extent(constraint.max.y),
        );
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, _ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let size = self.size.unwrap_or(Vector2F::zero());
        // The rule wraps the whole window and must read over every surface the
        // frame draws — panes, sheets, dialogs and the open menus/topbar
        // popovers that paint in the window's last layer. Queue it there; the
        // layer drains in push order, and this is pushed last of the tree.
        app.hover_chips.borrow_mut().push(
            origin,
            Box::new(WindowBorderPaint {
                rect: RectF::new(PointF::new(origin.x, origin.y), Size2F::new(size.x, size.y)),
                color: self.color,
                corner_radius: self.corner_radius,
                size: Some(size),
                origin: Some(Point::from_vec2f(origin, Default::default())),
            }),
        );
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}
