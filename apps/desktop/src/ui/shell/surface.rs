//! The shell's one rounded workspace sheet.
//!
//! The shell owns the sheet the main panel and the side panel sit on: it paints
//! the content fill, the rounded outer corners and the free margin of the
//! shell's own grey `Surface` band around it. The sheet is flush to the sidebar
//! on the LEFT and to the topbar on TOP; the only margin is the equal
//! [`WORKSPACE_MARGIN`] on the RIGHT and BOTTOM edges. The panels are flat
//! children inside it — they paint their own backgrounds but no casing, border
//! or radius of their own. The shared main/side-panel boundary is square and
//! carries only the one hairline separator the split layout paints.

use goble_ui::elements::{
    AppContext, Container, EdgeInsets, Element, EventContext, LayoutContext, PaintContext, Point,
    SizeConstraint,
};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::{rectf, Vector2F};
use goble_ui::theme::ColorToken;
use goble_ui::ColorU;

/// The free margin the workspace sheet keeps from the shell on its RIGHT and
/// BOTTOM edges (Pie's `WindowChromeMetrics.cardInset`). The sheet is flush to
/// the sidebar and the topbar, so the leading and top edges keep no margin at
/// all. The margin is painted with the shell's own grey `Surface` — the same
/// material as the topbar and the sidebar — so the chrome reads as one
/// continuous surface around the sheet.
pub const WORKSPACE_MARGIN: f32 = 8.0;

/// The workspace sheet's outer corner radius (Pie's
/// `WindowChromeMetrics.cardCornerRadius`). It is larger than a pane card's
/// radius because it wraps BOTH panels; the shared main/side-panel boundary is
/// square.
pub const WORKSPACE_RADIUS: f32 = 12.0;

/// The one rounded sheet the whole workspace (main panel + side panel) lives
/// on. The shell renders this; the panels are flat children inside it.
struct WorkspaceSurface {
    child: Box<dyn Element>,
    fill: ColorU,
    backdrop: ColorU,
    radius: f32,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl WorkspaceSurface {
    fn new(child: Box<dyn Element>, app: &AppContext, state: &crate::ui::UiSnapshot) -> Self {
        // The sheet is the content material (the black pane surface in the dark
        // theme, white in the light one). The free right/bottom margin and the
        // corner spandrels are the shell's chrome surface — the same material
        // as the topbar and the sidebar, tinted in a remote SSH window while
        // the content sheet itself stays the local token.
        Self {
            child,
            fill: app.theme.secondary.unwrap_or_else(|| app.theme.color(ColorToken::Surface)),
            backdrop: crate::ui::remote_tint::chrome_surface(app, state),
            radius: WORKSPACE_RADIUS,
            size: None,
            origin: None,
        }
    }
}

impl Element for WorkspaceSurface {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = self.child.layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size else { return };
        let sheet = rectf(origin.x, origin.y, size.x, size.y);
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.fill_rounded_rect(sheet, self.fill, self.radius);
            // The panes are flush to the sheet on the left and top, and the
            // pane frame's own gutter is pulled under the sheet by the pane
            // area's negative inset. Clip them to the sheet's rectangle so
            // nothing paints over the sidebar/topbar; the rounded corners are
            // cut below.
            renderer.clip_rect(sheet);
        }
        self.child.paint(origin, ctx, app);
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.pop_clip();
            // Cut what the children painted past the rounded path back to the
            // shell colour. The band is one margin wide: the deepest spandrel
            // of this radius is under 5 pt, so it stays in the free margin and
            // never reaches the sidebar or topbar. The clip keeps the cut from
            // painting over the chrome on the flush left/top edges; inside the
            // sheet it leaves exactly the four corner spandrels.
            let band = WORKSPACE_MARGIN;
            renderer.clip_rect(sheet);
            renderer.stroke_rect(
                rectf(
                    sheet.min_x() - band,
                    sheet.min_y() - band,
                    sheet.width() + band * 2.0,
                    sheet.height() + band * 2.0,
                ),
                self.backdrop,
                band,
                self.radius + band,
            );
            renderer.pop_clip();
            // Flat workspace sheet: no Border, no shadow/elevation. The sheet
            // is part of the shell; panels sit flat inside it, separated only
            // by the 1 pt hairline.
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    fn wants_animation(&self) -> bool {
        self.child.wants_animation()
    }

    fn dispatch_event(
        &mut self,
        event: &DispatchedEvent,
        ctx: &mut EventContext,
        app: &AppContext,
    ) -> bool {
        self.child.dispatch_event(event, ctx, app)
    }
}

/// Wrap `content` in the shell's workspace sheet. The sheet is flush at the
/// leading/top edges; the shell's grey `Surface` shows only in the equal
/// [`WORKSPACE_MARGIN`] strip on the right/bottom and in the rounded corners.
pub fn build_workspace_surface(
    app: &AppContext,
    state: &crate::ui::UiSnapshot,
    content: Box<dyn Element>,
    sidebar_left_inset: f32,
) -> Box<dyn Element> {
    let sheet = WorkspaceSurface::new(content, app, state).finish();
    Container::new(sheet)
        .with_padding(EdgeInsets::new(
            sidebar_left_inset,
            0.0,
            WORKSPACE_MARGIN,
            WORKSPACE_MARGIN,
        ))
        .with_background(goble_ui::elements::Fill::Solid(
            crate::ui::remote_tint::chrome_surface(app, state),
        ))
        .finish()
}
