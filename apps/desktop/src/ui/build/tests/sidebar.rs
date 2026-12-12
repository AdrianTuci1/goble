use super::helpers::*;
use super::*;

/// 1423: a section card and a sidebar conversation card share one measured
/// geometry: 32 pt high, 3 pt card inset, radius 12, 9/8 inner padding,
/// 14/20 title type and the same Hover/Selected tokens. No bespoke card.
#[test]
fn section_cards_match_the_sidebar_conversation_card_geometry() {
    use goble_ui::elements::conversation_list_item::{
        SIDEBAR_LEADING_SLOT_H, SIDEBAR_PAINT_INSET, SIDEBAR_ROW_HEIGHT, SIDEBAR_ROW_PADDING_END,
        SIDEBAR_ROW_PADDING_START, SIDEBAR_ROW_RADIUS, SIDEBAR_TITLE_SIZE,
    };
    use goble_ui::elements::{Padding, Text};

    let app = AppContext::default();
    let inner = |text: &str| {
        Text::new(text.to_string())
            .with_font_size(SIDEBAR_TITLE_SIZE)
            .with_line_height(20.0 / SIDEBAR_TITLE_SIZE)
            .with_theme_color(ColorToken::Text, &app)
            .finish()
    };
    let card = crate::ui::chrome::overview_card_row(inner("Section row"), false, || {});
    let mut card = Padding::new(card, goble_ui::elements::EdgeInsets::uniform(0.0)).finish();
    let card_commands = render_at(&mut card, &app, window(), vec2f(10.0, 10.0));
    let sidebar_row = goble_ui::elements::conversation_list_item::SidebarSessionRow::new(
        "c1",
        "Conversation row",
        "4min",
    )
    .without_leading_mark()
    .with_hovered(true)
    .finish();
    let mut sidebar_row = sidebar_row;
    let sidebar_commands = render_at(&mut sidebar_row, &app, window(), vec2f(10.0, 10.0));

    let band = |commands: &[RenderCommand]| {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    corner_radius,
                    ..
                } if (*corner_radius - SIDEBAR_ROW_RADIUS).abs() < 0.01 => Some(*rect),
                _ => None,
            })
            .expect("the hovered card paints its rounded band")
    };
    let card_band = band(&card_commands);
    let sidebar_band = band(&sidebar_commands);
    assert!(
        (card_band.height() - SIDEBAR_ROW_HEIGHT).abs() < 0.01
            && (sidebar_band.height() - SIDEBAR_ROW_HEIGHT).abs() < 0.01,
        "both cards are one 32 pt row: {card_band:?} {sidebar_band:?}"
    );
    assert!(
        (card_band.width() - sidebar_band.width()).abs() < 0.01,
        "both cards have the same outer gap: {card_band:?} {sidebar_band:?}"
    );
    assert!(
        (card_band.min_x() - SIDEBAR_PAINT_INSET).abs() < 0.01
            && (sidebar_band.min_x() - SIDEBAR_PAINT_INSET).abs() < 0.01,
        "both cards inset 3 pt from the row box: {card_band:?} {sidebar_band:?}"
    );
    assert!(
        (card_band.height()
            - (SIDEBAR_LEADING_SLOT_H
                + 2.0 * ((SIDEBAR_ROW_HEIGHT - SIDEBAR_LEADING_SLOT_H) / 2.0)))
            .abs()
            < 0.01,
        "the row height is the sidebar's"
    );
    let text_x = |commands: &[RenderCommand], wanted: &str| {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == wanted => Some(origin.x),
                _ => None,
            })
            .expect("the card title")
    };
    let card_title_x = text_x(&card_commands, "Section row");
    let sidebar_title_x = text_x(&sidebar_commands, "Conversation row");
    assert!(
        (card_title_x - sidebar_title_x).abs() < 0.01,
        "both titles share the 9/8 pt card padding: {card_title_x} {sidebar_title_x}"
    );
    assert!(
        (card_title_x - (card_band.min_x() + SIDEBAR_ROW_PADDING_START)).abs() < 0.01,
        "the section title sits on the 9 pt start padding"
    );
    let _ = SIDEBAR_ROW_PADDING_END;
}

/// The sidebar auto-collapses below its responsive breakpoint and the
/// preference restores it when the window grows: with the sidebar gone the
/// panes take the frame from the panel inset.
#[test]
fn the_sidebar_auto_collapses_below_the_breakpoint_and_restores() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let wide = vec2f(1600.0, 900.0);
    let narrow = vec2f(900.0, 900.0);

    let commands = render_element(&mut root, wide, &app);
    assert!(
        sidebar_surface(&commands, &app, wide).is_some(),
        "a wide window shows the sidebar"
    );
    assert!(!state.borrow().responsive.sidebar_collapsed);

    let commands = render_element(&mut root, narrow, &app);
    assert!(
        sidebar_surface(&commands, &app, narrow).is_none(),
        "below the breakpoint the sidebar leaves the view"
    );
    assert!(state.borrow().responsive.sidebar_collapsed);
    let frames = pane_frames(&state);
    assert_eq!(
        frames.len(),
        1,
        "the active pane keeps the frame: {frames:?}"
    );
    assert_eq!(
        frames[0].min_x(),
        first_card_left(),
        "with the sidebar collapsed the panes start at the panel inset: {:?}",
        frames[0]
    );

    // Growing the window restores the sidebar from the preference.
    let commands = render_element(&mut root, wide, &app);
    assert!(
        sidebar_surface(&commands, &app, wide).is_some(),
        "growing back restores the sidebar"
    );
    assert!(!state.borrow().responsive.sidebar_collapsed);
    assert!(
        state.borrow().sidebar_visible,
        "the preference was never rewritten"
    );
}

/// A wide pane tree collapses the sidebar earlier than a single pane: the
/// breakpoint is the measured pane minimum plus the sidebar, not only the
/// DSH constant.
#[test]
fn a_wide_pane_tree_collapses_the_sidebar_earlier_than_the_floor() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    install_two_panes(&state, 0.5);
    let breakpoint = state.borrow().responsive_breakpoint();
    assert!(
        breakpoint > crate::state::SIDEBAR_AUTO_COLLAPSE,
        "two panes need more than the DSH floor: {breakpoint}"
    );

    let kept = render_element(&mut root, vec2f(1100.0, 900.0), &app);
    assert!(
        !state.borrow().responsive.sidebar_collapsed,
        "1100 still fits two panes beside the sidebar"
    );
    assert!(sidebar_surface(&kept, &app, vec2f(1100.0, 900.0)).is_some());

    let collapsed = render_element(&mut root, vec2f(1020.0, 900.0), &app);
    assert!(
        state.borrow().responsive.sidebar_collapsed,
        "1000 is below the measured breakpoint {breakpoint}"
    );
    assert!(sidebar_surface(&collapsed, &app, vec2f(1020.0, 900.0)).is_none());
    assert_eq!(pane_frames(&state).len(), 2, "both panes stay visible");
}

/// 339/343: the Conversations heading only appears when loose rows exist,
/// carries the same "+" box, and its menu is the shared project picker with
/// No Project checked.
#[test]
fn conversations_heading_appears_only_with_rows_and_opens_the_shared_picker() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.conversations.clear();
    }
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if origin.x < crate::ui::SIDEBAR_WIDTH => {
                Some(text.as_str())
            }
            _ => None,
        })
        .collect();
    assert!(
        !texts.contains(&"Conversations"),
        "no loose rows means no Conversations heading: {texts:?}"
    );

    state.borrow_mut().conversations = vec![goble_ui::elements::ConversationEntry::new(
        "loose-1",
        "Loose note",
        "Let's ship",
        "10:42",
    )
    .with_folder("Conversations")];
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let heading = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == "Conversations" && origin.x < crate::ui::SIDEBAR_WIDTH =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the loose row brings the Conversations heading back");
    let plus = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon {
                name, origin, size, ..
            } if name == "new-chat"
                && origin.x < crate::ui::SIDEBAR_WIDTH
                && (origin.y - heading.y).abs() < 22.0 =>
            {
                Some(*origin + vec2f(*size / 2.0, *size / 2.0))
            }
            _ => None,
        })
        .expect("the Conversations heading draws its plus");
    click(&mut root, &app, plus);
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    for label in ["Remote", "SSH Host", "New Project", "No Project"] {
        assert!(
            texts.contains(&label),
            "the shared picker lists {label:?}: {texts:?}"
        );
    }
}

/// 528: a persisted sidebar width is restored before the first frame.
#[test]
fn the_sidebar_width_is_persisted_and_restored() {
    let dir = tempfile::tempdir().expect("temp thread-store dir");
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory().expect("in-memory store"),
        ThreadStore::new(dir.path()).expect("thread store"),
    ));
    desktop.set_ui_sidebar_width(420.0).expect("persist width");
    let app = AppContext::default();
    let view = RootView::new(&app, &desktop, None);
    assert_eq!(view.state_rc().borrow().sidebar_width, 420.0);
}

/// 1455: the rendered sidebar's done dot takes the custom Appearance accent
/// (red and purple), read off the actual rasterized pixels rather than only
/// the command colour. The centre of the 6 pt core must be the custom hex.
#[test]
fn sidebar_done_dot_pixels_take_the_custom_appearance_accent() {
    use goble_ui::elements::{ConversationEntry, ConversationStatus};

    for (name, hex) in [("red", 0xe11d48u32), ("purple", 0x8b5cf6)] {
        let mut app = AppContext::default();
        app.theme.custom_accent = Some(goble_ui::ColorU::hex(hex));
        let (mut root, state, dir) = app_root_for(&app);
        {
            let mut s = state.borrow_mut();
            s.conversations = vec![
                ConversationEntry::new("c1", "Fix checkout totals", "both fixes in", "4min")
                    .with_status(ConversationStatus::Success)
                    .with_folder("Acme Storefront"),
                ConversationEntry::new("c2", "Apple Pay checkout", "tested", "3h")
                    .with_status(ConversationStatus::Success)
                    .with_folder("Acme Storefront"),
            ];
            s.conversations_expanded = true;
        }

        let size = window();
        let commands = render_element(&mut root, size, &app);
        let expected = goble_ui::ColorU::hex(hex);
        let core = goble_ui::elements::conversation_list_item::SIDEBAR_STATUS_DOT * 0.6;
        let dot = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. }
                    if *color == expected
                        && (rect.width() - core).abs() < 0.01
                        && (rect.height() - core).abs() < 0.01
                        && rect.min_x() < crate::ui::SIDEBAR_WIDTH =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .next()
            .unwrap_or_else(|| panic!("the {name} done dot is painted in the sidebar"));

        let assets = raster::PreviewAssets::load(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../crates/goble-ui/assets")
                .canonicalize()
                .expect("the bundled icon and font assets"),
        )
        .expect("the preview assets load");
        let out = dir.path().join(format!("sidebar-accent-{name}.png"));
        raster::render_element_to_png(&assets, &app, &mut root, size.x, size.y, 1.0, None, &out)
            .expect("the sidebar rasterizes");
        let pixels = image::open(&out)
            .expect("the rendered sidebar reads back")
            .to_rgba8();
        let sampled = pixel_at(
            &pixels,
            dot.min_x() + dot.width() / 2.0,
            dot.min_y() + dot.height() / 2.0,
        );
        assert!(
            near_color(sampled, expected),
            "the {name} dot's pixel is {sampled:?}, not the custom accent {expected:?}"
        );
    }
}

/// 1745: a conversation created with "No project" is a loose row under the
/// sidebar's **Conversations** group — flush, with no project/default
/// workspace and no generic "General" section. The grouping is read back from
/// the persisted directory, so it survives a rename, a reply and a refresh,
/// and it moves under the project's group once a project is chosen.
#[test]
fn a_no_project_conversation_stays_under_conversations_until_a_project_is_chosen() {
    use goble_ui::elements::conversation_list_item::SIDEBAR_LEADING_SLOT_W;

    let app = AppContext::default();
    let (mut root, state, dir, desktop) = app_root_with_desktop();
    let home = crate::state::home_workspace_path();
    let project = dir.path().join("Projects").join("acme-storefront");
    std::fs::create_dir_all(&project).expect("project directory");
    let project = project.to_string_lossy().to_string();

    // The real persisted conversation the Conversations "+" starts: no
    // project, so its workspace is the home fallback (1346).
    let loose = desktop
        .create_chat(crate::state::NEW_CONVERSATION_TITLE, None, None)
        .expect("create the no-project conversation");
    desktop
        .set_chat_title(&loose, "Sidebar grouping")
        .expect("give it a subject");
    desktop
        .set_chat_working_dir(&loose, &home)
        .expect("persist the no-project workspace");
    desktop
        .add_chat_message(&loose, "user", "Group this one under Conversations")
        .expect("the user's prompt");
    desktop
        .add_chat_message(&loose, "assistant", "Done.")
        .expect("the agent's reply");

    // A second conversation with a real project gives the sidebar a Projects
    // group to sit above the loose list.
    let project_chat = desktop
        .create_chat("Project conversation", None, None)
        .expect("create the project conversation");
    desktop
        .set_chat_working_dir(&project_chat, &project)
        .expect("persist the project directory");
    desktop
        .add_chat_message(&project_chat, "assistant", "In the project.")
        .expect("the agent's reply");

    {
        let mut s = state.borrow_mut();
        s.conversations_expanded = true;
        s.selected_id = Some(loose.clone());
        s.refresh_conversations(&desktop);
    }

    let origin = |commands: &[RenderCommand], wanted: &str| -> Option<(f32, f32)> {
        commands.iter().find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == wanted && origin.x < crate::ui::SIDEBAR_WIDTH =>
            {
                Some((origin.x, origin.y))
            }
            _ => None,
        })
    };
    let render = |root: &mut Box<dyn Element>| {
        let commands = render_element(root, vec2f(1200.0, 1400.0), &app);
        (drawn_texts(&commands), commands)
    };

    let (texts, commands) = render(&mut root);
    assert!(
        texts.iter().any(|text| text == "Conversations"),
        "the loose row brings the Conversations heading back: {texts:?}"
    );
    assert!(
        !texts.iter().any(|text| text == "General"),
        "no project never becomes a generic General section: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == "acme-storefront"),
        "the real project still draws its own group: {texts:?}"
    );
    let heading = origin(&commands, "Conversations").expect("Conversations heading");
    let loose_at = origin(&commands, "Sidebar grouping").expect("the loose row");
    let project_at = origin(&commands, "Project conversation").expect("the project row");
    assert!(
        loose_at.1 > heading.1,
        "the no-project row is under the Conversations heading: {loose_at:?} vs {heading:?}"
    );
    assert!(
        project_at.1 < loose_at.1,
        "Conversations sits under the Projects groups: {project_at:?} vs {loose_at:?}"
    );
    assert!(
        (loose_at.0 - heading.0).abs() < 0.5,
        "the no-project row is flush with the Conversations heading, not indented: {loose_at:?} vs {heading:?}"
    );
    assert!(
        project_at.0 > loose_at.0 + SIDEBAR_LEADING_SLOT_W,
        "the project row keeps its leading indent: {project_at:?} vs {loose_at:?}"
    );

    // Rename and another reply: the persisted grouping still says no project.
    desktop
        .set_chat_title(&loose, "Renamed loose row")
        .expect("rename the conversation");
    desktop
        .add_chat_message(&loose, "assistant", "Still no project.")
        .expect("a later reply");
    state.borrow_mut().refresh_conversations(&desktop);
    let (texts, commands) = render(&mut root);
    assert!(
        texts.iter().any(|text| text == "Renamed loose row"),
        "the renamed row is still listed: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == "Conversations")
            && !texts.iter().any(|text| text == "General"),
        "rename and reply keep it under Conversations, not General: {texts:?}"
    );
    assert!(
        origin(&commands, "Renamed loose row").is_some_and(|(_, y)| origin(
            &commands,
            "Conversations"
        )
        .is_some_and(|(_, h)| y > h)),
        "the renamed row stays under the Conversations heading"
    );

    // A fresh view reads the same durable row and workspace back (a restart).
    let view = RootView::new(&app, &desktop, None);
    {
        let state = view.state_rc();
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.conversations_expanded = true;
        s.refresh_conversations(&desktop);
    }
    let mut restart: Box<dyn Element> = Box::new(view);
    let (texts, _commands) = render(&mut restart);
    assert!(
        texts.iter().any(|text| text == "Renamed loose row")
            && texts.iter().any(|text| text == "Conversations")
            && !texts.iter().any(|text| text == "General"),
        "the grouping survives a refresh/restart: {texts:?}"
    );

    // Choosing a project writes its directory onto the conversation; the next
    // sidebar refresh moves the row out of Conversations and under the project.
    desktop
        .set_chat_working_dir(&loose, &project)
        .expect("choose the project");
    state.borrow_mut().refresh_conversations(&desktop);
    let (texts, commands) = render(&mut root);
    assert!(
        texts.iter().any(|text| text == "Renamed loose row"),
        "the moved conversation is still listed: {texts:?}"
    );
    assert!(
        !texts.iter().any(|text| text == "Conversations"),
        "the only loose row moved, so its heading disappears: {texts:?}"
    );
    assert!(
        !texts.iter().any(|text| text == "General"),
        "no generic General group appears after the move: {texts:?}"
    );
    let moved_at = origin(&commands, "Renamed loose row").expect("the moved row");
    let project_at = origin(&commands, "Project conversation").expect("the project row");
    assert!(
        (moved_at.0 - project_at.0).abs() < 0.5,
        "the moved row takes the project row's indentation: {moved_at:?} vs {project_at:?}"
    );
}
