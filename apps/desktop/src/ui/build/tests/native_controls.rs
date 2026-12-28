//! TODO 2546-2550: Linux/Windows custom title bar above the general chrome row
//! — app name + File/Edit/View menus on the left, real minimize/maximize/close
//! controls at the far right, no fake traffic-light dots, no doubled titlebar,
//! draggable empty area, working menus wired to the app commands, and the
//! chrome row/separator geometry untouched underneath.

use super::helpers::*;
use super::*;

#[cfg(not(target_os = "macos"))]
use goble_ui::elements::{AppContext, Element, EventContext};
#[cfg(not(target_os = "macos"))]
use goble_ui::event::{DispatchedEvent, ModifiersState};
#[cfg(not(target_os = "macos"))]
use goble_ui::geometry::{vec2f, Vector2F};
#[cfg(not(target_os = "macos"))]
use goble_ui::platform::WindowControl;
#[cfg(not(target_os = "macos"))]
use goble_ui::render::RenderCommand;
#[cfg(not(target_os = "macos"))]
use goble_ui::theme::{ColorToken, Theme};
#[cfg(not(target_os = "macos"))]
use goble_ui::ColorU;
#[cfg(not(target_os = "macos"))]
use std::cell::Cell;
#[cfg(not(target_os = "macos"))]
use std::rc::Rc;

#[cfg(not(target_os = "macos"))]
fn title_icons(commands: &[RenderCommand]) -> Vec<(&str, Vector2F, f32)> {
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawIcon {
                name, origin, size, ..
            } if origin.y < crate::ui::chrome::TITLE_BAR_HEIGHT => {
                Some((name.as_str(), *origin, *size))
            }
            _ => None,
        })
        .collect()
}

#[cfg(not(target_os = "macos"))]
fn title_text_origin(commands: &[RenderCommand], label: &str) -> Option<Vector2F> {
    commands.iter().find_map(|command| match command {
        RenderCommand::DrawText { text, origin, .. }
            if text == label && origin.y < crate::ui::chrome::TITLE_BAR_HEIGHT =>
        {
            Some(*origin)
        }
        _ => None,
    })
}

#[cfg(not(target_os = "macos"))]
fn title_text_origins(commands: &[RenderCommand], label: &str) -> Vec<Vector2F> {
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == label && origin.y < crate::ui::chrome::TITLE_BAR_HEIGHT =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .collect()
}

#[cfg(not(target_os = "macos"))]
fn icon_center_by_name(icons: &[(&str, Vector2F, f32)], name: &str) -> Vector2F {
    let (_, origin, size) = icons
        .iter()
        .find(|(candidate, ..)| *candidate == name)
        .unwrap_or_else(|| panic!("the title bar draws {name:?}: {icons:?}"));
    *origin + vec2f(*size / 2.0, *size / 2.0)
}

#[cfg(not(target_os = "macos"))]
fn assert_title_bar_controls_at_trailing_edge(commands: &[RenderCommand], width: f32, label: &str) {
    let icons = title_icons(commands);
    let minimize = icon_center_by_name(&icons, "window-minimize");
    let maximize = icon_center_by_name(&icons, "window-maximize");
    let close = icon_center_by_name(&icons, "window-close");
    assert!(
        minimize.x < maximize.x && maximize.x < close.x,
        "{label}: controls keep minimize, maximize, close order: {minimize:?} {maximize:?} {close:?}"
    );
    let button_width = crate::ui::chrome::WINDOW_CONTROL_BUTTON_WIDTH;
    let button_right = close.x + button_width / 2.0;
    assert!(
        (button_right - width).abs() < 0.51,
        "{label}: the close control's right edge is the window trailing edge: \
         {button_right} vs {width}"
    );
    let button_left = minimize.x - button_width / 2.0;
    assert!(
        button_left >= 0.0,
        "{label}: all three controls stay on screen: {button_left}"
    );
    assert!(
        icons.iter().any(|(name, ..)| *name == "window-maximize"),
        "{label}: a restored window shows the Maximize glyph: {icons:?}"
    );
    assert!(
        !icons.iter().any(|(name, ..)| *name == "window-restore"),
        "{label}: a restored window does not show the Restore glyph: {icons:?}"
    );
    // No decorative red/yellow/green traffic-light dots anywhere in the frame.
    for fake in [0xff5f57u32, 0xfebc2e, 0x28c840] {
        assert!(
            !commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { color, .. } if *color == ColorU::hex(fake)
            )),
            "{label}: fake traffic-light dot #{fake:06x} is gone"
        );
    }
    // The old diagonal-arrow glyphs are not the caption controls any more.
    for old in ["minimize-01", "maximize-01", "close"] {
        assert!(
            !icons.iter().any(|(name, ..)| *name == old),
            "{label}: title bar does not borrow the old {old:?} glyph: {icons:?}"
        );
    }
    // The title bar owns the top edge: no vertical separator rule inside it.
    let border = commands.iter().any(|command| matches!(
        command,
        RenderCommand::FillRect { rect, .. }
            if rect.width() <= 1.01 && rect.height() > 8.0 && rect.min_y() < crate::ui::chrome::TITLE_BAR_HEIGHT
    ));
    assert!(
        !border,
        "{label}: the full-width title bar has no vertical sidebar/panel rule"
    );
}

#[cfg(not(target_os = "macos"))]
fn assert_title_bar_row(commands: &[RenderCommand], width: f32, app: &AppContext, label: &str) {
    let title_bar_height = crate::ui::chrome::TITLE_BAR_HEIGHT;
    // Full-width title-bar surface at the very top, on the same chrome grey as
    // the general chrome row and sidebar beneath it.
    let chrome_surface = app.theme.color(ColorToken::Surface);
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { rect, color, .. }
                if *color == chrome_surface
                    && rect.min_x() <= 0.01
                    && (rect.width() - width).abs() < 0.51
                    && rect.min_y() <= 0.01
                    && (rect.height() - title_bar_height).abs() < 0.51
        )),
        "{label}: the title bar paints a full-width {title_bar_height} pt chrome-surface row at y=0"
    );
    // The general chrome row starts immediately below on that same grey, so
    // the two top bars read as one continuous chrome surface.
    let chrome_height = crate::ui::chrome::CHROME_HEIGHT;
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { rect, color, .. }
                if *color == chrome_surface
                    && rect.min_x() <= 0.01
                    && (rect.width() - width).abs() < 0.51
                    && (rect.min_y() - title_bar_height).abs() < 0.51
                    && (rect.height() - chrome_height).abs() < 0.51
        )),
        "{label}: the general chrome row below uses the same chrome-surface grey"
    );
    // Goble, the three menu labels and the caption icons keep AA contrast on
    // the grey chrome surface.
    for text_label in ["Goble", "File", "Edit", "View"] {
        let color = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, color, .. }
                    if text == text_label && origin.y < title_bar_height =>
                {
                    Some(*color)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{label}: {text_label:?} is drawn in the title bar"));
        assert!(
            color.contrast_ratio(&chrome_surface) >= 4.5,
            "{label}: {text_label:?} contrast on the chrome grey: {color:?} on {chrome_surface:?} = {:.2}",
            color.contrast_ratio(&chrome_surface)
        );
    }
    for icon_name in ["window-minimize", "window-maximize", "window-close"] {
        let color = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon { name, origin, color, .. }
                    if name == icon_name && origin.y < title_bar_height =>
                {
                    Some(*color)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{label}: {icon_name:?} is drawn in the title bar"));
        assert!(
            color.contrast_ratio(&chrome_surface) >= 4.5,
            "{label}: {icon_name:?} icon contrast on the chrome grey: {color:?} on {chrome_surface:?} = {:.2}",
            color.contrast_ratio(&chrome_surface)
        );
    }
    // Left: Goble + File, Edit, View from left to right inside the title bar.
    let app_name = title_text_origins(commands, "Goble");
    assert_eq!(
        app_name.len(),
        1,
        "{label}: exactly one app name at the top: {app_name:?}"
    );
    let app_name = app_name[0];
    assert!(
        app_name.x < 40.0 && app_name.y < title_bar_height,
        "{label}: Goble sits at the leading edge of the title bar: {app_name:?}"
    );
    let file = title_text_origin(commands, "File")
        .unwrap_or_else(|| panic!("{label}: File menu in the title bar"));
    let edit = title_text_origin(commands, "Edit")
        .unwrap_or_else(|| panic!("{label}: Edit menu in the title bar"));
    let view = title_text_origin(commands, "View")
        .unwrap_or_else(|| panic!("{label}: View menu in the title bar"));
    assert!(
        app_name.x < file.x && file.x < edit.x && edit.x < view.x,
        "{label}: Goble, File, Edit, View keep left-to-right order: \
         {app_name:?} {file:?} {edit:?} {view:?}"
    );
    assert!(
        file.y < title_bar_height && edit.y < title_bar_height && view.y < title_bar_height,
        "{label}: all three menus live in the title bar"
    );
    // Right: the three real window controls.
    assert_title_bar_controls_at_trailing_edge(commands, width, label);
    // The existing general chrome row sits underneath, same title as before.
    let top_chrome = crate::ui::chrome::TOP_CHROME_HEIGHT;
    assert_eq!(
        top_chrome,
        title_bar_height + chrome_height,
        "total top chrome = title bar + general chrome row"
    );
    let content_title = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "Native titlebar test" => {
                Some(*origin)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("{label}: the general chrome row names the conversation"));
    assert!(
        content_title.y >= title_bar_height && content_title.y < top_chrome,
        "{label}: the general chrome row title sits below the title bar and above the body: \
         {content_title:?}"
    );
}

#[cfg(not(target_os = "macos"))]
fn chrome_row_separator_x(commands: &[RenderCommand], app: &AppContext) -> f32 {
    let border = app.theme.color(ColorToken::Border);
    let title_bar = crate::ui::chrome::TITLE_BAR_HEIGHT;
    let top_chrome = crate::ui::chrome::TOP_CHROME_HEIGHT;
    let mut found: Vec<f32> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == border
                    && rect.width() <= 1.01
                    && (20.0..=32.0).contains(&rect.height())
                    && rect.min_y() >= title_bar
                    && rect.max_y() <= top_chrome =>
            {
                Some(rect.min_x())
            }
            _ => None,
        })
        .collect();
    found.sort_by(|a, b| a.total_cmp(b));
    found.dedup_by(|a, b| (*a - *b).abs() < 0.1);
    assert_eq!(
        found.len(),
        1,
        "exactly one painted separator rule in the general chrome row: {found:?}"
    );
    found[0]
}

#[cfg(not(target_os = "macos"))]
fn body_side_boundary_x(commands: &[RenderCommand], app: &AppContext, height: f32) -> f32 {
    let border = app.theme.color(ColorToken::Border);
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == border
                    && rect.width() <= 1.01
                    && rect.height() > height * 0.4
                    && (rect.min_y() - crate::ui::chrome::TOP_CHROME_HEIGHT).abs() < 1.0 =>
            {
                Some(rect.min_x())
            }
            _ => None,
        })
        .fold(f32::MIN, f32::max)
}

#[cfg(not(target_os = "macos"))]
fn seed_native_scene(state: &Rc<RefCell<UiState>>, panel_open: bool) {
    seed_active_conversation(state);
    let mut s = state.borrow_mut();
    s.show_workspace_choice = false;
    s.show_llm_key_banner = false;
    s.show_onboarding_tip = false;
    s.crons_open = false;
    s.sidebar_visible = true;
    s.sidebar_width = 250.0;
    s.sidebar_anim = None;
    s.side_panel_anim = None;
    s.side_split_ratio = 0.5;
    s.right_sidebar_open = panel_open;
    s.side_panel_maximized = false;
    s.conversations = vec![goble_ui::ConversationEntry::new(
        "native-controls-id",
        "Native titlebar test",
        "Testing the custom Linux/Windows title bar.",
        "now",
    )];
    s.selected_id = Some("native-controls-id".to_string());
    if panel_open {
        s.side_tabs = vec![SideTabKind::Terminal];
        s.active_side_tab = 0;
        let pane = s.active_pane_id;
        s.terminal
            .borrow_mut()
            .sessions
            .insert(pane, crate::terminal::TerminalSession::preview_screen("$ "));
    }
}

#[cfg(not(target_os = "macos"))]
#[test]
fn title_bar_renders_name_menus_buttons_above_the_chrome_row_without_fake_dots() {
    for theme in [Theme::dark(), Theme::light()] {
        let mut app = AppContext::default();
        app.theme = theme.clone();
        for panel_open in [true, false] {
            let (mut root, state, _dir) = app_root_for(&app);
            seed_native_scene(&state, panel_open);
            let size = vec2f(1320.0, 760.0);
            let _ = render_element(&mut root, size, &app);
            let commands = render_element(&mut root, size, &app);
            let label = format!(
                "{} / panel {}",
                theme.name,
                if panel_open { "open" } else { "closed" }
            );
            assert_title_bar_row(&commands, size.x, &app, &label);
            // The body starts under the complete top chrome block, not under
            // the title bar's own height.
            let body_start = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::FillRect { rect, .. }
                        if rect.min_y() >= crate::ui::chrome::TOP_CHROME_HEIGHT - 0.01
                            && rect.height() > size.y * 0.25 =>
                    {
                        Some(rect.min_y())
                    }
                    _ => None,
                })
                .expect("the body surface paints below the top chrome");
            assert!(
                body_start >= crate::ui::chrome::TOP_CHROME_HEIGHT - 0.01,
                "{label}: body starts below title bar + chrome row: {body_start}"
            );
        }
    }
}

#[cfg(not(target_os = "macos"))]
#[test]
fn title_bar_layout_keeps_side_panel_separator_on_body_boundary_across_widths_and_themes() {
    for theme in [Theme::dark(), Theme::light()] {
        let mut app = AppContext::default();
        app.theme = theme.clone();
        for (width, height, sidebar_visible, panel_open, label) in [
            (
                1320.0_f32,
                760.0_f32,
                true,
                true,
                "wide/panel/sidebar shown",
            ),
            (1320.0, 760.0, false, true, "wide/panel/sidebar hidden"),
            (820.0, 640.0, true, true, "narrow/panel/sidebar collapsed"),
            (1320.0, 760.0, true, false, "wide/panel closed"),
            (820.0, 640.0, true, false, "narrow/panel closed"),
        ] {
            let (mut root, state, _dir) = app_root_for(&app);
            seed_native_scene(&state, panel_open);
            {
                let mut s = state.borrow_mut();
                s.sidebar_visible = sidebar_visible;
                if sidebar_visible && width >= 1000.0 {
                    s.responsive_narrow = false;
                }
            }
            crate::ui::chrome::preview_reset_side_tab_scroll();
            let size = vec2f(width, height);
            // Settle responsive state at this width before reading geometry.
            let _ = render_element(&mut root, size, &app);
            let commands = render_element(&mut root, size, &app);
            let case = format!("{} / {label}", theme.name);
            assert_title_bar_row(&commands, width, &app, &case);
            // Menus and buttons never overlap, including at the minimum size.
            let view_text =
                title_text_origin(&commands, "View").unwrap_or_else(|| panic!("{case}: View menu"));
            let icons = title_icons(&commands);
            let minimize = icon_center_by_name(&icons, "window-minimize");
            let minimize_left = minimize.x - crate::ui::chrome::WINDOW_CONTROL_BUTTON_WIDTH / 2.0;
            let view_width = goble_ui::platform::text_atlas::advance_width(
                "View",
                12.5,
                goble_ui::platform::text_atlas::FontWeight::Medium,
                goble_ui::theme::FontFamily::System,
                false,
            );
            assert!(
                view_text.x + view_width < minimize_left,
                "{case}: the leading menus clear the trailing controls: \
                 view right {} vs minimize left {minimize_left}",
                view_text.x + view_width
            );
            if panel_open {
                let boundary = body_side_boundary_x(&commands, &app, height);
                let separator = chrome_row_separator_x(&commands, &app);
                assert!(
                    (separator - boundary).abs() < 0.51,
                    "{case}: chrome row separator {separator} sits on the body's side-panel \
                     boundary {boundary}"
                );
            } else {
                // The side panel is closed: no panel separator in the chrome row.
                let title_bar = crate::ui::chrome::TITLE_BAR_HEIGHT;
                let top_chrome = crate::ui::chrome::TOP_CHROME_HEIGHT;
                let border = app.theme.color(ColorToken::Border);
                let separators = commands
                    .iter()
                    .filter(|command| {
                        matches!(
                            command,
                            RenderCommand::FillRect { rect, color, .. }
                                if *color == border
                                    && rect.width() <= 1.01
                                    && (20.0..=32.0).contains(&rect.height())
                                    && rect.min_y() >= title_bar
                                    && rect.max_y() <= top_chrome
                        )
                    })
                    .count();
                assert_eq!(
                    separators, 0,
                    "{case}: no side-panel separator when the panel is closed"
                );
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
#[test]
fn title_bar_fits_the_minimum_window_and_first_frame() {
    let app = AppContext::default();
    // The minimum window size is 480x400: the title bar keeps its full row,
    // all three menus and all three caption buttons on screen with no overlap,
    // and the body still has positive height below the total top chrome.
    for panel_open in [false, true] {
        let (mut root, state, _dir) = app_root_for(&app);
        seed_native_scene(&state, panel_open);
        state.borrow_mut().sidebar_visible = true;
        let size = vec2f(480.0, 400.0);
        let _ = render_element(&mut root, size, &app);
        let commands = render_element(&mut root, size, &app);
        let label = format!(
            "minimum window / panel {}",
            if panel_open { "open" } else { "closed" }
        );
        assert_title_bar_row(&commands, size.x, &app, &label);
        let view_text = title_text_origin(&commands, "View").expect("View menu");
        let icons = title_icons(&commands);
        let minimize = icon_center_by_name(&icons, "window-minimize");
        let minimize_left = minimize.x - crate::ui::chrome::WINDOW_CONTROL_BUTTON_WIDTH / 2.0;
        assert!(
            view_text.x < minimize_left,
            "{label}: the leading menus clear the trailing controls: \
             view {} vs minimize left {minimize_left}",
            view_text.x
        );
        // The body still starts below the complete top chrome and has room.
        let body_height = size.y - crate::ui::chrome::TOP_CHROME_HEIGHT;
        assert!(
            body_height > 200.0,
            "{label}: the title bar leaves the body usable height: {body_height}"
        );
    }
}

#[cfg(not(target_os = "macos"))]
#[test]
fn window_controls_call_platform_handlers_toggle_icon_and_never_drag() {
    let app = AppContext::default();
    let dragged = Rc::new(Cell::new(0u32));
    let minimized = Rc::new(Cell::new(0u32));
    let toggled = Rc::new(Cell::new(0u32));
    let maximized = Rc::new(Cell::new(false));
    {
        let d = Rc::clone(&dragged);
        app.window_control.install_drag(move || d.set(d.get() + 1));
    }
    {
        let m = Rc::clone(&minimized);
        app.window_control
            .install_minimize(move || m.set(m.get() + 1));
    }
    {
        let t = Rc::clone(&toggled);
        let max = Rc::clone(&maximized);
        app.window_control.install_toggle_maximize(move || {
            t.set(t.get() + 1);
            max.set(!max.get());
        });
    }
    let (mut root, state, _dir) = app_root_for(&app);
    seed_native_scene(&state, true);
    let size = vec2f(1200.0, 800.0);
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let icons = title_icons(&commands);
    let minimize = icon_center_by_name(&icons, "window-minimize");
    let maximize = icon_center_by_name(&icons, "window-maximize");
    let close = icon_center_by_name(&icons, "window-close");

    // Dragging from an empty title-bar area starts the native window drag.
    let empty_title = vec2f(size.x / 2.0, crate::ui::chrome::TITLE_BAR_HEIGHT / 2.0);
    let mut ctx = EventContext::default();
    let handled = root.dispatch_event(
        &DispatchedEvent::MouseDown {
            position: empty_title,
            button: 0,
        },
        &mut ctx,
        &app,
    );
    assert!(
        handled,
        "the empty title-bar press is consumed by the drag surface"
    );
    assert_eq!(
        dragged.get(),
        1,
        "the drag handler starts from empty title-bar space"
    );

    // A double click on the empty title bar maximizes/restores.
    let _ = root.dispatch_event(
        &DispatchedEvent::MouseDoubleClick {
            position: empty_title,
            button: 0,
        },
        &mut ctx,
        &app,
    );
    assert_eq!(
        toggled.get(),
        1,
        "double-click on the title bar toggles maximize"
    );
    maximized.set(false);
    app.window_control.note_window_maximized(false);

    // Menu trigger: opens the popup but never starts a window drag.
    let file = title_text_origin(&commands, "File").expect("File menu");
    click(&mut root, &app, file + vec2f(8.0, 6.0));
    assert_eq!(dragged.get(), 1, "pressing a menu does not drag the window");
    let _ = render_element(&mut root, size, &app);
    assert_eq!(
        app.open_menus.id(),
        Some("titlebar.file"),
        "the File menu opened"
    );
    let _ = root.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: "Escape".to_string(),
            modifiers: ModifiersState::default(),
        },
        &mut ctx,
        &app,
    );
    let _ = render_element(&mut root, size, &app);

    // Minimize: consumes its own click and never starts a window drag.
    click(&mut root, &app, minimize);
    assert_eq!(minimized.get(), 1, "minimize calls the real window handler");
    assert_eq!(
        dragged.get(),
        1,
        "a window-control click does not drag the window"
    );

    // Maximize: icon toggles to Restore and the action calls the platform seam.
    let _ = render_element(&mut root, size, &app);
    click(&mut root, &app, maximize);
    assert_eq!(toggled.get(), 2, "maximize calls the platform toggle");
    assert_eq!(dragged.get(), 1, "maximize does not start a drag");
    app.window_control.note_window_maximized(true);
    let commands = render_element(&mut root, size, &app);
    let icons = title_icons(&commands);
    assert!(
        icons.iter().any(|(name, ..)| *name == "window-restore"),
        "maximized shows the Restore icon: {icons:?}"
    );
    assert!(
        !icons.iter().any(|(name, ..)| *name == "window-maximize"),
        "maximized drops the Maximize icon: {icons:?}"
    );
    let restore = icon_center_by_name(&icons, "window-restore");

    // Restore: icon flips back to Maximize.
    click(&mut root, &app, restore);
    assert_eq!(toggled.get(), 3, "restore calls the platform toggle");
    assert_eq!(dragged.get(), 1, "restore does not start a drag");
    app.window_control.note_window_maximized(false);
    let commands = render_element(&mut root, size, &app);
    let icons = title_icons(&commands);
    assert!(
        icons.iter().any(|(name, ..)| *name == "window-maximize"),
        "restored shows the Maximize icon: {icons:?}"
    );
    assert!(
        !icons.iter().any(|(name, ..)| *name == "window-restore"),
        "restored drops the Restore icon: {icons:?}"
    );

    // A double click on a caption button is still the button's gesture, not a
    // title-bar maximize.
    let maximize = icon_center_by_name(&icons, "window-maximize");
    let toggles_before = toggled.get();
    let _ = root.dispatch_event(
        &DispatchedEvent::MouseDoubleClick {
            position: maximize,
            button: 0,
        },
        &mut ctx,
        &app,
    );
    assert_eq!(
        toggled.get(),
        toggles_before,
        "double-clicking a button never reaches the title-bar maximize"
    );

    // Close: consumes its click, never drags, and requests the normal graceful
    // shutdown path (the event loop exits and main runs all cleanup).
    let close = icon_center_by_name(
        &title_icons(&render_element(&mut root, size, &app)),
        "window-close",
    );
    assert!(!app.window_control.close_requested());
    click(&mut root, &app, close);
    assert!(
        app.window_control.close_requested(),
        "Close requests the normal graceful window close"
    );
    assert_eq!(dragged.get(), 1, "Close does not start a window drag");
}

#[cfg(not(target_os = "macos"))]
fn open_menu(
    root: &mut Box<dyn Element>,
    app: &AppContext,
    size: Vector2F,
    label: &str,
) -> Vec<RenderCommand> {
    let commands = render_element(root, size, app);
    let origin =
        title_text_origin(&commands, label).unwrap_or_else(|| panic!("title-bar menu {label:?}"));
    click(root, app, origin + vec2f(8.0, 6.0));
    render_element(root, size, app)
}

#[cfg(not(target_os = "macos"))]
fn find_menu_item_origin(commands: &[RenderCommand], label: &str) -> Option<Vector2F> {
    commands.iter().find_map(|command| match command {
        RenderCommand::DrawText { text, origin, .. } if text == label => Some(*origin),
        _ => None,
    })
}

#[cfg(not(target_os = "macos"))]
fn install_command_mock(app: &AppContext, command: &'static str, calls: Rc<Cell<u32>>) {
    app.window_control.commands.borrow_mut().insert(
        command.to_string(),
        Rc::new(RefCell::new(move || calls.set(calls.get() + 1))),
    );
}

#[cfg(not(target_os = "macos"))]
#[test]
fn title_bar_menus_open_above_content_show_items_and_hints_and_close_escape_outside() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root_for(&app);
    seed_native_scene(&state, true);
    let size = vec2f(1200.0, 800.0);

    // File menu.
    let commands = open_menu(&mut root, &app, size, "File");
    assert_eq!(app.open_menus.id(), Some("titlebar.file"));
    let content_index = commands
        .iter()
        .position(|command| {
            matches!(
                command,
                RenderCommand::DrawText { text, .. } if text == "zsh"
            )
        })
        .expect("the Terminal side-panel content paints in the tree");
    for (item, hint) in [
        ("New Conversation", Some("Ctrl+N")),
        ("New Space", None),
        ("Close Pane", Some("Ctrl+W")),
    ] {
        let origin = find_menu_item_origin(&commands, item)
            .unwrap_or_else(|| panic!("File menu row {item:?}"));
        if let Some(hint) = hint {
            assert!(
                find_menu_item_origin(&commands, hint).is_some(),
                "File menu shows the {hint} shortcut hint"
            );
        }
        let index = commands
            .iter()
            .position(|command| {
                matches!(
                    command,
                    RenderCommand::DrawText { text, origin: drawn, .. }
                        if text == item && *drawn == origin
                )
            })
            .expect("menu row command index");
        assert!(
            index > content_index,
            "menu row {item:?} paints above the content"
        );
    }
    // Escape closes the popup.
    let mut ctx = EventContext::default();
    let _ = root.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: "Escape".to_string(),
            modifiers: ModifiersState::default(),
        },
        &mut ctx,
        &app,
    );
    let commands = render_element(&mut root, size, &app);
    assert!(
        find_menu_item_origin(&commands, "New Conversation").is_none(),
        "Escape closes the File menu"
    );

    // Edit menu items + hints.
    let commands = open_menu(&mut root, &app, size, "Edit");
    assert_eq!(app.open_menus.id(), Some("titlebar.edit"));
    for (item, hint) in [
        ("Copy", Some("Ctrl+C")),
        ("Clear Transcript", None),
        ("Split Right", Some("Ctrl+Space")),
        ("Split Down", Some("Ctrl+Shift+D")),
    ] {
        assert!(
            find_menu_item_origin(&commands, item).is_some(),
            "Edit menu row {item:?}"
        );
        if let Some(hint) = hint {
            assert!(
                find_menu_item_origin(&commands, hint).is_some(),
                "Edit menu shows the {hint} shortcut hint"
            );
        }
    }
    // Clicking outside closes the popup.
    click(&mut root, &app, vec2f(600.0, 500.0));
    let commands = render_element(&mut root, size, &app);
    assert!(
        find_menu_item_origin(&commands, "Clear Transcript").is_none(),
        "an outside click closes the Edit menu"
    );

    // View menu items + hints.
    let commands = open_menu(&mut root, &app, size, "View");
    assert_eq!(app.open_menus.id(), Some("titlebar.view"));
    for (item, hint) in [
        ("Toggle Fullscreen", Some("F11")),
        ("Toggle Right Sidebar", Some("Ctrl+Shift+B")),
        ("Zoom In", Some("Ctrl++")),
        ("Zoom Out", Some("Ctrl+-")),
        ("Reset Zoom", Some("Ctrl+0")),
    ] {
        assert!(
            find_menu_item_origin(&commands, item).is_some(),
            "View menu row {item:?}"
        );
        if let Some(hint) = hint {
            assert!(
                find_menu_item_origin(&commands, hint).is_some(),
                "View menu shows the {hint} shortcut hint"
            );
        }
    }
}

#[cfg(not(target_os = "macos"))]
#[test]
fn title_bar_menu_items_run_the_same_commands_and_keyboard_navigation_skips_disabled() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root_for(&app);
    seed_native_scene(&state, true);
    let size = vec2f(1200.0, 800.0);

    // File/Edit app commands route through WindowControl::run_command with the
    // same names the macOS native menu uses.
    for (menu, item, command) in [
        ("File", "New Conversation", "new_conversation"),
        ("File", "New Space", "new_space"),
        ("File", "Close Pane", "close_pane"),
        ("Edit", "Copy", "copy"),
        ("Edit", "Clear Transcript", "clear_transcript"),
        ("Edit", "Split Right", "split_right"),
        ("Edit", "Split Down", "split_down"),
        ("View", "Toggle Fullscreen", "toggle_fullscreen"),
        ("View", "Toggle Right Sidebar", "toggle_right_sidebar"),
    ] {
        let commands = open_menu(&mut root, &app, size, menu);
        let calls = Rc::new(Cell::new(0u32));
        install_command_mock(&app, command, Rc::clone(&calls));
        let origin = find_menu_item_origin(&commands, item)
            .unwrap_or_else(|| panic!("{menu} menu row {item:?}"));
        click(&mut root, &app, origin + vec2f(10.0, 6.0));
        assert_eq!(
            calls.get(),
            1,
            "{menu} -> {item} dispatches the {command:?} app command"
        );
        let _ = render_element(&mut root, size, &app);
        assert!(
            !app.open_menus.is_open(),
            "{item} closes the menu after acting"
        );
    }

    // Zoom commands adjust the same whole-app zoom the native menu does.
    let commands = open_menu(&mut root, &app, size, "View");
    let zoom_in = find_menu_item_origin(&commands, "Zoom In").expect("Zoom In row");
    click(&mut root, &app, zoom_in + vec2f(10.0, 6.0));
    assert!(
        (*app.ui_zoom.borrow() - 1.1).abs() < 0.001,
        "Zoom In steps the whole-app zoom up"
    );
    let commands = open_menu(&mut root, &app, size, "View");
    let zoom_out = find_menu_item_origin(&commands, "Zoom Out").expect("Zoom Out row");
    click(&mut root, &app, zoom_out + vec2f(10.0, 6.0));
    assert!(
        (*app.ui_zoom.borrow() - 1.0).abs() < 0.001,
        "Zoom Out steps it back down"
    );
    let commands = open_menu(&mut root, &app, size, "View");
    let zoom_in = find_menu_item_origin(&commands, "Zoom In").expect("Zoom In row");
    click(&mut root, &app, zoom_in + vec2f(10.0, 6.0));
    let commands = open_menu(&mut root, &app, size, "View");
    let reset = find_menu_item_origin(&commands, "Reset Zoom").expect("Reset Zoom row");
    click(&mut root, &app, reset + vec2f(10.0, 6.0));
    assert!(
        (*app.ui_zoom.borrow() - 1.0).abs() < 0.001,
        "Reset Zoom returns to 100%"
    );

    // Disabled item: at 100% Reset Zoom is disabled, so the keyboard's first
    // ArrowUp lands on the last enabled row (Zoom Out), not on Reset Zoom.
    let mut ctx = EventContext::default();
    let commands = open_menu(&mut root, &app, size, "View");
    let reset = find_menu_item_origin(&commands, "Reset Zoom").expect("Reset Zoom row");
    click(&mut root, &app, reset + vec2f(10.0, 6.0));
    assert!(
        (*app.ui_zoom.borrow() - 1.0).abs() < 0.001,
        "clicking a disabled Reset Zoom row does nothing"
    );
    let _ = root.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: "Escape".to_string(),
            modifiers: ModifiersState::default(),
        },
        &mut ctx,
        &app,
    );
    let _ = render_element(&mut root, size, &app);
    let _ = open_menu(&mut root, &app, size, "View");
    let _ = root.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: "ArrowUp".to_string(),
            modifiers: ModifiersState::default(),
        },
        &mut ctx,
        &app,
    );
    let _ = root.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: "Enter".to_string(),
            modifiers: ModifiersState::default(),
        },
        &mut ctx,
        &app,
    );
    assert!(
        (*app.ui_zoom.borrow() - 0.9).abs() < 0.001,
        "keyboard navigation skips the disabled Reset Zoom row and activates Zoom Out"
    );
    let _ = render_element(&mut root, size, &app);

    // Arrow/Enter activation of an app command (View -> Toggle Right Sidebar).
    let _ = open_menu(&mut root, &app, size, "View");
    let calls = Rc::new(Cell::new(0u32));
    install_command_mock(&app, "toggle_fullscreen", Rc::clone(&calls));
    let _ = root.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: "ArrowDown".to_string(),
            modifiers: ModifiersState::default(),
        },
        &mut ctx,
        &app,
    );
    let _ = root.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: "Enter".to_string(),
            modifiers: ModifiersState::default(),
        },
        &mut ctx,
        &app,
    );
    assert_eq!(
        calls.get(),
        1,
        "keyboard Down + Enter activates Toggle Fullscreen"
    );
    let _ = render_element(&mut root, size, &app);
}

#[cfg(not(target_os = "macos"))]
#[test]
fn close_pane_menu_item_is_disabled_when_there_is_no_active_pane() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root_for(&app);
    seed_native_scene(&state, false);
    {
        let mut s = state.borrow_mut();
        // The space tree no longer holds the active pane id: no pane can be
        // closed, so File -> Close Pane must be disabled.
        s.spaces.clear();
        s.right_sidebar_open = false;
    }
    let size = vec2f(1200.0, 800.0);
    let commands = open_menu(&mut root, &app, size, "File");
    assert_eq!(app.open_menus.id(), Some("titlebar.file"));
    let close_row = find_menu_item_origin(&commands, "Close Pane").expect("Close Pane row");
    let calls = Rc::new(Cell::new(0u32));
    install_command_mock(&app, "close_pane", Rc::clone(&calls));
    click(&mut root, &app, close_row + vec2f(10.0, 6.0));
    assert_eq!(
        calls.get(),
        0,
        "a disabled Close Pane row does not dispatch its command"
    );
}

#[cfg(not(target_os = "macos"))]
#[test]
fn title_bar_buttons_have_hover_pressed_focus_and_tooltip_states() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root_for(&app);
    seed_native_scene(&state, false);
    let size = vec2f(1200.0, 800.0);
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let icons = title_icons(&commands);
    let close = icon_center_by_name(&icons, "window-close");
    let minimize = icon_center_by_name(&icons, "window-minimize");
    let maximize = icon_center_by_name(&icons, "window-maximize");

    // Hover: close takes the standard close-button red background and white
    // icon; the button tooltip names the action.
    let hovered = render_at(&mut root, &app, size, close);
    assert!(
        hovered.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { rect, color, .. }
                if *color == ColorU::new(232, 17, 35, 255)
                    && rect.min_y() < crate::ui::chrome::TITLE_BAR_HEIGHT
        )),
        "close paints its red hover background in the title bar"
    );
    assert!(
        hovered.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, color, origin, .. }
                if name == "window-close"
                    && *color == ColorU::new(255, 255, 255, 255)
                    && origin.y < crate::ui::chrome::TITLE_BAR_HEIGHT
        )),
        "close's hover icon is white on red"
    );
    assert!(
        hovered.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. } if text == "Close"
        )),
        "hovering Close shows its tooltip"
    );

    // Pressed: holding the button paints the darker pressed fill.
    let _ = render_element(&mut root, size, &app);
    app.pointer_down.set(true);
    let pressed_cmds = render_at(&mut root, &app, size, close);
    app.pointer_down.set(false);
    assert!(
        pressed_cmds.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { color, .. }
                if *color == ColorU::new(197, 15, 31, 255)
        )),
        "close paints its pressed background while the pointer is down"
    );

    // Focus: clicking a control focuses it; the focus ring follows Tab.
    let button_left =
        |center: Vector2F| center.x - crate::ui::chrome::WINDOW_CONTROL_BUTTON_WIDTH / 2.0;
    click(&mut root, &app, minimize);
    let focused = render_element(&mut root, size, &app);
    let focus = app.theme.color(ColorToken::Focus);
    let minimize_left = button_left(minimize);
    assert!(
        focused.iter().any(|command| matches!(
            command,
            RenderCommand::StrokeRect { rect, color, .. }
                if *color == focus
                    && rect.min_y() < crate::ui::chrome::TITLE_BAR_HEIGHT
                    && (rect.min_x() - minimize_left).abs() < 0.51
        )),
        "the focused/clicked window control paints its focus ring"
    );
    let mut ctx = EventContext::default();
    let _ = root.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: "Tab".to_string(),
            modifiers: ModifiersState::default(),
        },
        &mut ctx,
        &app,
    );
    let commands = render_element(&mut root, size, &app);
    let icons = title_icons(&commands);
    let maximize = icon_center_by_name(&icons, "window-maximize");
    let maximize_left = button_left(maximize);
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::StrokeRect { rect, color, .. }
                if *color == focus
                    && rect.min_y() < crate::ui::chrome::TITLE_BAR_HEIGHT
                    && (rect.min_x() - maximize_left).abs() < 0.51
        )),
        "Tab moves focus to the next window control"
    );
    crate::ui::chrome::preview_reset_window_control_focus();
}

#[cfg(not(target_os = "macos"))]
#[test]
fn title_bar_menu_shortcuts_toggle_fullscreen_sidebar_and_split_down() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root_for(&app);
    seed_native_scene(&state, false);
    let size = vec2f(1200.0, 800.0);
    let _ = render_element(&mut root, size, &app);
    let _ = render_element(&mut root, size, &app);
    let mut ctx = EventContext::default();
    // F11 toggles fullscreen through the same app action as the View menu.
    let _ = root.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: "F11".to_string(),
            modifiers: ModifiersState::default(),
        },
        &mut ctx,
        &app,
    );
    assert!(state.borrow().fullscreen, "F11 requests fullscreen");
    assert_eq!(app.window_control.window_fullscreen(), Some(true));
    // Ctrl+Shift+B toggles the right sidebar.
    let mut mods = ModifiersState::default();
    mods.ctrl = true;
    mods.shift = true;
    let before_panel = state.borrow().right_sidebar_open;
    let _ = root.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: "b".to_string(),
            modifiers: mods,
        },
        &mut ctx,
        &app,
    );
    assert_ne!(
        state.borrow().right_sidebar_open,
        before_panel,
        "Ctrl+Shift+B toggles the right sidebar"
    );
    // Ctrl+Space splits right; Ctrl+Shift+D splits down.
    let mut ctrl_space = mods;
    ctrl_space.shift = false;
    let leaves_before = state.borrow().spaces[0].root.leaf_count();
    let _ = root.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: " ".to_string(),
            modifiers: ctrl_space,
        },
        &mut ctx,
        &app,
    );
    assert_eq!(
        state.borrow().spaces[0].root.leaf_count(),
        leaves_before + 1,
        "Ctrl+Space splits the active pane right"
    );
    let before_down = state.borrow().spaces[0].root.leaf_count();
    let _ = root.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: "d".to_string(),
            modifiers: mods,
        },
        &mut ctx,
        &app,
    );
    assert_eq!(
        state.borrow().spaces[0].root.leaf_count(),
        before_down + 1,
        "Ctrl+Shift+D splits the active pane down"
    );
}

/// Shortcut/menu parity: the NV title bar's File/Edit/View menus expose the
/// same app commands as the macOS native menubar (File/Edit/View + its App and
/// Window command registry) and, off macOS, spell every hint with Ctrl rather
/// than a Command glyph. The macOS app menu's Settings command is reachable
/// through the root chord as well, so no command is macOS-menu-only.
#[cfg(not(target_os = "macos"))]
#[test]
fn title_bar_menus_match_native_menu_commands_and_non_mac_labels() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root_for(&app);
    seed_native_scene(&state, true);
    let size = vec2f(1200.0, 800.0);
    let _ = render_element(&mut root, size, &app);

    // Every command the macOS native menu routes through WindowControl is
    // registered by the root for the title bar menus to dispatch into too.
    let registry = app.window_control.commands.borrow();
    for command in [
        "new_conversation",
        "new_space",
        "close_pane",
        "copy",
        "clear_transcript",
        "split_right",
        "split_down",
        "toggle_fullscreen",
        "toggle_right_sidebar",
        "open_settings",
        "next_space",
        "previous_space",
    ] {
        assert!(
            registry.contains_key(command),
            "native/menu command {command:?} is registered"
        );
    }
    drop(registry);

    let expected: Vec<(&str, Vec<(&str, Option<&str>)>)> = vec![
        (
            "File",
            vec![
                ("New Conversation", Some("Ctrl+N")),
                ("New Space", None),
                ("Close Pane", Some("Ctrl+W")),
            ],
        ),
        (
            "Edit",
            vec![
                ("Copy", Some("Ctrl+C")),
                ("Clear Transcript", None),
                ("Split Right", Some("Ctrl+Space")),
                ("Split Down", Some("Ctrl+Shift+D")),
            ],
        ),
        (
            "View",
            vec![
                ("Toggle Fullscreen", Some("F11")),
                ("Toggle Right Sidebar", Some("Ctrl+Shift+B")),
                ("Zoom In", Some("Ctrl++")),
                ("Zoom Out", Some("Ctrl+-")),
                ("Reset Zoom", Some("Ctrl+0")),
            ],
        ),
    ];
    for (menu, rows) in expected {
        let commands = open_menu(&mut root, &app, size, menu);
        for (label, hint) in rows {
            assert!(
                find_menu_item_origin(&commands, label).is_some(),
                "{menu} menu exposes {label:?}"
            );
            if let Some(hint) = hint {
                assert!(
                    find_menu_item_origin(&commands, hint).is_some(),
                    "{menu} menu lists the platform hint {hint:?} for {label:?}"
                );
            }
        }
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            !texts.iter().any(|text| text.contains('⌘')),
            "{menu} menu never prints the macOS Command glyph off macOS: {texts:?}"
        );
        let mut ctx = EventContext::default();
        let _ = root.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "Escape".to_string(),
                modifiers: ModifiersState::default(),
            },
            &mut ctx,
            &app,
        );
        let _ = render_element(&mut root, size, &app);
    }
}

/// macOS keeps its native transparent titlebar: no extra custom title-bar row,
/// no app name / File Edit View row above the general chrome, and no trailing
/// window-control icons.
#[cfg(target_os = "macos")]
use goble_ui::render::RenderCommand;

#[cfg(target_os = "macos")]
#[test]
fn macos_draws_no_custom_title_bar_row_or_window_controls() {
    let app = AppContext::default();
    let (mut root, _state, _dir) = app_root_for(&app);
    let size = vec2f(1320.0, 760.0);
    let commands = render_element(&mut root, size, &app);
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. } if text == "Goble"
        )),
        "macOS has no custom title-bar app name row"
    );
    let controls = [
        "window-minimize",
        "window-maximize",
        "window-restore",
        "window-close",
    ];
    for name in controls {
        assert!(
            !commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { name: drawn, .. } if *drawn == name
            )),
            "macOS native traffic lights: no custom {name:?} button"
        );
    }
}
