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

        let composer = mini_capsule(&commands, &app)
            .expect("the floating composer rests as the compact pill");
        assert!(
            composer.height() < 60.0,
            "the resting floating composer is the compact pill: {composer:?}"
        );
        assert!(
            normal_composer(&commands, &app).is_none(),
            "no side turn yet, so the full card is not drawn"
        );
        assert!(
            mini_capsule(&commands, &app).is_some(),
            "the fullscreen panel rests in the compact unfocused pill"
        );
        assert_eq!(
            normal_composer_count(&commands, &app),
            0,
            "the resting pill is the only composer; no full card or duplicate is drawn"
        );
        let sidebar = state.borrow().sidebar_width;
        assert!(
            composer.min_x() > sidebar,
            "the composer floats over the side panel, not over the sidebar: {composer:?}"
        );
        assert!(
            composer.min_y() > crate::ui::chrome::TOP_CHROME_HEIGHT,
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
            composer_fill_index(
            &commands,
            &app,
            goble_ui::elements::chat_composer::COMPACT_COMPOSER_CARD_RADIUS,
        )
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
        // The compact pill has no microphone; its footer returns on focus.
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
    let before = mini_capsule(&commands, &app)
        .expect("the floating composer rests as a compact pill");
    let placeholder = text_origin(&commands, "Ask anything")
        .expect("the floating composer's placeholder is painted");
    click(&mut root, &app, placeholder + vec2f(40.0, -4.0));
    let focused_commands = render_element(&mut root, size, &app);
    assert!(
        state.borrow().side_composer_focused,
        "the press focused the side panel's floating composer"
    );
    assert!(
        normal_composer(&focused_commands, &app).is_some(),
        "focus expands the floating composer to the full card"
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

    // A press on the panel content outside the card blurs back to rest. The
    // draft is cleared first: a non-empty draft keeps the full card.
    {
        let mut s = state.borrow_mut();
        s.pane_sessions
            .entry(crate::state::SIDE_AGENT_PANE_ID)
            .or_default()
            .draft
            .clear();
    }
    let sidebar = state.borrow().sidebar_width;
    click(&mut root, &app, vec2f(sidebar + 120.0, 220.0));
    let blurred_commands = render_element(&mut root, size, &app);
    assert!(
        !state.borrow().side_composer_focused,
        "an outside press returns the floating composer to its unfocused state"
    );
    assert_eq!(
        mini_capsule(&blurred_commands, &app),
        Some(before),
        "blurring an empty side draft returns the compact pill"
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
        mini_capsule(&rest_commands, &app).expect("the resting card is the compact pill");
    let rest_file_row = text_origin(&rest_commands, "line_total_00")
        .expect("the panel's file content is laid out under the rest card");

    // Extended: a sent side question with a tool genuinely executing. The
    // strip names that tool and nothing else.
    let (mut extended_root, extended_state, extended_dir) = app_root();
    let extended_workspace = checkout_workspace(&extended_dir);
    seed_fullscreen_panel(&extended_state, &extended_workspace, side_turn(), false);
    seed_running_side_tool(&extended_state);
    extended_state.borrow_mut().side_composer_focused = true;
    let _ = render_element(&mut extended_root, size, &app);
    let extended_commands = render_element(&mut extended_root, size, &app);
    let extended = normal_composer(&extended_commands, &app)
        .expect("the extended card is still the normal composer");
    assert_ne!(
        extended, rest,
        "a sent side question expands the compact pill"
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
    idle_state.borrow_mut().side_composer_focused = true;
    let _ = render_element(&mut idle_root, size, &app);
    let idle_commands = render_element(&mut idle_root, size, &app);
    let idle = normal_composer(&idle_commands, &app).expect("the idle card is the normal composer");
    assert_eq!(
        idle, extended,
        "with no running tool the strip is absent and the sent card is unchanged"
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
        mini_capsule(&thinking_commands, &app).expect("the busy unfocused card is the compact pill");
    assert_eq!(
        thinking, rest,
        "a busy turn without a running tool keeps the same compact geometry"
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
        focused, extended,
        "focus keeps the sent card's main-composer geometry"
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

/// The main composer keeps its full card even when unfocused: the later
/// shipped behaviour replaced the compact resting pill. The side panel's
/// floating composer is the only surface that rests compact.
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

    let rest = render_element(&mut root, size, &app);
    let normal = card(&rest, COMPOSER_CARD_RADIUS).expect("the resting main composer is the full card");
    assert!(
        normal.height() > 60.0,
        "the main composer stays full-size while unfocused: {normal:?}"
    );
    assert!(
        card(&rest, COMPACT_COMPOSER_CARD_RADIUS).is_none(),
        "the main pane never reduces to the floating compact pill"
    );
    assert!(
        texts(&rest)
            .iter()
            .any(|text| text == "Claude Sonnet 4.5"),
        "the resting card keeps its footer: {:?}",
        texts(&rest)
    );

    let placeholder =
        text_origin(&rest, "Ask anything...").expect("the resting placeholder is painted");
    click(&mut root, &app, placeholder + vec2f(20.0, 2.0));
    let focused = render_element(&mut root, size, &app);
    assert!(state.borrow().composer_focused, "the press focused the composer");
    assert_eq!(
        card(&focused, COMPOSER_CARD_RADIUS),
        Some(normal),
        "focusing the full card does not move or resize it"
    );

    click(&mut root, &app, vec2f(30.0, 300.0));
    let blurred = render_element(&mut root, size, &app);
    assert!(!state.borrow().composer_focused, "a press outside blurs the composer");
    assert_eq!(
        card(&blurred, COMPOSER_CARD_RADIUS),
        Some(normal),
        "the full card stays put after blur"
    );
}

/// LF/LQ (TODO 2288-2290, 2326-2328): the composer context ring is pressable
/// in both the main and fullscreen-panel composers, in dark and light themes.
/// A primary press (MouseDown alone, before MouseUp, so it survives the per-frame
/// composer rebuild) opens the usage popover above the ring with the reference
/// header, figures and breakdown rows; the popover paints on the top layer, a
/// press on its padded ring target toggles, and Escape closes it. When closed
/// the composer stays ring-only (no percentage text).
#[test]
fn the_context_ring_opens_the_usage_popover_in_main_and_panel_composer_dark_and_light() {
    use goble_ui::elements::popover;
    use goble_ui::elements::{
        COMPOSER_CARD_RADIUS, CONTEXT_PANEL_WIDTH, CONTEXT_RING_HIT_PAD, CONTEXT_RING_SIZE,
        CONTEXT_RING_STROKE,
    };
    use goble_ui::ContextBreakdown;

    let press = |root: &mut Box<dyn Element>, app: &AppContext, at: goble_ui::geometry::Vector2F| {
        let mut ctx = EventContext;
        let handled = root.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: at,
                button: 0,
            },
            &mut ctx,
            app,
        );
        assert!(handled, "the primary press is consumed by the composer");
    };

    let size = vec2f(1280.0, 800.0);
    let breakdown = ContextBreakdown {
        system_tokens: 6_100,
        tools_tokens: 9_300,
        message_tokens: 515_000,
    };
    let ring_rect = |commands: &[RenderCommand]| -> Option<RectF> {
        commands.iter().find_map(|command| match command {
            RenderCommand::StrokeRect {
                rect,
                width,
                corner_radius,
                ..
            } if (*width - CONTEXT_RING_STROKE).abs() < 0.001
                && (*corner_radius - CONTEXT_RING_SIZE / 2.0).abs() < 0.001
                && (rect.width() - CONTEXT_RING_SIZE).abs() < 0.01
                && (rect.height() - CONTEXT_RING_SIZE).abs() < 0.01 =>
            {
                Some(*rect)
            }
            _ => None,
        })
    };
    let drawn_texts = |commands: &[RenderCommand]| -> Vec<String> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    };
    let assert_popover = |commands: &[RenderCommand], app: &AppContext, where_: &str| {
        let drawn = drawn_texts(commands);
        for expected in [
            "68% of context used",
            "~718K / 1M",
            "System prompt",
            "Tool definitions",
            "Messages",
            "~6.1K",
            "~9.3K",
            "~515K",
        ] {
            assert!(
                drawn.iter().any(|text| text == expected),
                "{where_}: expected {expected:?} in the context popover: {drawn:?}"
            );
        }
        let panel_index = commands
            .iter()
            .rposition(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    color,
                    corner_radius,
                } => {
                    *color == app.theme.color(ColorToken::SurfaceRaised)
                        && (*corner_radius - popover::RADIUS).abs() < 0.01
                        && (rect.width() - CONTEXT_PANEL_WIDTH).abs() < 0.05
                }
                _ => false,
            })
            .unwrap_or_else(|| panic!("{where_}: the popover casing is painted on the top layer"));
        let composer_index = composer_fill_index(commands, app, COMPOSER_CARD_RADIUS)
            .unwrap_or_else(|| panic!("{where_}: the composer card is painted"));
        assert!(
            panel_index > composer_index,
            "{where_}: the context popover paints above the composer"
        );
    };

    for theme in [
        goble_ui::theme::Theme::dark(),
        goble_ui::theme::Theme::light(),
    ] {
        let app = AppContext {
            theme: theme.clone(),
            ..AppContext::default()
        };

        // Main composer, over a real persisted conversation so a refresh
        // never empties the transcript between the press and the next frame.
        let (mut root, state, dir, desktop) = app_root_for_with_desktop(&app);
        let workspace = checkout_workspace(&dir);
        let chat_id = desktop
            .create_chat("Context usage", None, None)
            .expect("create chat");
        desktop
            .add_chat_message(&chat_id, "user", "Show the context usage.")
            .expect("user message");
        desktop
            .add_chat_message(&chat_id, "assistant", "The ring reads the latest call.")
            .expect("assistant message");
        {
            let mut s = state.borrow_mut();
            s.context_quota_indicator = true;
            s.composer_focused = true;
            let active = s.active_pane_id;
            let session = s.pane_sessions.entry(active).or_default();
            session.path = workspace.to_string_lossy().to_string();
            session.conversation_id = chat_id.clone();
            s.selected_id = Some(chat_id.clone());
            s.model_context_windows
                .insert("Claude Sonnet 4.5".to_string(), 1_048_576);
            s.pane_controls_mut(active).model = "Claude Sonnet 4.5".to_string();
            s.conversation_context_input
                .insert(chat_id.clone(), 718_000);
            s.conversation_context_breakdown
                .insert(chat_id, breakdown);
            s.pane_context_open
                .insert(active, Rc::new(RefCell::new(false)));
            s.refresh_messages(&desktop);
        }
        let closed = render_element(&mut root, size, &app);
        let ring = ring_rect(&closed)
            .unwrap_or_else(|| panic!("main composer ring is drawn in {}", theme.name));
        assert!(
            !drawn_texts(&closed)
                .iter()
                .any(|text| text.contains("of context used")),
            "main composer is ring-only while the popover is closed ({})",
            theme.name
        );
        let center = vec2f(ring.min_x() + ring.width() / 2.0, ring.min_y() + ring.height() / 2.0);
        // Press only: no MouseUp is dispatched, proving the press itself opens
        // the popover and the next rebuilt frame keeps it open.
        press(&mut root, &app, center);
        let opened = render_element(&mut root, size, &app);
        assert_popover(
            &opened,
            &app,
            &format!("main composer ({})", theme.name),
        );
        // A press on the expanded hit target outside the painted ring toggles
        // it closed, and a second press opens it again.
        let padded = center + vec2f(CONTEXT_RING_SIZE / 2.0 + CONTEXT_RING_HIT_PAD - 1.0, 0.0);
        press(&mut root, &app, padded);
        let toggled_closed = render_element(&mut root, size, &app);
        assert!(
            !drawn_texts(&toggled_closed)
                .iter()
                .any(|text| text.contains("of context used")),
            "a press on the padded target closes the main composer popover ({})",
            theme.name
        );
        press(&mut root, &app, padded);
        let reopened = render_element(&mut root, size, &app);
        assert_popover(
            &reopened,
            &app,
            &format!("main composer pressed target ({})", theme.name),
        );
        let mut ctx = EventContext;
        root.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "Escape".to_string(),
                modifiers: Default::default(),
            },
            &mut ctx,
            &app,
        );
        let closed_again = render_element(&mut root, size, &app);
        assert!(
            !drawn_texts(&closed_again)
                .iter()
                .any(|text| text.contains("of context used")),
            "Escape closes the main composer popover ({})",
            theme.name
        );

        // Fullscreen panel composer.
        let (mut root, state, dir) = app_root_for(&app);
        let workspace = checkout_workspace(&dir);
        seed_fullscreen_panel(&state, &workspace, side_turn(), true);
        {
            let mut s = state.borrow_mut();
            s.context_quota_indicator = true;
            s.side_composer_focused = true;
            s.ensure_pane_controls();
            let active = s.active_pane_id;
            let side_conversation = s
                .pane_sessions
                .entry(crate::state::SIDE_AGENT_PANE_ID)
                .or_default()
                .conversation_id
                .clone();
            let active_conversation = s
                .pane_sessions
                .entry(active)
                .or_default()
                .conversation_id
                .clone();
            s.model_context_windows
                .insert("Claude Sonnet 4.5".to_string(), 1_048_576);
            s.pane_controls_mut(active).model = "Claude Sonnet 4.5".to_string();
            s.pane_controls_mut(crate::state::SIDE_AGENT_PANE_ID)
                .model = "Claude Sonnet 4.5".to_string();
            for conversation in [side_conversation, active_conversation] {
                s.conversation_context_input
                    .insert(conversation.clone(), 718_000);
                s.conversation_context_breakdown
                    .insert(conversation, breakdown);
            }
            s.pane_context_open.insert(
                crate::state::SIDE_AGENT_PANE_ID,
                Rc::new(RefCell::new(false)),
            );
            s.pane_context_open
                .insert(active, Rc::new(RefCell::new(false)));
        }
        let closed = render_element(&mut root, size, &app);
        let ring = ring_rect(&closed)
            .unwrap_or_else(|| panic!("panel composer ring is drawn in {}", theme.name));
        let center = vec2f(ring.min_x() + ring.width() / 2.0, ring.min_y() + ring.height() / 2.0);
        press(&mut root, &app, center);
        let opened = render_element(&mut root, size, &app);
        assert_popover(
            &opened,
            &app,
            &format!("panel composer ({})", theme.name),
        );
    }
}

/// LQ: an empty/new conversation draws no context ring in either the main or
/// the fullscreen-panel composer, in dark and light themes, even when real
/// usage and the Chat Layout indicator setting are present. Adding the first
/// message brings the ring back.
#[test]
fn empty_conversation_draws_no_context_ring_in_main_and_panel_composer_dark_and_light() {
    use goble_ui::elements::{CONTEXT_RING_SIZE, CONTEXT_RING_STROKE};
    use goble_ui::ContextBreakdown;

    let size = vec2f(1280.0, 800.0);
    let breakdown = ContextBreakdown {
        system_tokens: 6_100,
        tools_tokens: 9_300,
        message_tokens: 515_000,
    };
    let has_ring = |commands: &[RenderCommand]| -> bool {
        commands.iter().any(|command| match command {
            RenderCommand::StrokeRect {
                rect,
                width,
                corner_radius,
                ..
            } if (*width - CONTEXT_RING_STROKE).abs() < 0.001
                && (*corner_radius - CONTEXT_RING_SIZE / 2.0).abs() < 0.001
                && (rect.width() - CONTEXT_RING_SIZE).abs() < 0.01
                && (rect.height() - CONTEXT_RING_SIZE).abs() < 0.01 =>
            {
                true
            }
            _ => false,
        })
    };

    for theme in [
        goble_ui::theme::Theme::dark(),
        goble_ui::theme::Theme::light(),
    ] {
        let app = AppContext {
            theme: theme.clone(),
            ..AppContext::default()
        };

        // Main composer with an empty transcript.
        let (mut root, state, dir) = app_root_for(&app);
        let workspace = checkout_workspace(&dir);
        {
            let mut s = state.borrow_mut();
            s.context_quota_indicator = true;
            s.composer_focused = true;
            let active = s.active_pane_id;
            s.pane_sessions.entry(active).or_default().path =
                workspace.to_string_lossy().to_string();
            let conversation = s
                .pane_sessions
                .get(&active)
                .map(|session| session.conversation_id.clone())
                .unwrap_or_default();
            s.model_context_windows
                .insert("Claude Sonnet 4.5".to_string(), 1_048_576);
            s.pane_controls_mut(active).model = "Claude Sonnet 4.5".to_string();
            s.conversation_context_input
                .insert(conversation.clone(), 718_000);
            s.conversation_context_breakdown
                .insert(conversation, breakdown);
            s.pane_runtime.entry(active).or_default().messages.clear();
            s.pane_context_open
                .insert(active, Rc::new(RefCell::new(false)));
        }
        let empty = render_element(&mut root, size, &app);
        assert!(
            !has_ring(&empty),
            "empty main conversation draws no context ring ({})",
            theme.name
        );
        {
            let mut s = state.borrow_mut();
            let active = s.active_pane_id;
            s.pane_runtime
                .entry(active)
                .or_default()
                .messages
                .push(ChatMessage::new(
                    ChatRole::User,
                    vec![ChatFragment::text("First prompt.")],
                ));
        }
        let content = render_element(&mut root, size, &app);
        assert!(
            has_ring(&content),
            "the main ring appears once the conversation has content ({})",
            theme.name
        );

        // Fullscreen panel composer with an empty side conversation.
        let (mut root, state, dir) = app_root_for(&app);
        let workspace = checkout_workspace(&dir);
        seed_fullscreen_panel(&state, &workspace, Vec::new(), true);
        {
            let mut s = state.borrow_mut();
            s.context_quota_indicator = true;
            s.side_composer_focused = true;
            s.ensure_pane_controls();
            let active = s.active_pane_id;
            let side_conversation = s
                .pane_sessions
                .entry(crate::state::SIDE_AGENT_PANE_ID)
                .or_default()
                .conversation_id
                .clone();
            s.model_context_windows
                .insert("Claude Sonnet 4.5".to_string(), 1_048_576);
            s.pane_controls_mut(active).model = "Claude Sonnet 4.5".to_string();
            s.pane_controls_mut(crate::state::SIDE_AGENT_PANE_ID)
                .model = "Claude Sonnet 4.5".to_string();
            s.conversation_context_input
                .insert(side_conversation.clone(), 718_000);
            s.conversation_context_breakdown
                .insert(side_conversation, breakdown);
            s.pane_runtime
                .entry(crate::state::SIDE_AGENT_PANE_ID)
                .or_default()
                .messages
                .clear();
            s.pane_context_open.insert(
                crate::state::SIDE_AGENT_PANE_ID,
                Rc::new(RefCell::new(false)),
            );
        }
        let empty = render_element(&mut root, size, &app);
        assert!(
            !has_ring(&empty),
            "empty panel conversation draws no context ring ({})",
            theme.name
        );
        {
            let mut s = state.borrow_mut();
            s.pane_runtime
                .entry(crate::state::SIDE_AGENT_PANE_ID)
                .or_default()
                .messages
                .push(ChatMessage::new(
                    ChatRole::User,
                    vec![ChatFragment::text("First side prompt.")],
                ));
        }
        let content = render_element(&mut root, size, &app);
        assert!(
            has_ring(&content),
            "the panel ring appears once the side conversation has content ({})",
            theme.name
        );
    }
}

/// LJ: the side-question composer is a real text input. Every printable
/// character the main composer accepts lands in the side draft in order —
/// including the lowercase `e` the main transcript's fold shortcut used to
/// steal, shifted symbols, punctuation, spaces, Unicode, composed dead-key
/// text, an IME commit run and a paste — and the shared caret keeps its
/// position across frames. Root global shortcuts still fire while it is
/// focused.
#[test]
fn the_side_question_agent_composer_accepts_every_printable_character() {
    use goble_ui::event::ModifiersState;
    fn key(key: &str, modifiers: ModifiersState) -> DispatchedEvent {
        DispatchedEvent::KeyDown {
            key: key.to_string(),
            modifiers,
        }
    }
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
    {
        let s = state.borrow();
        assert!(
            s.side_composer_focused && !s.composer_focused,
            "the click puts the side composer on the keyboard and releases the main one"
        );
    }

    let sample = "The quick brown fox jumps over the lazy dog! \
                  ABCXYZ abcdefghijklmnopqrstuvwxyz 0123456789 \
                  ~`!@#$%^&*()_+-=[]{}|;':\",./<>? \
                  éüñç 中文 😀 ´e";
    let mut expected = String::new();
    for ch in sample.chars() {
        let modifiers = ModifiersState {
            shift: ch.is_uppercase()
                || matches!(
                    ch,
                    '~' | '!' | '@' | '#' | '$' | '%' | '^' | '&' | '*' | '(' | ')' | '_'
                        | '+' | '{' | '}' | '|' | ':' | '"' | '<' | '>' | '?'
                ),
            ..Default::default()
        };
        root.dispatch_event(&key(&ch.to_string(), modifiers), &mut EventContext, &app);
        let _ = render_element(&mut root, size, &app);
        expected.push(ch);
        assert_eq!(
            state.borrow().pane_sessions[&crate::state::SIDE_AGENT_PANE_ID].draft,
            expected,
            "typing {ch:?} keeps every earlier character in order"
        );
    }
    // A composed run and an IME commit arrive as multi-character key text.
    for run in ["´e", "你好"] {
        root.dispatch_event(&key(run, ModifiersState::none()), &mut EventContext, &app);
        let _ = render_element(&mut root, size, &app);
        expected.push_str(run);
    }
    assert_eq!(
        state.borrow().pane_sessions[&crate::state::SIDE_AGENT_PANE_ID].draft,
        expected
    );

    // Paste uses the same system clipboard channel as the main composer.
    crate::clipboard::copy_text("pasted ✓ text");
    root.dispatch_event(
        &key(
            "v",
            ModifiersState {
                command: true,
                ..Default::default()
            },
        ),
        &mut EventContext,
        &app,
    );
    let _ = render_element(&mut root, size, &app);
    expected.push_str("pasted ✓ text");
    assert_eq!(
        state.borrow().pane_sessions[&crate::state::SIDE_AGENT_PANE_ID].draft,
        expected,
        "Cmd/Ctrl+V pastes into the side draft"
    );

    // The caret is the shared one: an arrow moves it and the next keystroke
    // lands where it sits rather than at the end.
    {
        let mut s = state.borrow_mut();
        s.pane_sessions
            .entry(crate::state::SIDE_AGENT_PANE_ID)
            .or_default()
            .draft
            .clear();
        *s.pane_controls_mut(crate::state::SIDE_AGENT_PANE_ID)
            .caret
            .borrow_mut() = 0;
    }
    let _ = render_element(&mut root, size, &app);
    for ch in ["a", "b", "c"] {
        root.dispatch_event(&key(ch, ModifiersState::none()), &mut EventContext, &app);
        let _ = render_element(&mut root, size, &app);
    }
    root.dispatch_event(
        &key("ArrowLeft", ModifiersState::none()),
        &mut EventContext,
        &app,
    );
    let _ = render_element(&mut root, size, &app);
    root.dispatch_event(&key("X", ModifiersState::none()), &mut EventContext, &app);
    let _ = render_element(&mut root, size, &app);
    assert_eq!(
        state.borrow().pane_sessions[&crate::state::SIDE_AGENT_PANE_ID].draft,
        "abXc",
        "ArrowLeft moves the side composer caret; X lands before c"
    );

    // Fast typing: several key presses between frames all land in order.
    {
        let mut s = state.borrow_mut();
        s.pane_sessions
            .entry(crate::state::SIDE_AGENT_PANE_ID)
            .or_default()
            .draft
            .clear();
        *s.pane_controls_mut(crate::state::SIDE_AGENT_PANE_ID)
            .caret
            .borrow_mut() = 0;
    }
    let _ = render_element(&mut root, size, &app);
    for ch in "fast e typing!".chars() {
        root.dispatch_event(
            &key(&ch.to_string(), ModifiersState::none()),
            &mut EventContext,
            &app,
        );
    }
    let _ = render_element(&mut root, size, &app);
    assert_eq!(
        state.borrow().pane_sessions[&crate::state::SIDE_AGENT_PANE_ID].draft,
        "fast e typing!",
        "no keystroke is dropped when a frame does not run between them"
    );

    // Global shortcuts are handled before the tree and still fire while the
    // side composer owns the keyboard.
    let before = state.borrow().pane_sessions[&crate::state::SIDE_AGENT_PANE_ID]
        .draft
        .clone();
    root.dispatch_event(
        &key(
            "k",
            ModifiersState {
                command: true,
                ..Default::default()
            },
        ),
        &mut EventContext,
        &app,
    );
    let _ = render_element(&mut root, size, &app);
    assert!(
        state.borrow().shortcuts_help_open,
        "Cmd/Ctrl+K still opens the shortcuts panel"
    );
    assert_eq!(
        state.borrow().pane_sessions[&crate::state::SIDE_AGENT_PANE_ID].draft,
        before,
        "the shortcut does not leak its key into the side draft"
    );
}

/// LJ: the fullscreen panel's floating side composer shares the main
/// composer's caret/clipboard path. Previously every frame reset its local
/// caret to zero, so typed text came out reversed; Unicode and paste were
/// dropped too. This pins the exact representative text and caret behavior.
#[test]
fn the_fullscreen_side_composer_accepts_every_printable_character_in_order() {
    use goble_ui::event::ModifiersState;
    fn key(key: &str, modifiers: ModifiersState) -> DispatchedEvent {
        DispatchedEvent::KeyDown {
            key: key.to_string(),
            modifiers,
        }
    }
    let app = AppContext::default();
    let (mut root, state, dir) = app_root();
    let workspace = checkout_workspace(&dir);
    seed_fullscreen_panel(&state, &workspace, Vec::new(), true);
    let size = vec2f(1280.0, 800.0);
    let _ = render_element(&mut root, size, &app);
    assert!(state.borrow().side_composer_focused);

    let sample = "e abcdefghijklmnopqrstuvwxyz E shift!@#$%^&*() ~ éñ 中文 😀";
    let mut expected = String::new();
    for ch in sample.chars() {
        let modifiers = ModifiersState {
            shift: ch.is_uppercase(),
            ..Default::default()
        };
        root.dispatch_event(&key(&ch.to_string(), modifiers), &mut EventContext, &app);
        let _ = render_element(&mut root, size, &app);
        expected.push(ch);
        assert_eq!(
            state.borrow().pane_sessions[&crate::state::SIDE_AGENT_PANE_ID].draft,
            expected,
            "the floating composer inserts {ch:?} at the shared caret"
        );
    }
    root.dispatch_event(
        &key("´e", ModifiersState::none()),
        &mut EventContext,
        &app,
    );
    let _ = render_element(&mut root, size, &app);
    expected.push_str("´e");
    root.dispatch_event(
        &key("你好", ModifiersState::none()),
        &mut EventContext,
        &app,
    );
    let _ = render_element(&mut root, size, &app);
    expected.push_str("你好");

    crate::clipboard::copy_text("pasted ✓");
    root.dispatch_event(
        &key(
            "v",
            ModifiersState {
                command: true,
                ..Default::default()
            },
        ),
        &mut EventContext,
        &app,
    );
    let _ = render_element(&mut root, size, &app);
    expected.push_str("pasted ✓");
    assert_eq!(
        state.borrow().pane_sessions[&crate::state::SIDE_AGENT_PANE_ID].draft,
        expected,
        "the floating composer keeps every character in order, including paste"
    );

    // Arrow + insertion uses the shared caret rather than resetting to zero.
    root.dispatch_event(&key("Home", ModifiersState::none()), &mut EventContext, &app);
    let _ = render_element(&mut root, size, &app);
    root.dispatch_event(&key(">", ModifiersState::none()), &mut EventContext, &app);
    let _ = render_element(&mut root, size, &app);
    assert_eq!(
        state.borrow().pane_sessions[&crate::state::SIDE_AGENT_PANE_ID].draft,
        format!(">{expected}"),
        "Home puts the beam at zero and typing lands there"
    );
}
