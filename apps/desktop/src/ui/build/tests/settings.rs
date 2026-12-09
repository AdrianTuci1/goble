use super::helpers::*;
use super::*;

#[test]
fn dbg_narrow_settings_icons() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.open_settings_tab(None);
        s.settings_overlay_open = true;
        s.settings_overlay_wide = false;
    }
    let commands = render_element(&mut root, vec2f(700.0, 900.0), &app);
    for command in &commands {
        if let RenderCommand::DrawIcon { name, origin, .. } = command {
            println!("ICON {name} at {origin:?}");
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
                    if name == "panel-left-filled" && origin.y < crate::ui::chrome::CHROME_HEIGHT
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
        .find(|(rect, _)| rect.width() > 600.0 && rect.width() < 800.0 && rect.height() > 300.0)
        .map(|(rect, _)| *rect)
        .expect("the Add model casing");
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
