//! The shared centered-overlay design system used by the Add/Edit modals.
//!
//! Add model established the register the other host/agent overlays follow:
//! a `Surface` sheet with a 1px `Border`, a 16px casing radius and 24px inner
//! padding; a 18/600 title with a close x; 13/600 field labels; 12px muted
//! hint and error lines; 32px controls (text fields and selects both read as
//! full pills inside these forms); and a right-aligned Cancel + primary footer
//! with 10px between the two. Keeping the helpers here means the host and
//! agent-CLI overlays cannot drift from the model one.
//!
//! LE: every settings overlay also shares one compact geometry: a ~460pt sheet
//! that shrinks to its content, a shorter absolute/fractional height cap, and
//! an internally scrolling body above a pinned footer. A short form (Add host,
//! agent CLI config) therefore reads as a card instead of spanning the sheet,
//! while a long one (Add/Edit model, a long SSH config list) scrolls inside it
//! without clipping its labels, errors or Cancel/Save buttons.

use std::cell::RefCell;
use std::rc::Rc;

use goble_ui::color::ColorU;
use goble_ui::elements::settings::SettingsButton;
use goble_ui::elements::{
    AppContext, Axis, Border, Container, CrossAxisAlignment, EdgeInsets, Element, Empty,
    EventContext, Fill, Flex, Icon, IconButton, LayoutContext, MainAxisAlignment, MainAxisSize,
    PaintContext, Point, ScrollState, Scrollable, SizeConstraint, Text,
};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::{vec2f, Vector2F};
use goble_ui::platform::text_atlas::FontWeight;
use goble_ui::theme::ColorToken;

use super::super::state::StatusKind;

/// The inner padding every overlay sheet keeps.
pub(crate) const MODAL_PADDING: f32 = 24.0;
/// The sheet's casing radius (rounded-2xl / 16).
pub(crate) const MODAL_RADIUS: f32 = 16.0;
/// The compact sheet width: narrow enough to read as a card over Settings and
/// wide enough for a two-column model row and five pill fields.
pub(crate) const MODAL_WIDTH: f32 = 460.0;
/// The shortest width the sheet keeps before it relies on its parent clamp.
pub(crate) const MODAL_MIN_WIDTH: f32 = 320.0;
/// Space kept between a modal and the window edges when it floats.
pub(crate) const MODAL_WINDOW_MARGIN: f32 = 32.0;
/// The absolute height cap for a compact overlay. A small form stays shorter
/// than this because the shell is content-sized; a long form scrolls inside it.
pub(crate) const MODAL_MAX_HEIGHT: f32 = 560.0;
/// A shorter share of the window height, so a short window still leaves the
/// Settings sheet visible around the card.
pub(crate) const MODAL_HEIGHT_FRACTION: f32 = 0.72;

/// The white ink over the primary action's accent fill, in both themes.
pub(crate) const PRIMARY_INK: ColorU = ColorU::new(0xff, 0xff, 0xff, 0xff);

/// The compact sheet width for a window of `window_width` points: at most
/// [`MODAL_WIDTH`], and never wider than the window minus its margins.
pub(crate) fn modal_width(window_width: f32) -> f32 {
    let window_width = if window_width.is_finite() && window_width > 0.0 {
        window_width
    } else {
        1280.0
    };
    (window_width - MODAL_WINDOW_MARGIN * 2.0)
        .max(MODAL_MIN_WIDTH)
        .min(MODAL_WIDTH)
}

/// A small vertical spacer.
pub(crate) fn gap(height: f32) -> Box<dyn Element> {
    Empty::new().with_size(vec2f(0.0, height)).finish()
}

/// The overlay header: an 18px semibold title and the trailing close x.
pub(crate) fn modal_title(
    app: &AppContext,
    title: &str,
    on_close: impl FnMut() + 'static,
) -> Box<dyn Element> {
    Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_child(
            Text::new(title.to_string())
                .with_font_size(18.0)
                .with_line_height(1.2)
                .with_weight(FontWeight::SemiBold)
                .with_color(app.theme.color(ColorToken::Text))
                .finish(),
        )
        .with_child(
            IconButton::new(
                Icon::new("x")
                    .with_size(13.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_size(vec2f(26.0, 26.0))
            .with_on_click(on_close)
            .finish(),
        )
        .finish()
}

/// A field's label, matching Add model.
pub(crate) fn field_label(app: &AppContext, label: &str) -> Box<dyn Element> {
    Text::new(label.to_string())
        .with_font_size(13.0)
        .with_weight(FontWeight::SemiBold)
        .with_color(app.theme.color(ColorToken::Text))
        .finish()
}

/// A muted explanatory line under a field or the title.
pub(crate) fn hint_line(app: &AppContext, text: &str) -> Box<dyn Element> {
    Text::new(text.to_string())
        .with_font_size(12.0)
        .with_line_height(1.4)
        .with_color(app.theme.color(ColorToken::Muted))
        .finish()
}

/// A validation error line under its field, in the shared error style.
pub(crate) fn error_line(app: &AppContext, text: &str) -> Box<dyn Element> {
    Text::new(text.to_string())
        .with_font_size(12.0)
        .with_line_height(1.4)
        .with_color(app.theme.color(ColorToken::Error))
        .finish()
}

/// A labeled field with an optional hint or inline error.
pub(crate) fn field_block(
    app: &AppContext,
    label: &str,
    field: Box<dyn Element>,
    hint: Option<String>,
    error: Option<String>,
) -> Box<dyn Element> {
    let mut column = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(6.0)
        .with_child(field_label(app, label))
        .with_child(field);
    if let Some(error) = error {
        column = column.with_child(error_line(app, &error));
    } else if let Some(hint) = hint {
        column = column.with_child(hint_line(app, &hint));
    }
    column.finish()
}

/// A form-level status sentence (success/error) in the shared status style.
pub(crate) fn status_line(
    app: &AppContext,
    kind: StatusKind,
    text: &str,
) -> Box<dyn Element> {
    let token = match kind {
        StatusKind::Success => ColorToken::Success,
        StatusKind::Warning | StatusKind::Error => ColorToken::Error,
        _ => ColorToken::Muted,
    };
    Text::new(text.to_string())
        .with_font_size(12.0)
        .with_line_height(1.4)
        .with_color(app.theme.color(token))
        .finish()
}

/// The scrolling body of a modal: 24px inner padding around the content.
pub(crate) fn modal_body(children: Vec<Box<dyn Element>>) -> Box<dyn Element> {
    Container::new(
        Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_children(children)
            .finish(),
    )
    .with_padding(EdgeInsets::uniform(MODAL_PADDING))
    .finish()
}

/// The footer's Cancel + primary pair, right-aligned with the shared spacing.
pub(crate) fn modal_footer(
    _app: &AppContext,
    cancel: Box<dyn Element>,
    primary: Box<dyn Element>,
) -> Box<dyn Element> {
    Container::new(
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_main_axis_alignment(MainAxisAlignment::End)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(10.0)
            .with_child(cancel)
            .with_child(primary)
            .finish(),
    )
    .with_padding(EdgeInsets::new(MODAL_PADDING, 0.0, MODAL_PADDING, MODAL_PADDING))
    .finish()
}

/// A secondary (Cancel) button in the overlay footer register.
pub(crate) fn cancel_button(label: &str, on_click: impl FnMut() + 'static) -> Box<dyn Element> {
    SettingsButton::new(label)
        .with_height(32.0)
        .with_on_click(on_click)
        .finish()
}

/// The primary action button: accent fill, white ink, 32px tall.
pub(crate) fn primary_button(
    app: &AppContext,
    label: &str,
    on_click: impl FnMut() + 'static,
) -> Box<dyn Element> {
    primary_button_state(app, label, false, on_click)
}

/// The primary action button with an explicit disabled state.
pub(crate) fn primary_button_state(
    app: &AppContext,
    label: &str,
    disabled: bool,
    on_click: impl FnMut() + 'static,
) -> Box<dyn Element> {
    SettingsButton::new(label)
        .primary()
        .with_height(32.0)
        .with_fill(app.theme.color(ColorToken::Accent))
        .with_ink(PRIMARY_INK)
        .with_disabled(disabled)
        .with_on_click(on_click)
        .finish()
}

/// The compact sheet's inner layout: a content-sized scrolling body above a
/// pinned footer.
///
/// `Dialog` gives this wrapper at most the window-derived height cap. The
/// wrapper measures the footer first, hands the rest to the body, and reports
/// the smaller of the content height and the cap, so a short form yields a
/// short card and a long form fills the cap and scrolls internally.
struct ModalSheet {
    body: Box<dyn Element>,
    footer: Box<dyn Element>,
    body_size: Vector2F,
    footer_size: Vector2F,
    origin: Option<Point>,
    size: Option<Vector2F>,
}

impl Element for ModalSheet {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let width = constraint
            .max
            .x
            .min(MODAL_WIDTH)
            .max(constraint.min.x.min(MODAL_WIDTH))
            .max(0.0);
        let max_height = constraint
            .max
            .y
            .min(MODAL_MAX_HEIGHT)
            .max(constraint.min.y.min(MODAL_MAX_HEIGHT))
            .max(0.0);
        let footer_constraint =
            SizeConstraint::new(vec2f(width, 0.0), vec2f(width, max_height));
        let footer_size = self.footer.layout(footer_constraint, ctx, app);
        let remaining = (max_height - footer_size.y).max(0.0);
        let body_constraint = SizeConstraint::new(vec2f(width, 0.0), vec2f(width, remaining));
        let body_size = self.body.layout(body_constraint, ctx, app);
        self.body_size = body_size;
        self.footer_size = footer_size;
        let size = vec2f(width, (body_size.y + footer_size.y).min(max_height));
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        self.body.paint(origin, ctx, app);
        self.footer
            .paint(vec2f(origin.x, origin.y + self.body_size.y), ctx, app);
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
        if self.body.dispatch_event(event, ctx, app) {
            return true;
        }
        self.footer.dispatch_event(event, ctx, app)
    }
}

/// Wrap a body + footer in the shared compact sheet casing (Surface, 1px
/// Border, 16px radius). The body is the internal vertical scroll region with
/// a fit-content viewport, so the sheet sizes to short content and scrolls
/// long content within the reduced cap while the footer stays pinned and
/// visible.
pub(crate) fn modal_shell(
    app: &AppContext,
    body: Box<dyn Element>,
    footer: Box<dyn Element>,
    scroll: Rc<RefCell<ScrollState>>,
) -> Box<dyn Element> {
    let body = Scrollable::new(body, Axis::Vertical)
        .with_state(scroll)
        .with_scrollbar(true)
        .with_fit_content(true)
        .finish();
    let panel = ModalSheet {
        body,
        footer,
        body_size: Vector2F::zero(),
        footer_size: Vector2F::zero(),
        origin: None,
        size: None,
    };
    Container::new(panel.finish())
        .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
        .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
        .with_corner_radius(MODAL_RADIUS)
        .finish()
}
