//! A warp-new style context pill: an icon and a label that open a tray of
//! choices.
//!
//! One control, two homes: the agent keeps its pills in the composer's context
//! band at the top of the card, while a plain pty shows only its
//! working-directory and branch pills in the pane's topbar. Both build the same
//! element so the two surfaces cannot drift apart.
//!
//! The pill is borderless, like every control inside the composer: an icon, a
//! 12px label, and — when it opens a menu — a trailing chevron-down. A pill
//! whose menu is open reads its label in `Text` instead of `Muted`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::color::ColorU;
use crate::elements::{
    AppContext, ComposerButton, ConstrainedBox, CrossAxisAlignment, Element, Flex, Icon,
    LayoutContext, PaintContext, Point, PopupMenu, PopupMenuItem, PopupMenuPosition,
    PopupMenuStyle, SizeConstraint, Text, Tooltip, TooltipPosition, COMPOSER_CONTROL_RADIUS,
};
use crate::geometry::{vec2f, Vector2F};
use crate::platform::text_atlas::{advance_width, measure_text_family, FontWeight};
use crate::theme::{ColorToken, FontFamily};

/// Height of a context pill. It matches the rich input's other footer
/// controls — the model, the attach button, the stop control — so one row of
/// them reads as one strip instead of a mix of heights.
pub const CONTEXT_PILL_HEIGHT: f32 = 24.0;

/// The label size every rich-input control shares. The reference composer's
/// context band draws its labels one step above the old 12pt body size.
pub const CONTEXT_PILL_LABEL_SIZE: f32 = 13.0;

/// Which side of the trigger a pill's tray opens on. A pill at the bottom of
/// the window opens above itself; one in the topbar opens below.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PillTraySide {
    Above,
    Below,
}

/// A labelled context pill with an optional choice tray.
///
/// The pill is the flat control the composer draws: an icon, a 12px label and,
/// when it opens a tray, a trailing chevron. The tray opens from the pill
/// itself.
pub struct ContextPill {
    /// The leading glyph, when the control draws one. A control whose word is
    /// enough (the approval mode) sets `None` and lets the label's colour carry
    /// the state.
    icon: Option<&'static str>,
    label: String,
    label_color: ColorToken,
    items: Vec<PopupMenuItem>,
    open: Option<Rc<RefCell<bool>>>,
    /// The app-owned keyboard highlight, shared with the tray's [`PopupMenu`]
    /// so Up/Down survives the per-frame rebuild.
    highlight: Option<Rc<RefCell<Option<usize>>>>,
    on_select: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    tooltip: String,
    tray_side: PillTraySide,
    /// When set, the label is clipped to this width (a long working-directory
    /// path narrows to fit instead of pushing the bar out of the pane).
    max_label_width: Option<f32>,
    /// The fill under the pointer. The band's pills sit on the card's `Surface`,
    /// where the theme's `Hover` is one step up; a pill in the composer's raised
    /// input segment asks for `Selected` instead, the first step above it.
    hover_fill: ColorToken,
    /// The widest the opened tray may be. `None` keeps [`PopupMenu`]'s default;
    /// the composer's branch tray asks for the reference's wider casing.
    menu_max_width: Option<f32>,
    /// The app's type/casing scale for the tray.
    menu_style: Option<PopupMenuStyle>,
    /// The tray's selected-row label ink. `None` keeps [`PopupMenu`]'s default
    /// theme accent; the project tray asks for normal `Text`, so a bound
    /// project's name never reads as an accent label.
    menu_selected_color: Option<ColorToken>,
    /// The open flyout's parent row, its keyboard row and whether it was opened
    /// from the keyboard. App-owned like the open flag, because the tree is
    /// rebuilt every frame.
    submenu_state: Option<(
        Rc<RefCell<Option<usize>>>,
        Rc<RefCell<usize>>,
        Rc<Cell<bool>>,
    )>,
}

impl ContextPill {
    pub fn new(icon: &'static str, label: impl Into<String>) -> Self {
        Self {
            icon: Some(icon),
            label: label.into(),
            label_color: ColorToken::Muted,
            items: Vec::new(),
            open: None,
            highlight: None,
            on_select: None,
            tooltip: String::new(),
            tray_side: PillTraySide::Above,
            max_label_width: None,
            hover_fill: ColorToken::Hover,
            menu_max_width: None,
            menu_style: None,
            menu_selected_color: None,
            submenu_state: None,
        }
    }

    /// Draw the label alone, with no leading glyph. The word is the whole
    /// control; its colour says the state.
    pub fn without_icon(mut self) -> Self {
        self.icon = None;
        self
    }

    /// The label's colour. The glyph, when drawn, stays muted.
    pub fn with_label_color(mut self, color: ColorToken) -> Self {
        self.label_color = color;
        self
    }

    /// Attach the choice tray. Without items the pill is a plain label.
    pub fn with_menu<F: FnMut(usize) + 'static>(
        mut self,
        items: Vec<PopupMenuItem>,
        open: Rc<RefCell<bool>>,
        on_select: F,
    ) -> Self {
        self.items = items;
        self.open = Some(open);
        self.on_select = Some(Rc::new(RefCell::new(on_select)));
        self
    }

    /// Share the tray's keyboard highlight with the app, like the open flag:
    /// the pill is rebuilt every frame, so the row Up/Down moved to has to live
    /// outside it.
    pub fn with_highlight_index(mut self, highlight: Rc<RefCell<Option<usize>>>) -> Self {
        self.highlight = Some(highlight);
        self
    }

    pub fn with_tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = tooltip.into();
        self
    }

    pub fn with_tray_side(mut self, side: PillTraySide) -> Self {
        self.tray_side = side;
        self
    }

    pub fn with_max_label_width(mut self, width: f32) -> Self {
        self.max_label_width = Some(width);
        self
    }

    /// The fill under the pointer (see the field's docs).
    pub fn with_hover_fill(mut self, fill: ColorToken) -> Self {
        self.hover_fill = fill;
        self
    }

    /// The widest the opened tray may be (see the field's docs).
    pub fn with_menu_max_width(mut self, width: f32) -> Self {
        self.menu_max_width = Some(width);
        self
    }

    /// Use the app's type/casing scale for the tray.
    pub fn with_menu_style(mut self, style: PopupMenuStyle) -> Self {
        self.menu_style = Some(style);
        self
    }

    /// The ink of the tray's selected row. The project tray asks for `Text`:
    /// a bound project's name is a normal label, marked by the row's check and
    /// hover band, not by accent-blue type.
    pub fn with_menu_selected_color(mut self, token: ColorToken) -> Self {
        self.menu_selected_color = Some(token);
        self
    }

    /// Share the tray's flyout state with the app, so an open submenu (and the
    /// keyboard row inside it) survives the per-frame rebuild.
    pub fn with_submenu_state(
        mut self,
        index: Rc<RefCell<Option<usize>>>,
        highlight: Rc<RefCell<usize>>,
        keyboard: Rc<Cell<bool>>,
    ) -> Self {
        self.submenu_state = Some((index, highlight, keyboard));
        self
    }

    pub fn finish(self, app: &AppContext) -> Box<dyn Element> {
        let open = self.open.as_ref().is_some_and(|open| *open.borrow());
        // An open pill's label is the value in force: it reads in the text
        // colour, while a closed one stays muted. The leading glyph and the
        // chevron stay muted either way.
        let label_color = if open {
            ColorToken::Text
        } else {
            self.label_color
        };
        let label = EllipsizedLabel::new(self.label.clone(), app.theme.color(label_color))
            .with_font_size(CONTEXT_PILL_LABEL_SIZE)
            .finish();
        // A long name narrows to the cap instead of pushing the row out of the
        // pane (and draws the reference's ellipsis instead of clipping); a
        // short label just hugs its text.
        let label: Box<dyn Element> = match self.max_label_width {
            Some(width) => ConstrainedBox::new(label).with_max_width(width).finish(),
            None => label,
        };
        // The icon sits 8pt from the label; the chevron sits tight against the
        // label (4pt), the reference's chip chrome.
        let mut lead = Flex::row()
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(8.0);
        if let Some(icon) = self.icon {
            lead = lead.with_child(
                Icon::new(icon)
                    .with_size(14.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            );
        }
        lead = lead.with_child(label);
        let mut row = Flex::row()
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(4.0)
            .with_child(lead.finish());
        // A pill that opens a tray says so with the reference's trailing
        // chevron: the pill is still the trigger, and the chevron names the
        // direction the panel opens.
        if self.on_select.is_some() {
            row = row.with_child(
                Icon::new("chevron-down")
                    .with_size(12.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            );
        }
        let row = row.finish();
        let trigger = Tooltip::new(
            ComposerButton::new(row)
                .with_height(CONTEXT_PILL_HEIGHT)
                .with_h_pad(8.0)
                .with_radius(COMPOSER_CONTROL_RADIUS)
                .with_outline(false)
                .with_hover_fill(self.hover_fill)
                .finish(),
            self.tooltip.clone(),
        )
        .with_position(match self.tray_side {
            PillTraySide::Above => TooltipPosition::Above,
            PillTraySide::Below => TooltipPosition::Below,
        })
        .finish();
        // A menu the host wired is a menu even before it has rows: a dropdown
        // whose content is read when it opens (the working directory, the
        // branch list) has nothing to show while it is closed, and gating the
        // menu on its rows would leave the pill with no way to open it.
        if self.on_select.is_none() {
            return trigger;
        }
        let mut menu = PopupMenu::new(trigger, self.items).with_position(match self.tray_side {
            PillTraySide::Above => PopupMenuPosition::Above,
            PillTraySide::Below => PopupMenuPosition::Below,
        });
        if let Some(width) = self.menu_max_width {
            menu = menu.with_max_width(width);
        }
        if let Some(style) = self.menu_style {
            menu = menu.with_style(style);
        }
        if let Some(token) = self.menu_selected_color {
            menu = menu.with_selected_color(token);
        }
        if let Some((index, highlight, keyboard)) = self.submenu_state {
            menu = menu.with_submenu_state(index, highlight, keyboard);
        }
        if let Some(open) = self.open {
            menu = menu.with_open(open);
        }
        if let Some(highlight) = self.highlight {
            menu = menu.with_highlight_index(highlight);
        }
        if let Some(cb) = self.on_select {
            menu = menu.with_on_select(move |idx| (cb.borrow_mut())(idx));
        }
        menu.finish()
    }
}

/// A one-line label that draws the reference's ellipsis when the width it is
/// given cannot hold it. `Text` wraps/clips at a width; a chip needs the `…`
/// that says the name continues.
struct EllipsizedLabel {
    text: String,
    font_size: f32,
    color: ColorU,
    shown: String,
    measured: Option<Vector2F>,
    origin: Option<Point>,
}

impl EllipsizedLabel {
    fn new(text: String, color: ColorU) -> Self {
        Self {
            shown: text.clone(),
            text,
            font_size: CONTEXT_PILL_LABEL_SIZE,
            color,
            measured: None,
            origin: None,
        }
    }

    fn with_font_size(mut self, size: f32) -> Self {
        self.font_size = size;
        self
    }

    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for EllipsizedLabel {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        let max_width = constraint.max.x.max(0.0);
        let natural = measure_text_family(
            &self.text,
            self.font_size,
            1.2,
            f32::INFINITY,
            FontWeight::Regular,
            FontFamily::System,
            false,
        );
        self.shown = if natural.x > max_width {
            ellipsize_to_width(&self.text, self.font_size, max_width)
        } else {
            self.text.clone()
        };
        let measured = measure_text_family(
            &self.shown,
            self.font_size,
            1.2,
            max_width,
            FontWeight::Regular,
            FontFamily::System,
            false,
        );
        let size = vec2f(
            measured.x.min(max_width).max(constraint.min.x),
            measured.y.max(constraint.min.y).min(constraint.max.y),
        );
        self.measured = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, _app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.measured else { return };
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.draw_text_with_font(
                origin,
                self.shown.clone(),
                self.font_size,
                self.color,
                size.x,
                1.2,
                FontWeight::Regular,
                FontFamily::System,
                false,
            );
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.measured
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

/// `text` cut to one line that fits `max_width`, with an ellipsis where it was
/// cut.
fn ellipsize_to_width(text: &str, font_size: f32, max_width: f32) -> String {
    let ellipsis = advance_width("…", font_size, FontWeight::Regular, FontFamily::System, false);
    let mut out = String::new();
    let mut width = 0.0;
    for ch in text.chars() {
        let mut buffer = [0u8; 4];
        let advance = advance_width(
            ch.encode_utf8(&mut buffer),
            font_size,
            FontWeight::Regular,
            FontFamily::System,
            false,
        );
        if width + advance + ellipsis > max_width {
            out.push('…');
            return out;
        }
        out.push(ch);
        width += advance;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elements::{EventContext, LayoutContext, PaintContext, SizeConstraint};
    use crate::event::{DispatchedEvent, ModifiersState};
    use crate::geometry::vec2f;
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    /// The pill's tray reads and writes the app's highlight cell, so Up/Down
    /// keeps its row across the per-frame rebuild.
    #[test]
    fn the_pill_tray_shares_the_apps_keyboard_highlight() {
        let app = AppContext::default();
        let open = Rc::new(RefCell::new(true));
        let highlight: Rc<RefCell<Option<usize>>> = Rc::new(RefCell::new(None));
        let picked = Rc::new(RefCell::new(None));
        let click = Rc::clone(&picked);
        let mut element = ContextPill::new("git-branch", "main")
            .with_menu(
                vec![
                    PopupMenuItem::new("main").selected(),
                    PopupMenuItem::new("dev"),
                ],
                Rc::clone(&open),
                move |index| *click.borrow_mut() = Some(index),
            )
            .with_highlight_index(Rc::clone(&highlight))
            .finish(&app);

        element.layout(
            SizeConstraint::loose(vec2f(400.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        element.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);
        assert_eq!(
            *highlight.borrow(),
            None,
            "the open tray starts with no highlighted row"
        );

        let mut ctx = EventContext::default();
        let mut press = |element: &mut Box<dyn Element>, key: &str| {
            element.dispatch_event(
                &DispatchedEvent::KeyDown {
                    key: key.to_string(),
                    modifiers: ModifiersState::default(),
                },
                &mut ctx,
                &app,
            )
        };
        assert!(press(&mut element, "ArrowDown"), "the tray takes the arrow");
        assert_eq!(*highlight.borrow(), Some(0), "Down starts on the first row");
        assert!(press(&mut element, "ArrowDown"));
        assert_eq!(*highlight.borrow(), Some(1));
        assert!(press(&mut element, "Enter"), "and Enter");
        assert_eq!(*picked.borrow(), Some(1), "Enter takes the highlighted row");
        assert!(!*open.borrow(), "and closes the tray");
    }

    /// 1571: the project tray marks the bound project with its check and the
    /// hover band; the selected row's NAME stays the normal label ink, not the
    /// accent blue the shared popup casing defaults to.
    #[test]
    fn a_project_tray_keeps_the_selected_name_in_normal_ink() {
        let app = AppContext::default();
        let mut pill = ContextPill::new("folder", "goble")
            .with_menu(
                vec![
                    PopupMenuItem::new("goble").selected(),
                    PopupMenuItem::new("No Project"),
                ],
                Rc::new(RefCell::new(true)),
                |_| {},
            )
            .with_menu_selected_color(ColorToken::Text)
            .finish(&app);
        let commands = render_element(&mut pill, vec2f(400.0, 300.0), &app);
        let inks: Vec<_> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, color, .. } if text == "goble" => Some(*color),
                _ => None,
            })
            .collect();
        assert!(
            inks.len() >= 2,
            "the pill label and the open tray's selected row both draw: {commands:?}"
        );
        assert!(
            inks.iter()
                .all(|ink| *ink == app.theme.color(ColorToken::Text)),
            "the bound project's name is normal Text ink in the tray: {inks:?}"
        );
    }

    /// A menu-backed pill draws the trailing chevron and no outline; a plain
    /// pill (no menu) is just its glyph and label.
    #[test]
    fn a_menu_pill_draws_a_trailing_chevron_and_no_outline() {
        let app = AppContext::default();
        let with_menu = ContextPill::new("folder", "goble")
            .with_menu(
                vec![PopupMenuItem::new("goble")],
                Rc::new(RefCell::new(false)),
                |_| {},
            )
            .finish(&app);
        let mut with_menu = with_menu;
        let commands = render_element(&mut with_menu, vec2f(400.0, 80.0), &app);
        assert!(
            commands
                .iter()
                .any(|command| matches!(command, RenderCommand::DrawIcon { name, .. } if name == "chevron-down")),
            "a menu pill draws the chevron: {commands:?}"
        );
        assert!(
            !commands
                .iter()
                .any(|command| matches!(command, RenderCommand::StrokeRect { .. })),
            "the pill is borderless: {commands:?}"
        );

        let mut plain = ContextPill::new("folder", "goble").finish(&app);
        let commands = render_element(&mut plain, vec2f(400.0, 80.0), &app);
        assert!(
            !commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { name, .. } if name == "chevron-down"
            )),
            "a pill that opens nothing draws no chevron: {commands:?}"
        );
    }
}

#[cfg(test)]
mod gap_tests {
    use super::*;
    use crate::elements::{EventContext, LayoutContext, SizeConstraint};
    use crate::geometry::vec2f;
    use crate::platform::text_atlas::{advance_width, FontWeight};
    use crate::render::RenderCommand;
    use crate::test_util::render_element;
    use crate::theme::FontFamily;

    /// The label keeps the reference's tight trailing gap: the chevron sits 4pt
    /// after the label, while the leading glyph and label stay 6pt apart.
    #[test]
    fn the_chevron_sits_four_points_after_the_label() {
        let app = AppContext::default();
        let mut pill = ContextPill::new("folder", "Project")
            .with_menu(
                vec![PopupMenuItem::new("Project")],
                Rc::new(RefCell::new(false)),
                |_| {},
            )
            .finish(&app);
        let commands = render_element(&mut pill, vec2f(400.0, 80.0), &app);
        let label = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "Project" => Some(*origin),
                _ => None,
            })
            .expect("the label draws");
        let icon = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon { name, origin, .. } if name == "folder" => Some(*origin),
                _ => None,
            })
            .expect("the leading glyph draws");
        let chevron = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon { name, origin, .. } if name == "chevron-down" => {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the chevron draws");

        assert!(
            (label.x - (icon.x + 14.0) - 6.0).abs() < 0.01,
            "glyph -> label is 6pt: icon {icon:?}, label {label:?}"
        );
        let text_width = advance_width(
            "Project",
            CONTEXT_PILL_LABEL_SIZE,
            FontWeight::Regular,
            FontFamily::System,
            false,
        );
        let gap = chevron.x - (label.x + text_width);
        assert!(
            (gap - 4.0).abs() <= 1.0,
            "label -> chevron is ~4pt: label {label:?} + {text_width}, chevron {chevron:?} (gap {gap})"
        );

        // A label longer than its cap is cut with an ellipsis, never clipped
        // mid-glyph.
        let mut capped = ContextPill::new("folder", "a-very-long-project-name-that-keeps-going")
            .with_max_label_width(54.0)
            .finish(&app);
        let _ = capped.layout(
            SizeConstraint::loose(vec2f(400.0, 80.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let commands = render_element(&mut capped, vec2f(400.0, 80.0), &app);
        let drawn = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .expect("the capped label draws");
        assert!(
            drawn.ends_with('…') && drawn.len() < "a-very-long-project-name-that-keeps-going".len(),
            "the long label is ellipsized: {drawn:?}"
        );
        let _ = EventContext::default();
    }
}
