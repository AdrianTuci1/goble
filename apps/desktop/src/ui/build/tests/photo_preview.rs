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

// --- 2540-2542: agent-mentioned photos open in the side panel; only a
// user-attached photo tile opens the full-window overlay. ---

use std::time::Duration;

fn image_rects(commands: &[RenderCommand], source: &str) -> Vec<RectF> {
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawImage {
                rect,
                source: found,
                ..
            } if found == source => Some(*rect),
            _ => None,
        })
        .collect()
}

fn image_center(commands: &[RenderCommand], source: &str) -> Vector2F {
    let rect = image_rects(commands, source)
        .into_iter()
        .next()
        .unwrap_or_else(|| panic!("an image with source {source:?} paints: {commands:?}"));
    vec2f(
        (rect.min_x() + rect.max_x()) * 0.5,
        (rect.min_y() + rect.max_y()) * 0.5,
    )
}

fn paints_lightbox(commands: &[RenderCommand], size: Vector2F) -> bool {
    commands.iter().any(|command| {
        matches!(
            command,
            RenderCommand::FillRect { rect, color, .. }
                if *color == scrim_color() && *rect == rectf(0.0, 0.0, size.x, size.y)
        )
    })
}

fn drawn_texts(commands: &[RenderCommand]) -> Vec<String> {
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn wait_for_preview_image(state: &Rc<RefCell<UiState>>, id: u32) -> bool {
    for _ in 0..300 {
        {
            let mut s = state.borrow_mut();
            s.poll_previews();
            if s.preview_tab(id)
                .is_some_and(|tab| tab.data.borrow().image.is_some())
            {
                return true;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

fn seed_store_chat(
    desktop: &Arc<DesktopState>,
    workspace: &Path,
    title: &str,
    prefix: &str,
    rows: &[(&str, &str, Option<&str>)],
) -> String {
    let chat = desktop.create_chat(title, None, None).expect("create chat");
    desktop
        .set_chat_working_dir(&chat, workspace.to_str().expect("utf-8 workspace"))
        .expect("set working dir");
    let now = chrono::Utc::now().to_rfc3339();
    let store = desktop.store_clone();
    for (index, (role, content, tool_calls)) in rows.iter().enumerate() {
        store
            .insert_chat_message(
                &format!("{prefix}-row-{index}"),
                &chat,
                role,
                content,
                *tool_calls,
                &now,
            )
            .expect("seed chat row");
    }
    chat
}

fn bind_main_chat(
    state: &Rc<RefCell<UiState>>,
    desktop: &Arc<DesktopState>,
    workspace: &Path,
    title: &str,
    rows: &[(&str, &str, Option<&str>)],
) -> String {
    let chat = seed_store_chat(desktop, workspace, title, "main", rows);
    let mut s = state.borrow_mut();
    s.ensure_pane_controls();
    let active = s.active_pane_id;
    s.sidebar_visible = false;
    s.right_sidebar_open = false;
    s.side_panel_anim = None;
    s.side_file_tree_open = false;
    s.side_tabs = vec![SideTabKind::Agent];
    s.active_side_tab = 0;
    s.set_active_pane_path(workspace.to_string_lossy().to_string());
    s.selected_id = Some(chat.clone());
    let session = s.pane_sessions.entry(active).or_default();
    session.conversation_id = chat.clone();
    session.path = workspace.to_string_lossy().to_string();
    s.refresh_messages(desktop);
    chat
}

fn bind_side_chat(
    state: &Rc<RefCell<UiState>>,
    desktop: &Arc<DesktopState>,
    workspace: &Path,
    title: &str,
    rows: &[(&str, &str, Option<&str>)],
) -> String {
    let chat = seed_store_chat(desktop, workspace, title, "side", rows);
    let mut s = state.borrow_mut();
    s.ensure_pane_controls();
    s.set_pane_path(
        crate::state::SIDE_AGENT_PANE_ID,
        workspace.to_string_lossy().to_string(),
    );
    s.pane_sessions
        .entry(crate::state::SIDE_AGENT_PANE_ID)
        .or_default()
        .conversation_id = chat.clone();
    s.right_sidebar_open = true;
    s.side_panel_anim = None;
    s.side_panel_maximized = false;
    s.side_split_ratio = 0.5;
    s.side_tabs = vec![SideTabKind::Agent];
    s.active_side_tab = 0;
    s.side_composer_focused = false;
    s.composer_focused = false;
    s.side_file_tree_open = false;
    s.refresh_messages(desktop);
    chat
}

/// (a) Clicking an agent's inline photo mention opens the side panel's native
/// ImagePreview tab for the resolved path, never the full-window lightbox.
/// A `:line` suffix does not affect the image; the same-path mention reuses
/// its tab. Relative paths resolve against the pane's working directory.
#[test]
fn agent_photo_mention_opens_side_panel_image_preview_not_overlay() {
    let photos = tempfile::tempdir().expect("photo dir");
    let workspace = photos.path().join("workspace");
    std::fs::create_dir_all(workspace.join("assets")).expect("workspace assets");
    let photo = write_photo(&workspace.join("assets"), "preview.png", 320, 180);
    let resolved = photo.to_string_lossy().to_string();
    let app = AppContext::default();
    let (mut root, state, _dir, desktop) = app_root_for_with_desktop(&app);
    let size = window();
    bind_main_chat(
        &state,
        &desktop,
        &workspace,
        "Agent photo mention",
        &[
            ("user", "Show me the photo.", None),
            (
                "assistant",
                "Here is the screenshot: `assets/preview.png:12`.",
                None,
            ),
        ],
    );

    let commands = render_element(&mut root, size, &app);
    let mention = image_center(&commands, "file-type:file");
    click(&mut root, &app, mention);

    let (id, path_after_click) = {
        let s = state.borrow();
        assert!(s.right_sidebar_open, "the side panel opens");
        let id = match s.active_side_tab_kind() {
            SideTabKind::ImagePreview(id) => id,
            other => panic!("expected an active ImagePreview tab, got {other:?}"),
        };
        assert_eq!(s.preview_tabs.len(), 1, "one preview tab opens");
        assert_eq!(s.preview_tabs[0].path, resolved, "the path resolves against the pane cwd and drops :line");
        assert_eq!(
            s.side_tabs
                .iter()
                .filter(|tab| matches!(tab, SideTabKind::ImagePreview(_)))
                .count(),
            1,
            "one ImagePreview chip: {:?}",
            s.side_tabs
        );
        assert!(
            s.pane_controls
                .values()
                .all(|controls| controls.photo_preview.borrow().is_none()),
            "an agent mention never sets PaneControls::photo_preview"
        );
        (id, s.preview_tabs[0].path.clone())
    };
    let commands = render_element(&mut root, size, &app);
    assert!(
        !paints_lightbox(&commands, size),
        "the agent mention paints no full-window backdrop"
    );

    assert!(
        wait_for_preview_image(&state, id),
        "the side-panel ImagePreview decodes the photo"
    );
    let commands = render_element(&mut root, size, &app);
    assert!(
        !image_rects(&commands, &path_after_click).is_empty(),
        "the side panel paints the decoded photo"
    );
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| text.contains("320 × 180")),
        "the side preview shows its image metadata: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == "1:1"),
        "the side preview shows its fit/zoom controls: {texts:?}"
    );
    assert!(
        !paints_lightbox(&commands, size),
        "the decoded side preview still paints no lightbox"
    );

    // A second mention of the same path reactivates the existing tab.
    let mention = image_center(&commands, "file-type:file");
    click(&mut root, &app, mention);
    {
        let s = state.borrow();
        assert_eq!(s.preview_tabs.len(), 1, "the same path reuses its preview tab");
        assert_eq!(s.preview_tabs[0].id, id, "the same preview record");
        assert_eq!(s.preview_tabs[0].path, resolved);
        assert_eq!(
            s.side_tabs
                .iter()
                .filter(|tab| matches!(tab, SideTabKind::ImagePreview(_)))
                .count(),
            1,
            "no duplicate ImagePreview chip: {:?}",
            s.side_tabs
        );
        assert_eq!(s.active_side_tab_kind(), SideTabKind::ImagePreview(id));
        assert!(s.right_sidebar_open);
        assert!(s
            .pane_controls
            .values()
            .all(|controls| controls.photo_preview.borrow().is_none()));
    }
    let commands = render_element(&mut root, size, &app);
    assert!(!paints_lightbox(&commands, size));
}

/// (c) Markdown `![](...)` images in an assistant message, file tool rows and
/// user-admitted non-image file tags all follow the mention rule: they open
/// in the side panel (ImagePreview for photos, FileTab for text), never the
/// full-window photo overlay.
#[test]
fn markdown_image_tool_row_and_file_tag_open_side_panel_not_overlay() {
    let photos = tempfile::tempdir().expect("photo dir");
    let workspace = photos.path().join("workspace");
    std::fs::create_dir_all(workspace.join("assets")).expect("workspace assets");
    let wide = write_photo(&workspace.join("assets"), "wide.png", 240, 120);
    let row_photo = write_photo(&workspace.join("assets"), "row.png", 160, 160);
    let wide_path = wide.to_string_lossy().to_string();
    let row_path = row_photo.to_string_lossy().to_string();
    let note = workspace.join("notes.md");
    std::fs::write(&note, "# Note\n\nA user-admitted non-image file.\n").expect("write note");
    let note_path = note.to_string_lossy().to_string();

    let user_content = format!(
        "Show me the screenshots.\n\nAttached files:\n- {note_path} (text file, 37 B)\n"
    );
    let assistant_content = format!("Here is the shot:\n\n![wide shot]({wide_path})");
    let tool_calls = serde_json::json!([{
        "id": "read-row-photo",
        "name": "read_file",
        "arguments": { "path": row_path },
        "status": "finished",
        "result": "binary image"
    }])
    .to_string();
    let app = AppContext::default();
    let (mut root, state, _dir, desktop) = app_root_for_with_desktop(&app);
    let size = window();
    bind_main_chat(
        &state,
        &desktop,
        &workspace,
        "Markdown image and tool rows",
        &[
            ("user", &user_content, None),
            ("assistant", &assistant_content, Some(&tool_calls)),
        ],
    );

    let _ = render_element(&mut root, size, &app);
    assert!(
        app.wait_for_image_decodes(Duration::from_secs(10)),
        "the markdown image decodes"
    );
    let commands = render_element(&mut root, size, &app);

    // Markdown image click -> side panel ImagePreview, not overlay.
    let markdown_image = image_center(&commands, &wide_path);
    click(&mut root, &app, markdown_image);
    {
        let s = state.borrow();
        assert!(s.right_sidebar_open, "the markdown image opens the side panel");
        let id = match s.active_side_tab_kind() {
            SideTabKind::ImagePreview(id) => id,
            other => panic!("expected an ImagePreview tab, got {other:?}"),
        };
        assert_eq!(s.preview_tab(id).map(|tab| tab.path.as_str()), Some(wide_path.as_str()));
        assert!(s
            .pane_controls
            .values()
            .all(|controls| controls.photo_preview.borrow().is_none()));
    }
    let commands = render_element(&mut root, size, &app);
    assert!(
        !paints_lightbox(&commands, size),
        "a markdown image click paints no lightbox"
    );

    // File tool row click -> side panel ImagePreview for its path. The turn's
    // work run and its file phase start collapsed, so open both levels first
    // exactly as a reader would.
    let work = text_origin(&commands, "Worked for").expect("the turn's work run header");
    click(&mut root, &app, work + vec2f(12.0, 6.0));
    let commands = render_element(&mut root, size, &app);
    let phase = text_origin(&commands, "Explored 1 file").expect("the file phase header");
    click(&mut root, &app, phase + vec2f(12.0, 6.0));
    let commands = render_element(&mut root, size, &app);
    let tool_icon = image_center(&commands, "file-type:file");
    click(&mut root, &app, tool_icon);
    {
        let s = state.borrow();
        assert!(s.right_sidebar_open);
        let id = match s.active_side_tab_kind() {
            SideTabKind::ImagePreview(id) => id,
            other => panic!("expected an ImagePreview tab for the tool row, got {other:?}"),
        };
        assert_eq!(s.preview_tab(id).map(|tab| tab.path.as_str()), Some(row_path.as_str()));
        assert_eq!(s.preview_tabs.len(), 2, "the second photo gets its own tab");
        assert!(s
            .pane_controls
            .values()
            .all(|controls| controls.photo_preview.borrow().is_none()));
    }
    let commands = render_element(&mut root, size, &app);
    assert!(
        !paints_lightbox(&commands, size),
        "a file tool row click paints no lightbox"
    );

    // User-admitted non-image file tag click -> side panel FileTab, no overlay.
    let tag_icon = image_center(&commands, "file-type:file-markdown");
    click(&mut root, &app, tag_icon);
    {
        let s = state.borrow();
        assert!(s.right_sidebar_open);
        assert_eq!(s.active_side_tab_kind(), SideTabKind::FileTab);
        assert_eq!(s.side_file_tab.as_deref(), Some(note_path.as_str()));
        assert_eq!(s.side_file.as_deref(), Some(note_path.as_str()));
        assert_eq!(
            s.preview_tabs.len(),
            2,
            "the photo preview tabs remain untouched"
        );
        assert!(s
            .pane_controls
            .values()
            .all(|controls| controls.photo_preview.borrow().is_none()));
    }
    let commands = render_element(&mut root, size, &app);
    assert!(
        !paints_lightbox(&commands, size),
        "a user file tag click paints no lightbox"
    );
}

/// (b) Clicking a user-attached transcript photo tile opens the full-window
/// overlay and does not touch the side panel. X, Escape and backdrop close it.
/// A mention opened through another route while the overlay is open clears the
/// overlay and opens the side-panel preview instead.
#[test]
fn user_photo_tile_opens_full_window_overlay_and_no_side_panel_tab() {
    let photos = tempfile::tempdir().expect("photo dir");
    let workspace = photos.path().join("workspace");
    std::fs::create_dir_all(workspace.join("assets")).expect("workspace assets");
    let attached = write_photo(&workspace.join("assets"), "attached.png", 320, 180);
    let other = write_photo(&workspace.join("assets"), "other.png", 240, 120);
    let attached_path = attached.to_string_lossy().to_string();
    let other_path = other.to_string_lossy().to_string();
    let user_content = format!(
        "Look at this photo.\n\nAttached files:\n- {attached_path} (binary file, 100 B)\n"
    );
    let app = AppContext::default();
    let (mut root, state, _dir, desktop) = app_root_for_with_desktop(&app);
    let size = window();
    bind_main_chat(
        &state,
        &desktop,
        &workspace,
        "User attached photo",
        &[
            ("user", &user_content, None),
            ("assistant", "That is a nice photo.", None),
        ],
    );
    let initial_side_tabs = state.borrow().side_tabs.clone();
    let initial_active_tab = state.borrow().active_side_tab;

    let _ = render_element(&mut root, size, &app);
    assert!(
        app.wait_for_image_decodes(Duration::from_secs(10)),
        "the transcript photo tile decodes"
    );
    let commands = render_element(&mut root, size, &app);
    let tile = image_center(&commands, &attached_path);
    click(&mut root, &app, tile);

    let preview_cell = {
        let s = state.borrow();
        let active = s.active_pane_id;
        let cell = s
            .pane_controls
            .get(&active)
            .expect("active pane controls")
            .photo_preview
            .clone();
        assert_eq!(
            *cell.borrow(),
            Some(attached_path.clone()),
            "the user photo tile sets PaneControls::photo_preview"
        );
        assert!(
            !s.right_sidebar_open,
            "clicking the user photo tile keeps the side panel closed"
        );
        assert_eq!(
            s.side_tabs, initial_side_tabs,
            "clicking the user photo tile adds no side panel tab"
        );
        assert_eq!(s.active_side_tab, initial_active_tab);
        assert!(s.preview_tabs.is_empty(), "no media preview tab opens");
        cell
    };
    let commands = render_element(&mut root, size, &app);
    assert!(
        paints_lightbox(&commands, size),
        "the user photo tile paints the full-window lightbox"
    );

    // The visible X closes the overlay.
    let close = close_button(&commands, &app);
    click(
        &mut root,
        &app,
        vec2f(
            (close.min_x() + close.max_x()) * 0.5,
            (close.min_y() + close.max_y()) * 0.5,
        ),
    );
    assert_eq!(*preview_cell.borrow(), None, "the overlay X closes it");
    let commands = render_element(&mut root, size, &app);
    assert!(!paints_lightbox(&commands, size), "no lightbox remains after X");

    // Re-open via the photo tile, then close with Escape.
    let tile = image_center(&commands, &attached_path);
    click(&mut root, &app, tile);
    assert_eq!(*preview_cell.borrow(), Some(attached_path.clone()));
    let mut ctx = EventContext::default();
    let escape = DispatchedEvent::KeyDown {
        key: "Escape".to_string(),
        modifiers: goble_ui::event::ModifiersState::none(),
    };
    assert!(root.dispatch_event(&escape, &mut ctx, &app));
    assert_eq!(*preview_cell.borrow(), None, "Escape closes the overlay");

    // Opening a mention through another route while the overlay is open clears
    // the overlay and shows the photo in the side panel instead.
    let commands = render_element(&mut root, size, &app);
    let tile = image_center(&commands, &attached_path);
    click(&mut root, &app, tile);
    assert_eq!(*preview_cell.borrow(), Some(attached_path.clone()));
    state
        .borrow_mut()
        .open_file_from_chat(format!("{other_path}:9"));
    {
        let s = state.borrow();
        assert_eq!(*preview_cell.borrow(), None, "the mention route clears the overlay");
        assert!(s.right_sidebar_open);
        let id = match s.active_side_tab_kind() {
            SideTabKind::ImagePreview(id) => id,
            other => panic!("expected an ImagePreview tab, got {other:?}"),
        };
        assert_eq!(s.preview_tab(id).map(|tab| tab.path.as_str()), Some(other_path.as_str()));
    }
    let commands = render_element(&mut root, size, &app);
    assert!(
        !paints_lightbox(&commands, size),
        "the frame is no longer controlled by the overlay"
    );
}

/// The side panel's own Agent tab shares the mention rule: clicking a photo
/// mention in the side conversation opens/activates an ImagePreview tab in
/// that same side panel rather than the full-window overlay.
#[test]
fn side_panel_agent_tab_photo_mention_opens_side_panel_image_preview() {
    let photos = tempfile::tempdir().expect("photo dir");
    let workspace = photos.path().join("workspace");
    std::fs::create_dir_all(workspace.join("assets")).expect("workspace assets");
    let photo = write_photo(&workspace.join("assets"), "side.png", 180, 240);
    let resolved = photo.to_string_lossy().to_string();
    let attached = write_photo(&workspace.join("assets"), "side-attached.png", 320, 180);
    let attached_path = attached.to_string_lossy().to_string();
    let side_user_content = format!(
        "Which screenshot is this?\n\nAttached files:\n- {attached_path} (binary file, 100 B)\n"
    );
    let app = AppContext::default();
    let (mut root, state, _dir, desktop) = app_root_for_with_desktop(&app);
    let size = vec2f(1280.0, 860.0);
    bind_main_chat(
        &state,
        &desktop,
        &workspace,
        "Main chat beside side agent",
        &[
            ("user", "Main conversation.", None),
            ("assistant", "The side panel has its own transcript.", None),
        ],
    );
    bind_side_chat(
        &state,
        &desktop,
        &workspace,
        "Side agent photo mention",
        &[
            ("user", &side_user_content, None),
            (
                "assistant",
                "It is `assets/side.png:3` in the workspace.",
                None,
            ),
        ],
    );
    let _ = render_element(&mut root, size, &app);
    assert!(
        app.wait_for_image_decodes(Duration::from_secs(10)),
        "the side transcript photo tile decodes"
    );
    let commands = render_element(&mut root, size, &app);
    let side_tabs_before = state.borrow().side_tabs.clone();
    let tile = image_center(&commands, &attached_path);
    click(&mut root, &app, tile);
    let side_preview_cell = {
        let s = state.borrow();
        let cell = s
            .pane_controls
            .get(&crate::state::SIDE_AGENT_PANE_ID)
            .expect("side pane controls")
            .photo_preview
            .clone();
        assert_eq!(
            *cell.borrow(),
            Some(attached_path.clone()),
            "the side Agent tab's user photo tile sets its PaneControls::photo_preview"
        );
        assert_eq!(s.side_tabs, side_tabs_before, "the tile adds no side tab");
        assert!(s.preview_tabs.is_empty(), "the tile opens no media preview tab");
        cell
    };
    let commands = render_element(&mut root, size, &app);
    assert!(
        paints_lightbox(&commands, size),
        "a user-attached side photo tile paints the full-window overlay"
    );
    let mut ctx = EventContext::default();
    assert!(root.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: "Escape".to_string(),
            modifiers: goble_ui::event::ModifiersState::none(),
        },
        &mut ctx,
        &app,
    ));
    assert_eq!(*side_preview_cell.borrow(), None, "Escape closes the side tile overlay");
    let commands = render_element(&mut root, size, &app);
    assert!(!paints_lightbox(&commands, size));

    let mention = image_center(&commands, "file-type:file");
    click(&mut root, &app, mention);

    let id = {
        let s = state.borrow();
        assert!(s.right_sidebar_open, "the side panel stays open");
        assert!(s.side_tabs.contains(&SideTabKind::Agent), "the Agent tab remains");
        let id = match s.active_side_tab_kind() {
            SideTabKind::ImagePreview(id) => id,
            other => panic!("expected an ImagePreview tab, got {other:?}"),
        };
        assert_eq!(s.preview_tabs.len(), 1);
        assert_eq!(s.preview_tabs[0].path, resolved);
        assert!(s
            .pane_controls
            .values()
            .all(|controls| controls.photo_preview.borrow().is_none()));
        id
    };
    let commands = render_element(&mut root, size, &app);
    assert!(!paints_lightbox(&commands, size));
    assert!(wait_for_preview_image(&state, id));
    let commands = render_element(&mut root, size, &app);
    assert!(!image_rects(&commands, &resolved).is_empty());
    assert!(!paints_lightbox(&commands, size));
}
