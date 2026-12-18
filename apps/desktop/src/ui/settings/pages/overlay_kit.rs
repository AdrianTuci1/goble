//! The shared centered-overlay design system used by the Add/Edit modals.
//!
//! Add model established the register the other host/agent overlays follow:
//! a `Surface` sheet with a 1px `Border`, a 16px casing radius and 24px inner
//! padding; a 18/600 title with a close x; 13/600 field labels; 12px muted
//! hint and error lines; 32px controls (text fields and selects both read as
//! full pills inside these forms); and a right-aligned Cancel + primary footer
//! with 10px between the two. Keeping the helpers here means the host and
//! agent-CLI overlays cannot drift from the model one.

use goble_ui::color::ColorU;
use goble_ui::elements::settings::SettingsButton;
use goble_ui::elements::{
    AppContext, Border, Container, CrossAxisAlignment, EdgeInsets, Element, Empty, Fill, Flex,
    Icon, IconButton, MainAxisAlignment, MainAxisSize, Text,
};
use goble_ui::platform::text_atlas::FontWeight;
use goble_ui::theme::ColorToken;

use super::super::state::StatusKind;

/// The inner padding every overlay sheet keeps.
pub(crate) const MODAL_PADDING: f32 = 24.0;
/// The sheet's casing radius (rounded-2xl / 16).
pub(crate) const MODAL_RADIUS: f32 = 16.0;

/// The white ink over the primary action's accent fill, in both themes.
pub(crate) const PRIMARY_INK: ColorU = ColorU::new(0xff, 0xff, 0xff, 0xff);

/// A small vertical spacer.
pub(crate) fn gap(height: f32) -> Box<dyn Element> {
    Empty::new().with_size(goble_ui::geometry::vec2f(0.0, height)).finish()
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
            .with_size(goble_ui::geometry::vec2f(26.0, 26.0))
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
    app: &AppContext,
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

/// Wrap a body + footer in the shared sheet casing (Surface, 1px Border,
/// 16px radius) and let the body fill the dialog's height so its footer stays
/// pinned at the bottom while the body scrolls.
pub(crate) fn modal_shell(
    app: &AppContext,
    scroll: Box<dyn Element>,
    footer: Box<dyn Element>,
) -> Box<dyn Element> {
    let panel = Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(goble_ui::elements::Expanded::new(scroll).finish())
        .with_child(footer)
        .finish();
    Container::new(panel)
        .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
        .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
        .with_corner_radius(MODAL_RADIUS)
        .finish()
}
