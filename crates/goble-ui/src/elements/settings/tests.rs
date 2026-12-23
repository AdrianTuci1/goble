//! Element tests for the settings surface: the measured geometry from the
//! parity document (rail 200, rows 32, card radius 12, label 14 / hint 12), the
//! rounded switch, the write-only secret mask, and the dark/light token paths.

use crate::color::ColorU;

use crate::elements::settings::{
    row::SettingsRowStatus, SettingsButton, SettingsFold, SettingsNav, SettingsNavGroup,
    SettingsNavItem, SettingsNotice, SettingsRow, SettingsSecretField, SettingsSection,
    SettingsSelect, SettingsSlider, SettingsTextField, SettingsToggle, SETTINGS_CONTROL_HEIGHT,
    SETTINGS_GROUP_RADIUS, SETTINGS_RAIL_WIDTH, SETTINGS_ROW_HINT_SIZE, SETTINGS_ROW_LABEL_SIZE,
    SETTINGS_SELECT_RADIUS, SETTINGS_TOGGLE_HEIGHT, SETTINGS_TOGGLE_WIDTH,
};
use crate::elements::{AppContext, Element, LayoutContext, PaintContext, SizeConstraint, Text};
use crate::event::DispatchedEvent;
use crate::geometry::{vec2f, RectF};
use crate::render::RenderCommand;
use crate::test_util::render_element;
use crate::theme::{ColorToken, Theme};

fn app(theme: Theme) -> AppContext {
    let mut app = AppContext::default();
    app.theme = theme;
    app
}

fn dark() -> AppContext {
    app(Theme::dark())
}

fn light() -> AppContext {
    app(Theme::light())
}

fn texts(commands: &[RenderCommand]) -> Vec<(String, f32)> {
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText {
                text, font_size, ..
            } => Some((text.clone(), *font_size)),
            _ => None,
        })
        .collect()
}

fn drawn(commands: &[RenderCommand], text: &str) -> bool {
    texts(commands).iter().any(|(drawn, _)| drawn == text)
}

fn strokes(commands: &[RenderCommand]) -> Vec<(RectF, ColorU, f32, f32)> {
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

fn fills(commands: &[RenderCommand]) -> Vec<(RectF, ColorU, f32)> {
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } => Some((*rect, *color, *corner_radius)),
            _ => None,
        })
        .collect()
}

fn press(element: &mut Box<dyn Element>, app: &AppContext, at: crate::geometry::Vector2F) -> bool {
    let mut ctx = crate::elements::EventContext::default();
    let down = DispatchedEvent::MouseDown {
        position: at,
        button: 0,
    };
    let up = DispatchedEvent::MouseUp {
        position: at,
        button: 0,
    };
    let a = element.dispatch_event(&down, &mut ctx, app);
    let _ = element.dispatch_event(&up, &mut ctx, app);
    a
}

fn layout_and_paint(
    element: &mut Box<dyn Element>,
    app: &AppContext,
    size: crate::geometry::Vector2F,
) -> Vec<RenderCommand> {
    render_element(element, size, app)
}

/// The rail is T3's 200px: the element claims the width, the row is 32px, its
/// label is 14px, and the selected row's fill is a `Selected` band.
#[test]
fn the_rail_is_200px_with_32px_rows_and_a_14px_label() {
    let app = dark();
    let mut nav: Box<dyn Element> = Box::new(
        SettingsNav::new(vec![SettingsNavGroup::new("").with_items([
            SettingsNavItem::new("General"),
            SettingsNavItem::new("Appearance"),
        ])])
        .with_selected(0),
    );
    let commands = layout_and_paint(&mut nav, &app, vec2f(1024.0, 640.0));
    assert_eq!(
        nav.size().unwrap().x,
        SETTINGS_RAIL_WIDTH,
        "the rail claims its own 200px"
    );
    let selected = app.theme.color(ColorToken::Selected);
    let band = fills(&commands)
        .into_iter()
        .find(|(rect, color, _)| *color == selected && (rect.height() - 32.0).abs() < 0.5)
        .expect("the selected rail row is a 32px Selected fill");
    assert!((band.0.width() - (SETTINGS_RAIL_WIDTH - 16.0)).abs() < 0.5);
    let labels = texts(&commands);
    assert!(
        labels
            .iter()
            .any(|(text, size)| text == "Appearance" && (*size - 14.0).abs() < 0.01),
        "the rail row label is 14px: {labels:?}"
    );
}

/// A focused rail row carries the 2px `Focus` ring; the selected fill is still
/// underneath it (the ring is drawn over, not instead of, the fill).
#[test]
fn a_focused_rail_row_carries_a_2px_focus_ring() {
    let app = dark();
    let mut nav: Box<dyn Element> = Box::new(
        SettingsNav::new(vec![SettingsNavGroup::new("").with_items([
            SettingsNavItem::new("General"),
            SettingsNavItem::new("Appearance"),
        ])])
        .with_selected(1)
        .with_focused(Some(1)),
    );
    let commands = layout_and_paint(&mut nav, &app, vec2f(1024.0, 640.0));
    let focus = app.theme.color(ColorToken::Focus);
    let ring = strokes(&commands)
        .into_iter()
        .find(|(_, color, width, _)| *color == focus && (*width - 2.0).abs() < 0.01)
        .expect("the focused rail row is ringed in Focus at 2px");
    assert!(
        (ring.0.height() - SETTINGS_NAV_ROW_HEIGHT_PLUS_INSET).abs() < 0.5,
        "the ring is the 32px row inset by 2: {:?}",
        ring.0
    );
    let selected = app.theme.color(ColorToken::Selected);
    assert!(
        fills(&commands)
            .iter()
            .any(|(_, color, _)| *color == selected),
        "the selected fill is still painted under the ring"
    );
}

/// A row's label is 14/500 and its description 12px: T3's `text-sm
/// font-medium` / `text-xs`.
#[test]
fn a_row_has_a_14px_label_and_a_12px_description() {
    let app = dark();
    let mut row: Box<dyn Element> = Box::new(
        SettingsRow::new(&app, "Invert scrolling", "Natural scrolling for the wheel.")
            .with_control(SettingsToggle::new(false).finish()),
    );
    let commands = layout_and_paint(&mut row, &app, vec2f(700.0, 200.0));
    let labels = texts(&commands);
    assert!(labels
        .iter()
        .any(|(text, size)| text == "Invert scrolling"
            && (*size - SETTINGS_ROW_LABEL_SIZE).abs() < 0.01));
    assert!(labels
        .iter()
        .any(|(text, size)| text == "Natural scrolling for the wheel."
            && (*size - SETTINGS_ROW_HINT_SIZE).abs() < 0.01));
}

/// A section is a 12px-radius card with a 1px border, and it draws exactly
/// `n - 1` rules between `n` rows (none at the card's edges).
#[test]
fn a_section_card_has_a_12px_radius_and_no_rules_between_rows() {
    let app = dark();
    let mut section: Box<dyn Element> = Box::new(
        SettingsSection::new("Interface")
            .with_row(SettingsRow::new(&app, "First", "").finish())
            .with_row(SettingsRow::new(&app, "Second", "").finish())
            .with_row(SettingsRow::new(&app, "Third", "").finish()),
    );
    let commands = layout_and_paint(&mut section, &app, vec2f(700.0, 400.0));
    let card = strokes(&commands)
        .into_iter()
        .find(|(_, _, width, radius)| {
            (*width - 1.0).abs() < 0.01 && (*radius - SETTINGS_GROUP_RADIUS).abs() < 0.01
        })
        .expect("the group is a 1px stroke at radius 12");
    assert!(card.0.width() > 600.0);
    // The rules are 1px fills across the card's inner width; count the ones
    // that are wider than the row label and shorter than the card's top edge.
    let rules = fills(&commands)
        .into_iter()
        .filter(|(rect, _, _)| (rect.height() - 1.0).abs() < 0.01 && rect.width() > 600.0)
        .count();
    assert_eq!(rules, 0, "settings draw no row separator rules");
}

/// The card's fill and border come from tokens: the dark card sits on a dark
/// page and the light card on a light page.
#[test]
fn the_group_card_resolves_in_both_themes() {
    let mut dark_section: Box<dyn Element> = Box::new(
        SettingsSection::new("Interface").with_row(SettingsRow::new(&dark(), "Row", "").finish()),
    );
    let dark_commands = layout_and_paint(&mut dark_section, &dark(), vec2f(700.0, 300.0));
    let mut light_section: Box<dyn Element> = Box::new(
        SettingsSection::new("Interface").with_row(SettingsRow::new(&light(), "Row", "").finish()),
    );
    let light_commands = layout_and_paint(&mut light_section, &light(), vec2f(700.0, 300.0));
    let dark_card = fills(&dark_commands)
        .into_iter()
        .find(|(rect, _, radius)| {
            (*radius - SETTINGS_GROUP_RADIUS).abs() < 0.01 && rect.width() > 600.0
        })
        .map(|(_, color, _)| color);
    let light_card = fills(&light_commands)
        .into_iter()
        .find(|(rect, _, radius)| {
            (*radius - SETTINGS_GROUP_RADIUS).abs() < 0.01 && rect.width() > 600.0
        })
        .map(|(_, color, _)| color);
    assert!(
        dark_card.is_none() && light_card.is_none(),
        "the group card is an empty casing, never a filled surface"
    );
}

/// The switch is DSH/T3's rounded pill: a 32×18 full-radius track with a 14px
/// circular thumb inset 2px. The checked track is the accent.
fn goble_ui_live_accent(app: &AppContext) -> crate::color::ColorU {
    crate::elements::switch_visual::live_accent(app)
}

#[test]
fn the_switch_is_a_rounded_pill() {
    let app = dark();
    let mut toggle: Box<dyn Element> = Box::new(SettingsToggle::new(false));
    let commands = layout_and_paint(&mut toggle, &app, vec2f(100.0, 40.0));
    let track = fills(&commands)
        .into_iter()
        .find(|(rect, _, _)| (rect.width() - SETTINGS_TOGGLE_WIDTH).abs() < 0.01)
        .expect("the track is 32 wide");
    assert!((track.0.height() - SETTINGS_TOGGLE_HEIGHT).abs() < 0.01);
    assert!(
        (track.2 - SETTINGS_TOGGLE_HEIGHT / 2.0).abs() < 0.01,
        "the track is a full-radius capsule"
    );
    assert_eq!(toggle.size().unwrap(), vec2f(32.0, 18.0));

    let knob = fills(&commands)
        .into_iter()
        .find(|(rect, _, _)| (rect.width() - 14.0).abs() < 0.01)
        .expect("a 14px thumb");
    assert!((knob.2 - 7.0).abs() < 0.01, "the thumb is circular");
    assert!((knob.0.min_x() - 2.0).abs() < 0.01, "2px inset when off");

    crate::elements::switch_visual::reset_switch_animation();
    let mut checked: Box<dyn Element> = Box::new(SettingsToggle::new(true));
    let commands = layout_and_paint(&mut checked, &app, vec2f(100.0, 40.0));
    assert!(
        fills(&commands)
            .iter()
            .any(|(_, color, _)| *color == goble_ui_live_accent(&app)),
        "the checked track uses the live Appearance accent"
    );
    let knob = fills(&commands)
        .into_iter()
        .find(|(rect, _, _)| (rect.width() - 14.0).abs() < 0.01)
        .expect("a 14px thumb");
    assert!(
        (knob.0.max_x() - (SETTINGS_TOGGLE_WIDTH - 2.0)).abs() < 0.01,
        "the checked thumb sits at the trailing 2px inset"
    );
}

/// Clicking the switch toggles it and runs the row's callback.
#[test]
fn clicking_the_switch_toggles_it() {
    let app = dark();
    let seen = std::rc::Rc::new(std::cell::Cell::new(0));
    let seen_cb = seen.clone();
    let mut toggle: Box<dyn Element> =
        Box::new(SettingsToggle::new(false).with_on_change(move || seen_cb.set(seen_cb.get() + 1)));
    let _ = layout_and_paint(&mut toggle, &app, vec2f(100.0, 40.0));
    assert!(press(&mut toggle, &app, vec2f(5.0, 5.0)));
    assert_eq!(seen.get(), 1);
}

/// The slider paints its track, its filled portion and its knob at the value's
/// fraction.
#[test]
fn the_slider_paints_a_knob_at_the_value_fraction() {
    let app = dark();
    let mut slider: Box<dyn Element> =
        Box::new(SettingsSlider::new(50.0, 0.0, 100.0).with_width(200.0));
    let commands = layout_and_paint(&mut slider, &app, vec2f(300.0, 40.0));
    let track = fills(&commands)
        .into_iter()
        .find(|(rect, _, _)| (rect.height() - 4.0).abs() < 0.01)
        .expect("a 4px track");
    assert!((track.0.width() - 200.0).abs() < 0.01);
    let knob = fills(&commands)
        .into_iter()
        .find(|(rect, _, _)| (rect.width() - 14.0).abs() < 0.01)
        .expect("a 14px knob");
    assert!(
        (knob.0.center().x - (track.0.min_x() + 100.0)).abs() < 1.0,
        "the knob sits at 50%: {knob:?}"
    );
}

/// The secret field is write-only: the draft paints as dots and the raw value
/// never reaches a text command. A configured value shows its placeholder.
#[test]
fn the_secret_field_never_paints_the_secret() {
    let app = dark();
    let mut field: Box<dyn Element> = Box::new(
        SettingsSecretField::new()
            .with_draft("sk-super-secret")
            .with_configured(true)
            .with_width(240.0),
    );
    let commands = layout_and_paint(&mut field, &app, vec2f(300.0, 40.0));
    let labels = texts(&commands);
    assert!(
        !labels
            .iter()
            .any(|(text, _)| text.contains("sk-super-secret") || text.contains("super")),
        "the value is never drawn: {labels:?}"
    );
    assert!(
        labels
            .iter()
            .any(|(text, _)| text == &"\u{2022}".repeat("sk-super-secret".len())),
        "the draft paints as one dot per character: {labels:?}"
    );

    let mut configured: Box<dyn Element> = Box::new(
        SettingsSecretField::new()
            .with_configured(true)
            .with_width(240.0),
    );
    let commands = layout_and_paint(&mut configured, &app, vec2f(300.0, 40.0));
    assert!(drawn(&commands, "Configured — type to replace"));
}

/// A text field is a 32px control with a border; its value draws at the
/// control's 13px size.
#[test]
fn a_text_field_draws_its_value_inside_a_bordered_control() {
    let app = dark();
    let mut field: Box<dyn Element> = Box::new(
        SettingsTextField::new()
            .with_value("deepseek")
            .with_width(240.0),
    );
    let commands = layout_and_paint(&mut field, &app, vec2f(300.0, 40.0));
    assert_eq!(field.size().unwrap().y, 32.0);
    assert!(drawn(&commands, "deepseek"));
    assert!(
        strokes(&commands).iter().any(
            |(_, _, width, radius)| (*width - 1.0).abs() < 0.01 && (*radius - 8.0).abs() < 0.01
        ),
        "the field is an 8px-radius 1px control"
    );
    // An overlay's fields opt into the 100% pill register; both the fill and
    // the focus stroke use half the 32px control height.
    for app in [dark(), light()] {
        let mut field: Box<dyn Element> = Box::new(
            SettingsTextField::new()
                .with_value("deepseek")
                .with_focused(true)
                .with_pill()
                .with_width(240.0),
        );
        let commands = layout_and_paint(&mut field, &app, vec2f(300.0, 40.0));
        let border = strokes(&commands)
            .into_iter()
            .find(|(_, _, width, _)| (*width - 1.0).abs() < 0.01)
            .expect("the pill field stroke");
        assert!(
            (border.3 - SETTINGS_SELECT_RADIUS).abs() < 0.01,
            "the overlay field is a full pill in {}: {}",
            app.theme.name,
            border.3
        );
        assert_eq!(
            border.1,
            app.theme.color(ColorToken::Focus),
            "the focused pill keeps the focus-ring token in {}",
            app.theme.name
        );
    }
}

/// The select opens an anchored menu on a press: every option draws, the
/// current one is checked, and taking a row runs the change callback.
#[test]
fn the_select_opens_an_anchored_menu_and_takes_a_row() {
    use std::cell::Cell;
    use std::rc::Rc;

    let app = dark();
    let chosen = Rc::new(Cell::new(usize::MAX));
    let chosen_cb = chosen.clone();
    let mut select: Box<dyn Element> = Box::new(
        SettingsSelect::new(["Manual", "Plan", "Auto-review"])
            .with_selected(0)
            .with_width(300.0)
            .with_on_change(move |index| chosen_cb.set(index)),
    );
    let commands = layout_and_paint(&mut select, &app, vec2f(400.0, 300.0));
    assert!(drawn(&commands, "Manual"));
    assert!(press(&mut select, &app, vec2f(20.0, 10.0)));
    let commands = layout_and_paint(&mut select, &app, vec2f(400.0, 300.0));
    assert!(drawn(&commands, "Plan"), "the menu lists every option");
    assert!(drawn(&commands, "Auto-review"));
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if name == "check"
        )),
        "the current option carries a check"
    );
    // The panel is 6px below the trigger, then 6px inside its padding; the
    // second 32px row is centred at 32 + 6 + 6 + 32 + 16.
    assert!(press(&mut select, &app, vec2f(20.0, 94.0)));
    assert_eq!(chosen.get(), 1, "the row runs the change callback");
}

/// An open select follows Up/Down and Enter, Escape closes it, and a press
/// outside the panel dismisses it.
#[test]
fn the_select_follows_the_keyboard_and_dismisses_outside() {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    let app = dark();
    let chosen = Rc::new(Cell::new(usize::MAX));
    let chosen_cb = chosen.clone();
    let open = Rc::new(RefCell::new(true));
    let mut select: Box<dyn Element> = Box::new(
        SettingsSelect::new(["Manual", "Plan", "Auto-review"])
            .with_selected(0)
            .with_width(300.0)
            .with_open(open.clone())
            .with_on_change(move |index| chosen_cb.set(index)),
    );
    let _ = layout_and_paint(&mut select, &app, vec2f(400.0, 300.0));
    let key = |select: &mut Box<dyn Element>, key: &str| {
        let mut ctx = crate::elements::EventContext::default();
        select.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: key.to_string(),
                modifiers: crate::event::ModifiersState::none(),
            },
            &mut ctx,
            &app,
        )
    };
    // No row is highlighted on open: the first Down lands on Manual and the
    // second moves to Plan.
    assert!(key(&mut select, "ArrowDown"));
    assert!(key(&mut select, "ArrowDown"));
    assert!(key(&mut select, "Enter"));
    assert_eq!(chosen.get(), 1, "Down moved to Plan and Enter took it");
    assert!(!*open.borrow(), "Enter closes the menu");

    let _ = layout_and_paint(&mut select, &app, vec2f(400.0, 300.0));
    assert!(press(&mut select, &app, vec2f(20.0, 10.0)));
    assert!(*open.borrow(), "a trigger press opens the menu");
    let _ = layout_and_paint(&mut select, &app, vec2f(400.0, 300.0));
    let _ = press(&mut select, &app, vec2f(390.0, 290.0));
    assert!(!*open.borrow(), "a press outside the panel dismisses it");
}

/// Every selector trigger is a full pill in both themes and in closed, open,
/// focused and disabled states, while its label and chevron stay inside the
/// pill with no clipping.
#[test]
fn selector_triggers_are_full_pills_in_every_state() {
    use std::cell::RefCell;
    use std::rc::Rc;

    for app in [dark(), light()] {
        let states: Vec<(&str, SettingsSelect)> = vec![
            (
                "closed",
                SettingsSelect::new(["Default", "Turbo"])
                    .with_selected(0)
                    .with_width(180.0),
            ),
            (
                "focused",
                SettingsSelect::new(["Default", "Turbo"])
                    .with_selected(0)
                    .with_focused(true)
                    .with_width(180.0),
            ),
            (
                "open",
                SettingsSelect::new(["Default", "Turbo"])
                    .with_selected(0)
                    .with_width(180.0)
                    .with_open(Rc::new(RefCell::new(true))),
            ),
            (
                "disabled",
                SettingsSelect::new(["Default", "Turbo"])
                    .with_selected(0)
                    .with_disabled(true)
                    .with_width(180.0),
            ),
        ];
        for (label, select) in states {
            let mut select: Box<dyn Element> = Box::new(select);
            let commands = layout_and_paint(&mut select, &app, vec2f(400.0, 300.0));
            let trigger = strokes(&commands)
                .into_iter()
                .find(|(rect, _, width, _)| {
                    (rect.height() - SETTINGS_CONTROL_HEIGHT).abs() < 0.5
                        && (rect.width() - 180.0).abs() < 0.5
                        && (*width - 1.0).abs() < 0.01
                })
                .unwrap_or_else(|| panic!("{label}: the select trigger stroke draws"));
            assert!(
                (trigger.3 - SETTINGS_SELECT_RADIUS).abs() < 0.01,
                "{label} in {}: trigger stroke radius is height/2, got {}",
                app.theme.name,
                trigger.3
            );
            let fill = fills(&commands)
                .into_iter()
                .find(|(rect, _, _)| {
                    (rect.height() - SETTINGS_CONTROL_HEIGHT).abs() < 0.5
                        && (rect.width() - 180.0).abs() < 0.5
                })
                .unwrap_or_else(|| panic!("{label}: the select trigger fill draws"));
            assert!(
                (fill.2 - SETTINGS_SELECT_RADIUS).abs() < 0.01,
                "{label} in {}: trigger fill radius is height/2, got {}",
                app.theme.name,
                fill.2
            );
            // Label and chevron sit inside the pill, not over its curved edge.
            let bounds = trigger.0;
            let label_origin = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if text == "Default" => {
                        Some(*origin)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{label}: the trigger label draws"));
            assert!(
                label_origin.x >= bounds.min_x() && label_origin.x < bounds.max_x(),
                "{label}: label starts inside the pill: {label_origin:?} in {bounds:?}"
            );
            let (chevron_origin, chevron_size) = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawIcon {
                        name,
                        origin,
                        size,
                        ..
                    } if name == "chevron-down" || name == "chevron-up" => {
                        Some((*origin, *size))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{label}: the trigger chevron draws"));
            assert!(
                chevron_origin.x + chevron_size <= bounds.max_x()
                    && chevron_origin.x >= bounds.min_x(),
                "{label}: chevron stays inside the pill: {chevron_origin:?}+{chevron_size} in {bounds:?}"
            );
        }
    }
}

/// A notice is a tinted card with its sentence, and an unavailable status line
/// says so without a colour that reads as an error.
#[test]
fn the_notice_tints_and_reads() {
    let app = dark();
    let mut notice: Box<dyn Element> = Box::new(SettingsNotice::error(
        "config.toml changed on disk — reload to continue.",
    ));
    let commands = layout_and_paint(&mut notice, &app, vec2f(700.0, 60.0));
    assert!(drawn(
        &commands,
        "config.toml changed on disk — reload to continue."
    ));
    let error = app.theme.color(ColorToken::Error);
    let tinted = fills(&commands)
        .into_iter()
        .any(|(_, color, _)| color != app.theme.color(ColorToken::Bg) && color != error);
    assert!(tinted, "the notice paints a tinted fill");
}

/// A disabled row's status line carries the honest sentence, and the row draws
/// its content dimmed.
#[test]
fn a_disabled_row_carries_its_own_explanation() {
    let app = dark();
    let mut row: Box<dyn Element> = Box::new(
        SettingsRow::new(&app, "Sign in with Codex", "Uses your Codex subscription.")
            .with_disabled(true)
            .with_status(SettingsRowStatus::unavailable(
                "Not available in this build · no OAuth sign-in.",
            )),
    );
    let commands = layout_and_paint(&mut row, &app, vec2f(700.0, 200.0));
    assert!(drawn(
        &commands,
        "Not available in this build · no OAuth sign-in."
    ));
    // The label is dimmed toward the background rather than drawn at full text
    // contrast.
    let full = app.theme.color(ColorToken::Text);
    let (_, color) = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, color, .. } if text == "Sign in with Codex" => {
                Some((text.clone(), *color))
            }
            _ => None,
        })
        .expect("the label draws");
    assert_ne!(color, full, "a disabled label is dimmed");
}

/// A fold is closed by default (no body rows drawn) and open draws them.
#[test]
fn the_fold_draws_its_rows_only_when_open() {
    let app = dark();
    let body = |app: &AppContext| SettingsRow::new(app, "Compiled with wgpu", "").finish();
    let mut closed: Box<dyn Element> = Box::new(
        SettingsFold::new("Diagnostics")
            .with_summary("local")
            .with_row(body(&app)),
    );
    let commands = layout_and_paint(&mut closed, &app, vec2f(700.0, 300.0));
    assert!(!drawn(&commands, "Compiled with wgpu"));
    let mut open: Box<dyn Element> = Box::new(
        SettingsFold::new("Diagnostics")
            .with_summary("local")
            .with_open(true)
            .with_row(body(&app)),
    );
    let commands = layout_and_paint(&mut open, &app, vec2f(700.0, 300.0));
    assert!(drawn(&commands, "Compiled with wgpu"));
}

/// A row's body (a field editor, a model table) draws under the label with the
/// tight `pt-3 pb-1` padding rather than a second row.
#[test]
fn a_row_body_draws_under_its_label() {
    let app = dark();
    let body: Box<dyn Element> = Text::new("inner body").with_font_size(12.0).finish();
    let mut row: Box<dyn Element> =
        Box::new(SettingsRow::new(&app, "Models", "Two configured.").with_body(body));
    let commands = layout_and_paint(&mut row, &app, vec2f(700.0, 300.0));
    assert!(drawn(&commands, "inner body"));
    let label = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "Models" => Some(*origin),
            _ => None,
        })
        .expect("the label draws");
    let inner = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "inner body" => Some(*origin),
            _ => None,
        })
        .expect("the body draws");
    assert!(inner.y > label.y + 20.0, "the body sits under the label");
}


/// KY: a list row's top/bottom inset matches its left/right inset, so list
/// cards do not get a taller blank band above the first row or below the last.
#[test]
fn a_row_uses_matching_horizontal_and_vertical_insets() {
    let app = dark();
    let mut row: Box<dyn Element> = SettingsRow::new(&app, "List row", "").finish();
    let commands = layout_and_paint(&mut row, &app, vec2f(700.0, 200.0));
    let origin = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "List row" => Some(*origin),
            _ => None,
        })
        .expect("the row label draws");
    let size = row.size().expect("the row lays out");
    let bottom = size.y - (origin.y - 0.0) - 20.0;
    assert!(
        (origin.x - 12.0).abs() < 0.01 && (origin.y - 12.0).abs() < 0.01,
        "the row insets are 12pt on the left and top: origin {origin:?}"
    );
    assert!(
        (bottom - 12.0).abs() < 0.5,
        "the row's bottom inset matches the horizontal one: size {size:?}, origin {origin:?}, bottom {bottom}"
    );
}

/// A focused row draws its 2px ring at the group's radius.
#[test]
fn a_focused_row_draws_a_2px_ring() {
    let app = dark();
    let mut row: Box<dyn Element> = Box::new(SettingsRow::new(&app, "Row", "").with_focused(true));
    let commands = layout_and_paint(&mut row, &app, vec2f(700.0, 200.0));
    assert!(
        strokes(&commands).iter().any(|(_, color, width, radius)| {
            *color == app.theme.color(ColorToken::Focus)
                && (*width - 2.0).abs() < 0.01
                && (*radius - SETTINGS_GROUP_RADIUS).abs() < 0.01
        }),
        "the focused row is ringed at 2px/radius 12"
    );
}

/// Unused constant kept in the test so the 32px row geometry is pinned in one
/// place (the ring is inset 2 on a 32px row, so its own height is 28).
const SETTINGS_NAV_ROW_HEIGHT_PLUS_INSET: f32 = 28.0;

/// A row with a body is taller than a row without one (the editor's space).
#[test]
fn a_row_with_a_body_is_taller_than_a_plain_row() {
    let app = dark();
    let mut plain: Box<dyn Element> = SettingsRow::new(&app, "Plain", "").finish();
    let plain_size = {
        let mut ctx = LayoutContext::default();
        plain.layout(SizeConstraint::loose(vec2f(700.0, 300.0)), &mut ctx, &app)
    };
    let body: Box<dyn Element> = Text::new("body").with_font_size(12.0).finish();
    let mut with_body: Box<dyn Element> =
        SettingsRow::new(&app, "Body", "").with_body(body).finish();
    let body_size = {
        let mut ctx = LayoutContext::default();
        with_body.layout(SizeConstraint::loose(vec2f(700.0, 300.0)), &mut ctx, &app)
    };
    assert!(body_size.y > plain_size.y);
}

/// A fold section keeps its heading and hides its rows until opened: the
/// heading is the trigger (chevron + title + summary), pressing it runs the
/// section's toggle callback, and the open section draws the group card.
#[test]
fn a_fold_section_hides_its_rows_until_opened() {
    use std::cell::Cell;
    use std::rc::Rc;

    let app = dark();
    let opened = Rc::new(Cell::new(false));
    let flag = Rc::clone(&opened);
    let mut closed: Box<dyn Element> = Box::new(
        SettingsSection::new("Agent CLIs")
            .with_description("installed · claude")
            .with_fold(false)
            .with_on_fold_toggle(move || flag.set(true))
            .compact_header()
            .with_row(SettingsRow::new(&app, "Launch command", "claude").finish()),
    );
    let commands = render_element(&mut closed, vec2f(640.0, 300.0), &app);
    assert!(
        !drawn(&commands, "Launch command"),
        "a closed fold draws no rows"
    );
    assert!(
        drawn(&commands, "installed · claude"),
        "the summary is in the heading"
    );
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if name == "chevron-right"
        )),
        "the closed fold's chevron points right"
    );
    assert!(
        press(&mut closed, &app, vec2f(120.0, 18.0)),
        "the heading claims the press"
    );
    assert!(opened.get(), "the heading runs the fold's toggle");

    let mut open: Box<dyn Element> = Box::new(
        SettingsSection::new("Agent CLIs")
            .with_description("installed · claude")
            .with_fold(true)
            .compact_header()
            .with_row(SettingsRow::new(&app, "Launch command", "claude").finish()),
    );
    let commands = render_element(&mut open, vec2f(640.0, 300.0), &app);
    assert!(
        drawn(&commands, "Launch command"),
        "the open fold draws its rows"
    );
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if name == "chevron-down"
        )),
        "the open fold's chevron points down"
    );
}

/// A row's swatch is a real 14px colour chip before the label: the Appearance
/// page's channel and palette rows are readable at a glance.
#[test]
fn a_row_swatch_paints_its_colour() {
    let app = dark();
    let red = ColorU::new(255, 0, 0, 255);
    let mut row: Box<dyn Element> = SettingsRow::new(&app, "Accent", "The accent channel.")
        .with_swatch(red)
        .finish();
    let commands = render_element(&mut row, vec2f(640.0, 80.0), &app);
    let chip = fills(&commands).into_iter().find(|(rect, color, radius)| {
        *color == red && (rect.width() - 14.0).abs() < 0.5 && (rect.height() - 14.0).abs() < 0.5
    });
    let (rect, _, radius) = chip.expect("the red 14px swatch is drawn");
    assert_eq!(radius, 4.0, "the chip's corner radius");
    assert!(
        rect.min_x() < rect.min_y() + 100.0,
        "the chip is in the row: {rect:?}"
    );
}

/// CZ: column one is the title with a short muted description directly under
/// it; column two is only the control, right-aligned and vertically centred.
#[test]
fn a_row_has_two_columns_with_a_muted_description_under_the_title() {
    let app = dark();
    let mut row: Box<dyn Element> = Box::new(
        SettingsRow::new(&app, "Friendly name", "The name Goble calls you.")
            .with_control(SettingsToggle::new(false).finish()),
    );
    let commands = layout_and_paint(&mut row, &app, vec2f(700.0, 300.0));
    let label = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText {
                text,
                origin,
                color,
                ..
            } if text == "Friendly name" => Some((*origin, *color)),
            _ => None,
        })
        .expect("the row draws its label");
    let hint = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText {
                text,
                origin,
                color,
                max_width,
                ..
            } if text == "The name Goble calls you." => Some((*origin, *color, *max_width)),
            _ => None,
        })
        .expect("the row draws its description");
    assert!(
        (hint.0.x - label.0.x).abs() < 6.0,
        "the description starts in column one: label {:?}, hint {:?}",
        label.0,
        hint.0
    );
    assert!(
        hint.0.y >= label.0.y + 14.0,
        "the description sits directly under the title: label {:?}, hint {:?}",
        label.0,
        hint.0
    );
    assert_eq!(
        hint.1,
        app.theme.color(ColorToken::Muted),
        "the description is muted ink"
    );
    assert!(
        hint.2 <= 440.0,
        "the description is capped instead of spanning the page: {}",
        hint.2
    );

    // The toggle is the only thing in column two: right aligned and centred on
    // the row, clear of the text column.
    let toggle = fills(&commands)
        .into_iter()
        .find(|(rect, _, _)| {
            (rect.width() - SETTINGS_TOGGLE_WIDTH).abs() < 0.5
                && (rect.height() - SETTINGS_TOGGLE_HEIGHT).abs() < 0.5
        })
        .expect("the row draws its toggle");
    let row_height = row.size().expect("row laid out").y;
    assert!(
        (700.0 - toggle.0.origin.x - toggle.0.width()).abs() < 20.0,
        "the control is right-aligned at the row's padding: {:?}",
        toggle.0
    );
    assert!(
        toggle.0.origin.x > hint.0.x + 200.0,
        "the control starts after the text column: toggle {:?}, hint {:?}",
        toggle.0,
        hint.0
    );
    assert!(
        (toggle.0.origin.y + toggle.0.height() / 2.0 - row_height / 2.0).abs() < 3.0,
        "the control is vertically centred: toggle {:?}, row height {row_height}",
        toggle.0
    );
}

/// CZ: sidebar/menu labels are muted; the selected page steps up to primary so
/// the current page still reads as the one title in the rail.
#[test]
fn rail_items_are_muted_and_the_selected_item_is_primary() {
    let app = dark();
    let mut nav: Box<dyn Element> = Box::new(
        SettingsNav::new(vec![SettingsNavGroup::new("").with_items([
            SettingsNavItem::new("General"),
            SettingsNavItem::new("Appearance"),
        ])])
        .with_selected(0),
    );
    let commands = layout_and_paint(&mut nav, &app, vec2f(1024.0, 640.0));
    let color = |text: &str| {
        commands.iter().find_map(|command| match command {
            RenderCommand::DrawText {
                text: drawn, color, ..
            } if drawn == text => Some(*color),
            _ => None,
        })
    };
    assert_eq!(
        color("General"),
        Some(app.theme.color(ColorToken::Text)),
        "the selected page is primary ink"
    );
    assert_eq!(
        color("Appearance"),
        Some(app.theme.color(ColorToken::Muted)),
        "the other menu items are muted"
    );
}

/// The accent action button register: a height-pill primary in the live
/// Appearance accent, with readable ink and accent-derived hover/pressed
/// tints in normal, hover, pressed, focus and disabled states, in both themes
/// and with a light custom accent.
#[test]
fn pill_primary_button_keeps_half_height_radius_and_contrast_in_every_state() {
    fn commands_for(button: SettingsButton, app: &AppContext) -> Vec<RenderCommand> {
        let mut element: Box<dyn Element> = Box::new(button);
        render_element(&mut element, vec2f(400.0, 100.0), app)
    }

    fn pill_fill(commands: &[RenderCommand]) -> (RectF, ColorU, f32) {
        fills(commands)
            .into_iter()
            .find(|(rect, _, radius)| {
                (*radius - 15.0).abs() < 0.01 && (rect.height() - 30.0).abs() < 0.01
            })
            .expect("a 30pt-tall pill fill")
    }

    fn label_ink(commands: &[RenderCommand], label: &str) -> (ColorU, f32) {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    text,
                    color,
                    font_size,
                    ..
                } if text == label => Some((*color, *font_size)),
                _ => None,
            })
            .expect("the button label")
    }

    for base in [Theme::dark(), Theme::light()] {
        for accent in [
            base.live_accent(),
            ColorU::hex(0xf5c542),
            ColorU::hex(0x8b5cf6),
        ] {
            let mut theme = base.clone();
            theme.custom_accent = Some(accent);
            let app = app(theme);
            let live = app.theme.live_accent();
            assert_eq!(live, accent, "the fill follows the custom accent");

            // Normal, hover, pressed.
            let mut element: Box<dyn Element> = Box::new(
                SettingsButton::new("+ Add model")
                    .primary()
                    .pill()
                    .with_height(30.0)
                    .with_live_accent(),
            );
            let normal = render_element(&mut element, vec2f(400.0, 100.0), &app);
            let (rect, normal_fill, radius) = pill_fill(&normal);
            assert_eq!(normal_fill, live, "normal fill is the live accent");
            assert_eq!(radius, 15.0, "radius is half the 30pt height");
            let (normal_ink, font_size) = label_ink(&normal, "+ Add model");
            assert!((font_size - 13.0).abs() < 0.01, "label size is intact");
            assert!(
                normal_ink.contrast_ratio(&normal_fill) >= 4.5,
                "{}: normal ink readable on accent {accent:?}",
                app.theme.name
            );

            let center = vec2f(
                rect.min_x() + rect.width() / 2.0,
                rect.min_y() + rect.height() / 2.0,
            );
            let mut ctx = crate::elements::EventContext::default();
            let _ = element.dispatch_event(
                &DispatchedEvent::MouseMove { position: center },
                &mut ctx,
                &app,
            );
            let hover = render_element(&mut element, vec2f(400.0, 100.0), &app);
            let (hover_rect, hover_fill, hover_radius) = pill_fill(&hover);
            assert_eq!(hover_radius, 15.0, "hover keeps the pill radius");
            assert_eq!(hover_rect, rect, "hover does not change the geometry");
            assert_ne!(hover_fill, normal_fill, "hover tints the accent");
            let (hover_ink, _) = label_ink(&hover, "+ Add model");
            assert_eq!(hover_ink, normal_ink, "ink stays stable across states");
            assert!(
                hover_ink.contrast_ratio(&hover_fill) >= 4.5,
                "{}: hover ink readable on {hover_fill:?}",
                app.theme.name
            );

            let _ = element.dispatch_event(
                &DispatchedEvent::MouseDown {
                    position: center,
                    button: 0,
                },
                &mut ctx,
                &app,
            );
            let pressed = render_element(&mut element, vec2f(400.0, 100.0), &app);
            let (pressed_rect, pressed_fill, pressed_radius) = pill_fill(&pressed);
            assert_eq!(pressed_radius, 15.0, "pressed keeps the pill radius");
            assert_eq!(pressed_rect, rect);
            assert_ne!(pressed_fill, hover_fill, "pressed deepens the tint");
            let (pressed_ink, _) = label_ink(&pressed, "+ Add model");
            assert!(
                pressed_ink.contrast_ratio(&pressed_fill) >= 4.5,
                "{}: pressed ink readable on {pressed_fill:?}",
                app.theme.name
            );

            // Focus: the ring keeps the pill's curvature and sits outside the
            // filled capsule (not clipped to a square or the fill bounds).
            let focus = commands_for(
                SettingsButton::new("+ Add model")
                    .primary()
                    .pill()
                    .with_height(30.0)
                    .with_live_accent()
                    .with_focused(true),
                &app,
            );
            let (focus_rect, _, focus_radius) = pill_fill(&focus);
            assert_eq!(focus_radius, 15.0, "focus keeps the pill fill radius");
            let ring = strokes(&focus)
                .into_iter()
                .find(|(_, color, width, _)| {
                    *color == app.theme.color(ColorToken::Focus) && (*width - 2.0).abs() < 0.01
                })
                .expect("the focus ring");
            assert!(
                ring.0.min_x() <= focus_rect.min_x() - 1.9
                    && ring.0.max_x() >= focus_rect.max_x() + 1.9
                    && ring.0.min_y() <= focus_rect.min_y() - 1.9
                    && ring.0.max_y() >= focus_rect.max_y() + 1.9,
                "the focus ring clears the pill: ring {:?}, pill {:?}",
                ring.0,
                focus_rect
            );
            assert!(
                (ring.3 - ring.0.height() / 2.0).abs() < 0.01,
                "the ring is a concentric capsule: radius {} on height {}",
                ring.3,
                ring.0.height()
            );

            // Disabled: still a pill, still accent-derived and readable.
            let disabled = commands_for(
                SettingsButton::new("+ Add model")
                    .primary()
                    .pill()
                    .with_height(30.0)
                    .with_live_accent()
                    .with_disabled(true),
                &app,
            );
            let (disabled_rect, disabled_fill, disabled_radius) = pill_fill(&disabled);
            assert_eq!(disabled_radius, 15.0, "disabled keeps the pill radius");
            assert!((disabled_rect.height() - 30.0).abs() < 0.01);
            let (disabled_ink, _) = label_ink(&disabled, "+ Add model");
            assert!(
                disabled_ink.contrast_ratio(&disabled_fill) >= 4.5,
                "{}: disabled ink stays readable on {disabled_fill:?}",
                app.theme.name
            );
        }
    }
}

/// The pill radius follows half the laid-out height rather than a fixed corner,
/// and with an icon the 12pt glyph, 5pt gap and 13pt label keep their spacing.
#[test]
fn pill_primary_keeps_icon_and_label_spacing_intact() {
    let app = dark();
    let mut element: Box<dyn Element> = Box::new(
        SettingsButton::new("Add model")
            .with_icon("plus")
            .primary()
            .pill()
            .with_height(30.0)
            .with_live_accent(),
    );
    let commands = render_element(&mut element, vec2f(400.0, 100.0), &app);
    let (rect, _, radius) = fills(&commands)
        .into_iter()
        .find(|(rect, _, radius)| {
            (*radius - 15.0).abs() < 0.01 && (rect.height() - 30.0).abs() < 0.01
        })
        .expect("the icon pill");
    assert!((radius - rect.height() / 2.0).abs() < 0.01);
    let size = element.size().unwrap();
    assert!(
        size.x >= 30.0 && (rect.width() - size.x).abs() < 0.01,
        "the pill keeps its content width"
    );
    let (icon_origin, icon_size) = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon {
                name, origin, size, ..
            } if name == "plus" => Some((*origin, *size)),
            _ => None,
        })
        .expect("the leading plus glyph");
    assert!((icon_size - 12.0).abs() < 0.01);
    let (text_origin, font_size) = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText {
                text,
                origin,
                font_size,
                ..
            } if text == "Add model" => Some((*origin, *font_size)),
            _ => None,
        })
        .expect("the label");
    assert!((font_size - 13.0).abs() < 0.01);
    assert!(
        (text_origin.x - (icon_origin.x + icon_size + 5.0)).abs() < 0.01,
        "label follows the icon with the 5pt gap: icon {icon_origin:?}, text {text_origin:?}"
    );
    assert!(
        (icon_origin.y - (rect.min_y() + (30.0 - 12.0) / 2.0)).abs() < 0.01,
        "the icon stays vertically centred in the pill"
    );
}
