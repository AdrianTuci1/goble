use super::helpers::*;
use super::*;
use goble_ui::elements::photo_attachment::{
    PHOTO_PREVIEW_CLOSE_INSET, PHOTO_PREVIEW_IMAGE_INSET,
};
use goble_ui::theme::ColorToken;

fn write_photo(dir: &Path, name: &str, width: u32, height: u32) -> std::path::PathBuf {
    let path = dir.join(name);
    let image = image::RgbaImage::from_fn(width, height, |x, y| {
        image::Rgba([
            ((x * 200) / width.max(1)) as u8,
            ((y * 200) / height.max(1)) as u8,
            140,
            255,
        ])
    });
    image.save(&path).expect("write preview photo");
    path
}

fn scrim_color() -> goble_ui::ColorU {
    goble_ui::ColorU::new(0, 0, 0, 110)
}

fn scrim_rect(commands: &[RenderCommand]) -> (usize, RectF) {
    let mut found = commands.iter().enumerate().filter_map(|(index, command)| {
        if let RenderCommand::FillRect { rect, color, .. } = command {
            (*color == scrim_color()).then_some((index, *rect))
        } else {
            None
        }
    });
    let first = found.next().expect("the photo preview paints a dimmed backdrop");
    assert!(
        found.next().is_none(),
        "the preview paints exactly one full-window backdrop"
    );
    first
}

fn close_button(commands: &[RenderCommand], app: &AppContext) -> RectF {
    commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == app.theme.color(ColorToken::Bg)
                && *corner_radius >= 13.5
                && rect.width() <= 30.0
                && rect.height() <= 30.0 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the preview draws its visible top-right close control")
}

/// The enlarged transcript photo preview covers the ENTIRE app window — the
/// general topbar/chrome included — in dark and light, normal, narrow and
/// side-panel layouts. Its backdrop is the full window rect, the window edge
/// and topbar paint underneath it, and the photo and top-right X stay inside
/// the window.
#[test]
fn photo_preview_covers_the_full_window_including_the_topbar() {
    let photos = tempfile::tempdir().expect("photo dir");
    let photo = write_photo(photos.path(), "preview.png", 320, 180);
    let photo_path = photo.to_string_lossy().to_string();
    let light = AppContext {
        theme: goble_ui::theme::Theme::light(),
        ..AppContext::default()
    };
    let dark = AppContext::default();

    for (theme_name, app) in [("dark", &dark), ("light", &light)] {
        for (layout, size, side_panel) in [
            ("normal", vec2f(1280.0, 860.0), false),
            ("narrow", vec2f(480.0, 820.0), false),
            ("side-panel", vec2f(1280.0, 860.0), true),
        ] {
            let (mut root, state, _dir) = app_root_for(app);
            {
                let mut s = state.borrow_mut();
                s.sidebar_visible = false;
                s.right_sidebar_open = side_panel;
                s.side_panel_maximized = false;
                if side_panel {
                    s.side_tabs = vec![crate::state::SideTabKind::Agent];
                    s.active_side_tab = 0;
                    s.side_composer_focused = false;
                }
                s.ensure_pane_controls();
                let pane = s.active_pane_id;
                let controls = s.pane_controls_mut(pane);
                *controls.photo_preview.borrow_mut() = Some(photo_path.clone());
            }
            // First frame requests the off-thread decode; settle it and render
            // the real photo.
            let _ = render_element(&mut root, size, app);
            assert!(
                app.wait_for_image_decodes(std::time::Duration::from_secs(10)),
                "{theme_name}/{layout}: the preview photo decodes"
            );
            let commands = render_element(&mut root, size, app);
            let (scrim_index, scrim) = scrim_rect(&commands);
            assert_eq!(
                scrim,
                rectf(0.0, 0.0, size.x, size.y),
                "{theme_name}/{layout}: the dimmed backdrop covers the full window"
            );
            // The topbar painted before the preview, so the backdrop dims and
            // covers it rather than stopping below it.
            let topbar_height = crate::ui::shell::TOPBAR_HEIGHT;
            let topbar_paint = commands
                .iter()
                .position(|command| match command {
                    RenderCommand::DrawText { origin, .. }
                    | RenderCommand::DrawIcon { origin, .. } => origin.y < topbar_height,
                    _ => false,
                })
                .unwrap_or_else(|| panic!("{theme_name}/{layout}: topbar paints"));
            assert!(
                topbar_paint < scrim_index,
                "{theme_name}/{layout}: the topbar paints under the preview backdrop"
            );
            // The window edge paints under the preview too, so no uncovered
            // strip is left around the topbar or the macOS traffic-light area.
            if let Some((_, _, _)) = window_rule(&commands, app) {
                // `window_rule` searches from the start; recompute its exact
                // index to compare paint order.
                let window_rect = rectf(0.0, 0.0, size.x, size.y);
                let rule_index = commands
                    .iter()
                    .position(|command| matches!(
                        command,
                        RenderCommand::StrokeRect { rect, width, .. }
                            if *rect == window_rect
                                && (*width - WINDOW_BORDER_WIDTH).abs() < 0.01
                    ))
                    .expect("window edge command");
                assert!(
                    rule_index < scrim_index,
                    "{theme_name}/{layout}: the window edge paints under the preview"
                );
            }
            let close = close_button(&commands, app);
            assert!(
                (close.max_x() - (size.x - PHOTO_PREVIEW_CLOSE_INSET)).abs() < 0.6
                    && (close.min_y() - PHOTO_PREVIEW_CLOSE_INSET).abs() < 0.6,
                "{theme_name}/{layout}: X sits in the absolute top-right corner of the window: {close:?}"
            );
            let image = commands
                .iter()
                .skip(scrim_index + 1)
                .find_map(|command| match command {
                    RenderCommand::DrawImage { rect, source, .. }
                        if source == &photo_path =>
                    {
                        Some(*rect)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{theme_name}/{layout}: decoded preview photo"));
            assert!(
                image.min_x() >= PHOTO_PREVIEW_IMAGE_INSET.min(size.x * 0.25) - 0.5
                    && image.max_x() <= size.x - PHOTO_PREVIEW_IMAGE_INSET.min(size.x * 0.25) + 0.5
                    && image.min_y() >= PHOTO_PREVIEW_IMAGE_INSET.min(size.y * 0.25) - 0.5
                    && image.max_y() <= size.y - PHOTO_PREVIEW_IMAGE_INSET.min(size.y * 0.25) + 0.5,
                "{theme_name}/{layout}: photo aspect-fits inside the whole window: {image:?} in {size:?}"
            );
        }
    }
}

/// While the preview is open the root consumes modal input: a topbar control
/// cannot be clicked through (a press there is the backdrop dismiss), global
/// shortcuts do not fire behind it, Escape closes it, and the state cell is
/// cleared so the next frame has no backdrop.
#[test]
fn photo_preview_blocks_topbar_click_through_and_global_shortcuts() {
    let app = AppContext::default();
    let photos = tempfile::tempdir().expect("photo dir");
    let photo = write_photo(photos.path(), "modal.png", 320, 180);
    let photo_path = photo.to_string_lossy().to_string();
    let (mut root, state, _dir) = app_root_for(&app);
    let preview_cell = {
        let mut s = state.borrow_mut();
        s.sidebar_visible = true;
        s.ensure_pane_controls();
        let pane = s.active_pane_id;
        let cell = s.pane_controls_mut(pane).photo_preview.clone();
        *cell.borrow_mut() = Some(photo_path.clone());
        cell
    };
    let size = window();
    let _ = render_element(&mut root, size, &app);
    assert!(app.wait_for_image_decodes(std::time::Duration::from_secs(10)));
    let commands = render_element(&mut root, size, &app);
    let topbar_height = crate::ui::shell::TOPBAR_HEIGHT;
    // Find a topbar toggle control: clicking it must not toggle the sidebar
    // while the preview owns the window.
    let toggle = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon {
                name,
                origin,
                size,
                ..
            } if origin.y < topbar_height
                && (name.contains("panel-left") || name.contains("left-panel")) =>
            {
                Some(vec2f(origin.x + size * 0.5, origin.y + size * 0.5))
            }
            _ => None,
        })
        .unwrap_or_else(|| vec2f(22.0, topbar_height * 0.5));
    let sidebar_before = state.borrow().sidebar_visible;
    let shortcuts_before = state.borrow().shortcuts_help_open;
    let mut ctx = goble_ui::elements::EventContext::default();
    assert!(
        root.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: toggle,
                button: 0,
            },
            &mut ctx,
            &app,
        ),
        "the modal consumes a topbar press"
    );
    assert!(
        root.dispatch_event(
            &DispatchedEvent::MouseUp {
                position: toggle,
                button: 0,
            },
            &mut ctx,
            &app,
        ),
        "the modal consumes the matching release"
    );
    assert_eq!(
        *preview_cell.borrow(),
        None,
        "a press on the dimmed backdrop closes the preview"
    );
    assert_eq!(
        state.borrow().sidebar_visible,
        sidebar_before,
        "the topbar control behind the preview was not clicked through"
    );

    // Re-open and prove a global shortcut chord is swallowed while modal.
    *preview_cell.borrow_mut() = Some(photo_path.clone());
    let _ = render_element(&mut root, size, &app);
    let cmd_k = DispatchedEvent::KeyDown {
        key: "k".to_string(),
        modifiers: goble_ui::event::ModifiersState {
            command: true,
            ctrl: true,
            ..goble_ui::event::ModifiersState::none()
        },
    };
    assert!(root.dispatch_event(&cmd_k, &mut ctx, &app));
    assert_eq!(
        state.borrow().shortcuts_help_open,
        shortcuts_before,
        "Cmd/Ctrl+K does not open the shortcuts panel behind the preview"
    );
    assert_eq!(*preview_cell.borrow(), Some(photo_path.clone()));

    let escape = DispatchedEvent::KeyDown {
        key: "Escape".to_string(),
        modifiers: goble_ui::event::ModifiersState::none(),
    };
    assert!(root.dispatch_event(&escape, &mut ctx, &app));
    assert_eq!(*preview_cell.borrow(), None, "Escape closes the preview");
    let closed = render_element(&mut root, size, &app);
    assert!(
        !closed.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { color, .. } if *color == scrim_color()
        )),
        "no preview backdrop remains after closing"
    );
}
