use super::helpers::*;
use super::*;

/// HC: the MAIN chat composer is never the mini. Beside a side panel
/// dragged to its widest split, the main pane still draws its normal card;
/// the mini composer is not there at all.
#[test]
fn the_main_composer_stays_normal_beside_a_full_width_side_panel() {
    let app = AppContext::default();
    let (mut root, state, dir) = app_root();
    let workspace = checkout_workspace(&dir);
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_panel_maximized = false;
        s.side_split_ratio = 0.75;
        s.sidebar_visible = true;
        s.composer_focused = true;
        let active = s.active_pane_id;
        s.pane_sessions.entry(active).or_default().path = workspace.to_string_lossy().to_string();
        s.open_file_side(workspace.join("checkout.rs").to_string_lossy().to_string());
        s.side_panel_maximized = false;
    }
    let size = vec2f(1280.0, 800.0);
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);

    let main = pane_frames(&state)[0];
    let normal = normal_composer(&commands, &app)
        .expect("the main composer keeps its normal card beside the wide panel");
    assert!(
        normal.min_x() >= main.min_x() - 0.5
            && normal.max_x() <= main.max_x() + 0.5
            && normal.min_y() >= main.min_y() - 0.5
            && normal.max_y() <= main.max_y() + 0.5,
        "the normal composer is still inside the main pane: {normal:?} vs {main:?}"
    );
    assert!(
        mini_capsule(&commands, &app).is_none(),
        "the main pane is never reduced to the floating mini"
    );
}

/// HC: with the side panel fullscreen and a real file inside, the floating
/// composer is the main composer card (not a pill), sits over the panel
/// content in paint order, stays clear of the sidebar/topbar, and carries
/// the same footer controls (model chip) in both themes.
#[test]
fn the_fullscreen_side_panel_floats_the_normal_composer_over_its_content() {
    for theme in [
        goble_ui::theme::Theme::dark(),
        goble_ui::theme::Theme::light(),
    ] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let (mut root, state, dir) = app_root_for(&app);
        let workspace = checkout_workspace(&dir);
        seed_fullscreen_panel(&state, &workspace, Vec::new(), false);
        let size = vec2f(1280.0, 800.0);
        let _ = render_element(&mut root, size, &app);
        let commands = render_element(&mut root, size, &app);

        let composer = normal_composer(&commands, &app)
            .expect("the floating composer is the normal main-composer card");
        assert!(
            composer.height() > 60.0,
            "the floating input is the full card, not a compact pill: {composer:?}"
        );
        assert!(
            mini_capsule(&commands, &app).is_none(),
            "the fullscreen panel never draws the bespoke mini capsule"
        );
        assert_eq!(
            normal_composer_count(&commands, &app),
            1,
            "the fullscreen panel draws exactly one composer, never a duplicate"
        );
        let sidebar = state.borrow().sidebar_width;
        assert!(
            composer.min_x() > sidebar,
            "the composer floats over the side panel, not over the sidebar: {composer:?}"
        );
        assert!(
            composer.min_y() > crate::ui::chrome::CHROME_HEIGHT,
            "the composer is below the general topbar: {composer:?}"
        );
        assert!(
            composer.max_y() <= size.y - 5.0,
            "the composer is not clipped by the window/sheet edge: {composer:?}"
        );
        // The panel's content topbar (the file path row) is above the card:
        // no overlap with the Files/Review/File topbar.
        let path_row = text_origin(&commands, "checkout.rs")
            .expect("the real file path is in the side panel topbar");
        assert!(
            composer.min_y() > path_row.y + 20.0,
            "the floating composer stays below the side panel's own topbar: {composer:?} vs {path_row:?}"
        );
        // The real file is inside the panel, and the composer paints after
        // it.
        let file_row = text_origin(&commands, "line_total_00")
            .expect("the real file content is inside the fullscreen panel");
        let composer_index =
            composer_fill_index(&commands, &app, goble_ui::elements::COMPOSER_CARD_RADIUS)
                .expect("composer fill painted");
        let file_index = commands
            .iter()
            .position(|command| {
                matches!(
                    command,
                    RenderCommand::DrawText { text, .. } if text.contains("line_total_00")
                )
            })
            .expect("file text painted");
        assert!(
            composer_index > file_index,
            "the composer is above the panel content in paint order: {composer_index} vs {file_index}"
        );
        assert!(
            file_index > 0 && file_row.x > sidebar,
            "the file content fills the fullscreen side panel: {file_row:?}"
        );
        // The footer is the main composer's: the model chip is present in
        // both themes, and there is no microphone.
        assert!(
            text_origin(&commands, "Claude Sonnet 4.5").is_some(),
            "the floating card keeps the main composer's model chip"
        );
        assert!(
            !commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { name, .. } if name == "mic"
            )),
            "the floating card has no microphone"
        );
        // The side question draws no project/branch/directory chips.
        assert!(
            text_origin(&commands, "feature/desktop-redesign").is_none(),
            "the resting card shows no branch context chip"
        );
    }
}

/// HC: the floating composer is a real input, not a paint-only card. A
/// press focuses the editor (with no geometry change), typed keys land in
/// the side conversation's draft, and a press outside puts it back to rest
/// without moving the card.
#[test]
fn the_fullscreen_panel_composer_takes_focus_and_typing() {
    let app = AppContext::default();
    let (mut root, state, dir) = app_root();
    let workspace = checkout_workspace(&dir);
    seed_fullscreen_panel(&state, &workspace, Vec::new(), false);
    let size = vec2f(1280.0, 800.0);
    let commands = render_element(&mut root, size, &app);
    let before = normal_composer(&commands, &app)
        .expect("the floating composer is the normal card before focus");
    let placeholder = text_origin(&commands, "Ask anything")
        .expect("the floating composer's placeholder is painted");
    click(&mut root, &app, placeholder + vec2f(40.0, -4.0));
    let focused_commands = render_element(&mut root, size, &app);
    assert!(
        state.borrow().side_composer_focused,
        "the press focused the side panel's floating composer"
    );
    assert_eq!(
        normal_composer(&focused_commands, &app),
        Some(before),
        "focusing the floating composer does not move or resize the card"
    );
    let mut ctx = EventContext;
    root.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: "a".to_string(),
            modifiers: Default::default(),
        },
        &mut ctx,
        &app,
    );
    assert_eq!(
        state.borrow().pane_sessions[&crate::state::SIDE_AGENT_PANE_ID].draft,
        "a",
        "typing reaches the side conversation, not the main composer"
    );

    // A press on the panel content outside the card blurs back to rest,
    // and the card keeps the same geometry.
    let sidebar = state.borrow().sidebar_width;
    click(&mut root, &app, vec2f(sidebar + 120.0, 220.0));
    let blurred_commands = render_element(&mut root, size, &app);
    assert!(
        !state.borrow().side_composer_focused,
        "an outside press returns the floating composer to its unfocused state"
    );
    assert_eq!(
        normal_composer(&blurred_commands, &app),
        Some(before),
        "blurring the floating composer does not move or resize the card"
    );
}

/// HC: the floating composer is the main card in every state. A running
/// side tool adds exactly one compact strip above it (the executing action
/// only, no project/branch chips); with no tool in flight the strip is
/// absent; focus changes nothing about the card's geometry.
#[test]
fn the_fullscreen_panel_composer_keeps_its_geometry_and_shows_only_the_running_tool() {
    let app = AppContext::default();
    let size = vec2f(1280.0, 800.0);

    // Rest: no side turn yet.
    let (mut rest_root, rest_state, rest_dir) = app_root();
    let rest_workspace = checkout_workspace(&rest_dir);
    seed_fullscreen_panel(&rest_state, &rest_workspace, Vec::new(), false);
    let _ = render_element(&mut rest_root, size, &app);
    let rest_commands = render_element(&mut rest_root, size, &app);
    let rest =
        normal_composer(&rest_commands, &app).expect("the resting card is the normal composer");
    let rest_file_row = text_origin(&rest_commands, "line_total_00")
        .expect("the panel's file content is laid out under the rest card");

    // Extended: a sent side question with a tool genuinely executing. The
    // strip names that tool and nothing else.
    let (mut extended_root, extended_state, extended_dir) = app_root();
    let extended_workspace = checkout_workspace(&extended_dir);
    seed_fullscreen_panel(&extended_state, &extended_workspace, side_turn(), false);
    seed_running_side_tool(&extended_state);
    let _ = render_element(&mut extended_root, size, &app);
    let extended_commands = render_element(&mut extended_root, size, &app);
    let extended = normal_composer(&extended_commands, &app)
        .expect("the extended card is still the normal composer");
    assert_eq!(
        extended, rest,
        "a sent side question keeps the main-composer card geometry"
    );
    assert_eq!(
        text_origin(&extended_commands, "line_total_00"),
        Some(rest_file_row),
        "the live tool strip does not move the side panel content"
    );
    let extended_texts: Vec<&str> = extended_commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        extended_texts
            .iter()
            .any(|text| text.contains("cargo test")),
        "the strip shows the executing tool's action: {extended_texts:?}"
    );
    assert!(
        !extended_texts
            .iter()
            .any(|text| text.contains("feature/desk")),
        "the strip does not show project/branch/environment/directory chips: {extended_texts:?}"
    );
    assert!(
        extended_texts
            .iter()
            .any(|text| text.contains("Claude Sonnet 4.5")),
        "the card keeps the main composer's footer model chip: {extended_texts:?}"
    );
    assert!(
        mini_capsule(&extended_commands, &app).is_none(),
        "the extended state never paints the bespoke mini capsule"
    );

    // Idle: the same sent conversation with no tool in flight. The strip is
    // absent, so the card stays exactly where the rest card is.
    let (mut idle_root, idle_state, idle_dir) = app_root();
    let idle_workspace = checkout_workspace(&idle_dir);
    seed_fullscreen_panel(&idle_state, &idle_workspace, side_turn(), false);
    let _ = render_element(&mut idle_root, size, &app);
    let idle_commands = render_element(&mut idle_root, size, &app);
    let idle = normal_composer(&idle_commands, &app).expect("the idle card is the normal composer");
    assert_eq!(
        idle, rest,
        "with no running tool the strip is absent and the geometry is unchanged"
    );
    assert_eq!(
        text_origin(&idle_commands, "line_total_00"),
        Some(rest_file_row),
        "the empty strip leaves the side panel content where it was"
    );
    assert!(
        !idle_commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. } if text.contains("cargo test")
        )),
        "no running tool leaves the strip empty"
    );

    // A busy turn between tools: nothing is executing, so the strip stays
    // absent even though the turn is live.
    let (mut thinking_root, thinking_state, thinking_dir) = app_root();
    let thinking_workspace = checkout_workspace(&thinking_dir);
    seed_fullscreen_panel(&thinking_state, &thinking_workspace, side_turn(), false);
    {
        let mut s = thinking_state.borrow_mut();
        let runtime = s
            .pane_runtime
            .entry(crate::state::SIDE_AGENT_PANE_ID)
            .or_default();
        runtime.busy = true;
        runtime.turn_started_at =
            Some(std::time::Instant::now() - std::time::Duration::from_secs(2));
    }
    let _ = render_element(&mut thinking_root, size, &app);
    let thinking_commands = render_element(&mut thinking_root, size, &app);
    let thinking =
        normal_composer(&thinking_commands, &app).expect("the busy card is the normal composer");
    assert_eq!(
        thinking, rest,
        "a busy turn without a running tool keeps the same card geometry"
    );
    for absent in ["cargo test", "Waiting for response", "Thinking"] {
        assert!(
            !thinking_commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawText { text, .. } if text.contains(absent)
            )),
            "the strip stays absent with no executing tool (found {absent:?})"
        );
    }
    assert_eq!(
        text_origin(&thinking_commands, "line_total_00"),
        Some(rest_file_row),
        "the absent strip leaves the side panel content where it was"
    );

    // Focused: the same card with the editor holding the keyboard.
    let (mut focused_root, focused_state, focused_dir) = app_root();
    let focused_workspace = checkout_workspace(&focused_dir);
    seed_fullscreen_panel(&focused_state, &focused_workspace, side_turn(), true);
    let _ = render_element(&mut focused_root, size, &app);
    let focused_commands = render_element(&mut focused_root, size, &app);
    let focused =
        normal_composer(&focused_commands, &app).expect("the focused card is the normal composer");
    assert_eq!(
        focused, rest,
        "focus does not change the main-composer geometry"
    );
    assert_eq!(
        text_origin(&focused_commands, "line_total_00"),
        Some(rest_file_row),
        "focusing the composer does not shift the side panel content"
    );
    assert!(
        mini_capsule(&focused_commands, &app).is_none(),
        "the focused card is not the mini capsule"
    );
    assert!(
        focused.min_x() > focused_state.borrow().sidebar_width,
        "the focused card stays over the side panel: {focused:?}"
    );
    assert!(
        !focused_commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if name == "mic"
        )),
        "the floating card has no microphone"
    );
}

/// 302/303/309/310: the chat footer has no shortcut strip, the model is
/// plain text, the text lane is narrower and the left scroll dots exist.
#[test]
fn the_chat_footer_is_plain_and_the_left_scroll_dots_are_drawn() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let commands = render_element(&mut root, vec2f(1600.0, 1000.0), &app);
    let dots = commands
        .iter()
        .filter(|command| {
            matches!(
                command,
                RenderCommand::FillRect { rect, .. }
                    if (rect.width() - 3.0).abs() < 0.01
                        && (rect.height() - 3.0).abs() < 0.01
                        && rect.min_x() < 420.0
            )
        })
        .count();
    assert_eq!(dots, 0, "an empty transcript has no rail markers");
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    for label in ["send", "send to cloud", "tasks"] {
        assert!(
            !texts.contains(&label),
            "the shortcut strip {label:?} is gone: {texts:?}"
        );
    }
    {
        let mut s = state.borrow_mut();
        let active = s.active_pane_id;
        let runtime = s.pane_runtime.entry(active).or_default();
        for index in 0..3 {
            runtime.messages.push(goble_ui::ChatMessage::new(
                goble_ui::ChatRole::User,
                vec![goble_ui::ChatFragment::text(format!("turn {index}"))],
            ));
            runtime.messages.push(goble_ui::ChatMessage::new(
                goble_ui::ChatRole::Assistant,
                vec![goble_ui::ChatFragment::text("reply")],
            ));
        }
        // The transcript view reads the snapshot's conversation mirror, not
        // the pane runtime directly.
        s.chat_messages = runtime.messages.clone();
    }
    let commands = render_element(&mut root, vec2f(1600.0, 1000.0), &app);
    // The owner disabled the left turn-dots rail for now (see the comment on
    // `ScrollDotsRail` in `chat_view/transcript.rs`); the transcript keeps its
    // full width. The old two-dots-plus-long-segment expectation is obsolete,
    // so this test now locks the shipped no-rail state.
    let dots = commands
        .iter()
        .filter(|command| {
            matches!(
                command,
                RenderCommand::FillRect { rect, .. }
                    if (rect.width() - 3.0).abs() < 0.01
                        && (rect.height() - 3.0).abs() < 0.01
                        && rect.min_x() < 420.0
            )
        })
        .count();
    assert_eq!(dots, 0, "the shipped transcript draws no rail markers");
    let long_segment = commands.iter().any(|command| {
        matches!(
            command,
            RenderCommand::FillRect { rect, .. }
                if (rect.width() - 3.0).abs() < 0.01
                    && rect.height() >= 12.0
                    && rect.min_x() < 420.0
        )
    });
    assert!(
        !long_segment,
        "the shipped transcript has no latest-turns rail segment"
    );
    // The composer card is still full-width while the transcript lane is
    // not: the first transcript words start well inside the pane.
    let first_text = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { origin, .. }
                if origin.y > 200.0 && origin.y < 600.0 && origin.x > 200.0 =>
            {
                Some(origin.x)
            }
            _ => None,
        })
        .fold(f32::INFINITY, f32::min);
    assert!(
        first_text > 250.0,
        "the narrowed transcript lane keeps a side margin, got {first_text}"
    );
}

/// 279: the Side Question composer takes a real click, focus and a typed
/// character on the reserved side pane.
#[test]
fn the_side_question_composer_takes_focus_and_typing() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.crons_open = false;
        s.side_tabs = vec![crate::state::SideTabKind::Agent];
        s.active_side_tab = 0;
    }
    let size = vec2f(1600.0, 1000.0);
    let commands = render_element(&mut root, size, &app);
    let placeholder = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == "Ask anything..." && origin.x > size.x * 0.55 =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the Side Question composer placeholder");
    click(&mut root, &app, placeholder + vec2f(40.0, -4.0));
    let _ = render_element(&mut root, size, &app);
    let mut ctx = EventContext;
    root.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: "a".to_string(),
            modifiers: Default::default(),
        },
        &mut ctx,
        &app,
    );
    assert_eq!(
        state.borrow().pane_sessions[&crate::state::SIDE_AGENT_PANE_ID].draft,
        "a",
        "typing reaches the side composer's draft"
    );
}

/// 711/712: the side composer and the main composer end on the same
/// bottom edge, and the side one keeps the same lane gutter relative to
/// its panel. The main composer uses the view's tighter bottom gutter, so
/// both cards sit five points lower than the shared card's old 12 pt inset.
#[test]
fn the_side_and_main_composers_share_a_baseline() {
    let app = AppContext::default();
    let (mut root, state, _dir, desktop) = app_root_with_desktop();
    seed_side_question(
        &state,
        &desktop,
        &[("user", "What changed?"), ("assistant", "The diff panel.")],
    );
    // Both inputs rest compact until focused now; pin the normal cards here
    // because this test compares the two FULL composer cards' baselines.
    {
        let mut s = state.borrow_mut();
        s.composer_focused = true;
        s.side_composer_focused = true;
    }
    let size = vec2f(1200.0, 1400.0);
    let commands = render_element(&mut root, size, &app);
    let cards: Vec<RectF> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == app.theme.color(ColorToken::Surface)
                && (*corner_radius - goble_ui::elements::COMPOSER_CARD_RADIUS).abs() < 0.01 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .collect();
    assert_eq!(cards.len(), 2, "one composer card per panel: {cards:?}");
    let main = cards
        .iter()
        .min_by(|a, b| a.min_x().total_cmp(&b.min_x()))
        .expect("the main composer card");
    let side = cards
        .iter()
        .max_by(|a, b| a.min_x().total_cmp(&b.min_x()))
        .expect("the side composer card");
    assert!(
        (main.max_y() - side.max_y()).abs() < 0.5,
        "the two composers share the bottom edge: main {:?}, side {:?}",
        main,
        side
    );
    // The shipped split side panel hosts the compact quick-ask card; the main
    // panel's focused composer keeps its full context row. They share the
    // bottom edge and the lane gutter, not a pixel height.
    assert!(
        side.height() < main.height(),
        "the side quick-ask stays compact: main {:?}, side {:?}",
        main,
        side
    );
    let main_gutter = main.min_x() - crate::ui::SIDEBAR_WIDTH;
    let content_width = size.x - crate::ui::SIDEBAR_WIDTH;
    let sheet_width = content_width - shell::WORKSPACE_MARGIN;
    let side_width =
        sheet_width * resolved_side_split_ratio(state.borrow().side_split_ratio, sheet_width);
    let side_left = crate::ui::SIDEBAR_WIDTH + sheet_width - side_width;
    let side_gutter = side.min_x() - side_left;
    assert!(
        (main_gutter - side_gutter).abs() < 0.5,
        "the same lane gutter from each panel: main {main_gutter}, side {side_gutter}"
    );
}

/// 1593: the MAIN chat input is a true not-focused state. Unfocused and empty
/// it is a compact pill with just the placeholder (no footer, model, send or
/// context controls); pressing it expands the normal card, and blurring an
/// empty draft returns the pill. This is separate from the side panel's
/// floating mini composer.
#[test]
fn the_main_chat_composer_rests_compact_until_it_is_focused() {
    use goble_ui::elements::chat_composer::{COMPACT_COMPOSER_CARD_RADIUS, COMPOSER_CARD_RADIUS};

    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let size = vec2f(1200.0, 900.0);
    {
        let mut s = state.borrow_mut();
        s.composer_focused = false;
        let active = s.active_pane_id;
        s.pane_sessions.entry(active).or_default().draft = String::new();
        s.pane_controls_mut(active).model = "Claude Sonnet 4.5".to_string();
    }

    let card = |commands: &[RenderCommand], radius: f32| {
        commands.iter().find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == app.theme.color(ColorToken::Surface)
                && (*corner_radius - radius).abs() < 0.01 =>
            {
                Some(*rect)
            }
            _ => None,
        })
    };
    let texts = |commands: &[RenderCommand]| -> Vec<String> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    };

    // Rest: one compact pill, only the placeholder, no footer/context copy.
    let rest = render_element(&mut root, size, &app);
    let pill = card(&rest, COMPACT_COMPOSER_CARD_RADIUS).expect("the compact resting pill");
    assert!(
        pill.height() < 60.0,
        "the resting input is one compact pill: {pill:?}"
    );
    assert!(
        card(&rest, COMPOSER_CARD_RADIUS).is_none(),
        "the resting main input is not the normal card"
    );
    let rest_texts = texts(&rest);
    assert!(
        rest_texts.iter().any(|text| text == "Ask anything..."),
        "the pill keeps the placeholder: {rest_texts:?}"
    );
    for absent in ["Claude Sonnet 4.5", "This Computer", "feature/desk"] {
        assert!(
            !rest_texts.iter().any(|text| text == absent),
            "the compact pill hides {absent:?}: {rest_texts:?}"
        );
    }

    // Pressing the placeholder focuses the real editor and expands the card.
    let placeholder =
        text_origin(&rest, "Ask anything...").expect("the compact placeholder is painted");
    click(&mut root, &app, placeholder + vec2f(20.0, 2.0));
    let focused = render_element(&mut root, size, &app);
    assert!(
        state.borrow().composer_focused,
        "the press focused the main composer"
    );
    assert!(
        card(&focused, COMPOSER_CARD_RADIUS).is_some(),
        "focus expands the normal composer card"
    );
    assert!(
        card(&focused, COMPACT_COMPOSER_CARD_RADIUS).is_none(),
        "the normal card replaces the pill while focused"
    );
    assert!(
        texts(&focused)
            .iter()
            .any(|text| text == "Claude Sonnet 4.5"),
        "the normal card's footer is back: {:?}",
        texts(&focused)
    );

    // Blurring the empty draft returns the pill.
    click(&mut root, &app, vec2f(30.0, 300.0));
    let blurred = render_element(&mut root, size, &app);
    assert!(
        !state.borrow().composer_focused,
        "a press outside blurs the composer"
    );
    assert!(
        card(&blurred, COMPACT_COMPOSER_CARD_RADIUS).is_some(),
        "an empty blurred draft returns to the compact pill"
    );

    // A non-empty draft keeps the normal card even when it is not focused.
    {
        let mut s = state.borrow_mut();
        let active = s.active_pane_id;
        s.pane_sessions.entry(active).or_default().draft = "half-written".to_string();
        s.composer_focused = false;
    }
    let drafted = render_element(&mut root, size, &app);
    assert!(
        card(&drafted, COMPOSER_CARD_RADIUS).is_some(),
        "a draft keeps the normal card so the text is visible"
    );
}
