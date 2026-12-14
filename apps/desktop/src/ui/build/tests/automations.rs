use super::helpers::*;
use super::*;

/// 347/348/349/350: conversation rows carry no harness mark, and the
/// Automations row's clock opens the real task popover with a switch.
#[test]
fn automations_opens_a_real_task_popover_and_rows_lose_the_harness_mark() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.right_sidebar_open = true;
        s.side_tabs = vec![crate::state::SideTabKind::Terminal];
        s.active_side_tab = 0;
        let pane = s.active_pane_id;
        s.terminal
            .borrow_mut()
            .sessions
            .insert(pane, crate::terminal::TerminalSession::preview_screen("$ "));
        s.crons = vec![crate::ui::CronEntry::new(
            "auto-1",
            "Nightly audit",
            "Every day at 02:00",
            "2h ago",
        )];
    }
    let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if name == "harness-goble"
        )),
        "conversation rows do not lead with a harness mark"
    );
    let automations = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "Automations" => Some(*origin),
            _ => None,
        })
        .expect("the Automations row");
    click(&mut root, &app, automations + vec2f(8.0, 6.0));
    assert!(
        state.borrow().automations_open,
        "the clock shows the full Automations page"
    );
    assert_eq!(
        state.borrow().automations_restore_sidebar,
        Some(true),
        "opening remembers the side-panel state"
    );
    let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    for label in [
        "Automation tasks",
        "Nightly audit",
        "New",
        "New conversation",
    ] {
        assert!(
            texts.contains(&label),
            "the real automation popover lists {label:?}: {texts:?}"
        );
    }
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if name == "clock"
        )),
        "the sidebar Automations row uses the clock icon"
    );
    // Escape closes the page and restores the previous side panel.
    let mut ctx = EventContext;
    let _ = root.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: "Escape".to_string(),
            modifiers: Default::default(),
        },
        &mut ctx,
        &app,
    );
    assert!(!state.borrow().automations_open);
    assert_eq!(
        state.borrow().active_side_tab_kind(),
        crate::state::SideTabKind::Terminal,
        "the previous side panel is restored"
    );
    assert_eq!(
        state.borrow().automations_restore_sidebar,
        None,
        "the saved side-panel state was restored"
    );
}

/// 900/902/904: the event sequence from Automations to every navigation
/// target leaves the page first (restoring the side panel) and lands on the
/// target; no two full surfaces overlap.
#[test]
fn leaving_automations_lands_every_navigation_target() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.right_sidebar_open = true;
        s.side_tabs = vec![crate::state::SideTabKind::Terminal];
        s.active_side_tab = 0;
        s.crons = vec![crate::ui::CronEntry::new(
            "auto-1",
            "Nightly audit",
            "Every day at 02:00",
            "2h ago",
        )];
    }
    let click_left = |root: &mut Box<dyn Element>, label: &str| {
        let commands = render_element(root, vec2f(1200.0, 900.0), &app);
        let origin = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == label && origin.x < 260.0 =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .min_by(|a, b| a.y.total_cmp(&b.y))
            .unwrap_or_else(|| panic!("{label:?} in the sidebar"));
        click(root, &app, origin + vec2f(8.0, 6.0));
    };
    let open_automations = |state: &Rc<RefCell<UiState>>| {
        let mut s = state.borrow_mut();
        s.automations_restore_sidebar = Some(true);
        s.right_sidebar_open = false;
        s.automations_open = true;
    };

    open_automations(&state);
    click_left(&mut root, "New conversation");
    {
        let s = state.borrow();
        assert!(!s.automations_open, "New conversation leaves Automations");
        assert!(
            s.automations_restore_sidebar.is_none(),
            "the saved side-panel state was consumed on navigation"
        );
    }

    open_automations(&state);
    // A topbar tab is navigation too.
    {
        let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
        if let Some(origin) = commands.iter().find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == "New conversation" && origin.x > 260.0 && origin.y < 50.0 =>
            {
                Some(*origin)
            }
            _ => None,
        }) {
            click(&mut root, &app, origin + vec2f(8.0, 6.0));
            assert!(
                !state.borrow().automations_open,
                "a topbar tab leaves Automations"
            );
        }
    }

    open_automations(&state);
    click_left(&mut root, "Settings");
    {
        let s = state.borrow();
        assert!(!s.automations_open, "Settings leaves Automations");
        assert!(s.settings_overlay_open, "Settings is the target surface");
    }
    let mut ctx = EventContext;
    let _ = root.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: "Escape".to_string(),
            modifiers: Default::default(),
        },
        &mut ctx,
        &app,
    );

    open_automations(&state);
    click_left(&mut root, "Customizations");
    {
        let s = state.borrow();
        assert!(!s.automations_open, "Customizations leaves Automations");
        assert!(
            s.customizations_open,
            "Customizations is its own page, not Settings"
        );
        assert!(
            !s.settings_overlay_open,
            "Customizations does not open the Settings overlay"
        );
        assert_eq!(
            s.customizations_restore_sidebar,
            Some(true),
            "opening Customizations remembers the side-panel state"
        );
    }
}

/// The reference's plain empty block: a bold title the size of the page
/// heading over a muted two-line paragraph, left-aligned with the content,
/// with no illustration, no CTA and no search field above it.
#[test]
fn automation_empty_page_is_the_reference_block() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.show_onboarding_tip = false;
        s.automations_open = true;
        s.crons.clear();
    }
    // The first frame settles the snapshot's window size; the second is
    // the steady one the block is measured in.
    let _ = render_element(&mut root, vec2f(1200.0, 900.0), &app);
    let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);

    struct Run {
        origin: Vector2F,
        font_size: f32,
        color: ColorU,
        max_width: f32,
        line_height: f32,
        weight: goble_ui::platform::text_atlas::FontWeight,
        family: goble_ui::theme::FontFamily,
    }
    let run = |label: &str| {
        commands.iter().find_map(|command| match command {
            RenderCommand::DrawText {
                origin,
                text,
                font_size,
                color,
                max_width,
                line_height,
                font_weight,
                font_family,
                ..
            } if text == label => Some(Run {
                origin: *origin,
                font_size: *font_size,
                color: *color,
                max_width: *max_width,
                line_height: *line_height,
                weight: *font_weight,
                family: *font_family,
            }),
            _ => None,
        })
    };

    let heading = run("Automation tasks").expect("the section heading");
    let title = run("No automations yet").expect("the empty title");
    let body_text = "Run a prompt on a schedule, like a morning summary of yesterday's changes. Runs show up here.";
    let body = run(body_text).expect("the empty paragraph");

    assert_eq!(
        title.font_size, heading.font_size,
        "the empty title is the section heading's size"
    );
    assert_eq!(
        title.weight,
        goble_ui::platform::text_atlas::FontWeight::Bold,
        "the empty title is bold"
    );
    assert_eq!(
        title.origin.x, heading.origin.x,
        "the empty block starts on the page content's left edge"
    );
    assert_eq!(body.origin.x, heading.origin.x);
    assert_eq!(
        body.color,
        app.theme.color(ColorToken::Muted),
        "the paragraph is muted"
    );

    let lines = goble_ui::platform::text_atlas::wrapped_lines(
        body_text,
        body.font_size,
        body.line_height,
        body.max_width,
        body.weight,
        body.family,
        false,
    );
    assert_eq!(
        lines.len(),
        2,
        "the paragraph wraps as the reference does: {lines:?}"
    );
    assert_eq!(
        lines[0].text.trim(),
        "Run a prompt on a schedule, like a morning summary of yesterday's"
    );
    assert_eq!(lines[1].text.trim(), "changes. Runs show up here.");

    let texts = drawn_texts(&commands);
    assert!(!texts
        .iter()
        .any(|text| text == "No active automation tasks"));
    assert!(!texts.iter().any(|text| text == "New automation task"));
    assert!(!texts.iter().any(|text| text == "Search automation tasks"));
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, size, .. }
                if (*name == "file" && *size > 30.0)
                    || (*name == "clock" && *size > 20.0)
        )),
        "the empty page carries no illustration"
    );
}

/// The automation tabs still filter the page, and the search field is gone.
#[test]
fn automation_page_filters_still_work_without_the_search_field() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.show_onboarding_tip = false;
        s.automations_open = true;
        s.crons = vec![
            crate::ui::CronEntry::new("a", "Nightly audit", "Every day at 02:00", "2h ago"),
            crate::ui::CronEntry::new("b", "PR digest", "Every Friday at 16:00", "6d ago")
                .with_enabled(false),
        ];
    }
    let render = |root: &mut Box<dyn Element>| {
        let commands = render_element(root, vec2f(1200.0, 900.0), &app);
        let texts = drawn_texts(&commands);
        (commands, texts)
    };
    let (commands, texts) = render(&mut root);
    for label in ["Enabled", "Paused", "Ended", "All"] {
        assert!(texts.iter().any(|text| text == label), "the {label} tab");
    }
    assert!(texts.iter().any(|text| text == "Nightly audit"));
    assert!(!texts.iter().any(|text| text == "PR digest"));
    assert!(
        !texts.iter().any(|text| text == "Search automation tasks"),
        "the search field is gone from the page"
    );

    let paused = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "Paused" => Some(*origin),
            _ => None,
        })
        .expect("the Paused tab");
    click(&mut root, &app, paused + vec2f(6.0, 6.0));
    let (_, texts) = render(&mut root);
    assert!(texts.iter().any(|text| text == "PR digest"));
    assert!(!texts.iter().any(|text| text == "Nightly audit"));

    state.borrow_mut().automations_filter.set(2);
    let (_, texts) = render(&mut root);
    assert!(texts.iter().any(|text| text == "No automations yet"));

    state.borrow_mut().automations_filter.set(3);
    let (_, texts) = render(&mut root);
    assert!(texts.iter().any(|text| text == "Nightly audit"));
    assert!(texts.iter().any(|text| text == "PR digest"));
}

/// The New control is one solid casing split by a 1px rule into two equal
/// halves, each with its own hover, and the chevron opens a real menu
/// anchored under itself whose first row creates a scheduled task.
#[test]
fn automation_new_split_button_hovers_and_opens_its_menu() {
    let app = AppContext::default();
    let theme = app.theme.clone();
    let casing_color = theme.color(ColorToken::Text);
    let ink = theme.color(ColorToken::Bg);
    let hover_color = casing_color.mix(&ink, 0.10);
    let divider_color = casing_color.mix(&ink, 0.18);

    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.show_onboarding_tip = false;
        s.automations_open = true;
        s.crons.clear();
    }
    let size = vec2f(1200.0, 900.0);
    // The first frame settles the snapshot's window size; the second is
    // the steady one the control is measured in.
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let text_origin = |label: &str| {
        commands.iter().find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == label => Some(*origin),
            _ => None,
        })
    };
    let icon = |name: &str| {
        commands.iter().find_map(|command| match command {
            RenderCommand::DrawIcon {
                name: icon_name,
                origin,
                size,
                ..
            } if icon_name == name => Some((*origin, *size)),
            _ => None,
        })
    };

    let new_label = text_origin("New").expect("the New label");
    let (chevron, chevron_size) = icon("chevron-down").expect("the chevron");
    // The shipped control is two 24 pt segments with their own left/right
    // corners, not one 30 pt casing; find each half by what it contains.
    let casings: Vec<RectF> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == casing_color
                && (*corner_radius - crate::ui::split_segment::SPLIT_SEGMENT_RADIUS).abs()
                    < 0.01
                && (rect.height() - crate::ui::split_segment::SPLIT_HEIGHT).abs() < 0.01 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .collect();
    let left_casing = casings
        .iter()
        .copied()
        .find(|rect| contains(*rect, new_label + vec2f(1.0, 1.0)))
        .expect("the New control's left segment casing");
    let right_casing = casings
        .iter()
        .copied()
        .find(|rect| {
            contains(
                *rect,
                chevron + vec2f(chevron_size / 2.0, chevron_size / 2.0),
            )
        })
        .expect("the New control's right segment casing");
    for casing in [left_casing, right_casing] {
        assert!(
            (casing.height() - crate::ui::split_segment::SPLIT_HEIGHT).abs() < 0.01,
            "{casing:?}"
        );
    }

    let divider = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == divider_color
                    && rect.width() <= 1.01
                    && (rect.height() - crate::ui::split_segment::SPLIT_HEIGHT).abs() < 0.01
                    && rect.min_x() > new_label.x
                    && rect.max_x() < chevron.x =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the 1px divider between the two halves");
    assert!(
        (divider.height() - crate::ui::split_segment::SPLIT_HEIGHT).abs() < 0.01,
        "{divider:?}"
    );
    assert!(divider.min_y() >= left_casing.min_y() && divider.max_y() <= left_casing.max_y());

    let left_point = new_label + vec2f(4.0, 8.0);
    let right_point = chevron + vec2f(chevron_size / 2.0, chevron_size / 2.0);
    let band_at = |commands: &[RenderCommand], point: Vector2F| {
        commands.iter().find_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == hover_color && contains(*rect, point) =>
            {
                Some(*rect)
            }
            _ => None,
        })
    };

    let left_hover = render_at(&mut root, &app, size, left_point);
    let left_band = band_at(&left_hover, left_point).expect("the New half hovers");
    assert!(
        band_at(&left_hover, right_point).is_none(),
        "the halves hover independently"
    );

    let right_hover = render_at(&mut root, &app, size, right_point);
    let right_band = band_at(&right_hover, right_point).expect("the chevron half hovers");
    assert!(
        band_at(&right_hover, left_point).is_none(),
        "the halves hover independently"
    );
    assert!((left_band.height() - right_band.height()).abs() < 0.01);
    assert!((left_band.height() - crate::ui::split_segment::SPLIT_HEIGHT).abs() < 0.01);

    // The chevron opens the real menu, 0..6pt under its own bottom edge,
    // and the first row creates a scheduled task.
    let arrow_center = chevron + vec2f(chevron_size / 2.0, chevron_size / 2.0);
    click(&mut root, &app, arrow_center);
    assert!(*state.borrow().automations_new_menu_open.borrow());
    let menu = render_element(&mut root, size, &app);
    let item = menu
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "Blank automation" => {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the opened menu's first row");
    assert!(
        item.y >= chevron.y + chevron_size,
        "the menu is anchored under the arrow: {item:?} below {chevron:?}"
    );
    let before = state.borrow().crons.len();
    click(&mut root, &app, item + vec2f(6.0, 6.0));
    assert!(!*state.borrow().automations_new_menu_open.borrow());
    assert_eq!(
        state.borrow().crons.len(),
        before + 1,
        "the menu's row is real"
    );

    // The create half is its own target: it runs the same action without
    // opening the menu.
    let before = state.borrow().crons.len();
    click(&mut root, &app, new_label + vec2f(4.0, 8.0));
    assert_eq!(
        state.borrow().crons.len(),
        before + 1,
        "the New half creates"
    );
}
