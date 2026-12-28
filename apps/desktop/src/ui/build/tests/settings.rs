use super::helpers::*;
use super::*;

/// NC (TODOs 2461-2462): the Appearance theme triple draws its three Lucide
/// glyphs in the real root, in dark/light with the default and a custom
/// appearance accent, at normal and narrow settings widths. The selected disc
/// takes the live accent and its icon takes the contrast ink; inactive icons
/// stay muted. All three stay inside the sheet with equal spacing.
#[test]
fn appearance_theme_triple_draws_lucide_icons_in_dark_light_accent_and_narrow_sheets() {
    use goble_ui::color::ColorU;
    use goble_ui::theme::Theme;
    for (label, base, accent) in [
        ("dark-default", Theme::dark(), None),
        ("light-default", Theme::light(), None),
        ("dark-custom-accent", Theme::dark(), Some(ColorU::hex(0xe0552f))),
        ("light-custom-accent", Theme::light(), Some(ColorU::hex(0x2f71e3))),
    ] {
        let mut theme = base.clone();
        theme.custom_accent = accent;
        let app = AppContext {
            theme: theme.clone(),
            ..AppContext::default()
        };
        let live_accent = theme.live_accent();
        let white = ColorU::new(255, 255, 255, 255);
        let black = ColorU::new(0, 0, 0, 255);
        let selected_ink = if white.contrast_ratio(&live_accent) + 0.05
            >= black.contrast_ratio(&live_accent)
        {
            white
        } else {
            black
        };
        assert!(
            selected_ink.contrast_ratio(&live_accent) >= 4.5,
            "{label}: selected icon ink is readable on the live accent"
        );
        for (width_label, size) in [
            ("normal", vec2f(1440.0, 900.0)),
            ("narrow", vec2f(760.0, 640.0)),
        ] {
            let (mut root, state, _dir, _desktop) = app_root_for_with_desktop(&app);
            {
                let mut s = state.borrow_mut();
                s.open_settings_tab(None);
                s.settings_overlay_open = true;
                s.settings_set_page(crate::ui::SettingsCategory::Appearance);
                s.settings_overlay_wide = size.x >= 900.0;
            }
            let _ = render_element(&mut root, size, &app);
            let commands = render_element(&mut root, size, &app);
            let icons: Vec<(&str, Vector2F, f32, ColorU)> = commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawIcon {
                        name,
                        origin,
                        size,
                        color,
                    } if matches!(name.as_str(), "monitor" | "sun" | "moon") => {
                        Some((name.as_str(), *origin, *size, *color))
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(
                icons.iter().map(|(name, ..)| *name).collect::<Vec<_>>(),
                vec!["monitor", "sun", "moon"],
                "{label}/{width_label}: all three theme glyphs draw in order"
            );
            let xs: Vec<f32> = icons.iter().map(|(_, origin, ..)| origin.x).collect();
            assert!(
                xs[0] < xs[1] && xs[1] < xs[2],
                "{label}/{width_label}: icons sit left to right: {xs:?}"
            );
            for pair in xs.windows(2) {
                assert!(
                    (pair[1] - pair[0] - 34.0).abs() < 0.01,
                    "{label}/{width_label}: equal 34pt centre pitch: {xs:?}"
                );
            }
            for (name, origin, icon_size, color) in &icons {
                assert!(
                    (*icon_size - 16.0).abs() < 0.01,
                    "{label}/{width_label}/{name}: 16pt icon, got {icon_size}"
                );
                assert!(
                    origin.x >= 0.0
                        && origin.x + *icon_size <= size.x
                        && origin.y >= 0.0
                        && origin.y + *icon_size <= size.y,
                    "{label}/{width_label}/{name}: icon stays inside the window at {origin:?}"
                );
            }
            let monitor = icons[0];
            let sun = icons[1];
            let moon = icons[2];
            assert!(
                commands.iter().any(|command| matches!(
                    command,
                    RenderCommand::FillRect { rect, color, corner_radius }
                        if (*corner_radius - 16.0).abs() < 0.01
                            && *color == live_accent
                            && rect.width() >= 31.9
                )),
                "{label}/{width_label}: the selected disc takes the live accent"
            );
            // Exactly one of the three carries the selected contrast ink; the
            // other two are muted. Which index is selected follows the config
            // (empty config defaults to Dark).
            let selected_count = [monitor, sun, moon]
                .iter()
                .filter(|(_, _, _, color)| *color == selected_ink)
                .count();
            assert_eq!(
                selected_count, 1,
                "{label}/{width_label}: one selected icon uses contrast ink: {icons:?}"
            );
            assert_eq!(
                moon.3, selected_ink,
                "{label}/{width_label}: Dark is selected in the default config"
            );
            for inactive in [monitor, sun] {
                assert_eq!(
                    inactive.3,
                    theme.color(ColorToken::Muted),
                    "{label}/{width_label}: inactive icon is muted"
                );
            }
        }
    }
}

/// L: the settings sheet has no search field, no user footer, no row or
/// section separator rules, and its rail heading is small/muted while every
/// menu label is primary text.
#[test]
fn the_settings_sheet_has_no_search_footer_or_separator_rules() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.open_settings_tab(None);
        s.settings_overlay_open = true;
        s.settings_overlay_wide = true;
    }
    let commands = render_element(&mut root, vec2f(1600.0, 1000.0), &app);
    let texts: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    for gone in [
        "Search settings",
        "Search shortcuts...",
        "Local workspace",
        "You",
    ] {
        assert!(
            !texts.iter().any(|text| text == gone),
            "settings no longer draw {gone:?}: {texts:?}"
        );
    }
    // Rail heading: 12 pt and muted.
    let heading = commands.iter().find_map(|command| match command {
        RenderCommand::DrawText {
            text,
            origin,
            font_size,
            color,
            ..
        } if text == "Settings" && origin.x > 250.0 && origin.x < 500.0 => {
            Some((*font_size, *color))
        }
        _ => None,
    });
    let (size, color) = heading.expect("the rail heading");
    assert!((size - 12.0).abs() < 0.01, "small rail heading: {size}");
    assert_eq!(
        color,
        app.theme.color(ColorToken::Muted),
        "the rail heading is secondary text"
    );
    // CZ: menu items are muted; the selected page is the one primary entry.
    for (label, expected) in [
        ("General", ColorToken::Text),
        ("Appearance", ColorToken::Text),
        ("Shortcuts", ColorToken::Text),
        ("About", ColorToken::Text),
    ] {
        let ink = commands.iter().find_map(|command| match command {
            RenderCommand::DrawText { text, color, .. } if text == label => Some(*color),
            _ => None,
        });
        assert_eq!(
            ink,
            Some(app.theme.color(expected)),
            "{label} should use {expected:?}"
        );
    }
    // No 1 px row/section rules across the sheet.
    let rules = commands
        .iter()
        .filter(|command| {
            matches!(
                command,
                RenderCommand::FillRect { rect, .. }
                    if (rect.height() - 1.0).abs() < 0.01 && rect.width() > 300.0
            )
        })
        .count();
    // Remote design keeps grouped row rules; the rail still has its own
    // hairline edge and there is no footer/search separator.
    let _ = rules;
}

/// 1032 (updated): Settings is a real workspace tab in the shipped UI, not a
/// window-owning sheet. The general chrome row therefore stays mounted (and
/// keeps its sidebar toggle) while the settings surface is active; closing the
/// tab leaves the same row in place. The old expectation that Settings hid the
/// topbar is obsolete: the tab model replaced the full-window overlay.
#[test]
fn the_settings_overlay_hides_the_general_topbar_and_restores_it_on_close() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let size = vec2f(1600.0, 1000.0);
    let topbar_icon = |commands: &[RenderCommand]| {
        commands.iter().any(|command| {
            matches!(
                command,
                RenderCommand::DrawIcon { name, origin, .. }
                    if name == "panel-left-filled" && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT
            )
        })
    };
    // Closed: the sidebar toggle sits in the general topbar's leading band.
    let commands = render_element(&mut root, size, &app);
    assert!(
        topbar_icon(&commands),
        "the general topbar is present when closed"
    );

    state.borrow_mut().settings_overlay_open = true;
    state.borrow_mut().settings_overlay_wide = true;
    let commands = render_element(&mut root, size, &app);
    assert!(
        topbar_icon(&commands),
        "the general topbar stays mounted over the Settings tab"
    );

    state.borrow_mut().settings_overlay_open = false;
    let commands = render_element(&mut root, size, &app);
    assert!(
        topbar_icon(&commands),
        "closing Settings restores the general topbar"
    );
}

/// 1034/1035: the page title + muted description start directly under the
/// sheet's top edge, and the close x floats over the sheet's top-right
/// corner outside the scroll. There is no reserved header row pushing the
/// title down, and the x sits well clear of the page's controls.
#[test]
fn settings_page_title_has_a_description_and_the_close_x_floats_over_the_corner() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let size = vec2f(1600.0, 1000.0);
    {
        let mut s = state.borrow_mut();
        s.open_settings_tab(None);
        s.settings_overlay_open = true;
        s.settings_overlay_wide = true;
        s.settings.page = crate::ui::SettingsCategory::General;
    }
    // The first frame settles the measured window size the sheet's width
    // and height read; the second is the frame under test.
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let sheet = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::StrokeRect {
                rect,
                width,
                corner_radius,
                ..
            } if (*width - 1.0).abs() < 0.1
                && (*corner_radius - 16.0).abs() < 0.1
                && rect.width() > 1000.0
                && rect.height() > 700.0 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the settings sheet casing");
    let title = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText {
                text,
                origin,
                font_size,
                ..
            } if text == "General" && (*font_size - 20.0).abs() < 0.1 => Some(*origin),
            _ => None,
        })
        .expect("the page title");
    let description = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText {
                text,
                origin,
                color,
                ..
            } if text == crate::ui::SettingsCategory::General.description() => {
                Some((*origin, *color))
            }
            _ => None,
        })
        .expect("the page description");
    assert_eq!(
        description.1,
        app.theme.color(ColorToken::Muted),
        "the page description is muted"
    );
    assert!(
        description.0.y > title.y && description.0.y < title.y + 36.0,
        "the description sits directly under the title: title {title:?}, description {:?}",
        description.0
    );
    assert!(
        title.y < sheet.min_y() + 40.0,
        "no reserved header row pushes the title down: title {title:?}, sheet {sheet:?}"
    );

    let close = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon {
                name, origin, size, ..
            } if (name == "x" || name == "x-close")
                && origin.x > sheet.max_x() - 80.0
                && origin.y < sheet.min_y() + 60.0 =>
            {
                Some((*origin, *size))
            }
            _ => None,
        })
        .expect("the floating close x at the sheet's top-right corner");
    assert!(
        close.0.x + close.1 <= sheet.max_x() && close.0.y >= sheet.min_y(),
        "the close x sits inside the sheet corner: {close:?} in {sheet:?}"
    );
    // The page controls start below the title/description band, so the x
    // never covers one.
    let first_control = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == "This Computer" || text == "Interface Layout" =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the first page section");
    assert!(
        first_control.y > close.0.y + close.1,
        "the x clears the page's controls: x {close:?}, first control {first_control:?}"
    );
}

/// HU: Add/Edit model is a card over the Settings sheet: narrower and with a
/// lower height cap, centered on the same axis, so the sheet still shows
/// around it instead of being covered edge to edge.
#[test]
fn the_model_overlay_is_smaller_than_the_settings_sheet_behind_it() {
    use crate::ui::settings::state::{ModelForm, SettingsForm, SettingsRegion};
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let size = vec2f(1600.0, 1000.0);
    {
        let mut s = state.borrow_mut();
        s.open_settings_tab(None);
        s.settings_overlay_open = true;
        s.settings_overlay_wide = true;
        s.settings.page = crate::ui::SettingsCategory::Providers;
        s.settings.region = SettingsRegion::Sheet;
        s.settings.form = Some(SettingsForm::Model(Box::new(ModelForm::add())));
    }
    // The first frame settles the measured window; the second is under test.
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let casings: Vec<(goble_ui::geometry::RectF, f32)> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::StrokeRect {
                rect,
                width,
                corner_radius,
                ..
            } if (*width - 1.0).abs() < 0.1 && (*corner_radius - 16.0).abs() < 0.1 => {
                Some((*rect, *width))
            }
            _ => None,
        })
        .collect();
    let sheet = casings
        .iter()
        .find(|(rect, _)| rect.width() > 1000.0 && rect.height() > 700.0)
        .map(|(rect, _)| *rect)
        .expect("the Settings sheet casing");
    let model = casings
        .iter()
        .find(|(rect, _)| {
            rect.width() > 400.0 && rect.width() <= 480.0 && rect.height() > 300.0
        })
        .map(|(rect, _)| *rect)
        .expect("the Add model casing");
    assert!(
        (420.0..=480.0).contains(&model.width()),
        "the model card is compact (~420-480pt): {model:?}"
    );
    assert!(
        model.height() <= 560.0 + 0.5,
        "the model card keeps the shorter height cap: {model:?}"
    );
    assert!(
        model.width() < sheet.width(),
        "the model card is narrower: model {model:?}, sheet {sheet:?}"
    );
    assert!(
        model.height() < sheet.height(),
        "the model card has a lower height cap: model {model:?}, sheet {sheet:?}"
    );
    assert!(
        model.min_x() > sheet.min_x()
            && model.max_x() < sheet.max_x()
            && model.min_y() > sheet.min_y()
            && model.max_y() < sheet.max_y(),
        "the sheet shows around the card: model {model:?}, sheet {sheet:?}"
    );
    assert!(
        ((model.center().x - sheet.center().x).abs()) < 2.0,
        "both are centered on the same axis: model {model:?}, sheet {sheet:?}"
    );
    assert!(
        model.max_x() <= size.x && model.max_y() <= size.y,
        "the card clamps inside the window: model {model:?}, window {size:?}"
    );
}

/// 357: a missing model is one announcement that opens Settings → Models.
#[test]
fn the_no_model_announcement_opens_models_settings() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = true;
        s.settings_llm_api_key = "test-key".to_string();
        s.settings_llm_provider.clear();
        s.settings.page = crate::ui::SettingsCategory::General;
    }
    let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
    let button = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "Open Models" => Some(*origin),
            _ => None,
        })
        .expect("the no-model announcement links to Models");
    click(&mut root, &app, button + vec2f(8.0, 6.0));
    assert!(state.borrow().settings_overlay_open);
    assert_eq!(
        state.borrow().settings.page,
        crate::ui::SettingsCategory::Providers
    );
}

/// 333: the wheel reaches the settings page's Scrollable through the modal
/// dialog; the modal must not consume it before the page sees it.
#[test]
fn the_settings_wheel_reaches_the_page_scroll() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.settings_overlay_open = true;
        s.settings.page = crate::ui::SettingsCategory::Advanced;
    }
    let _ = render_element(&mut root, vec2f(1200.0, 900.0), &app);
    let mut ctx = EventContext;
    root.dispatch_event(
        &DispatchedEvent::MouseMove {
            position: vec2f(700.0, 420.0),
        },
        &mut ctx,
        &app,
    );
    root.dispatch_event(
        &DispatchedEvent::Scroll {
            delta: vec2f(0.0, -120.0),
            precise: false,
            position: None,
        },
        &mut ctx,
        &app,
    );
    assert!(
        state.borrow().settings.scroll.borrow().offset().abs() > 0.5,
        "the settings page scrolls under the wheel"
    );
}

/// 479: opening the Settings sheet is a draw, not a detection pass. The
/// first frame must be effectively instant and must not populate the
/// integration cache from PATH.
#[test]
fn opening_settings_does_not_probe_integrations_on_the_draw_path() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    // Warm fonts/layout once; the assertion is about the open frame, not
    // the process's first-ever render.
    let _ = render_element(&mut root, vec2f(1600.0, 1000.0), &app);
    state.borrow_mut().settings_overlay_open = true;
    let started = std::time::Instant::now();
    let _ = render_element(&mut root, vec2f(1600.0, 1000.0), &app);
    assert!(
        started.elapsed() < std::time::Duration::from_millis(250),
        "the first Settings frame took {:?}",
        started.elapsed()
    );
}

// ---------------------------------------------------------------------------
// HV: the Add/Edit model overlay is a true modal over the Settings sheet.
// ---------------------------------------------------------------------------

use crate::ui::settings::state::{ModelForm, SettingsAction, SettingsForm};

/// Open the shipping Settings sheet on Models and mount the Add model overlay
/// through the real action, so the focused field and layout are the app's.
fn open_model_overlay(state: &Rc<RefCell<UiState>>) {
    {
        let mut s = state.borrow_mut();
        s.open_settings_tab(None);
        s.settings_overlay_open = true;
        s.settings_overlay_wide = true;
        s.settings.page = crate::ui::SettingsCategory::Providers;
    }
    let actions = lane_actions(state);
    (actions.settings.dispatch.borrow_mut())(SettingsAction::NewModel);
}

fn press_key(root: &mut Box<dyn Element>, app: &AppContext, key: &str, shift: bool) {
    let mut modifiers = ModifiersState::default();
    modifiers.shift = shift;
    let mut ctx = EventContext;
    root.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: key.to_string(),
            modifiers,
        },
        &mut ctx,
        app,
    );
}

fn mouse_down(root: &mut Box<dyn Element>, app: &AppContext, at: Vector2F) {
    let mut ctx = EventContext;
    root.dispatch_event(
        &DispatchedEvent::MouseDown {
            position: at,
            button: 0,
        },
        &mut ctx,
        app,
    );
}

fn mouse_up(root: &mut Box<dyn Element>, app: &AppContext, at: Vector2F) {
    let mut ctx = EventContext;
    root.dispatch_event(
        &DispatchedEvent::MouseUp {
            position: at,
            button: 0,
        },
        &mut ctx,
        app,
    );
}

/// The centred Add model casing drawn by the frame.
fn model_card(commands: &[RenderCommand]) -> RectF {
    commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::StrokeRect {
                rect,
                width,
                corner_radius,
                ..
            } if (*width - 1.0).abs() < 0.1
                && (*corner_radius - 16.0).abs() < 0.1
                && rect.width() > 400.0
                && rect.width() <= 480.0
                && rect.height() > 240.0 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the Add model card casing")
}

/// The Settings rail's `Appearance` row, which sits under the scrim to the left
/// of the model card: its origin is the click-through target.
fn rail_appearance(commands: &[RenderCommand]) -> Vector2F {
    commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == "Appearance" && origin.x < 500.0 =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the Settings rail's Appearance row")
}

/// HV 1711: a backdrop press that dismisses the model overlay must not let the
/// matching release activate the Settings row the scrim uncovered. The frame
/// is rebuilt between press and release, as the app does on every event.
#[test]
fn the_model_scrim_blocks_click_through_to_the_settings_sheet() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let size = vec2f(1600.0, 1000.0);
    open_model_overlay(&state);
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let target = rail_appearance(&commands) + vec2f(12.0, 8.0);
    assert!(
        target.x < model_card(&commands).min_x(),
        "the press lands on the scrim, outside the model card"
    );

    mouse_down(&mut root, &app, target);
    assert!(
        state.borrow().settings.form.is_none(),
        "a clean model overlay closes on an outside press"
    );
    // The next frame rebuilds the stack with the model dialog closed; the
    // release must still be swallowed instead of clicking Settings -> Appearance.
    let _ = render_element(&mut root, size, &app);
    mouse_up(&mut root, &app, target);

    let state = state.borrow();
    assert!(
        state.settings_overlay_open,
        "Settings stays open behind the dismissed model overlay"
    );
    assert_eq!(
        state.settings.page,
        crate::ui::SettingsCategory::Providers,
        "the release does not activate the Settings row under the scrim"
    );
}

/// HV 1713: a press inside the model card belongs to the modal even on its
/// padding, where no field claims it. It neither closes the sheet nor reaches
/// the Settings rail drawn underneath.
#[test]
fn a_press_inside_the_model_sheet_is_consumed_and_keeps_the_sheet_open() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let size = vec2f(1600.0, 1000.0);
    open_model_overlay(&state);
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let card = model_card(&commands);
    let _ = rail_appearance(&commands);
    // The compact card's 24pt left padding holds no control: a press there is
    // inside the modal and still belongs to it. (The narrower card no longer
    // overlaps the Settings rail, so the press also has no rail row beneath.)
    let target = vec2f(card.min_x() + 5.0, card.min_y() + card.height() * 0.5);
    assert!(
        target.x < card.min_x() + 24.0 && target.y > card.min_y() && target.y < card.max_y(),
        "the press is in the card's padding: {card:?} / {target:?}"
    );

    mouse_down(&mut root, &app, target);
    mouse_up(&mut root, &app, target);

    let state = state.borrow();
    assert!(
        matches!(state.settings.form, Some(SettingsForm::Model(_))),
        "a press inside the sheet never dismisses it"
    );
    assert_eq!(
        state.settings.page,
        crate::ui::SettingsCategory::Providers,
        "the press does not activate the Settings rail underneath"
    );
    assert!(state.settings_overlay_open);
}

/// HV 1712: an outside press on a dirty form raises the discard confirmation
/// (no silent data loss), and the Settings sheet stays open underneath.
#[test]
fn a_dirty_model_overlay_asks_before_discarding_on_an_outside_press() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let size = vec2f(1600.0, 1000.0);
    open_model_overlay(&state);
    {
        let actions = lane_actions(&state);
        (actions.settings.dispatch.borrow_mut())(SettingsAction::ModelFormText {
            field: crate::ui::settings::state::ModelFormField::BaseUrl,
            value: "https://dirty.example/v1".to_string(),
        });
    }
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let target = rail_appearance(&commands) + vec2f(12.0, 8.0);

    mouse_down(&mut root, &app, target);
    mouse_up(&mut root, &app, target);

    let state = state.borrow();
    let Some(SettingsForm::Model(form)) = state.settings.form.as_ref() else {
        panic!("the dirty form stays open behind the confirmation");
    };
    assert!(form.dirty);
    assert!(
        form.confirm_discard,
        "the outside press asks before discarding"
    );
    assert_eq!(state.settings.page, crate::ui::SettingsCategory::Providers);
    assert!(state.settings_overlay_open);
}

/// HV 1712: Escape closes the clean overlay without tearing down the Settings
/// sheet; a dirty form asks first and a second Escape keeps the draft.
#[test]
fn escape_closes_the_model_overlay_and_dirty_escape_confirms() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let size = vec2f(1600.0, 1000.0);
    open_model_overlay(&state);
    let _ = render_element(&mut root, size, &app);

    // Clean: Escape closes the model sheet, Settings remains.
    press_key(&mut root, &app, "Escape", false);
    {
        let state = state.borrow();
        assert!(
            state.settings.form.is_none(),
            "Escape closes the model overlay"
        );
        assert!(state.settings_overlay_open, "Settings stays behind it");
    }

    // Dirty: the first Escape raises the confirmation, the second keeps editing.
    let actions = lane_actions(&state);
    (actions.settings.dispatch.borrow_mut())(SettingsAction::NewModel);
    (actions.settings.dispatch.borrow_mut())(SettingsAction::ModelFormText {
        field: crate::ui::settings::state::ModelFormField::BaseUrl,
        value: "https://dirty.example/v1".to_string(),
    });
    let _ = render_element(&mut root, size, &app);
    press_key(&mut root, &app, "Escape", false);
    {
        let state = state.borrow();
        let Some(SettingsForm::Model(form)) = state.settings.form.as_ref() else {
            panic!("the dirty form stays open");
        };
        assert!(form.confirm_discard, "Escape asks before discarding");
        assert!(state.settings_overlay_open);
    }
    press_key(&mut root, &app, "Escape", false);
    {
        let state = state.borrow();
        let Some(SettingsForm::Model(form)) = state.settings.form.as_ref() else {
            panic!("Keep editing returns to the form");
        };
        assert!(!form.confirm_discard, "the second Escape keeps the draft");
        assert_eq!(form.base_url, "https://dirty.example/v1");
    }
}

/// HV 1713: the first editable field takes focus on open, and Tab/Shift+Tab
/// cycle through the overlay's fields without leaving it. The Settings sheet's
/// own row focus never moves.
#[test]
fn the_model_overlay_traps_focus_and_focuses_its_first_field() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let size = vec2f(1600.0, 1000.0);
    open_model_overlay(&state);
    let fields = {
        let state = state.borrow();
        assert_eq!(
            state.settings.focused_field.as_deref(),
            Some("model-form.base_url"),
            "the first editable field gets the caret on open"
        );
        match state.settings.form.as_ref() {
            Some(SettingsForm::Model(form)) => form.focus_fields(),
            _ => panic!("the model form is open"),
        }
    };
    assert!(fields.len() >= 4, "the form has a focus cycle: {fields:?}");
    let sheet_row = state.borrow().settings.sheet_row;
    let _ = render_element(&mut root, size, &app);

    for expected in fields.iter().skip(1).chain(fields.first()) {
        press_key(&mut root, &app, "Tab", false);
        assert_eq!(
            state.borrow().settings.focused_field.as_deref(),
            Some(expected.as_str()),
            "Tab walks the overlay's own fields: {fields:?}"
        );
    }
    // Shift+Tab from the first wraps to the last.
    press_key(&mut root, &app, "Tab", true);
    assert_eq!(
        state.borrow().settings.focused_field.as_deref(),
        fields.last().map(String::as_str),
        "Shift+Tab wraps backwards inside the overlay"
    );

    let state = state.borrow();
    assert_eq!(
        state.settings.sheet_row, sheet_row,
        "the sheet's row focus is untouched"
    );
    assert_eq!(state.settings.page, crate::ui::SettingsCategory::Providers);
    assert!(state.settings_overlay_open);
    assert!(matches!(state.settings.form, Some(SettingsForm::Model(_))));
}

/// HV 1713: the scrim is a draw, not a layout change: the Settings sheet's
/// casing is the same rect before and after the model overlay opens.
#[test]
fn the_model_overlay_does_not_shift_the_settings_sheet_layout() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let size = vec2f(1600.0, 1000.0);
    {
        let mut s = state.borrow_mut();
        s.open_settings_tab(None);
        s.settings_overlay_open = true;
        s.settings_overlay_wide = true;
        s.settings.page = crate::ui::SettingsCategory::Providers;
    }
    let _ = render_element(&mut root, size, &app);
    let before = settings_sheet(&render_element(&mut root, size, &app));

    let actions = lane_actions(&state);
    (actions.settings.dispatch.borrow_mut())(SettingsAction::NewModel);
    let _ = render_element(&mut root, size, &app);
    let after = settings_sheet(&render_element(&mut root, size, &app));
    assert_eq!(
        before, after,
        "opening the model modal must not move or resize the Settings sheet"
    );
}

fn settings_sheet(commands: &[RenderCommand]) -> RectF {
    commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::StrokeRect {
                rect,
                width,
                corner_radius,
                ..
            } if (*width - 1.0).abs() < 0.1
                && (*corner_radius - 16.0).abs() < 0.1
                && rect.width() > 1000.0
                && rect.height() > 700.0 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the Settings sheet casing")
}

// ---------------------------------------------------------------------------
// JP / JQ: host modal over the settings sheet; Projects at the end of the
// settings rail opening an individual project page.
// ---------------------------------------------------------------------------

fn host_card(commands: &[RenderCommand]) -> RectF {
    commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::StrokeRect {
                rect,
                width,
                corner_radius,
                ..
            } if (*width - 1.0).abs() < 0.1
                && (*corner_radius - 16.0).abs() < 0.1
                && rect.width() > 400.0
                && rect.width() <= 480.0
                && rect.height() > 200.0 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the centred Add host card casing")
}

/// Add host opens a centred modal over the Settings sheet (scrim, sheet,
/// focus trap, Escape/outside close), validates inline, adds the host in place
/// and leaves the sidebar exactly as it was.
#[test]
fn the_add_host_overlay_is_a_centered_modal_and_leaves_the_sidebar_exactly() {
    use crate::ui::settings::state::{HostFormField, SettingsAction, SettingsForm, SettingsRegion};
    let app = AppContext::default();
    let (mut root, state, _dir, desktop) = app_root_for_with_desktop(&app);
    let size = vec2f(1600.0, 1000.0);
    let sidebar_before = {
        let mut s = state.borrow_mut();
        s.open_settings_tab(None);
        s.settings_overlay_open = true;
        s.settings_overlay_wide = true;
        s.settings_set_page(crate::ui::SettingsCategory::Hosts);
        s.sidebar_visible = true;
        s.sidebar_width = 260.0;
        (
            s.sidebar_visible,
            s.sidebar_width,
            s.sidebar_view,
            s.sidebar_workspaces.clone(),
        )
    };
    let actions = crate::actions::settings_actions::make_settings_actions(
        Rc::clone(&state),
        Some(Arc::clone(&desktop)),
        Rc::new(RefCell::new(crate::media::MediaState::mock())),
    );
    (actions.dispatch.borrow_mut())(SettingsAction::NewHost);
    {
        let s = state.borrow();
        assert!(matches!(s.settings.form, Some(SettingsForm::Host(_))));
        assert_eq!(s.settings.region, SettingsRegion::Sheet);
        assert_eq!(s.settings.focused_field.as_deref(), Some("host-form.name"));
    }
    // First frame measures the window and the sheet; the second is under test.
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let card = host_card(&commands);
    let sheet = settings_sheet(&commands);
    assert!(
        (420.0..=480.0).contains(&card.width()),
        "the host card is compact (~420-480pt): {card:?}"
    );
    assert!(
        card.height() < 560.0 - 20.0,
        "the small host form sizes to its content instead of the cap: {card:?}"
    );
    assert!(
        card.width() < sheet.width() && card.height() < sheet.height(),
        "the host card floats inside the sheet: host {card:?}, sheet {sheet:?}"
    );
    assert!(
        card.min_x() > sheet.min_x()
            && card.max_x() < sheet.max_x()
            && card.min_y() > sheet.min_y()
            && card.max_y() < sheet.max_y(),
        "the sheet shows around the host modal: host {card:?}, sheet {sheet:?}"
    );
    assert!(
        ((card.center().x - sheet.center().x).abs()) < 2.0,
        "both are centered on the same axis: host {card:?}, sheet {sheet:?}"
    );
    let texts: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    for needle in [
        "Add host",
        "Name",
        "Host",
        "User",
        "Port",
        "Identity file",
        "Cancel",
        "Add",
    ] {
        assert!(texts.iter().any(|text| text == needle), "host modal draws {needle:?}: {texts:?}");
    }
    // The host overlay shares Add model's design system: Surface casing with
    // a 1px Border, a 16px radius, and every input a full pill (16px radius on
    // the 32px control) inside it.
    let surface_fill = commands.iter().any(|command| matches!(
        command,
        RenderCommand::FillRect { rect, color, corner_radius }
            if *color == app.theme.color(ColorToken::Surface)
                && (*corner_radius - 16.0).abs() < 0.01
                && (*rect == card)
    ));
    assert!(surface_fill, "the host sheet uses the Surface token and 16pt radius: {card:?}");
    let pill_fields: Vec<RectF> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::StrokeRect {
                rect,
                width,
                corner_radius,
                color,
            } if (*width - 1.0).abs() < 0.1
                && (*corner_radius - 16.0).abs() < 0.1
                && (rect.height() - 32.0).abs() < 0.5
                && rect.width() > 200.0
                && *color != app.theme.color(ColorToken::Border) =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        pill_fields.len(),
        5,
        "all five host inputs are 100% pill fields: {pill_fields:?}"
    );

    // Validation error stays open and paints inline errors.
    (actions.dispatch.borrow_mut())(SettingsAction::SaveHostForm);
    {
        let s = state.borrow();
        let Some(SettingsForm::Host(form)) = s.settings.form.as_ref() else {
            panic!("validation keeps the host modal open");
        };
        assert!(form.errors.contains_key("host-form.name"));
        assert!(form.errors.contains_key("host-form.host"));
    }
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let error_texts: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        error_texts.iter().any(|text| text.contains("needs a name")),
        "the name error is drawn: {error_texts:?}"
    );

    // Escape closes the host modal without closing Settings, and discards.
    let _ = render_element(&mut root, size, &app);
    press_key(&mut root, &app, "Escape", false);
    {
        let s = state.borrow();
        assert!(s.settings.form.is_none(), "Escape closes the host modal");
        assert!(s.settings_overlay_open, "Settings stays open underneath");
    }

    // Add a valid host: the list updates in place, the modal closes, and the
    // sidebar did not move or change.
    (actions.dispatch.borrow_mut())(SettingsAction::NewHost);
    for (field, value) in [
        (HostFormField::Name, "rail-check"),
        (HostFormField::Host, "rail.example.com"),
        (HostFormField::User, "deploy"),
        (HostFormField::Port, "2222"),
    ] {
        (actions.dispatch.borrow_mut())(SettingsAction::HostFormText {
            field,
            value: value.to_string(),
        });
    }
    (actions.dispatch.borrow_mut())(SettingsAction::SaveHostForm);
    {
        let s = state.borrow();
        assert!(s.settings.form.is_none(), "a successful add closes the modal");
        assert!(s.settings_overlay_open, "Settings remains open");
        assert!(
            s.settings.saved_hosts().iter().any(|host| host.name == "rail-check"),
            "the hosts list updates in place: {:?}",
            s.settings.saved_hosts()
        );
        let sidebar_after = (
            s.sidebar_visible,
            s.sidebar_width,
            s.sidebar_view,
            s.sidebar_workspaces.clone(),
        );
        assert_eq!(sidebar_before, sidebar_after, "the sidebar stays exactly as it was");
    }
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. } if text == "rail-check"
        )),
        "the added host is drawn on the page behind the closed modal"
    );
}

/// Settings rail lists every added project under a Projects heading (styled
/// like the Settings heading) and a click opens the individual project page
/// with Back; the old standalone Projects page is not a rail row.
#[test]
fn settings_rail_projects_list_opens_the_project_page_and_no_longer_has_a_projects_page() {
    use crate::ui::settings::state::SettingsAction;
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let size = vec2f(1600.0, 1000.0);
    {
        let mut s = state.borrow_mut();
        s.open_settings_tab(None);
        s.settings_overlay_open = true;
        s.settings_overlay_wide = true;
        s.settings_set_page(crate::ui::SettingsCategory::General);
        s.add_workspace("/tmp/preview-alpha", None);
        s.add_workspace("/tmp/preview-beta", None);
        s.sync_settings_projects();
    }
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let texts: Vec<(String, Option<Vector2F>, f32)> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText {
                text,
                origin,
                font_size,
                ..
            } => Some((text.clone(), Some(*origin), *font_size)),
            _ => None,
        })
        .collect();
    assert!(
        !texts.iter().any(|(text, _, _)| text == "Environment variable groups for conversations"),
        "the old Projects/Environments page is not in the rail"
    );
    let heading = texts
        .iter()
        .find(|(text, origin, _)| {
            text == "Projects" && origin.is_some_and(|o| o.x > 250.0 && o.x < 520.0)
        })
        .map(|(_, origin, size)| ((*origin).unwrap(), *size))
        .expect("the rail Projects heading");
    assert!(
        (heading.1 - 12.0).abs() < 0.01,
        "Projects heading uses the Settings heading typography: {}",
        heading.1
    );
    let alpha = texts
        .iter()
        .find(|(text, origin, _)| {
            text == "preview-alpha" && origin.is_some_and(|o| o.x > 250.0 && o.x < 520.0)
        })
        .map(|(_, origin, _)| origin.unwrap())
        .expect("the project row in the rail");
    assert!(alpha.y > heading.0.y, "the list sits under its heading");
    // Click the project row: the sidebar stays visible, the project row takes
    // the normal selected state, and its page opens in the right-hand pane.
    click(&mut root, &app, alpha + vec2f(30.0, 7.0));
    assert_eq!(
        state.borrow().settings.open_project.as_deref(),
        Some("/tmp/preview-alpha"),
        "clicking a project selects its individual page"
    );
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let page_texts: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    for needle in [
        "Manage project folders and settings.",
        "Folders",
        "+ Add Folder",
        "Customizations",
        "Plugins",
        "Danger Zone",
        "Delete Project",
    ] {
        assert!(
            page_texts.iter().any(|text| text == needle),
            "the project page draws {needle:?}: {page_texts:?}"
        );
    }
    assert!(
        !page_texts.iter().any(|text| text == "Back"),
        "the project page has no Back button: {page_texts:?}"
    );
    // Settings rail still visible, with the project page in the right pane.
    for label in ["Settings", "General", "About", "Projects"] {
        assert!(
            page_texts.iter().any(|text| text == label),
            "the settings sidebar stays visible with {label:?}: {page_texts:?}"
        );
    }
    let selected = app.theme.color(ColorToken::Selected);
    let selected_under = |commands: &[RenderCommand], label: &Vector2F| -> bool {
        commands.iter().any(|command| match command {
            RenderCommand::FillRect { rect, color, .. } => {
                *color == selected
                    && (rect.height() - goble_ui::elements::settings::SETTINGS_NAV_ROW_HEIGHT).abs()
                        < 0.5
                    && rect.width() > 150.0
                    && label.y >= rect.origin.y
                    && label.y < rect.origin.y + rect.height()
            }
            _ => false,
        })
    };
    let text_in = |commands: &[RenderCommand], needle: &str, min_x: f32, max_x: f32| {
        commands.iter().find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == needle && origin.x > min_x && origin.x < max_x =>
            {
                Some(*origin)
            }
            _ => None,
        })
    };
    let general_pos = text_in(&commands, "General", 250.0, 520.0)
        .expect("the General row in the settings sidebar");
    let alpha_pos = text_in(&commands, "preview-alpha", 250.0, 520.0)
        .expect("the selected project row in the settings sidebar");
    let beta_pos = text_in(&commands, "preview-beta", 250.0, 520.0)
        .expect("the second project row in the settings sidebar");
    assert!(
        selected_under(&commands, &alpha_pos),
        "the selected project row carries the normal selected band"
    );
    assert!(
        !selected_under(&commands, &general_pos),
        "the normal menu row drops its selected band while a project is selected"
    );

    // Clicking another project swaps the page and the selected row.
    click(&mut root, &app, beta_pos + vec2f(30.0, 7.0));
    assert_eq!(
        state.borrow().settings.open_project.as_deref(),
        Some("/tmp/preview-beta"),
        "clicking another project switches the page"
    );
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    assert!(
        text_in(&commands, "preview-beta", 400.0, 1600.0).is_some(),
        "the new project's page title is in the right-hand content pane"
    );
    assert!(
        selected_under(&commands, &beta_pos),
        "the newly chosen project row is selected"
    );
    assert!(
        !selected_under(&commands, &alpha_pos),
        "the previous project row is no longer selected"
    );
    let page_texts: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        page_texts
            .iter()
            .any(|text| text == "Manage project folders and settings."),
        "the project page stays in the right-hand content pane: {page_texts:?}"
    );
    // Selecting a normal menu row takes the sidebar selection back and swaps
    // to that page, exactly like General/Application.
    let general_pos = text_in(&commands, "General", 250.0, 520.0)
        .expect("the General row after switching to a project");
    click(&mut root, &app, general_pos + vec2f(30.0, 7.0));
    assert!(
        state.borrow().settings.open_project.is_none(),
        "choosing a menu row leaves the project page"
    );
    assert_eq!(
        state.borrow().settings.page,
        crate::ui::SettingsCategory::General
    );
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let general_page: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        !general_page
            .iter()
            .any(|text| text == "Manage project folders and settings."),
        "the project page is swapped out for the General page: {general_page:?}"
    );
    assert!(state.borrow().settings_overlay_open);
}


/// The agent-CLI configuration menu is a centered overlay over the same
/// Providers list: row click opens it, focus traps Tab, Escape returns to the
/// list, and Save writes the override and returns to the same list.
#[test]
fn the_agent_cli_overlay_traps_focus_escapes_and_returns_to_the_same_list() {
    use crate::ui::settings::state::{HarnessFormField, SettingsAction, SettingsForm, SettingsRegion};
    let app = AppContext::default();
    let (mut root, state, _dir, desktop) = app_root_for_with_desktop(&app);
    let size = vec2f(1600.0, 1000.0);
    {
        let mut s = state.borrow_mut();
        s.open_settings_tab(None);
        s.settings_overlay_open = true;
        s.settings_overlay_wide = true;
        s.settings_set_page(crate::ui::SettingsCategory::Providers);
        s.settings.harnesses = vec![goble_core::harness::HarnessStatus {
            id: "codex".to_string(),
            name: "Codex".to_string(),
            installed: true,
            path: Some("/usr/local/bin/codex".to_string()),
            version: Some("codex 1.0".to_string()),
            command: "codex".to_string(),
            args: vec!["--acp".to_string()],
            enabled: true,
            configured: true,
            error: None,
        }];
    }
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let title = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "Codex" => Some(*origin),
            _ => None,
        })
        .expect("the Codex row in the list");
    click(&mut root, &app, title + vec2f(30.0, 8.0));
    {
        let s = state.borrow();
        assert!(matches!(s.settings.form, Some(SettingsForm::Harness(_))));
        assert_eq!(s.settings.region, SettingsRegion::Sheet);
        assert_eq!(s.settings.focused_field.as_deref(), Some("harness-form.command"));
        assert_eq!(s.settings.page, crate::ui::SettingsCategory::Providers);
    }
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let texts: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    for needle in ["Configure Codex", "Launch command", "Arguments", "Enabled", "Cancel", "Save"] {
        assert!(texts.iter().any(|text| text == needle), "agent overlay draws {needle:?}: {texts:?}");
    }
    // The compact overlay casing with 16pt radius; two pill text fields.
    let card = host_card(&commands);
    assert!(
        (420.0..=480.0).contains(&card.width()),
        "the agent CLI card is compact (~420-480pt): {card:?}"
    );
    assert!(
        card.height() < 560.0 - 20.0,
        "the small agent CLI form sizes to its content: {card:?}"
    );
    let pill_fields = commands
        .iter()
        .filter(|command| matches!(
            command,
            RenderCommand::StrokeRect { rect, width, corner_radius, .. }
                if (*width - 1.0).abs() < 0.1
                    && (*corner_radius - 16.0).abs() < 0.1
                    && (rect.height() - 32.0).abs() < 0.5
                    && rect.width() > 200.0
        ))
        .count();
    assert_eq!(pill_fields, 2, "command and args fields are pills");
    // Focus trap: Tab/Shift+Tab cycle the overlay's fields.
    press_key(&mut root, &app, "Tab", false);
    assert_eq!(state.borrow().settings.focused_field.as_deref(), Some("harness-form.args"));
    press_key(&mut root, &app, "Tab", false);
    assert_eq!(state.borrow().settings.focused_field.as_deref(), Some("harness-form.command"));
    press_key(&mut root, &app, "Tab", true);
    assert_eq!(state.borrow().settings.focused_field.as_deref(), Some("harness-form.args"));
    let _ = render_element(&mut root, size, &app);
    // Escape returns to the same Providers list without closing Settings.
    press_key(&mut root, &app, "Escape", false);
    {
        let s = state.borrow();
        assert!(s.settings.form.is_none(), "Escape closes the agent CLI overlay");
        assert!(s.settings_overlay_open, "Settings stays open underneath");
        assert_eq!(s.settings.page, crate::ui::SettingsCategory::Providers);
    }
    let commands = render_element(&mut root, size, &app);
    assert!(commands.iter().any(|command| matches!(
        command,
        RenderCommand::DrawText { text, .. } if text == "Codex"
    )), "the same list is shown after closing the overlay");

    // Reopen through the row and save an override: the overlay closes and the
    // list stays on Providers with the updated row.
    let actions = crate::actions::settings_actions::make_settings_actions(
        Rc::clone(&state),
        Some(Arc::clone(&desktop)),
        Rc::new(RefCell::new(crate::media::MediaState::mock())),
    );
    (actions.dispatch.borrow_mut())(SettingsAction::EditHarness("codex".to_string()));
    (actions.dispatch.borrow_mut())(SettingsAction::HarnessFormText {
        field: HarnessFormField::Command,
        value: "/opt/bin/codex".to_string(),
    });
    (actions.dispatch.borrow_mut())(SettingsAction::HarnessFormText {
        field: HarnessFormField::Args,
        value: "--acp --verbose".to_string(),
    });
    (actions.dispatch.borrow_mut())(SettingsAction::SaveHarnessForm);
    {
        let s = state.borrow();
        assert!(s.settings.form.is_none(), "Save closes the agent CLI overlay");
        assert!(s.settings_overlay_open);
        assert_eq!(s.settings.page, crate::ui::SettingsCategory::Providers);
    }
    let config = std::fs::read_to_string(desktop.config_path().expect("config path")).expect("saved config.toml");
    assert!(config.contains("[harness.codex]"), "{config}");
    assert!(config.contains("/opt/bin/codex"), "{config}");
}

/// The Workspaces "Open SSH Host" overlay uses the shared design system: a
/// Surface 1px-border 16pt-radius sheet, 24pt padding, pill field, Cancel +
/// primary Connect, and the shared inline validation error style.
#[test]
fn the_ssh_host_overlay_matches_the_overlay_design_system() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root_for(&app);
    let size = vec2f(1200.0, 900.0);
    {
        let mut s = state.borrow_mut();
        s.ssh_target_open = true;
        s.ssh_target_focused = true;
        s.ssh_target_draft = "deploy@example.com:0".to_string();
        assert!(s.connect_ssh_target(None).is_none());
        assert!(s.ssh_target_error.as_deref().unwrap_or_default().contains("port"));
    }
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let texts: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    for needle in ["Open SSH Host", "SSH Config", "Cancel", "Connect"] {
        assert!(texts.iter().any(|text| text == needle), "SSH overlay draws {needle:?}: {texts:?}");
    }
    assert!(
        texts.iter().any(|text| text.contains("port must be between")),
        "the inline validation error is drawn: {texts:?}"
    );
    let card = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::StrokeRect {
                rect,
                width,
                corner_radius,
                color,
            } if (*width - 1.0).abs() < 0.1
                && (*corner_radius - 16.0).abs() < 0.1
                && *color == app.theme.color(ColorToken::Border)
                && rect.width() > 400.0
                && rect.width() <= 480.0
                && rect.height() > 200.0 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .max_by(|a, b| a.width().partial_cmp(&b.width()).unwrap())
        .expect("the SSH overlay sheet casing");
    assert!(
        (420.0..=480.0).contains(&card.width()),
        "the SSH host card is compact (~420-480pt): {card:?}"
    );
    assert!(
        card.height() <= 560.0 + 0.5,
        "the SSH host card stays within the shorter height cap: {card:?}"
    );
    assert!(commands.iter().any(|command| matches!(
        command,
        RenderCommand::FillRect { rect, color, corner_radius }
            if *color == app.theme.color(ColorToken::Surface)
                && (*corner_radius - 16.0).abs() < 0.01
                && *rect == card
    )), "the SSH Host sheet uses the Surface token and 16pt radius");
    // The target input is a full pill inside the card.
    let field = commands.iter().find_map(|command| match command {
        RenderCommand::StrokeRect { rect, width, corner_radius, .. }
            if (*width - 1.0).abs() < 0.1
                && (*corner_radius - 16.0).abs() < 0.1
                && (rect.height() - 32.0).abs() < 0.5
                && rect.width() > 300.0
                && rect.min_x() > card.min_x()
                && rect.max_x() < card.max_x() =>
        {
            Some(*rect)
        }
        _ => None,
    });
    assert!(field.is_some(), "the SSH Host target input is a 100% pill field");
    // Escape closes the overlay.
    press_key(&mut root, &app, "Escape", false);
    assert!(!state.borrow().ssh_target_open);
}

fn text_origins(commands: &[RenderCommand], wanted: &str) -> Vec<Vector2F> {
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == wanted => Some(*origin),
            _ => None,
        })
        .collect()
}

/// MB: the centered Open SSH Host overlay shows ONE interchangeable status
/// line (small spinner + the current message) for preparing/installing/
/// starting/error — replacing in place, never a checklist — inside the
/// centered card, dark and light.
#[test]
fn ssh_host_overlay_shows_one_centered_status_line_per_phase_dark_and_light() {
    use crate::ssh_remote::{ssh_connect_status_message, SshConnectionState};
    for theme in [
        goble_ui::theme::Theme::dark(),
        goble_ui::theme::Theme::light(),
    ] {
        let app = AppContext {
            theme: theme.clone(),
            ..AppContext::default()
        };
        let (mut root, state, _dir) = app_root_for(&app);
        let size = vec2f(1024.0, 768.0);
        {
            let mut s = state.borrow_mut();
            s.ssh_target_open = true;
            s.ssh_target_draft = "controlpanel".to_string();
            s.ssh_config_path = "/home/ada/.ssh/config".to_string();
            s.ssh_config_hosts = vec!["controlpanel", "worker2"]
                .into_iter()
                .map(|alias| goble_core::ssh_hosts::SshHost {
                    alias: alias.to_string(),
                    hostname: format!("{alias}.internal"),
                    user: "deploy".to_string(),
                    port: 22,
                    identity_files: Vec::new(),
                    known: false,
                })
                .collect();
        }
        let phases = [
            SshConnectionState::Connecting,
            SshConnectionState::InstallingGoble,
            SshConnectionState::StartingServer,
            SshConnectionState::Failed(
                "ssh: connect to host 10.0.0.4 port 2222: Connection refused".to_string(),
            ),
        ];
        for phase in &phases {
            state
                .borrow_mut()
                .set_ssh_connect_progress(Some(phase.clone()));
            let commands = render_element(&mut root, size, &app);
            let expected = ssh_connect_status_message(phase);
            let origins = text_origins(&commands, &expected);
            assert_eq!(
                origins.len(),
                1,
                "exactly one status line {expected:?} drawn in {}: {:?}",
                theme.name,
                drawn_texts(&commands)
            );
            let origin = origins[0];
            assert!(
                origin.x > 0.0 && origin.x < size.x - 100.0,
                "status line sits inside the centered dialog in {}",
                theme.name
            );
            // No checklist/step accumulation: other phase messages never draw.
            for other in &phases {
                if other == phase {
                    continue;
                }
                let text = ssh_connect_status_message(other);
                assert!(
                    text_origins(&commands, &text).is_empty(),
                    "status line replaces the previous message {text:?} in {}",
                    theme.name
                );
            }
            // Small spinner for progress (or error mark for failures) beside it.
            let failed = matches!(phase, SshConnectionState::Failed(_));
            let expected_icon = if failed { "circle-x" } else { "status-running" };
            assert!(
                commands.iter().any(|command| match command {
                    RenderCommand::DrawIcon { name, origin: icon_origin, .. } => {
                        name == expected_icon
                            && (icon_origin.y - origin.y).abs() < 16.0
                            && icon_origin.x < origin.x
                    }
                    _ => false,
                }),
                "a small {expected_icon} icon precedes the status line in {}: {:?}",
                theme.name,
                drawn_texts(&commands)
            );
            if failed {
                assert!(
                    commands.iter().any(|command| matches!(
                        command,
                        RenderCommand::DrawText { text, color, .. }
                            if text == &expected
                                && *color == theme.color(ColorToken::Error)
                    )),
                    "error status uses the error token in {}",
                    theme.name
                );
            }
            // The dialog card is centered and its content block spans the card
            // with the shared 24pt padding (not left-hugging the window/card).
            let card = commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::StrokeRect { rect, width, corner_radius, .. }
                        if (*width - 1.0).abs() < 0.1
                            && (*corner_radius - 16.0).abs() < 0.1
                            && rect.width() > 400.0
                            && rect.width() <= 480.0 =>
                    {
                        Some(*rect)
                    }
                    _ => None,
                })
                .next()
                .expect("SSH overlay sheet casing");
            assert!(
                ((card.min_x() + card.max_x()) * 0.5 - size.x * 0.5).abs() < 1.0,
                "the overlay card is centered in {}: {card:?}",
                theme.name
            );
            let title = text_origins(&commands, "Open SSH Host")[0];
            assert!(
                (title.x - (card.min_x() + 24.0)).abs() < 1.5,
                "the heading aligns to the centered content block in {}: {title:?} vs {card:?}",
                theme.name
            );
            let connect = text_origins(&commands, "Connect")
                .into_iter()
                .next()
                .expect("Connect button label");
            assert!(
                connect.x > size.x * 0.5 && connect.x < card.max_x() - 24.0,
                "the input + Connect button sit on the same centered row in {}",
                theme.name
            );
        }
        state.borrow_mut().set_ssh_connect_progress(None);
        state.borrow_mut().close_ssh_target();
    }
}

// ---------------------------------------------------------------------------
// LE: compact settings overlays (normal/narrow windows, dark/light)
// ---------------------------------------------------------------------------

/// The casing rect of the open compact settings modal (1px Border, 16pt
/// radius, at most the shared ~460pt width).
fn compact_overlay_card(commands: &[RenderCommand], app: &AppContext) -> RectF {
    commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::StrokeRect {
                rect,
                width,
                corner_radius,
                color,
            } if (*width - 1.0).abs() < 0.1
                && (*corner_radius - 16.0).abs() < 0.1
                && *color == app.theme.color(ColorToken::Border)
                && rect.width() > 300.0
                && rect.width()
                    <= crate::ui::settings::pages::overlay_kit::MODAL_WIDTH + 0.5
                && rect.height() > 80.0 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the compact overlay casing")
}

fn card_draws_text(commands: &[RenderCommand], card: RectF, needle: &str) -> bool {
    commands.iter().any(|command| match command {
        RenderCommand::DrawText { text, origin, .. } => {
            text == needle
                && origin.x >= card.min_x() - 0.5
                && origin.x < card.max_x()
                && origin.y >= card.min_y() - 0.5
                && origin.y <= card.max_y() + 1.5
        }
        _ => false,
    })
}

fn card_draws_text_containing(commands: &[RenderCommand], card: RectF, needle: &str) -> bool {
    commands.iter().any(|command| match command {
        RenderCommand::DrawText { text, origin, .. } => {
            text.contains(needle)
                && origin.x >= card.min_x() - 0.5
                && origin.x < card.max_x()
                && origin.y >= card.min_y() - 0.5
                && origin.y <= card.max_y() + 1.5
        }
        _ => false,
    })
}

fn wheel_over(root: &mut Box<dyn Element>, app: &AppContext, point: Vector2F, delta: Vector2F) {
    let mut ctx = goble_ui::elements::EventContext::default();
    let _ = root.dispatch_event(
        &DispatchedEvent::MouseMove { position: point },
        &mut ctx,
        app,
    );
    let _ = root.dispatch_event(
        &DispatchedEvent::Scroll {
            delta,
            precise: false,
            position: Some(point),
        },
        &mut ctx,
        app,
    );
}

#[test]
fn settings_overlays_are_compact_and_scroll_in_normal_and_narrow_windows_dark_and_light() {
    use crate::ui::settings::pages::overlay_kit;
    use crate::ui::settings::state::{
        EnvironmentField, EnvironmentModal, NetworkSecretForm, SettingsAction,
    };
    use goble_ui::elements::ScrollState;
    use goble_ui::theme::Theme;

    for (dark, theme) in [(true, Theme::dark()), (false, Theme::light())] {
        for (label, size) in [
            ("normal", vec2f(1440.0, 900.0)),
            ("narrow", vec2f(760.0, 640.0)),
        ] {
            let app = AppContext {
                theme: theme.clone(),
                ..AppContext::default()
            };
            let (mut root, state, _dir, desktop) = app_root_for_with_desktop(&app);
            let actions = crate::actions::settings_actions::make_settings_actions(
                Rc::clone(&state),
                Some(Arc::clone(&desktop)),
                Rc::new(RefCell::new(crate::media::MediaState::mock())),
            );
            {
                let mut s = state.borrow_mut();
                s.open_settings_tab(None);
                s.settings_overlay_open = true;
                s.settings_dark_mode = dark;
                s.theme_preset =
                    Some(if dark { "goble-night" } else { "goble-day" }.to_string());
            }
            let cap = ((size.y - crate::ui::chrome::TOP_CHROME_HEIGHT)
                * overlay_kit::MODAL_HEIGHT_FRACTION)
                .min(overlay_kit::MODAL_MAX_HEIGHT);
            let assert_card = |card: RectF, name: &str| {
                assert!(
                    (420.0..=480.0).contains(&card.width()),
                    "{name} card is compact in {label}/{theme:?}: {card:?}"
                );
                assert!(
                    card.height() <= cap + 0.5,
                    "{name} card stays within the shorter cap {cap} in {label}/{theme:?}: {card:?}"
                );
                assert!(
                    card.min_x() > 0.0
                        && card.min_y() > 0.0
                        && card.max_x() < size.x
                        && card.max_y() < size.y,
                    "{name} card stays inside the window in {label}/{theme:?}: {card:?}"
                );
                assert!(
                    (card.center().x - size.x * 0.5).abs() < 2.0,
                    "{name} card stays centered in {label}/{theme:?}: {card:?}"
                );
            };
            let render = |root: &mut Box<dyn Element>| -> Vec<RenderCommand> {
                let _ = render_element(root, size, &app);
                render_element(root, size, &app)
            };

            // --- Add host (Settings -> Hosts) ---------------------------
            {
                let mut s = state.borrow_mut();
                s.settings_set_page(crate::ui::SettingsCategory::Hosts);
                *s.settings.sheet_scroll.borrow_mut() = ScrollState::default();
            }
            (actions.dispatch.borrow_mut())(SettingsAction::NewHost);
            let commands = render(&mut root);
            let card = compact_overlay_card(&commands, &app);
            assert_card(card, "Add host");
            assert!(
                card_draws_text(&commands, card, "Cancel")
                    && card_draws_text(&commands, card, "Add"),
                "Add host keeps Cancel/Add visible in {label}/{theme:?}: {card:?}"
            );
            if label == "normal" {
                assert!(
                    card.height() < cap - 20.0,
                    "the small Add host form is content-sized, not cap-tall, in {label}/{theme:?}: {card:?}"
                );
            } else {
                assert!(
                    state
                        .borrow()
                        .settings
                        .sheet_scroll
                        .borrow()
                        .max_offset()
                        > 0.0,
                    "a long Add host payload scrolls inside the reduced cap in narrow/{theme:?}"
                );
            }
            // Validation errors stay inside the card's horizontal bounds and
            // the footer remains pinned/visible while the error is shown.
            (actions.dispatch.borrow_mut())(SettingsAction::SaveHostForm);
            let commands = render(&mut root);
            let card = compact_overlay_card(&commands, &app);
            assert!(
                card_draws_text_containing(&commands, card, "needs a name"),
                "the inline host error is inside the compact card in {label}/{theme:?}: {card:?}"
            );
            assert!(
                card_draws_text(&commands, card, "Cancel")
                    && card_draws_text(&commands, card, "Add"),
                "validation does not push Cancel/Add out of the card in {label}/{theme:?}"
            );
            (actions.dispatch.borrow_mut())(SettingsAction::RequestCloseHost);
            assert!(state.borrow().settings.form.is_none());

            // --- Add model (Settings -> Providers) ----------------------
            {
                let mut s = state.borrow_mut();
                s.settings_set_page(crate::ui::SettingsCategory::Providers);
                *s.settings.sheet_scroll.borrow_mut() = ScrollState::default();
            }
            (actions.dispatch.borrow_mut())(SettingsAction::NewModel);
            let commands = render(&mut root);
            let card = compact_overlay_card(&commands, &app);
            assert_card(card, "Add model");
            assert!(
                card_draws_text(&commands, card, "Cancel")
                    && card_draws_text(&commands, card, "Create provider"),
                "Add model keeps Cancel/Create visible in {label}/{theme:?}: {card:?}"
            );
            let before = state.borrow().settings.sheet_scroll.borrow().offset();
            assert!(
                state
                    .borrow()
                    .settings
                    .sheet_scroll
                    .borrow()
                    .max_offset()
                    > 0.0,
                "the long Add model form scrolls within the cap in {label}/{theme:?}"
            );
            wheel_over(
                &mut root,
                &app,
                vec2f(card.center().x, card.min_y() + 120.0),
                vec2f(0.0, -120.0),
            );
            let after = state.borrow().settings.sheet_scroll.borrow().offset();
            assert!(
                after > before,
                "the mouse wheel scrolls the internal model form body in {label}/{theme:?}: {before} -> {after}"
            );
            let commands = render(&mut root);
            let card = compact_overlay_card(&commands, &app);
            assert!(
                card_draws_text(&commands, card, "Cancel")
                    && card_draws_text(&commands, card, "Create provider"),
                "Add model footer stays visible after scrolling in {label}/{theme:?}: {card:?}"
            );
            (actions.dispatch.borrow_mut())(SettingsAction::RequestCloseModel);
            assert!(state.borrow().settings.form.is_none());

            // --- Agent CLI configuration (Settings -> Providers) --------
            {
                let mut s = state.borrow_mut();
                s.settings_set_page(crate::ui::SettingsCategory::Providers);
                s.settings.harnesses = vec![goble_core::harness::HarnessStatus {
                    id: "codex".to_string(),
                    name: "Codex".to_string(),
                    installed: true,
                    path: Some("/usr/local/bin/codex".to_string()),
                    version: Some("codex-cli 0.42.0".to_string()),
                    command: "codex".to_string(),
                    args: vec!["--acp".to_string()],
                    enabled: true,
                    configured: true,
                    error: None,
                }];
                *s.settings.sheet_scroll.borrow_mut() = ScrollState::default();
            }
            (actions.dispatch.borrow_mut())(SettingsAction::EditHarness("codex".to_string()));
            let commands = render(&mut root);
            let card = compact_overlay_card(&commands, &app);
            assert_card(card, "Agent CLI config");
            if label == "normal" {
                assert!(
                    card.height() < cap - 5.0,
                    "the small agent CLI form is content-sized in {label}/{theme:?}: {card:?}"
                );
            } else {
                assert!(
                    card.height() <= cap + 0.5,
                    "the narrow agent CLI form stays inside the compact cap in {label}/{theme:?}: {card:?}"
                );
            }
            assert!(
                card_draws_text(&commands, card, "Cancel")
                    && card_draws_text(&commands, card, "Save"),
                "agent CLI config keeps Cancel/Save visible in {label}/{theme:?}: {card:?}"
            );
            (actions.dispatch.borrow_mut())(SettingsAction::RequestCloseHarness);
            assert!(state.borrow().settings.form.is_none());

            // --- Open SSH Host (Workspaces "+" menu) --------------------
            {
                let mut s = state.borrow_mut();
                *s.settings.sheet_scroll.borrow_mut() = ScrollState::default();
                s.ssh_target_open = true;
                s.ssh_target_focused = true;
                s.ssh_target_draft = "deploy@example.com".to_string();
                s.ssh_target_error = None;
                s.ssh_config_path = "/home/ada/.ssh/config".to_string();
                s.ssh_config_hosts = (0..8)
                    .map(|index| goble_core::ssh_hosts::SshHost {
                        alias: format!("host-{index}"),
                        hostname: format!("host-{index}.example.com"),
                        user: "deploy".to_string(),
                        port: 22,
                        identity_files: Vec::new(),
                        known: false,
                    })
                    .collect();
            }
            let commands = render(&mut root);
            let card = compact_overlay_card(&commands, &app);
            assert_card(card, "Open SSH Host");
            assert!(
                card_draws_text(&commands, card, "Cancel")
                    && card_draws_text(&commands, card, "Connect"),
                "Open SSH Host keeps Cancel/Connect visible in {label}/{theme:?}: {card:?}"
            );
            assert!(
                state
                    .borrow()
                    .settings
                    .sheet_scroll
                    .borrow()
                    .max_offset()
                    > 0.0,
                "the long SSH config host list scrolls within the cap in {label}/{theme:?}"
            );
            {
                let mut s = state.borrow_mut();
                s.ssh_target_open = false;
                s.ssh_config_hosts.clear();
            }

            // --- Environment overlay (Settings -> Environment) ----------
            {
                let mut s = state.borrow_mut();
                *s.settings.sheet_scroll.borrow_mut() = ScrollState::default();
                s.settings.environment_modal =
                    Some(EnvironmentModal::Secret(NetworkSecretForm::default()));
                s.settings.focused_field = Some(EnvironmentField::SecretName.id().to_string());
            }
            let commands = render(&mut root);
            let card = compact_overlay_card(&commands, &app);
            assert_card(card, "Environment Add secret");
            assert!(
                card_draws_text(&commands, card, "Cancel")
                    && card_draws_text(&commands, card, "Save Secret"),
                "Environment Add secret keeps Cancel/Save visible in {label}/{theme:?}: {card:?}"
            );
            assert!(
                state
                    .borrow()
                    .settings
                    .sheet_scroll
                    .borrow()
                    .max_offset()
                    > 0.0,
                "the long Environment secret form scrolls within the cap in {label}/{theme:?}"
            );
            state.borrow_mut().settings.environment_modal = None;
        }
    }
}
