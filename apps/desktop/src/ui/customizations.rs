//! The sidebar's Customizations page.
//!
//! Customizations is its own full content page, not a Settings category: the
//! sidebar row owns the content area the same way Automations does. The page
//! is intentionally empty for now — a centered empty state on the rounded
//! content sheet, with the same workspace inset as the rest of the content
//! area (flush to the sidebar/topbar, [`WORKSPACE_MARGIN`] on the right and
//! bottom, [`WORKSPACE_RADIUS`] corners).

use goble_ui::elements::{
    AppContext, ConstrainedBox, Container, CrossAxisAlignment, EdgeInsets, Element, Fill, Flex,
    LayoutContext, MainAxisAlignment, MainAxisSize, PaintContext, Point, SizeConstraint, Text,
};
use goble_ui::geometry::{vec2f, Vector2F};
use goble_ui::platform::text_atlas::FontWeight;
use goble_ui::theme::ColorToken;

use super::shell::{WORKSPACE_MARGIN, WORKSPACE_RADIUS};
use super::snapshot::UiSnapshot;
use super::UiActions;

/// The muted one-line hint under the empty-state title.
pub const CUSTOMIZATIONS_HINT: &str = "Customizations you create will show up here.";

/// Fills its whole constraint with the child centered on both axes. The page's
/// sheet has no fixed width (it follows the sidebar and the window), so a flex
/// row alone would shrink-wrap to the copy and sit top-left; this element makes
/// the sheet itself the centering frame.
struct Centered {
    child: Box<dyn Element>,
    size: Option<Vector2F>,
    origin: Option<Point>,
    child_size: Vector2F,
}

impl Centered {
    fn new(child: Box<dyn Element>) -> Self {
        Self {
            child,
            size: None,
            origin: None,
            child_size: Vector2F::zero(),
        }
    }
}

impl Element for Centered {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = vec2f(constraint.max.x.max(0.0), constraint.max.y.max(0.0));
        self.child_size = self
            .child
            .layout(SizeConstraint::loose(size), ctx, app);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let size = self.size.unwrap_or(self.child_size);
        let offset = vec2f(
            ((size.x - self.child_size.x) / 2.0).max(0.0),
            ((size.y - self.child_size.y) / 2.0).max(0.0),
        );
        self.child.paint(origin + offset, ctx, app);
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

/// Build the Customizations page that takes the workspace + side-panel area
/// while the sidebar stays visible. It is deliberately empty.
pub fn build_customizations_page(
    app: &AppContext,
    _state: &UiSnapshot,
    _actions: &UiActions,
) -> Box<dyn Element> {
    // The same content material the shell's workspace sheet uses, so the page
    // reads as the content area rather than as a second window.
    let sheet_fill = app
        .theme
        .secondary
        .unwrap_or_else(|| app.theme.color(ColorToken::Surface));

    let copy = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_main_axis_alignment(MainAxisAlignment::Center)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(8.0)
        .with_child(
            Text::new("No customizations yet")
                .with_font_size(20.0)
                .with_weight(FontWeight::Bold)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        )
        .with_child(
            ConstrainedBox::new(
                Text::new(CUSTOMIZATIONS_HINT)
                    .with_font_size(14.0)
                    .with_line_height(1.5)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_max_width(420.0)
            .finish(),
        )
        .finish();

    let sheet = Container::new(Centered::new(copy).finish())
        .with_background(Fill::Solid(sheet_fill))
        .with_corner_radius(WORKSPACE_RADIUS)
        .finish();

    // The workspace inset: flush to the sidebar and the topbar band, with the
    // same right/bottom margin the content sheet keeps.
    Container::new(sheet)
        .with_padding(EdgeInsets::new(
            0.0,
            0.0,
            WORKSPACE_MARGIN,
            WORKSPACE_MARGIN,
        ))
        .with_background(Fill::Solid(app.theme.color(ColorToken::Bg)))
        .finish()
}
