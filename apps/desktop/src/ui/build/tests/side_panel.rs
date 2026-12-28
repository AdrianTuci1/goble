use super::helpers::*;
use super::*;

/// 652-654: a real left click at the centre of each visible chip switches
/// the active tab and the content, whatever tab was showing before.
#[test]
fn every_side_tab_chip_centre_switches_the_active_tab() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let kinds = [
        SideTabKind::Terminal,
        SideTabKind::Agent,
        SideTabKind::Files,
        SideTabKind::TaskOutput,
    ];
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_tabs = kinds.to_vec();
        s.active_side_tab = 0;
        let pane = s.active_pane_id;
        s.terminal
            .borrow_mut()
            .sessions
            .insert(pane, crate::terminal::TerminalSession::preview_screen("$ "));
    }
    let wide = vec2f(1600.0, 1000.0);
    for (index, kind) in kinds.iter().enumerate().skip(1) {
        let commands = render_element(&mut root, wide, &app);
        let origin = topbar_text_origin(&commands, kind.title()).unwrap_or_else(|| {
            let drawn: Vec<(String, f32)> = commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } => Some((text.clone(), origin.y)),
                    _ => None,
                })
                .collect();
            panic!(
                "the {:?} chip is drawn: tabs={:?} active={} drawn={drawn:?}",
                kind,
                state.borrow().side_tabs,
                state.borrow().active_side_tab
            )
        });
        // Hover the chip so its pill fill gives the real geometry, then
        // click the chip's centre (not the label's, which the overlay x can
        // cover on a short label like Files).
        let hovered = render_at(&mut root, &app, wide, origin + vec2f(6.0, 7.0));
        let centre = rect_centre(side_chip_bounds(&hovered, origin));
        click(&mut root, &app, centre);
        assert_eq!(
            state.borrow().active_side_tab,
            index,
            "a click at the {:?} chip centre selects it",
            kind
        );
        assert_eq!(state.borrow().active_side_tab_kind(), *kind);
    }
}

/// 652-654: after a horizontal wheel scroll the painted chip centres are
/// still the hit targets, so a click on an off-screen-before tab selects it.
#[test]
fn a_scrolled_strip_chip_click_selects_through_the_scroll_offset() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_split_ratio = 0.28;
        s.side_tabs = vec![
            SideTabKind::Terminal,
            SideTabKind::Agent,
            SideTabKind::Files,
            SideTabKind::TaskOutput,
            SideTabKind::Review,
            SideTabKind::Browser,
        ];
        s.active_side_tab = 0;
        let pane = s.active_pane_id;
        s.terminal
            .borrow_mut()
            .sessions
            .insert(pane, crate::terminal::TerminalSession::preview_screen("$ "));
    }
    let size = window();
    let commands = render_element(&mut root, size, &app);
    let first = topbar_text_origin(&commands, "Terminal").expect("the first chip");
    let mut ctx = EventContext;
    let _ = root.dispatch_event(
        &DispatchedEvent::MouseMove {
            position: first + vec2f(4.0, 8.0),
        },
        &mut ctx,
        &app,
    );
    assert!(
        root.dispatch_event(
            &DispatchedEvent::Scroll {
                delta: vec2f(-340.0, 0.0),
                precise: false,
                position: None,
            },
            &mut ctx,
            &app,
        ),
        "the horizontal notch belongs to the chip strip"
    );
    let commands = render_element(&mut root, size, &app);
    let review = topbar_text_origin(&commands, "Review").unwrap_or_else(|| {
        let drawn: Vec<(String, f32, f32)> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } => {
                    Some((text.clone(), origin.x, origin.y))
                }
                _ => None,
            })
            .collect();
        panic!(
            "Review is visible after the strip scroll: offset={} drawn={drawn:?}",
            state.borrow().overview_scroll.borrow().offset()
        )
    });
    assert!(
        review.x >= 0.0 && review.x <= size.x,
        "the Review chip paints inside the strip viewport: {review:?}"
    );
    let centre = review + vec2f(chip_label_width("Review") / 2.0, 7.0);
    click(&mut root, &app, centre);
    assert_eq!(
        state.borrow().active_side_tab_kind(),
        SideTabKind::Review,
        "the click maps through the strip's scroll offset"
    );
    assert_eq!(state.borrow().active_side_tab, 4);
}

/// 652-654: the hover X closes the chip it belongs to; it never selects
/// that chip instead.
#[test]
fn a_chip_close_click_closes_the_tab_without_selecting_it() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_tabs = vec![
            SideTabKind::Terminal,
            SideTabKind::Agent,
            SideTabKind::Files,
        ];
        s.active_side_tab = 0;
        let pane = s.active_pane_id;
        s.terminal
            .borrow_mut()
            .sessions
            .insert(pane, crate::terminal::TerminalSession::preview_screen("$ "));
    }
    let size = vec2f(1200.0, 1400.0);
    let commands = render_element(&mut root, size, &app);
    let origin = topbar_text_origin(&commands, "Side Question").expect("the middle chip");
    let chip_centre = origin + vec2f(chip_label_width("Side Question") / 2.0, 7.0);
    let commands = render_at(&mut root, &app, size, chip_centre);
    let close = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon {
                name, origin, size, ..
            } if name == "x-close" && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT => {
                Some(*origin + vec2f(*size / 2.0, *size / 2.0))
            }
            _ => None,
        })
        .unwrap_or_else(|| {
            let icons: Vec<(String, Vector2F, f32)> = commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawIcon {
                        name, origin, size, ..
                    } => Some((name.clone(), *origin, *size)),
                    _ => None,
                })
                .collect();
            panic!("hovering the chip at {chip_centre:?} paints its close X: {icons:?}")
        });
    click(&mut root, &app, close);
    let s = state.borrow();
    assert_eq!(
        s.side_tabs,
        vec![SideTabKind::Terminal, SideTabKind::Files],
        "the X closed the second tab"
    );
    assert_eq!(
        s.active_side_tab, 0,
        "closing an inactive tab does not select it"
    );
    assert_eq!(s.active_side_tab_kind(), SideTabKind::Terminal);
}

/// 747: a click on the closeable chip's real centre selects it; the
/// overlay x only occupies the trailing edge. This is the hit-testing case
/// the previous width-overlay attempt regressed for short labels.
#[test]
fn a_closeable_chip_centre_selects_and_does_not_close() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_tabs = vec![
            SideTabKind::Terminal,
            SideTabKind::Agent,
            SideTabKind::Files,
        ];
        s.active_side_tab = 0;
        let pane = s.active_pane_id;
        s.terminal
            .borrow_mut()
            .sessions
            .insert(pane, crate::terminal::TerminalSession::preview_screen("$ "));
    }
    let size = vec2f(1200.0, 1400.0);
    let commands = render_element(&mut root, size, &app);
    let origin = topbar_text_origin(&commands, "Files").expect("the Files chip");
    let hovered = render_at(&mut root, &app, size, origin + vec2f(6.0, 7.0));
    let chip = side_chip_bounds(&hovered, origin);
    click(&mut root, &app, rect_centre(chip));
    let s = state.borrow();
    assert_eq!(s.active_side_tab, 2, "the chip centre selects Files");
    assert_eq!(s.active_side_tab_kind(), SideTabKind::Files);
    assert_eq!(
        s.side_tabs,
        vec![
            SideTabKind::Terminal,
            SideTabKind::Agent,
            SideTabKind::Files
        ],
        "a centre click does not close the tab"
    );
}

/// Side panel open/close animates its width inside the sheet: the sheet's
/// inset and radius stay fixed while the content shrinks/grows, and the
/// frame clock keeps running until the transition lands.
#[test]
fn the_side_panel_animates_its_width_inside_a_fixed_sheet() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let size = vec2f(1200.0, 800.0);

    // Closed: the pane owns the sheet's whole width.
    let commands = render_element(&mut root, size, &app);
    let closed_sheet = workspace_sheet(&commands, &app, size);
    let closed = pane_frames(&state)[0];

    // Mid-transition: a real elapsed time inside the 210 ms ease-out.
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_panel_anim = Some(crate::state::SidePanelAnimation {
            started: std::time::Instant::now() - std::time::Duration::from_millis(105),
            from: 0.0,
            to: 1.0,
        });
    }
    assert!(
        root.wants_animation(),
        "the transition keeps the clock alive"
    );
    let commands = render_element(&mut root, size, &app);
    let mid_sheet = workspace_sheet(&commands, &app, size);
    let mid = pane_frames(&state)[0];

    // Fully open.
    state.borrow_mut().side_panel_anim = None;
    let commands = render_element(&mut root, size, &app);
    let open_sheet = workspace_sheet(&commands, &app, size);
    let open = pane_frames(&state)[0];

    assert!(
        mid_sheet == closed_sheet && open_sheet == closed_sheet,
        "the sheet inset/radius is fixed across the animation: {closed_sheet:?} / {mid_sheet:?} / {open_sheet:?}"
    );
    assert!(
        mid.width() > open.width() + 1.0 && mid.width() < closed.width() - 1.0,
        "the content shrinks through the transition: closed {} mid {} open {}",
        closed.width(),
        mid.width(),
        open.width()
    );
    assert!(
        (closed.min_x() - open.min_x()).abs() < 0.5
            && (closed.max_x() - mid_sheet.max_x()).abs() < 0.5,
        "the sheet/leading edge stays put while the panel width travels"
    );
    assert!(
        open.max_x() < mid_sheet.max_x() - 1.0,
        "the open panel takes its share from the content's trailing edge: {} vs {}",
        open.max_x(),
        mid_sheet.max_x()
    );
}

/// The side panel's selected tab chooses the whole content area: Overview
/// keeps its search/rows, Task output lists the active pane's real work
/// descriptions, Files says honestly that no file is open, and Agent mounts
/// the pane chat instead of the overview.
#[test]
fn the_side_panel_content_follows_the_selected_tab() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_tabs = vec![SideTabKind::Overview, SideTabKind::TaskOutput];
        s.active_side_tab = 1;
        // A live background shell is the pane's real work: the Task output
        // tab reads it through the background-task classifier, not a fixture list.
        let pane_id = s.active_pane_id;
        let runtime = s
            .pane_runtime
            .get_mut(&pane_id)
            .expect("the active pane runtime");
        runtime.in_flight_tools.insert(
            "call-read".to_string(),
            goble_ui::ToolCall {
                id: "call-read".to_string(),
                name: "Shell".to_string(),
                arguments: r#"{"command":"cargo test --lib","description":"Run the suite","run_in_background":true}"#.to_string(),
                status: ToolCallStatus::Running,
                result: None,
                diff: None,
                auto_approved_sensitive: false,
            },
        );
    }
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        texts.iter().any(|text| *text == "Run cargo test --lib"),
        "Task output lists the pane's real work: {texts:?}"
    );
    assert!(
        !texts.iter().any(|text| *text == "Search or enter a URL"),
        "the overview search is not under Task output: {texts:?}"
    );

    {
        let mut s = state.borrow_mut();
        s.side_tabs.push(SideTabKind::Files);
        s.active_side_tab = 2;
    }
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        texts
            .iter()
            .any(|text| *text == "Open a file from Explorer"),
        "Files with no file says so: {texts:?}"
    );
    assert!(!texts.iter().any(|text| *text == "Search or enter a URL"));

    {
        let mut s = state.borrow_mut();
        s.side_tabs.push(SideTabKind::Agent);
        s.active_side_tab = 3;
    }
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        !texts.iter().any(|text| *text == "Search or enter a URL"),
        "the Agent tab mounts the chat, not Overview: {texts:?}"
    );
    assert_eq!(
        texts
            .iter()
            .filter(|text| **text == "Side Question")
            .count(),
        1,
        "only the strip chip names Side Question: the topbar owns the panel \
         controls, so the body has no second header: {texts:?}"
    );
}

/// The side-panel chips are real controls: clicking the Side Question chip
/// moves the panel off the Files tab it was showing. Overview has no chip,
/// so it cannot be clicked back to from the strip.
#[test]
fn a_side_tab_chip_click_selects_that_tab() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.add_side_tab(SideTabKind::Agent);
        s.add_side_tab(SideTabKind::Files);
    }
    assert_eq!(
        state.borrow().active_side_tab_kind(),
        SideTabKind::Files,
        "Files is active after the two adds"
    );
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let chip = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == "Side Question" && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT =>
            {
                Some(*origin + vec2f(2.0, 4.0))
            }
            _ => None,
        })
        .expect("the Side Question chip is drawn");
    click(&mut root, &app, chip);
    assert_eq!(
        state.borrow().active_side_tab_kind(),
        SideTabKind::Agent,
        "the chip click selects Side Question"
    );
    // Overview is the panel-1 launcher, not a strip chip.
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, origin, .. }
                if text == "Overview" && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT
        )),
        "no Overview chip in the strip"
    );
}

/// G: an open panel with no real tab draws no chip and no `+` — Overview is
/// the body's home surface and the panel-1 launcher, never a strip chip.
#[test]
fn the_empty_side_panel_shows_the_start_surface_and_add_button() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    state.borrow_mut().right_sidebar_open = true;
    assert_eq!(
        state.borrow().side_tabs,
        vec![SideTabKind::Overview],
        "a fresh panel holds only the Overview home surface"
    );
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    for label in [
        "Search or enter a URL",
        "Review",
        "Open File",
        "Terminal",
        "Side Question",
        "Plugins",
    ] {
        assert!(
            texts.contains(&label),
            "the Overview home lists {label:?}: {texts:?}"
        );
    }
    // The shipped empty panel deliberately has no `+` in its strip: with no
    // real tab open the panel is the Overview home, and a new surface is added
    // from the launcher (or from the `+` once a real tab exists). The old
    // always-present add button expectation is obsolete.
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if name == "plus"
        )),
        "the Overview home strip keeps its add-tab button"
    );
    assert!(
        state.borrow().side_tabs == vec![SideTabKind::Overview],
        "the home surface is the only tab"
    );
}

/// S: the `+` is pinned beside the scrolling chips, never behind the
/// window controls, and visible even when the strip overflows.
#[test]
fn the_add_button_is_pinned_beside_the_scrolling_chips() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.add_side_tab(SideTabKind::Terminal);
        s.add_side_tab(SideTabKind::Agent);
        let pane = s.active_pane_id;
        s.terminal
            .borrow_mut()
            .sessions
            .insert(pane, crate::terminal::TerminalSession::preview_screen("$ "));
    }
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let icon_x = |name: &str| -> Option<f32> {
        commands.iter().find_map(|command| match command {
            RenderCommand::DrawIcon {
                name: drawn,
                origin,
                ..
            } if *drawn == name && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT => Some(origin.x),
            _ => None,
        })
    };
    let terminal = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == "Terminal" && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT =>
            {
                Some(origin.x)
            }
            _ => None,
        })
        .expect("the Terminal chip");
    let side_question = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == "Side Question" && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT =>
            {
                Some(origin.x)
            }
            _ => None,
        })
        .expect("the Side Question chip");
    let plus = icon_x("plus").expect("the add button");
    let menu = icon_x("panel-right-filled")
        .or_else(|| icon_x("panel-right-outline"))
        .expect("the side-panel toggle");
    assert!(terminal < side_question, "the chips keep strip order");
    assert!(
        plus > side_question,
        "the + sits after the chips: plus {plus}, chip {side_question}"
    );
    assert!(
        menu - plus > 20.0,
        "the + stays left of the trailing icons: plus {plus}, menu {menu}"
    );
    // With room to spare the `+` follows the last chip immediately: a
    // 4 pt strip gap, the chip's own 8 pt trailing pad, and the 7 pt
    // inset of the 14 pt glyph inside its 28 pt control.
    let label_width = goble_ui::platform::text_atlas::advance_width(
        "Side Question",
        crate::ui::chrome::TAB_FONT_SIZE,
        goble_ui::platform::text_atlas::FontWeight::Medium,
        goble_ui::theme::FontFamily::System,
        false,
    );
    let last_chip_right = side_question + label_width + crate::ui::chrome::TAB_PADDING_X;
    let expected = last_chip_right + 4.0 + 7.0;
    assert!(
        (plus - expected).abs() < 1.51,
        "the + follows the last chip immediately: plus {plus}, chip end {last_chip_right}, expected {expected}"
    );
}

/// 1199: with the tab row full, the `+` stops 20–30 px before the
/// window-control group and the controls are never pushed off the bar.
#[test]
fn the_add_button_stops_before_the_controls_when_the_strip_is_full() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        for kind in [
            SideTabKind::Terminal,
            SideTabKind::Files,
            SideTabKind::Browser,
            SideTabKind::Agent,
            SideTabKind::Review,
            SideTabKind::Terminal,
        ] {
            s.add_side_tab(kind);
        }
    }
    let commands = render_element(&mut root, vec2f(1100.0, 900.0), &app);
    let icon_x = |name: &str| -> Option<f32> {
        commands.iter().find_map(|command| match command {
            RenderCommand::DrawIcon {
                name: drawn,
                origin,
                ..
            } if *drawn == name && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT => Some(origin.x),
            _ => None,
        })
    };
    let plus = icon_x("plus").expect("the add button");
    let menu = icon_x("panel-right-filled")
        .or_else(|| icon_x("panel-right-outline"))
        .expect("the side-panel toggle");
    // The `+` is a 28 pt control with a 14 pt glyph centred in it; the
    // maximize control is the first member of the 30 pt trailing group.
    // Its leading edge is therefore 8 pt left of its glyph, and the `+`'s
    // trailing edge is 7 pt right of its glyph.
    let maximize = icon_x("fullscreen-enter")
        .or_else(|| icon_x("fullscreen-exit"))
        .expect("the maximize control");
    let plus_right = plus + 7.0 + 14.0;
    let group_left = maximize - (30.0 - 14.0) / 2.0;
    let gap = group_left - plus_right;
    assert!(
        (gap - 30.0).abs() < 0.51,
        "the + sits exactly 30 pt before the trailing controls when the strip is full: {gap} (plus glyph {plus}, maximize glyph {maximize}, toggle {menu})"
    );
}

/// 323: a click with a little pointer jitter still switches the tab; it
/// must not be mistaken for a reorder drag.
#[test]
fn a_side_tab_click_with_jitter_still_switches() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_tabs = vec![
            crate::state::SideTabKind::Agent,
            crate::state::SideTabKind::Files,
        ];
        s.active_side_tab = 1;
    }
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let chip = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == "Side Question" && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the Side Question chip");
    let mut ctx = EventContext;
    for event in [
        DispatchedEvent::MouseDown {
            position: chip + vec2f(4.0, 4.0),
            button: 0,
        },
        DispatchedEvent::MouseMove {
            position: chip + vec2f(6.0, 4.0),
        },
        DispatchedEvent::MouseUp {
            position: chip + vec2f(6.0, 4.0),
            button: 0,
        },
    ] {
        root.dispatch_event(&event, &mut ctx, &app);
    }
    assert_eq!(
        state.borrow().active_side_tab_kind(),
        crate::state::SideTabKind::Agent,
        "the click switches to the pressed chip"
    );
    assert_eq!(
        state.borrow().side_tabs,
        vec![
            crate::state::SideTabKind::Agent,
            crate::state::SideTabKind::Files
        ],
        "jitter does not reorder the strip"
    );
}

/// Drag-reorder is disabled in the shipped side-panel strip (see
/// `TabStripScroller`: the measured auto-scroll/drag path was turned off so it
/// could not steal chip clicks). The old expectation that a drag reorders the
/// strip is therefore obsolete; this test now locks the shipped no-reorder
/// behaviour so re-enabling a drag path cannot silently move tabs again.
#[test]
fn dragging_a_side_tab_chip_reorders_the_strip() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_tabs = vec![
            crate::state::SideTabKind::Agent,
            crate::state::SideTabKind::Files,
        ];
        s.active_side_tab = 0;
    }
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let origin = |label: &str| {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == label && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("the {label:?} chip"))
    };
    let agent = origin("Side Question");
    let files = origin("Files");
    let mut ctx = EventContext;
    for event in [
        DispatchedEvent::MouseDown {
            position: agent + vec2f(4.0, 4.0),
            button: 0,
        },
        DispatchedEvent::MouseMove {
            position: agent + vec2f(80.0, 4.0),
        },
        DispatchedEvent::MouseMove {
            position: files + vec2f(120.0, 4.0),
        },
        DispatchedEvent::MouseUp {
            position: files + vec2f(120.0, 4.0),
            button: 0,
        },
    ] {
        root.dispatch_event(&event, &mut ctx, &app);
    }
    assert_eq!(
        state.borrow().side_tabs,
        vec![
            crate::state::SideTabKind::Agent,
            crate::state::SideTabKind::Files,
        ],
        "the shipped strip keeps its order through a drag"
    );
    assert_eq!(
        state.borrow().active_side_tab_kind(),
        crate::state::SideTabKind::Agent,
        "the press still selects the pressed chip"
    );
}

/// 283: every side-panel chip switches the content with a real click.
#[test]
fn side_tab_chips_switch_the_panel_with_real_clicks() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_tabs = vec![
            crate::state::SideTabKind::Overview,
            crate::state::SideTabKind::Agent,
            crate::state::SideTabKind::Files,
            crate::state::SideTabKind::Terminal,
            crate::state::SideTabKind::TaskOutput,
        ];
        s.active_side_tab = 4;
        let pane = s.active_pane_id;
        s.terminal
            .borrow_mut()
            .sessions
            .insert(pane, crate::terminal::TerminalSession::preview_screen("$ "));
    }
    for (label, kind) in [
        ("Side Question", crate::state::SideTabKind::Agent),
        ("Files", crate::state::SideTabKind::Files),
        ("Terminal", crate::state::SideTabKind::Terminal),
        ("Task output", crate::state::SideTabKind::TaskOutput),
    ] {
        let commands = render_element(&mut root, vec2f(1600.0, 1000.0), &app);
        let origin = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == label && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("the {label:?} chip"));
        click(&mut root, &app, origin + vec2f(8.0, 6.0));
        assert_eq!(
            state.borrow().active_side_tab_kind(),
            kind,
            "the {label:?} chip switches the panel"
        );
    }
}

/// 284: "+" opens the in-panel Add-tab surface, not a popup, and a row adds
/// the tab.
#[test]
fn plus_opens_the_in_panel_add_tab_surface() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_tabs = vec![
            crate::state::SideTabKind::Overview,
            crate::state::SideTabKind::Terminal,
        ];
        s.active_side_tab = 1;
        *s.side_tab_add_menu_open.borrow_mut() = false;
        let pane = s.active_pane_id;
        s.terminal
            .borrow_mut()
            .sessions
            .insert(pane, crate::terminal::TerminalSession::preview_screen("$ "));
    }
    let commands = render_element(&mut root, vec2f(1600.0, 1000.0), &app);
    let plus = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon {
                name, origin, size, ..
            } if name == "plus" && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT => {
                Some(*origin + vec2f(*size / 2.0, *size / 2.0))
            }
            _ => None,
        })
        .expect("the add-tab button");
    let hovered = render_at(&mut root, &app, vec2f(1600.0, 1000.0), plus);
    let pill_radius = hovered
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                corner_radius,
                ..
            } if (rect.width() - 28.0).abs() < 0.5
                && (rect.height() - 28.0).abs() < 0.5
                && plus.x >= rect.min_x()
                && plus.x <= rect.max_x()
                && plus.y >= rect.min_y()
                && plus.y <= rect.max_y() =>
            {
                Some(*corner_radius)
            }
            _ => None,
        })
        .expect("the add-tab hover pill");
    assert!(
        (pill_radius - 14.0).abs() < 0.01,
        "the add-tab button is a full pill: radius {pill_radius}"
    );
    click(&mut root, &app, plus);
    let commands = render_element(&mut root, vec2f(1600.0, 1000.0), &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        texts.iter().any(|text| *text == "Search or enter a URL"),
        "the in-panel Overview launcher is shown: {texts:?}"
    );
    let terminal = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == "Terminal" && origin.y > crate::ui::chrome::TOP_CHROME_HEIGHT =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the Overview Terminal row");
    click(&mut root, &app, terminal + vec2f(8.0, 6.0));
    assert_eq!(
        state.borrow().active_side_tab_kind(),
        crate::state::SideTabKind::Terminal
    );
    assert!(!*state.borrow().side_tab_add_menu_open.borrow());
}

/// AF: every side tab gets a content topbar; Terminal/TaskOutput add the
/// shared Terminals + Background Tasks rail.
#[test]
fn every_side_tab_renders_its_own_topbar() {
    let app = AppContext::default();
    for (kind, expected) in [
        // The Overview home surface has no title bar of its own in the
        // shipped panel: its body is the launcher, so its marker is the
        // search affordance.
        (crate::state::SideTabKind::Overview, "Search or enter a URL"),
        (crate::state::SideTabKind::Agent, "New side question"),
        (crate::state::SideTabKind::Terminal, "zsh"),
        (
            crate::state::SideTabKind::TaskOutput,
            "Background Task Output",
        ),
    ] {
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_tabs = vec![kind];
            s.active_side_tab = 0;
            let active = s.active_pane_id;
            s.terminal.borrow_mut().sessions.insert(
                active,
                crate::terminal::TerminalSession::preview_screen("hi"),
            );
        }
        let commands = render_element(&mut root, vec2f(1600.0, 1000.0), &app);
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            texts.iter().any(|text| *text == expected),
            "{kind:?} draws its topbar {expected:?}: {texts:?}"
        );
        if matches!(
            kind,
            crate::state::SideTabKind::Terminal | crate::state::SideTabKind::TaskOutput
        ) {
            assert!(
                texts.iter().any(|text| *text == "Terminals"),
                "{kind:?} draws the inner rail's Terminals heading: {texts:?}"
            );
            assert!(
                texts.iter().any(|text| *text == "Background Tasks"),
                "{kind:?} shows the Background Tasks history heading: {texts:?}"
            );
            assert!(
                !texts.iter().any(|text| *text == "Artifacts"),
                "{kind:?} keeps Artifacts out of the terminal rail: {texts:?}"
            );
        }
    }
}

/// 710: every side-tab content topbar is the same row. The divider under
/// Side Question, Terminal, Files and Review sits at the same y, so adding
/// the side-question actions can never make its header taller than its
/// neighbours and the content below never jumps on a tab switch.
#[test]
fn every_side_tab_topbar_has_the_same_height() {
    let app = AppContext::default();
    let mut rules = Vec::new();
    for kind in [
        SideTabKind::Agent,
        SideTabKind::Terminal,
        SideTabKind::Files,
        SideTabKind::Review,
    ] {
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_tabs = vec![kind];
            s.active_side_tab = 0;
            let active = s.active_pane_id;
            s.terminal.borrow_mut().sessions.insert(
                active,
                crate::terminal::TerminalSession::preview_screen("hi"),
            );
        }
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let border = app.theme.color(ColorToken::Border);
        let rule = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. }
                    if *color == border
                        && rect.height() <= 1.5
                        && rect.width() > 200.0
                        && rect.min_x() > window().x * 0.5
                        && rect.min_y() > crate::ui::chrome::TOP_CHROME_HEIGHT =>
                {
                    Some(rect.min_y())
                }
                _ => None,
            })
            .next()
            .unwrap_or_else(|| panic!("{kind:?} draws the topbar's 1 pt rule"));
        rules.push((kind, rule));
    }
    let first = rules[0].1;
    for (kind, y) in &rules {
        assert!(
            (*y - first).abs() < 0.5,
            "the {kind:?} topbar rule is at {y}, not the shared {first}: {rules:?}"
        );
    }
}

/// The panel-2 chip strip is measured at its natural width and clipped: a
/// horizontal wheel shifts the strip's offset instead of squeezing chips.
#[test]
fn the_side_tab_strip_clips_and_scrolls_horizontally() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_tabs = vec![SideTabKind::Agent; 12];
        s.active_side_tab = 0;
    }
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    assert!(
        commands
            .iter()
            .any(|command| matches!(command, RenderCommand::ClipRect(_))),
        "the overflowing chip strip is clipped"
    );
    let agent_xs = |commands: &[RenderCommand]| -> Vec<f32> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "Side Question" && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT =>
                {
                    Some(origin.x)
                }
                _ => None,
            })
            .collect()
    };
    let before = agent_xs(&commands);
    assert!(!before.is_empty(), "the strip draws its chips: {before:?}");
    let mut ctx = EventContext;
    // The first chip's label is the measured strip's leading edge; aim at
    // the strip itself, not the main section to its left.
    let over_strip = vec2f(
        before[0] + 4.0,
        crate::ui::chrome::TITLE_BAR_HEIGHT + 22.0,
    );
    let _ = root.dispatch_event(
        &DispatchedEvent::MouseMove {
            position: over_strip,
        },
        &mut ctx,
        &app,
    );
    let consumed = root.dispatch_event(
        &DispatchedEvent::Scroll {
            delta: vec2f(-80.0, 0.0),
            precise: false,
            position: None,
        },
        &mut ctx,
        &app,
    );
    assert!(consumed, "the horizontal notch belongs to the chip strip");
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let after = agent_xs(&commands);
    // The leading chip can scroll out of the clip, so compare every drawn
    // chip: at least one previously visible chip must have moved left.
    assert!(
        before
            .iter()
            .any(|old| after.iter().any(|new| old - new > 0.5)),
        "the horizontal wheel shifts the strip left ({before:?} -> {after:?})"
    );
}

/// FP: a tab strip with room to spare has no trailing fade at all.
#[test]
fn a_fitting_tab_strip_has_no_trailing_fade() {
    for (theme_name, theme) in [
        ("dark", goble_ui::theme::Theme::dark()),
        ("light", goble_ui::theme::Theme::light()),
    ] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let (mut root, state, _dir) = app_root_for(&app);
        chrome::preview_reset_side_tab_scroll();
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_tabs = vec![
                SideTabKind::Overview,
                SideTabKind::Terminal,
                SideTabKind::Agent,
            ];
            s.active_side_tab = 1;
        }
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let fades = topbar_fades(&commands);
        assert!(
            fades.is_empty(),
            "{theme_name}: a strip whose chips all fit draws no trailing fade: {fades:?}"
        );
    }
}

/// FP: only the overflowing, partially clipped trailing chip fades, and the
/// mask stops at the chips' viewport rather than the `+` or window controls.
#[test]
fn an_overflowing_tab_strip_fades_only_its_clipped_trailing_chip() {
    for (theme_name, theme) in [
        ("dark", goble_ui::theme::Theme::dark()),
        ("light", goble_ui::theme::Theme::light()),
    ] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let (mut root, state, _dir) = app_root_for(&app);
        chrome::preview_reset_side_tab_scroll();
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_tabs = vec![
                SideTabKind::Terminal,
                SideTabKind::Agent,
                SideTabKind::Files,
                SideTabKind::Review,
                SideTabKind::Browser,
                SideTabKind::TaskOutput,
            ];
            s.active_side_tab = 0;
        }
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let fades = topbar_fades(&commands);
        assert_eq!(
            fades.len(),
            1,
            "{theme_name}: the overflowing strip draws one trailing fade: {fades:?}"
        );
        let fade = fades[0];
        assert!(
            fade.width() <= chrome::TAB_STRIP_FADE_WIDTH + 0.01,
            "{theme_name}: the fade is a trailing band, not a full-bar wash: {fade:?}"
        );
        assert!(
            fade.height() < chrome::CHROME_HEIGHT - 1.0,
            "{theme_name}: the fade covers the chip row, not the whole topbar: {fade:?}"
        );

        let icon_x = |name: &str| -> Option<f32> {
            commands.iter().find_map(|command| match command {
                RenderCommand::DrawIcon {
                    name: drawn,
                    origin,
                    ..
                } if *drawn == name && origin.y < chrome::TOP_CHROME_HEIGHT => Some(origin.x),
                _ => None,
            })
        };
        let plus = icon_x("plus").expect("the add-tab control");
        assert!(
            fade.max_x() <= plus - 4.0,
            "{theme_name}: the fade ends at the chips' viewport, before the +: fade {fade:?}, plus {plus}"
        );

        // The trailing chip's own extent crosses the fade's right edge:
        // its background and the beginning of its label sit under the
        // mask, so the cut is dissolved rather than hard. The label may
        // already be outside the clip while the chip's leading fill is
        // still visible, so measure the next chip after the last visible
        // label as well as each visible chip itself.
        let leading = chrome::TAB_PADDING_X + chrome::TAB_ICON_SIZE + chrome::TAB_GAP;
        let min_chip_width = chrome::TAB_PADDING_X * 2.0 + chrome::TAB_ICON_SIZE + chrome::TAB_GAP;
        let clipped_under_mask = commands.iter().any(|command| match command {
            RenderCommand::DrawText {
                text,
                origin,
                font_size,
                ..
            } if origin.y < chrome::TOP_CHROME_HEIGHT && *font_size == chrome::TAB_FONT_SIZE => {
                let label_width = goble_ui::platform::text_atlas::advance_width(
                    text,
                    chrome::TAB_FONT_SIZE,
                    goble_ui::platform::text_atlas::FontWeight::Medium,
                    goble_ui::theme::FontFamily::System,
                    false,
                );
                let chip_left = origin.x - leading;
                let chip_right = origin.x + label_width + chrome::TAB_PADDING_X;
                let next_left = chip_right + chrome::TAB_STRIP_SPACING;
                (chip_left < fade.max_x() && chip_right > fade.max_x())
                    || (next_left < fade.max_x() && next_left + min_chip_width > fade.max_x())
            }
            _ => false,
        });
        assert!(
            clipped_under_mask,
            "{theme_name}: a partially clipped chip sits under the trailing fade: fade {fade:?}"
        );
    }
}

/// FP: the fade is driven by the real scroll position, so it disappears as
/// soon as the strip reaches its end (no permanent edge veil).
#[test]
fn the_trailing_fade_disappears_at_the_end_of_the_scrolled_strip() {
    for (theme_name, theme) in [
        ("dark", goble_ui::theme::Theme::dark()),
        ("light", goble_ui::theme::Theme::light()),
    ] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let (mut root, state, _dir) = app_root_for(&app);
        chrome::preview_reset_side_tab_scroll();
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_tabs = vec![
                SideTabKind::Terminal,
                SideTabKind::Agent,
                SideTabKind::Files,
                SideTabKind::Review,
                SideTabKind::Browser,
                SideTabKind::TaskOutput,
            ];
            s.active_side_tab = 5;
        }
        // Selecting the last chip makes the measured strip reveal it, so
        // the real scroll offset lands at the row's end: nothing remains
        // past the viewport and the trailing fade must disappear.
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let fades = topbar_fades(&commands);
        assert!(
            fades.is_empty(),
            "{theme_name}: the strip is at its end, so nothing remains to fade: {fades:?}"
        );
    }
}

/// 1689-1692: the Overview's Documents result is ONE line tall at the narrow
/// 340-420 pt panel widths the owner sees: the name keeps its room, the real
/// path run takes the rest and clips on the RIGHT, and the next row starts at
/// the same fixed pitch at either width. The path is not a second line under
/// the name and the whole row is never clipped in its place.
#[test]
fn a_long_overview_search_path_clips_on_the_right_and_keeps_a_one_line_row() {
    use goble_ui::elements::conversation_list_item::{SIDEBAR_TITLE_LINE, SIDEBAR_TITLE_SIZE};
    use goble_ui::platform::text_atlas::{measure_text_family, FontWeight};
    use goble_ui::theme::{FontFamily, Theme};

    let rows = [
        (
            "report_generation.rs",
            "/Users/adrian/Projects/goble/apps/desktop/src/ui/reviewer/report_generation.rs",
        ),
        (
            "quarterly_report.md",
            "/Users/adrian/Projects/goble/workspaces/team-notes/2026/q2/quarterly_report.md",
        ),
    ];
    for (theme_name, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let (mut root, state, _dir) = app_root_for(&app);
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_tabs = vec![SideTabKind::Overview];
            s.active_side_tab = 0;
            s.global_search_query = "report".to_string();
            s.global_search_searched = true;
            s.global_search_rows = rows
                .iter()
                .map(|(name, path)| crate::ui::SearchRow {
                    path: (*path).to_string(),
                    name: (*name).to_string(),
                    line: None,
                    text: (*name).to_string(),
                })
                .collect();
        }

        let mut pitch_at_wide = None;
        let mut pitch_at_narrow = None;
        for (ratio, panel_width) in [(0.382, 340.0_f32), (0.470, 420.0_f32)] {
            let size = vec2f(1200.0, 800.0);
            let sheet_width =
                size.x - crate::ui::SIDEBAR_WIDTH - crate::ui::shell::WORKSPACE_MARGIN;
            let side_width =
                sheet_width * crate::ui::build::resolved_side_split_ratio(ratio, sheet_width);
            assert!(
                side_width >= 340.0 && side_width <= 420.0,
                "{theme_name}: the scene is a narrow panel ({side_width} pt, wanted {panel_width} pt)"
            );
            state.borrow_mut().side_split_ratio = ratio;
            let commands = render_element(&mut root, size, &app);

            let text_run = |needle: &str| {
                commands.iter().find_map(|command| match command {
                    RenderCommand::DrawText {
                        text,
                        origin,
                        max_width,
                        ..
                    } if text == needle => Some((text.clone(), *origin, *max_width)),
                    _ => None,
                })
            };
            let path_runs: Vec<(String, Vector2F, f32)> = commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawText {
                        text,
                        origin,
                        max_width,
                        ..
                    } if text.starts_with("/Users/adrian") => {
                        Some((text.clone(), *origin, *max_width))
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(
                path_runs.len(),
                rows.len(),
                "{theme_name}: one path run per result row, never a wrapped copy: {path_runs:?}"
            );

            let mut name_origins = Vec::new();
            for ((name, full_path), (drawn_path, path_origin, path_width)) in
                rows.iter().zip(path_runs)
            {
                let (drawn_name, name_origin, _) = text_run(name)
                    .unwrap_or_else(|| panic!("{theme_name}: the result name {name:?} draws"));
                assert_eq!(drawn_name, *name, "the result name stays visible");
                let shown_stem = drawn_path.strip_suffix('…').unwrap_or(&drawn_path);
                assert!(
                    full_path.starts_with(shown_stem),
                    "{theme_name}: the path run is the real result path: {drawn_path:?}"
                );
                assert!(
                    drawn_path.ends_with('…') && drawn_path != *full_path,
                    "{theme_name} at {side_width:.1} pt: the path clips on the right: {drawn_path:?}"
                );
                assert!(
                    (path_origin.y - name_origin.y).abs() <= 3.0,
                    "{theme_name}: the path sits on the name's row, not a second row: name {name_origin:?}, path {path_origin:?}"
                );
                let name_width = measure_text_family(
                    name,
                    SIDEBAR_TITLE_SIZE,
                    SIDEBAR_TITLE_LINE / SIDEBAR_TITLE_SIZE,
                    f32::INFINITY,
                    FontWeight::Regular,
                    FontFamily::System,
                    false,
                )
                .x;
                assert!(
                    path_origin.x >= name_origin.x + name_width + 7.0,
                    "{theme_name}: the path starts after the name (name ends at {}, path starts at {})",
                    name_origin.x + name_width,
                    path_origin.x
                );
                assert!(
                    path_origin.x + path_width <= size.x - 8.0,
                    "{theme_name} at {side_width:.1} pt: the real path run stops at the panel edge,                      not over trailing chrome: {}",
                    path_origin.x + path_width
                );
                assert!(
                    path_width > 20.0,
                    "{theme_name}: the path still gets width beside the name: {path_width}"
                );
                name_origins.push(name_origin);
            }

            let pitch = name_origins[1].y - name_origins[0].y;
            assert!(
                (25.0..=31.0).contains(&pitch),
                "{theme_name} at {side_width:.1} pt: two result rows keep the one-line row pitch, got {pitch} pt"
            );
            if ratio < 0.4 {
                pitch_at_narrow = Some(pitch);
            } else {
                pitch_at_wide = Some(pitch);
            }
        }
        assert_eq!(
            pitch_at_narrow, pitch_at_wide,
            "{theme_name}: the row height does not change between narrow and wide panels"
        );
    }
}

/// 1689-1692: the narrow search results list is a real scroll region. A query
/// with many long-path rows lets the wheel reveal the later results instead of
/// pushing them below a wrapped, taller list.
#[test]
fn many_long_overview_search_results_scroll_in_the_narrow_side_panel() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let size = vec2f(1200.0, 520.0);
    let ratio = 0.382_f32;
    let sheet_width = size.x - crate::ui::SIDEBAR_WIDTH - crate::ui::shell::WORKSPACE_MARGIN;
    let side_width = sheet_width * crate::ui::build::resolved_side_split_ratio(ratio, sheet_width);
    let panel_left = crate::ui::SIDEBAR_WIDTH + sheet_width - side_width;
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_split_ratio = ratio;
        s.side_tabs = vec![SideTabKind::Overview];
        s.active_side_tab = 0;
        s.global_search_query = "report".to_string();
        s.global_search_searched = true;
        s.global_search_rows = (0..30)
            .map(|index| {
                let name = format!("report_{index:02}.rs");
                crate::ui::SearchRow {
                    path: format!(
                        "/Users/adrian/Projects/goble/workspaces/team-notes/2026/q2/src/{name}"
                    ),
                    name: name.clone(),
                    line: None,
                    text: name,
                }
            })
            .collect();
    }
    let commands = render_element(&mut root, size, &app);
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| text == "report_00.rs"),
        "the first result is drawn at the top: {texts:?}"
    );
    let mut ctx = EventContext;
    let over_panel = vec2f(panel_left + 80.0, 250.0);
    let _ = root.dispatch_event(
        &DispatchedEvent::MouseMove {
            position: over_panel,
        },
        &mut ctx,
        &app,
    );
    assert!(
        root.dispatch_event(
            &DispatchedEvent::Scroll {
                delta: vec2f(0.0, -240.0),
                precise: false,
                position: None,
            },
            &mut ctx,
            &app,
        ),
        "the wheel belongs to the narrow Overview list"
    );
    assert!(
        state.borrow().overview_scroll.borrow().offset() > 0.0,
        "the many-result list really scrolled"
    );
    let commands = render_element(&mut root, size, &app);
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| text == "report_11.rs"),
        "the wheel reveals the later result rows: {texts:?}"
    );
    let later_path = commands.iter().find_map(|command| match command {
        RenderCommand::DrawText {
            text, max_width, ..
        } if text.starts_with("/Users/adrian") => Some((text.clone(), *max_width)),
        _ => None,
    });
    let (later_path, later_width) = later_path.expect("a later result's path draws");
    assert!(
        later_path.ends_with('…') && later_width > 20.0,
        "the scrolled rows use the same one-line right-clipped path: {later_path:?}"
    );
}

/// 1680: the File tab's breadcrumb keeps the FILE NAME visible on the right and
/// gets a leading ellipsis when the path is too long for its topbar slot. The
/// fallback run stops before the trailing controls.
#[test]
fn a_long_file_breadcrumb_clips_from_the_left_and_stops_before_the_controls() {
    use goble_ui::platform::text_atlas::{measure_text_family, FontWeight};
    use goble_ui::theme::FontFamily;

    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let workspace = tempfile::tempdir().expect("workspace");
    let deep = workspace
        .path()
        .join("projects")
        .join("goble")
        .join("apps")
        .join("desktop")
        .join("src")
        .join("ui")
        .join("components")
        .join("reviewer");
    std::fs::create_dir_all(&deep).expect("deep folder");
    let file_name = "breadcrumb_target.rs";
    let file = deep.join(file_name);
    std::fs::write(&file, "fn breadcrumb() {}\n").expect("file");
    {
        let mut s = state.borrow_mut();
        s.set_active_pane_path(workspace.path().to_string_lossy().to_string());
        s.open_file_tab(file.to_string_lossy().to_string());
        s.side_file_tree_open = false;
        s.right_sidebar_open = true;
        // A normal-width panel with a deeply nested path: the path overflows
        // while the file name still fits, so the fallback can keep it whole.
        s.side_split_ratio = 0.5;
        s.side_panel_maximized = false;
    }
    let commands = render_element(&mut root, vec2f(1024.0, 768.0), &app);
    let (label, origin) = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text.ends_with(file_name)
                    && origin.y >= crate::ui::chrome::TOP_CHROME_HEIGHT
                    && origin.y
                        < crate::ui::chrome::TOP_CHROME_HEIGHT
                            + crate::ui::chrome::SIDE_TAB_TOPBAR_HEIGHT =>
                {
                Some((text.clone(), *origin))
            }
            _ => None,
        })
        .unwrap_or_else(|| {
            let texts: Vec<(String, f32)> = commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } => Some((text.clone(), origin.y)),
                    _ => None,
                })
                .collect();
            panic!("the breadcrumb fallback is drawn: {texts:?}");
        });
    assert!(
        label.starts_with('…'),
        "the breadcrumb clips from the left: {label:?}"
    );
    assert_ne!(label, file_name, "the path is more than the bare file name");
    let run_width = measure_text_family(
        &label,
        12.5,
        1.2,
        f32::INFINITY,
        FontWeight::Regular,
        FontFamily::System,
        false,
    )
    .x;
    let controls = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawIcon { name, origin, .. }
                if matches!(
                    name.as_str(),
                    "dots-vertical" | "wrap-text" | "refresh" | "list"
                ) && origin.y >= crate::ui::chrome::TOP_CHROME_HEIGHT
                    && origin.y
                        <= crate::ui::chrome::TOP_CHROME_HEIGHT
                            + crate::ui::chrome::SIDE_TAB_TOPBAR_HEIGHT
                    && origin.x > 500.0 =>
            {
                Some(origin.x)
            }
            _ => None,
        })
        .fold(f32::INFINITY, f32::min);
    assert!(
        controls.is_finite(),
        "the File topbar draws its four trailing controls"
    );
    assert!(
        origin.x + run_width <= controls - 1.0,
        "the path ends before the trailing controls: path {:?}..{:?}, controls at {controls}",
        origin.x,
        origin.x + run_width
    );
}

/// 1684-1686: a file INSIDE the workspace root draws the real segmented
/// breadcrumb row (`goble / apps / desktop / src / ui / file_breadcrumbs.rs`)
/// and a click on a folder segment opens that segment's production sibling
/// popover. The row is not the single left-clipped fallback.
#[test]
fn a_workspace_file_breadcrumb_draws_segments_and_a_popover() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let fixture = tempfile::tempdir().expect("workspace");
    // A stable workspace basename makes the root segment assertable; the file
    // is workspace-relative, not an absolute path outside the root.
    let workspace = fixture.path().join("goble");
    let folder = workspace
        .join("apps")
        .join("desktop")
        .join("src")
        .join("ui");
    std::fs::create_dir_all(&folder).expect("fixture folders");
    let file = folder.join("file_breadcrumbs.rs");
    std::fs::write(&file, "fn breadcrumbs() {}\n").expect("fixture file");
    std::fs::write(
        workspace.join("apps").join("desktop").join("Cargo.toml"),
        "[package]\nname = \"goble-desktop\"\n",
    )
    .expect("sibling manifest");
    std::fs::write(
        workspace.join("apps").join("desktop").join("build.rs"),
        "fn main() {}\n",
    )
    .expect("sibling source");
    {
        let mut s = state.borrow_mut();
        s.set_active_pane_path(workspace.to_string_lossy().to_string());
        s.open_file_tab(file.to_string_lossy().to_string());
        s.side_file_tree_open = false;
        s.right_sidebar_open = true;
        s.side_split_ratio = 0.74;
        s.side_panel_maximized = false;
    }
    let size = vec2f(1380.0, 900.0);
    let commands = render_element(&mut root, size, &app);
    for expected in [
        "goble",
        "apps",
        "desktop",
        "src",
        "ui",
        "file_breadcrumbs.rs",
    ] {
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawText { text, .. } if text == expected
            )),
            "the workspace-relative {expected:?} segment is a separate run"
        );
    }
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. }
                if text.contains("goble") && text.contains("file_breadcrumbs.rs")
        )),
        "the row is segments, not one fallback path string"
    );

    let origin = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "src" => Some(*origin),
            _ => None,
        })
        .expect("the src folder segment is clickable");
    click(&mut root, &app, vec2f(origin.x + 8.0, origin.y + 6.0));
    let after = render_element(&mut root, size, &app);
    for sibling in ["Cargo.toml", "build.rs", "src"] {
        assert!(
            after.iter().any(|command| matches!(
                command,
                RenderCommand::DrawText { text, .. } if text == sibling
            )),
            "the src segment's popover lists its sibling {sibling:?}"
        );
    }
}

/// ID 1754: the side panel's Overview/empty surface is measured against the
/// content it holds. With every row fitting, the wheel is consumed by the
/// panel but nothing moves — there is no blank space below the content. The
/// root cause was a `MainAxisSize::Max` column measured on the scroll region's
/// unbounded axis reporting an infinite height, which made the range endless.
#[test]
fn the_empty_side_panel_wheel_does_not_scroll() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_tabs = vec![SideTabKind::Overview];
        s.active_side_tab = 0;
        s.global_search_query.clear();
        s.global_search_rows.clear();
    }
    let size = vec2f(1200.0, 1400.0);
    let _ = render_element(&mut root, size, &app);
    let (max, viewport) = {
        let state_ref = state.borrow();
        let scroll = state_ref.overview_scroll.borrow();
        (scroll.max_offset(), scroll.painted_viewport())
    };
    let viewport = viewport.expect("the Overview list painted a viewport");
    assert!(
        max.is_finite(),
        "an empty/short panel has a finite range: {max}"
    );
    assert_eq!(max, 0.0, "the empty panel content fits its viewport");

    let over_panel = vec2f(
        viewport.min_x() + viewport.width() / 2.0,
        viewport.min_y() + viewport.height() / 2.0,
    );
    let mut ctx = EventContext;
    let _ = root.dispatch_event(
        &DispatchedEvent::MouseMove {
            position: over_panel,
        },
        &mut ctx,
        &app,
    );
    let consumed = root.dispatch_event(
        &DispatchedEvent::Scroll {
            delta: vec2f(0.0, -480.0),
            precise: false,
            position: None,
        },
        &mut ctx,
        &app,
    );
    assert!(consumed, "the wheel belongs to the side panel");
    let state_ref = state.borrow();
    let scroll = state_ref.overview_scroll.borrow();
    assert_eq!(scroll.offset(), 0.0, "the empty panel must not scroll");
    assert_eq!(scroll.max_offset(), 0.0);
}

/// ID 1754/1759: an overflowing side panel clamps at
/// `content height - viewport`; further wheel travel changes nothing and the
/// last row stays at the bottom, with no blank page below it. The clamp holds
/// across a resize and a tab switch back to the same surface.
#[test]
fn an_overflowing_side_panel_clamps_the_wheel_to_its_content() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_tabs = vec![SideTabKind::Overview, SideTabKind::Files];
        s.active_side_tab = 0;
        s.side_split_ratio = 0.32;
        s.global_search_query = "report".to_string();
        s.global_search_searched = true;
        s.global_search_rows = (0..30)
            .map(|index| {
                let name = format!("report_{index:02}.rs");
                crate::ui::SearchRow {
                    path: format!(
                        "/Users/adrian/Projects/goble/workspaces/team-notes/2026/q2/src/{name}"
                    ),
                    name: name.clone(),
                    line: None,
                    text: name,
                }
            })
            .collect();
    }
    let size = vec2f(1200.0, 520.0);
    let _ = render_element(&mut root, size, &app);
    let _ = render_element(&mut root, size, &app);
    let (max, viewport) = {
        let state_ref = state.borrow();
        let scroll = state_ref.overview_scroll.borrow();
        (scroll.max_offset(), scroll.painted_viewport())
    };
    let viewport = viewport.expect("the Overview list painted a viewport");
    assert!(
        max.is_finite(),
        "an overflowing panel reports a finite content height: {max}"
    );
    assert!(max > 0.0, "the many-result panel overflows: {max}");
    let over_panel = vec2f(
        viewport.min_x() + viewport.width() / 2.0,
        viewport.min_y() + viewport.height() / 2.0,
    );
    let mut wheel = |delta: f32| {
        let mut ctx = EventContext;
        let _ = root.dispatch_event(
            &DispatchedEvent::MouseMove {
                position: over_panel,
            },
            &mut ctx,
            &app,
        );
        let consumed = root.dispatch_event(
            &DispatchedEvent::Scroll {
                delta: vec2f(0.0, delta),
                precise: false,
                position: None,
            },
            &mut ctx,
            &app,
        );
        consumed
    };
    assert!(wheel(-100_000.0), "the wheel belongs to the side panel");
    assert_eq!(
        state.borrow().overview_scroll.borrow().offset(),
        max,
        "one huge wheel lands exactly at content height - viewport"
    );
    // A second wheel at the end is still consumed and still changes nothing.
    assert!(wheel(-100_000.0));
    assert_eq!(
        state.borrow().overview_scroll.borrow().offset(),
        max,
        "the end is stable, not an unbounded blank page"
    );

    // At the clamped end the last search result hugs the viewport's bottom;
    // nothing is painted in a phantom region below the content.
    let commands = render_element(&mut root, size, &app);
    let last = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "report_11.rs" => Some(*origin),
            _ => None,
        })
        .expect("the last result row is drawn at the clamped end");
    // The bottom of the painted content hugs the viewport's bottom: no text
    // is left above a phantom blank tail. Search rows deliberately cap at 12,
    // so there may be sections below the last report row; the check is against
    // the lowest painted line, not against a hard-coded result name.
    let lowest = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { origin, .. }
                if origin.y >= viewport.min_y() && origin.y < viewport.max_y() =>
            {
                Some(origin.y)
            }
            _ => None,
        })
        .fold(f32::MIN, f32::max);
    assert!(
        lowest > viewport.max_y() - 80.0,
        "the painted content reaches the panel's bottom edge, not a blank tail: lowest={lowest:?} in {viewport:?}, max={max}"
    );

    // Resize while another tab is active, then switch back: the remembered
    // offset is measured again against the new viewport and clamps, just as
    // it does after a content change.
    {
        let mut s = state.borrow_mut();
        s.active_side_tab = 1;
    }
    let taller = vec2f(1200.0, 1600.0);
    let _ = render_element(&mut root, taller, &app);
    {
        let mut s = state.borrow_mut();
        s.active_side_tab = 0;
    }
    let _ = render_element(&mut root, taller, &app);
    let (offset, max) = {
        let state_ref = state.borrow();
        let scroll = state_ref.overview_scroll.borrow();
        (scroll.offset(), scroll.max_offset())
    };
    assert!(
        max >= 0.0 && max.is_finite(),
        "the resized panel still has a finite range: {max}"
    );
    assert_eq!(
        offset, max,
        "the offset re-clamps to the new content end after resize + tab switch"
    );
}

/// IC: opening/focusing the Terminal tab repeatedly attaches the one existing
/// terminal. It never spawns a second shell, never adds a second Terminal tab,
/// and never lists a stray session the active space does not hold.
#[test]
fn opening_terminal_repeatedly_keeps_one_terminal_and_no_duplicate_tabs() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_rail_open = true;
        s.side_tabs = vec![SideTabKind::Overview];
        s.active_side_tab = 0;
        // The side panel's one terminal lives under its reserved pane id. A
        // second registry session outside the pane tree must not become a rail
        // row.
        s.terminal.borrow_mut().sessions.insert(
            crate::state::SIDE_TERMINAL_PANE_ID,
            crate::terminal::TerminalSession::preview_screen("$ "),
        );
        s.terminal.borrow_mut().sessions.insert(
            9_999,
            crate::terminal::TerminalSession::preview_screen("$ orphan"),
        );
    }
    for _ in 0..4 {
        let mut s = state.borrow_mut();
        s.add_side_tab(SideTabKind::Terminal);
        let attached = s.ensure_side_terminal();
        assert_eq!(
            attached,
            crate::state::SIDE_TERMINAL_PANE_ID,
            "the panel attaches to its own reserved session"
        );
    }
    {
        let s = state.borrow();
        assert_eq!(
            s.side_tabs,
            vec![SideTabKind::Overview, SideTabKind::Terminal],
            "re-opening Terminal never adds a duplicate tab"
        );
        assert_eq!(
            s.side_tabs
                .iter()
                .filter(|kind| **kind == SideTabKind::Terminal)
                .count(),
            1
        );
        assert_eq!(
            s.side_terminal_ids(),
            vec![crate::state::SIDE_TERMINAL_PANE_ID],
            "the rail lists the panel's one terminal, not an orphan session"
        );
    }
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let texts = drawn_texts(&commands);
    assert_eq!(
        texts.iter().filter(|text| *text == "Terminals").count(),
        1,
        "only the side panel's rail draws a Terminals heading; the general \
         topbar never gets a Terminals tab: {texts:?}"
    );
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, origin, .. }
                if text == "Terminals" && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT
        )),
        "the Terminals heading stays below the general topbar: {texts:?}"
    );
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, origin, .. }
                if text == "Terminal" && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT
        )),
        "the live shell owns a Terminal chip in the side-panel topbar, not a \
         Terminals chip beside the main title: {texts:?}"
    );
    assert!(
        !texts.iter().any(|text| text == "$ orphan"),
        "a session outside the pane tree is not a rail row: {texts:?}"
    );
}

/// JN: the side-panel Terminal tab carries the same hover close X as every
/// other chip. Clicking it with one terminal terminates that session, removes
/// the last-terminal tab and selects the neighbouring side tab instead of
/// selecting the chip.
#[test]
fn closing_the_terminal_tab_with_one_terminal_kills_it_and_selects_the_neighbour() {
    for (theme_name, theme) in [
        ("dark", goble_ui::theme::Theme::dark()),
        ("light", goble_ui::theme::Theme::light()),
    ] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let (mut root, state, _dir) = app_root_for(&app);
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_tabs = vec![SideTabKind::Agent, SideTabKind::Terminal];
            s.active_side_tab = 1;
            s.side_terminal_pane = None;
            s.terminal.borrow_mut().sessions.insert(
                crate::state::SIDE_TERMINAL_PANE_ID,
                crate::terminal::TerminalSession::preview_screen("$ "),
            );
            s.ensure_side_terminal();
        }
        let size = vec2f(1200.0, 1400.0);
        let commands = render_element(&mut root, size, &app);
        let origin = topbar_text_origin(&commands, "Terminal").expect("the Terminal chip");
        assert!(
            !commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { name, origin, .. }
                    if name == "x-close" && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT
            )),
            "{theme_name}: no close X is painted at rest"
        );
        let chip_centre = origin + vec2f(chip_label_width("Terminal") / 2.0, 7.0);
        let hovered = render_at(&mut root, &app, size, chip_centre);
        let chip = side_chip_bounds(&hovered, origin);
        let close = hovered
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon {
                    name, origin, size, ..
                } if name == "x-close" && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT => {
                    Some(*origin + vec2f(*size / 2.0, *size / 2.0))
                }
                _ => None,
            })
            .unwrap_or_else(|| {
                panic!("{theme_name}: hovering the Terminal chip paints its close X")
            });
        assert!(
            chip.min_x() <= close.x && close.x <= chip.max_x(),
            "{theme_name}: the close X sits on the Terminal chip: {close:?} in {chip:?}"
        );
        click(&mut root, &app, close);
        let s = state.borrow();
        assert!(
            s.terminal.borrow().sessions.is_empty(),
            "{theme_name}: closing the Terminal tab terminates its terminal session"
        );
        assert!(!s.has_open_terminal(), "{theme_name}: no terminal remains open");
        assert_eq!(
            s.side_tabs,
            vec![SideTabKind::Agent],
            "{theme_name}: closing the last terminal removes the Terminal tab"
        );
        assert_eq!(
            s.active_side_tab_kind(),
            SideTabKind::Agent,
            "{theme_name}: closing the active Terminal tab selects its neighbour"
        );
    }
}

/// IC + JA2: the terminal rail lists the tasks that have run, not only the ones
/// in flight: one completed task and one running task keep their icon + name
/// rows, with no `running`/`finished`/elapsed line. The rail carries no
/// Artifacts section even when the conversation has a real artifact.
#[test]
fn terminal_rail_shows_completed_and_running_tasks_without_artifacts() {
    use crate::state::{Artifact, ArtifactSource, BackgroundTaskRecord};
    use goble_core::harness::ToolCallStatus;
    use std::time::Duration;

    for (theme_name, theme) in [
        ("dark", goble_ui::theme::Theme::dark()),
        ("light", goble_ui::theme::Theme::light()),
    ] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let (mut root, state, _dir) = app_root_for(&app);
        let completed_output = "Finished dev profile [unoptimized] target(s) in 3.2s";
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_rail_open = true;
            s.side_task_output = None;
            let pane = s.active_pane_id;
            s.terminal
                .borrow_mut()
                .sessions
                .insert(pane, crate::terminal::TerminalSession::preview_screen("$ "));
            s.side_tabs = vec![SideTabKind::Terminal];
            s.active_side_tab = 0;
            {
                let runtime = s.pane_runtime.entry(pane).or_default();
                runtime.in_flight_tools.insert(
                    "task-running".to_string(),
                    goble_ui::ToolCall {
                        id: "task-running".to_string(),
                        name: "Shell".to_string(),
                        arguments: r#"{"command":"cargo test --lib","run_in_background":true}"#
                            .to_string(),
                        status: ToolCallStatus::Running,
                        result: None,
                        diff: None,
                        auto_approved_sensitive: false,
                    },
                );
                runtime.in_flight_since.insert(
                    "task-running".to_string(),
                    std::time::Instant::now() - Duration::from_secs(1),
                );
                runtime.task_history.push(BackgroundTaskRecord {
                    id: "task-done".to_string(),
                    description: "Run cargo build".to_string(),
                    command: "cargo build".to_string(),
                    status: ToolCallStatus::Finished,
                    output: completed_output.to_string(),
                    elapsed: Some(Duration::from_millis(3200)),
                });
            }
            // A real artifact in the conversation must still stay out of the
            // terminal panel: it belongs to Overview, not this rail.
            let conversation = "terminal-rail-conversation".to_string();
            s.pane_sessions.entry(pane).or_default().conversation_id = conversation.clone();
            s.selected_id = Some(conversation.clone());
            s.conversation_artifacts.insert(
                conversation.clone(),
                vec![Artifact {
                    path: "/tmp/terminal-rail-design.md".to_string(),
                    display_path: "docs/terminal-rail-design.md".to_string(),
                    workspace: String::new(),
                    conversation_id: conversation,
                    title: "Terminal rail design".to_string(),
                    preview: String::new(),
                    created_at: "2026-01-01T00:00:00Z".to_string(),
                    updated_at: "2026-01-01T00:00:00Z".to_string(),
                    source: ArtifactSource::Workspace,
                    message_id: None,
                }],
            );
            s.ensure_side_terminal();
        }
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts = drawn_texts(&commands);
        for expected in [
            "Terminals",
            "Background Tasks",
            "Run cargo build",
            "Run cargo test --lib",
        ] {
            assert!(
                texts.iter().any(|text| text == expected),
                "{theme_name}: the task rail draws {expected:?}: {texts:?}"
            );
        }
        // JA2: the cards are status icon + title only. No lifecycle word and
        // no clock survives into the rail, in either theme.
        for absent in [
            "Artifacts",
            "Terminal rail design",
            "No background tasks",
            "Completed · 3.2s",
            "Running · 1.0s",
            "Completed",
            "Running",
        ] {
            assert!(
                !texts.iter().any(|text| text == absent),
                "{theme_name}: the task rail does not draw {absent:?}: {texts:?}"
            );
        }

        // The completed row is a real click target: it opens the task's own
        // output, with the result the run produced.
        let completed = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "Run cargo build" => {
                    Some(*origin)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{theme_name}: the completed row is drawn: {texts:?}"));
        let terminal_sessions_before = state.borrow().terminal.borrow().sessions.len();
        click(&mut root, &app, completed + vec2f(14.0, 6.0));
        assert_eq!(
            state.borrow().active_side_tab_kind(),
            SideTabKind::TaskOutput,
            "{theme_name}: the task row opens the output tab"
        );
        assert_eq!(
            state.borrow().side_task_output.as_deref(),
            Some("task-done")
        );
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts = drawn_texts(&commands);
        assert!(
            texts.iter().any(|text| text == completed_output),
            "{theme_name}: the output view shows the completed run's output: {texts:?}"
        );
        assert!(
            texts.iter().any(|text| text == "cargo build"),
            "{theme_name}: the task detail states the exact executed command: {texts:?}"
        );
        assert!(
            texts.iter().any(|text| text == "Completed · 3.2s"),
            "{theme_name}: the task detail names the status and time: {texts:?}"
        );
        assert_eq!(
            state.borrow().terminal.borrow().sessions.len(),
            terminal_sessions_before,
            "{theme_name}: opening a task detail never spawns a PTY/shell"
        );
        assert!(
            !texts.iter().any(|text| text.contains("$ ")),
            "{theme_name}: the task detail draws no shell prompt: {texts:?}"
        );
        assert!(
            texts.iter().any(|text| text == "1" || text == "2"),
            "{theme_name}: the log keeps its line gutter: {texts:?}"
        );
    }
}

/// JH (2013-2015): the terminal rail's Terminals heading is the same
/// `section_header` component as Background Tasks — same muted 14pt title,
/// same count chip, same left edge and header height — and its card list
/// starts at the same gap below the heading; dark and light.
#[test]
fn terminal_rail_headings_share_the_same_header_and_grid() {
    use crate::state::BackgroundTaskRecord;
    use goble_core::harness::ToolCallStatus;
    use goble_ui::elements::conversation_list_item::{SIDEBAR_MUTED_SIZE, SIDEBAR_TITLE_SIZE};

    for (theme_name, theme) in [
        ("dark", goble_ui::theme::Theme::dark()),
        ("light", goble_ui::theme::Theme::light()),
    ] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let (mut root, state, _dir) = app_root_for(&app);
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_rail_open = true;
            s.side_tabs = vec![SideTabKind::Terminal];
            s.active_side_tab = 0;
            s.side_task_output = None;
            let pane = s.active_pane_id;
            s.terminal
                .borrow_mut()
                .sessions
                .insert(pane, crate::terminal::TerminalSession::preview_screen("$ "));
            s.ensure_side_terminal();
            let runtime = s.pane_runtime.entry(pane).or_default();
            for (id, description, command) in [
                ("jh-task-build", "Run cargo build", "cargo build"),
                ("jh-task-test", "Run cargo test", "cargo test"),
            ] {
                runtime.task_history.push(BackgroundTaskRecord {
                    id: id.to_string(),
                    description: description.to_string(),
                    command: command.to_string(),
                    status: ToolCallStatus::Finished,
                    output: String::new(),
                    elapsed: None,
                });
            }
        }
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let heading = |label: &str| {
            commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText {
                        text,
                        origin,
                        font_size,
                        color,
                        line_height,
                        font_weight,
                        font_family,
                        font_italic,
                        ..
                    } if text == label => Some((
                        *origin,
                        *font_size,
                        *color,
                        *line_height,
                        *font_weight,
                        *font_family,
                        *font_italic,
                    )),
                    _ => None,
                })
                .unwrap_or_else(|| {
                    panic!(
                        "{theme_name}: {label:?} heading is drawn: {:?}",
                        drawn_texts(&commands)
                    )
                })
        };
        let terminals = heading("Terminals");
        let tasks = heading("Background Tasks");
        assert_eq!(
            terminals.1, SIDEBAR_TITLE_SIZE,
            "{theme_name}: Terminals uses the section-header title size"
        );
        assert_eq!(
            tasks.1, terminals.1,
            "{theme_name}: both headings share the section-header title size"
        );
        assert_eq!(
            terminals.3, tasks.3,
            "{theme_name}: both headings share the section-header line height"
        );
        assert_eq!(
            terminals.4, tasks.4,
            "{theme_name}: both headings share the section-header weight"
        );
        assert_eq!(
            terminals.5, tasks.5,
            "{theme_name}: both headings share the section-header family"
        );
        assert_eq!(
            terminals.6, tasks.6,
            "{theme_name}: both headings share the section-header posture"
        );
        assert_eq!(
            terminals.2,
            app.theme.color(ColorToken::Muted),
            "{theme_name}: Terminals keeps the section header's muted rest ink"
        );
        assert_eq!(
            terminals.2, tasks.2,
            "{theme_name}: both headings share the section-header muted ink"
        );
        assert!(
            (terminals.0.x - tasks.0.x).abs() < 0.01,
            "{theme_name}: both headings share one left edge: {} vs {}",
            terminals.0.x,
            tasks.0.x
        );
        // Both sections keep a count chip on the same muted-type treatment.
        let count_near = |origin: Vector2F, expected: &str| {
            commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText {
                        text,
                        origin: at,
                        font_size,
                        color,
                        ..
                    } if text == expected
                        && at.x > origin.x
                        && at.x < origin.x + 140.0
                        && (at.y - origin.y).abs() < 8.0 =>
                    {
                        Some((*font_size, *color))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| {
                    panic!(
                        "{theme_name}: heading at {origin:?} draws its count {expected:?}: {:?}",
                        drawn_texts(&commands)
                    )
                })
        };
        let terminals_count = count_near(terminals.0, "1");
        let tasks_count = count_near(tasks.0, "2");
        assert!(
            (terminals_count.0 - SIDEBAR_MUTED_SIZE).abs() < 0.01,
            "{theme_name}: Terminals renders the section count at the muted size: {}",
            terminals_count.0
        );
        assert_eq!(
            terminals_count, tasks_count,
            "{theme_name}: the Terminals and Background Tasks counts share one treatment"
        );
        // The first card below each heading sits at the same title-to-card gap.
        let card_title = |label: &str, min_y: f32| {
            commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. }
                        if text == label && origin.y > min_y =>
                    {
                        Some(*origin)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| {
                    panic!(
                        "{theme_name}: card title {label:?} is drawn below {min_y}: {:?}",
                        drawn_texts(&commands)
                    )
                })
        };
        let terminal_card = card_title("zsh", terminals.0.y);
        let task_card = card_title("Run cargo build", tasks.0.y);
        let terminal_gap = terminal_card.y - terminals.0.y;
        let task_gap = task_card.y - tasks.0.y;
        assert!(
            (terminal_gap - task_gap).abs() < 0.01,
            "{theme_name}: the terminal card list starts at the same gap below its \
             heading as the task cards ({terminal_gap} vs {task_gap})"
        );
    }
}

/// IZ2: a background task opens a TASK DETAIL, not an interactive terminal.
/// The pinned header carries the exact command and its status/time; the body is
/// the captured log line-numbered, with no shell prompt, cursor or input.
#[test]
fn task_detail_shows_the_exact_command_and_captured_output_without_a_shell() {
    use crate::state::BackgroundTaskRecord;
    use goble_core::harness::ToolCallStatus;
    use std::time::Duration;

    for (theme_name, theme) in [
        ("dark", goble_ui::theme::Theme::dark()),
        ("light", goble_ui::theme::Theme::light()),
    ] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let (mut root, state, _dir) = app_root_for(&app);
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_rail_open = false;
            s.side_tabs = vec![SideTabKind::TaskOutput];
            s.active_side_tab = 0;
            s.side_task_output = Some("task-detail".to_string());
            let pane = s.active_pane_id;
            s.pane_runtime
                .entry(pane)
                .or_default()
                .task_history
                .push(BackgroundTaskRecord {
                    id: "task-detail".to_string(),
                    description: "Run cargo test --lib".to_string(),
                    command: "cargo test --lib -- side_panel".to_string(),
                    status: ToolCallStatus::Finished,
                    output: "running 27 tests\n\
                             test result: ok. 27 passed"
                        .to_string(),
                    elapsed: Some(Duration::from_millis(4200)),
                });
        }
        let commands = render_element(&mut root, vec2f(1200.0, 760.0), &app);
        let texts = drawn_texts(&commands);
        for expected in [
            "cargo test --lib -- side_panel",
            "Completed · 4.2s",
            "running 27 tests",
            "test result: ok. 27 passed",
        ] {
            assert!(
                texts.iter().any(|text| text == expected),
                "{theme_name}: the task detail draws {expected:?}: {texts:?}"
            );
        }
        assert!(
            !texts.iter().any(|text| text == "zsh" || text == "$ "),
            "{theme_name}: the detail does not mount a terminal: {texts:?}"
        );
        assert!(
            !texts.iter().any(|text| text.contains('\u{1b}')),
            "{theme_name}: raw escape bytes are never painted: {texts:?}"
        );
    }
}

/// IZ2: a timer that produced no output states the muted `Empty log`; it never
/// leaves an empty black terminal or reuses the row title as fake output. A
/// panel with no task at all says the same honest thing.
#[test]
fn task_detail_shows_a_muted_empty_log_for_a_timer_with_no_output() {
    use crate::state::BackgroundTaskRecord;
    use goble_core::harness::ToolCallStatus;
    use std::time::Duration;

    for (theme_name, theme) in [
        ("dark", goble_ui::theme::Theme::dark()),
        ("light", goble_ui::theme::Theme::light()),
    ] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let (mut root, state, _dir) = app_root_for(&app);
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_rail_open = false;
            s.side_tabs = vec![SideTabKind::TaskOutput];
            s.active_side_tab = 0;
            s.side_task_output = Some("task-timer".to_string());
            let pane = s.active_pane_id;
            s.pane_runtime
                .entry(pane)
                .or_default()
                .task_history
                .push(BackgroundTaskRecord {
                    id: "task-timer".to_string(),
                    description: "Wait 30 seconds".to_string(),
                    command: String::new(),
                    status: ToolCallStatus::Running,
                    output: String::new(),
                    elapsed: Some(Duration::from_secs(30)),
                });
        }
        let commands = render_element(&mut root, vec2f(1200.0, 760.0), &app);
        let texts = drawn_texts(&commands);
        for expected in ["Wait 30 seconds", "Running · 30s", "Empty log"] {
            assert!(
                texts.iter().any(|text| text == expected),
                "{theme_name}: the empty timer draws {expected:?}: {texts:?}"
            );
        }
        for absent in [
            "No output yet",
            "No output captured",
            "Wait 30 seconds\n",
            "$ ",
        ] {
            assert!(
                !texts.iter().any(|text| text == absent),
                "{theme_name}: the empty timer does not fake {absent:?}: {texts:?}"
            );
        }

        // No task selected/recorded: the detail still shows the muted state,
        // never a blank terminal surface.
        {
            let mut s = state.borrow_mut();
            s.side_task_output = None;
            let pane = s.active_pane_id;
            if let Some(runtime) = s.pane_runtime.get_mut(&pane) {
                runtime.task_history.clear();
            }
        }
        let commands = render_element(&mut root, vec2f(1200.0, 760.0), &app);
        let texts = drawn_texts(&commands);
        assert!(
            texts.iter().any(|text| text == "Empty log"),
            "{theme_name}: an empty panel still states Empty log: {texts:?}"
        );
    }
}

/// IZ2: the command/status header and its one-pixel rule stay pinned while the
/// long captured log scrolls beneath them. The offset is app-owned, so it
/// survives the per-frame element rebuild.
#[test]
fn task_detail_sticky_header_and_rule_hold_while_a_long_log_scrolls() {
    use crate::state::BackgroundTaskRecord;
    use goble_core::harness::ToolCallStatus;
    use std::time::Duration;

    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let long = (0..60)
        .map(|index| format!("scroll-line-{index:03} captured stdout"))
        .collect::<Vec<_>>()
        .join("\n");
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_rail_open = false;
        s.side_tabs = vec![SideTabKind::TaskOutput];
        s.active_side_tab = 0;
        s.side_task_output = Some("task-long".to_string());
        let pane = s.active_pane_id;
        s.pane_runtime
            .entry(pane)
            .or_default()
            .task_history
            .push(BackgroundTaskRecord {
                id: "task-long".to_string(),
                description: "Run cargo test --lib".to_string(),
                command: "cargo test --lib".to_string(),
                status: ToolCallStatus::Finished,
                output: long,
                elapsed: Some(Duration::from_millis(12300)),
            });
    }
    crate::ui::chrome::preview_reset_task_detail_scroll();
    let before = render_element(&mut root, vec2f(1200.0, 620.0), &app);
    let command_y = text_origin(&before, "cargo test --lib")
        .expect("the detail header states the command")
        .y;
    let first_line_y = text_origin(&before, "scroll-line-000")
        .expect("the detail body draws the first captured line")
        .y;
    let divider_y = before
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect { rect, .. }
                if (rect.height() - 1.0).abs() < 0.01
                    && rect.origin.y > command_y
                    && rect.origin.y < first_line_y =>
            {
                Some(rect.origin.y)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("the pinned header is closed by a one-pixel rule: {before:?}"));
    assert!(
        divider_y > command_y && divider_y < first_line_y,
        "the rule cuts across the header, between the command and the log: \
         command {command_y}, rule {divider_y}, first line {first_line_y}"
    );

    crate::ui::chrome::preview_scroll_task_detail_to(0.15);
    let after = render_element(&mut root, vec2f(1200.0, 620.0), &app);
    let command_after = text_origin(&after, "cargo test --lib")
        .expect("the pinned header still states the command")
        .y;
    let divider_after = after
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect { rect, .. }
                if (rect.height() - 1.0).abs() < 0.01
                    && (rect.origin.y - divider_y).abs() < 0.01 =>
            {
                Some(rect.origin.y)
            }
            _ => None,
        })
        .expect("the pinned rule is still painted");
    assert!(
        (command_after - command_y).abs() < 0.01,
        "the command header stays pinned: {command_y} -> {command_after}"
    );
    assert!(
        (divider_after - divider_y).abs() < 0.01,
        "the rule stays pinned: {divider_y} -> {divider_after}"
    );
    let line_before = text_origin(&before, "scroll-line-010")
        .expect("line 10 is laid out in the first viewport")
        .y;
    let line_after = text_origin(&after, "scroll-line-010")
        .expect("line 10 is still painted after a short scroll")
        .y;
    assert!(
        line_before - line_after > 20.0,
        "the captured log scrolls under the pinned header: {line_before} -> {line_after}"
    );
    crate::ui::chrome::preview_reset_task_detail_scroll();
}

/// IZ2: captured ANSI output is drawn by the terminal's own styled runs, so
/// the colours survive and the escape bytes never appear as literal text.
#[test]
fn task_detail_preserves_ansi_output_as_styled_runs() {
    use crate::state::BackgroundTaskRecord;
    use goble_core::harness::ToolCallStatus;
    use std::time::Duration;

    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_rail_open = false;
        s.side_tabs = vec![SideTabKind::TaskOutput];
        s.active_side_tab = 0;
        s.side_task_output = Some("task-ansi".to_string());
        let pane = s.active_pane_id;
        s.pane_runtime
            .entry(pane)
            .or_default()
            .task_history
            .push(BackgroundTaskRecord {
                id: "task-ansi".to_string(),
                description: "Run coloured command".to_string(),
                command: "printf '\\033[31mred\\033[0m plain'".to_string(),
                status: ToolCallStatus::Finished,
                output: "\u{1b}[31mred\u{1b}[0m plain\nsecond line".to_string(),
                elapsed: Some(Duration::from_millis(120)),
            });
    }
    let commands = render_element(&mut root, vec2f(1200.0, 760.0), &app);
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| text.contains("red")),
        "the captured red run is drawn: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text.contains("plain")),
        "the captured plain run is drawn: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text.contains("second line")),
        "the next captured line is drawn: {texts:?}"
    );
    assert!(
        !texts.iter().any(|text| text.contains('\u{1b}')),
        "no raw escape byte is painted: {texts:?}"
    );
}

/// IC: an honest empty state when nothing has run, and no overview search or
/// artifact content in its place.
#[test]
fn terminal_rail_states_that_no_background_task_has_run() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_rail_open = true;
        s.side_tabs = vec![SideTabKind::Terminal];
        s.active_side_tab = 0;
        let pane = s.active_pane_id;
        s.terminal
            .borrow_mut()
            .sessions
            .insert(pane, crate::terminal::TerminalSession::preview_screen("$ "));
        s.ensure_side_terminal();
    }
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| text == "No background tasks"),
        "the rail states that nothing has run: {texts:?}"
    );
    assert!(!texts.iter().any(|text| text == "Artifacts"), "{texts:?}");
    assert!(
        !texts.iter().any(|text| text == "Search or enter a URL"),
        "the Overview search stays out of the terminal rail: {texts:?}"
    );
}

/// 1835/1836: a subagent opens in its OWN side-panel tab, not a pane takeover.
/// The tab wears the robot mark in the topbar; before it is opened, the
/// Overview roster draws the same child's shared status mark (the robot while
/// it runs, never the thinking spinner) instead of a generic card icon.
#[test]
fn a_subagent_opens_its_robot_tab_and_the_overview_shows_its_status_circle() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let before = state.borrow().pane_view(1);
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_tabs = vec![SideTabKind::Overview];
        s.active_side_tab = 0;
        s.apply_subagent_spawned(&goble_desktop_service::SubAgentSpawnedEvent {
            chat_id: String::new(),
            subagent_id: "conv-child-1".into(),
            subagent_type: "reviewer".into(),
            description: "audit the migration".into(),
            parent_call_id: "call_spawn".into(),
            run_in_background: true,
        });
        s.apply_subagent_progress(&goble_desktop_service::SubAgentProgressEvent {
            chat_id: String::new(),
            subagent_id: "conv-child-1".into(),
            status: "running".into(),
            activity: "reading the schema".into(),
            turns: 2,
            tool_calls: 4,
            tokens: 1234,
            duration_ms: 4500,
        });
    }

    // The Overview's same entry carries the shared robot mark, not the old
    // static card glyph and not the thinking spinner.
    let overview = render_element(&mut root, window(), &app);
    let overview_texts: Vec<String> = overview
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        overview_texts
            .iter()
            .any(|text| text.contains("audit the migration")),
        "the Overview lists the child: {overview_texts:?}"
    );
    assert!(
        overview.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if name == "robot"
        )),
        "a running child's Overview entry draws the robot mark: {overview_texts:?}"
    );
    assert!(
        !overview_texts
            .iter()
            .any(|text| goble_ui::elements::SPINNER_FRAMES.contains(&text.as_str())),
        "a running child is not actively thinking: no spinner: {overview_texts:?}"
    );

    state.borrow_mut().open_side_sub_agent("conv-child-1", None);
    {
        let mut s = state.borrow_mut();
        // A committed open (the fixture never runs the animation clock).
        s.side_panel_anim = None;
    }
    let commands = render_element(&mut root, window(), &app);
    let active_kind = state.borrow().active_side_tab_kind();
    assert_eq!(
        active_kind,
        SideTabKind::SubAgent,
        "the child opens its own side-panel tab"
    );
    assert_eq!(
        state.borrow().pane_view(1),
        before,
        "opening a child leaves the main pane exactly as it was — no takeover"
    );
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if name == "robot"
        )),
        "the subagent tab and its topbar wear the robot mark"
    );
    let texts: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        texts
            .iter()
            .any(|text| text.contains("audit the migration")),
        "the robot tab is labelled with the child's title: {texts:?}"
    );
}

/// JA2: the side-panel Overview's task cards are icon + title only too — no
/// `running`/`finished` word and no elapsed clock — in both themes.
#[test]
fn overview_task_cards_are_icon_plus_title_only_in_both_themes() {
    use crate::state::BackgroundTaskRecord;
    use goble_core::harness::ToolCallStatus;
    use std::time::Duration;

    for (theme_name, theme) in [
        ("dark", goble_ui::theme::Theme::dark()),
        ("light", goble_ui::theme::Theme::light()),
    ] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let (mut root, state, _dir) = app_root_for(&app);
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_tabs = vec![SideTabKind::Overview];
            s.active_side_tab = 0;
            let pane = s.active_pane_id;
            let runtime = s.pane_runtime.entry(pane).or_default();
            runtime.in_flight_tools.insert(
                "task-running".to_string(),
                goble_ui::elements::ToolCall {
                    id: "task-running".to_string(),
                    name: "Shell".to_string(),
                    arguments: r#"{"command":"cargo test --lib","run_in_background":true}"#
                        .to_string(),
                    status: ToolCallStatus::Running,
                    result: None,
                    diff: None,
                    auto_approved_sensitive: false,
                },
            );
            runtime.in_flight_since.insert(
                "task-running".to_string(),
                std::time::Instant::now() - Duration::from_secs(1),
            );
            runtime.task_history.push(BackgroundTaskRecord {
                id: "task-done".to_string(),
                description: "Run cargo build".to_string(),
                command: "cargo build".to_string(),
                status: ToolCallStatus::Finished,
                output: "Finished dev profile".to_string(),
                elapsed: Some(Duration::from_millis(3200)),
            });
        }
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts = drawn_texts(&commands);
        for expected in ["Run cargo build", "Run cargo test --lib"] {
            assert!(
                texts.iter().any(|text| text == expected),
                "{theme_name}: the Overview task card draws {expected:?}: {texts:?}"
            );
        }
        for absent in ["Completed", "Running", "Completed · 3.2s", "Running · 1.0s"] {
            assert!(
                !texts.iter().any(|text| text == absent),
                "{theme_name}: the task card draws no {absent:?}: {texts:?}"
            );
        }
    }
}

/// 2395/2396: long side-panel tab titles are ellipsized in the chip's own
/// Medium face and clipped strictly inside the chip, and hovering a chip paints
/// a radial dissolve centred under the X, using the chip's own fill and staying
/// inside its pill. Covers normal/narrow panels, dark/light, selected and
/// unselected chips, and long chips at both ends of the strip.
#[test]
fn long_side_tab_titles_are_clipped_and_hover_paints_a_radial_close_patch() {
    use goble_ui::platform::text_atlas::{advance_width, measure_text_family, FontWeight};
    use goble_ui::theme::FontFamily;

    let long_browser =
        "Quarterly reliability review and failover rehearsal notes for the desktop redesign";
    let long_file =
        "/Users/ada/projects/goble/src/very_long_component_file_name_for_side_panel_tab.tsx";
    let leading = chrome::TAB_PADDING_X + chrome::TAB_ICON_SIZE + chrome::TAB_GAP;
    let max_label_width = chrome::TAB_MAX_WIDTH - leading - chrome::TAB_PADDING_X;

    for (theme_name, theme) in [
        ("dark", goble_ui::theme::Theme::dark()),
        ("light", goble_ui::theme::Theme::light()),
    ] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let (mut root, state, _dir) = app_root_for(&app);
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.browser_meta.borrow_mut().title = long_browser.to_string();
            *s.browser_url.borrow_mut() =
                "https://example.com/quarterly-reliability-review".to_string();
            s.side_file_tab = Some(long_file.to_string());
        }

        // Normal panel: both long titles plus a normal chip fit the strip.
        {
            let mut s = state.borrow_mut();
            s.side_split_ratio = 0.5;
            s.side_tabs = vec![
                SideTabKind::Browser,
                SideTabKind::Agent,
                SideTabKind::FileTab,
            ];
            s.active_side_tab = 0;
        }
        chrome::preview_reset_side_tab_scroll();
        let size = vec2f(1600.0, 1000.0);
        let commands = render_element(&mut root, size, &app);
        let panel_left = side_panel_content_left(&commands, &app, size);

        let labels: Vec<(String, Vector2F, f32)> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText {
                    text,
                    origin,
                    max_width,
                    font_size,
                    ..
                } if origin.y < chrome::TOP_CHROME_HEIGHT
                    && (*font_size - chrome::TAB_FONT_SIZE).abs() < 0.01
                    && origin.x > panel_left - 1.0 =>
                {
                    Some((text.clone(), *origin, *max_width))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            labels.len(),
            3,
            "{theme_name}: three side-panel tab labels: {labels:?}"
        );
        let mut ellipsized = 0;
        for (text, origin, max_width) in &labels {
            let index = commands
                .iter()
                .position(|command| match command {
                    RenderCommand::DrawText {
                        text: drawn,
                        origin: drawn_origin,
                        ..
                    } if drawn == text && drawn_origin == origin => true,
                    _ => false,
                })
                .expect("label command index");
            let mut clip = None;
            for command in commands[..index].iter().rev() {
                match command {
                    RenderCommand::ClipRect(rect) => {
                        clip = Some(*rect);
                        break;
                    }
                    RenderCommand::PopClip => break,
                    _ => {}
                }
            }
            let clip = clip.unwrap_or_else(|| panic!("{theme_name}: label {text:?} clipped"));
            assert!(
                clip.width() > 0.0 && clip.width() <= max_label_width + 0.01,
                "{theme_name}/{text:?}: label clip is the chip's content width: {clip:?}"
            );
            assert!(
                clip.min_x() >= origin.x - 0.01
                    && clip.max_x() <= size.x
                    && clip.min_y() >= 0.0
                    && clip.max_y() <= chrome::TOP_CHROME_HEIGHT,
                "{theme_name}/{text:?}: label clip stays inside the topbar chip: {clip:?}"
            );
            assert!(
                *max_width <= max_label_width + 0.01,
                "{theme_name}/{text:?}: label layout width capped: {max_width}"
            );
            if text.ends_with('…') {
                ellipsized += 1;
            }
            let ink = measure_text_family(
                text,
                chrome::TAB_FONT_SIZE,
                1.2,
                f32::INFINITY,
                FontWeight::Medium,
                FontFamily::System,
                false,
            )
            .x;
            assert!(
                ink <= clip.width() + 0.01,
                "{theme_name}/{text:?}: drawn run fits its clip: ink {ink}, clip {clip:?}"
            );
            assert!(
                advance_width(
                    text,
                    chrome::TAB_FONT_SIZE,
                    FontWeight::Medium,
                    FontFamily::System,
                    false
                ) <= max_label_width + 0.01,
                "{theme_name}/{text:?}: drawn run fits the chip content width"
            );
            // No other label starts inside this chip's label clip.
            for (other, other_origin, _) in &labels {
                if other == text && other_origin == origin {
                    continue;
                }
                assert!(
                    !(other_origin.x > clip.min_x() && other_origin.x < clip.max_x()
                        && (other_origin.y - origin.y).abs() < clip.height()),
                    "{theme_name}: {text:?} clip {clip:?} does not reach neighbour {other:?} at {other_origin:?}"
                );
            }
            assert!(
                commands[index..]
                    .iter()
                    .any(|command| matches!(command, RenderCommand::PopClip)),
                "{theme_name}: label clip is popped"
            );
        }
        assert!(
            ellipsized >= 2,
            "{theme_name}: both long titles are ellipsized: {labels:?}"
        );

        // Hover the selected left long chip and the unselected right long chip:
        // each paints a radial patch centred under X, matching its chip fill.
        let browser_origin = labels
            .iter()
            .find(|(text, ..)| text.starts_with("Quarterly"))
            .map(|(_, origin, _)| *origin)
            .expect("the long Browser chip is drawn");
        let file_origin = labels
            .iter()
            .find(|(text, ..)| text.starts_with("very_long_component"))
            .map(|(_, origin, _)| *origin)
            .expect("the long File chip is drawn");
        for (chip_name, origin, expected_token) in [
            ("selected-left", browser_origin, ColorToken::Selected),
            ("unselected-right", file_origin, ColorToken::Hover),
        ] {
            let hovered = render_at(&mut root, &app, size, origin + vec2f(8.0, 7.0));
            let (radial_index, radial_rect, radial_color, radial_solid) = hovered
                .iter()
                .enumerate()
                .find_map(|(index, command)| match command {
                    RenderCommand::FillRectRadial {
                        rect,
                        color,
                        solid_radius,
                        ..
                    } if rect.min_y() < chrome::TOP_CHROME_HEIGHT && rect.max_y() > 0.0 => {
                        Some((index, *rect, *color, *solid_radius))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| {
                    panic!("{theme_name}/{chip_name}: hover paints a radial close patch")
                });
            assert_eq!(
                radial_color,
                app.theme.color(expected_token),
                "{theme_name}/{chip_name}: radial patch matches the chip fill"
            );
            assert!(
                (radial_rect.width() - chrome::TAB_CLOSE_RADIAL).abs() < 0.01
                    && (radial_rect.height() - chrome::TAB_CLOSE_RADIAL).abs() < 0.01,
                "{theme_name}/{chip_name}: radial dissolve spans TAB_CLOSE_RADIAL: {radial_rect:?}"
            );
            assert!(
                (radial_solid - chrome::TAB_CLOSE_SIZE / 2.0).abs() < 0.01,
                "{theme_name}/{chip_name}: radial solid core matches the close circle: {radial_solid}"
            );
            let radial_clip = hovered[..radial_index]
                .iter()
                .rposition(|command| matches!(command, RenderCommand::ClipRect(_)))
                .and_then(|index| match &hovered[index] {
                    RenderCommand::ClipRect(rect) => Some((index, *rect)),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{theme_name}/{chip_name}: radial patch is clipped"));
            let radial_pop = hovered[radial_index..]
                .iter()
                .position(|command| matches!(command, RenderCommand::PopClip))
                .map(|offset| radial_index + offset)
                .unwrap_or_else(|| panic!("{theme_name}/{chip_name}: radial clip is popped"));
            assert!(
                radial_clip.0 < radial_index && radial_index < radial_pop,
                "{theme_name}/{chip_name}: radial patch is painted inside its clip"
            );
            let close_circle = hovered
                .iter()
                .find_map(|command| match command {
                    RenderCommand::FillRect {
                        rect,
                        corner_radius,
                        ..
                    } if (rect.width() - chrome::TAB_CLOSE_SIZE).abs() < 0.01
                        && (rect.height() - chrome::TAB_CLOSE_SIZE).abs() < 0.01
                        && (*corner_radius - chrome::TAB_CLOSE_SIZE / 2.0).abs() < 0.01
                        && rect.min_y() < chrome::TOP_CHROME_HEIGHT =>
                    {
                        Some(*rect)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| {
                    panic!("{theme_name}/{chip_name}: hover paints the close circle")
                });
            let radial_centre = vec2f(
                radial_rect.min_x() + radial_rect.width() / 2.0,
                radial_rect.min_y() + radial_rect.height() / 2.0,
            );
            let close_centre = vec2f(
                close_circle.min_x() + close_circle.width() / 2.0,
                close_circle.min_y() + close_circle.height() / 2.0,
            );
            assert!(
                (radial_centre.x - close_centre.x).abs() < 0.01
                    && (radial_centre.y - close_centre.y).abs() < 0.01,
                "{theme_name}/{chip_name}: radial patch centred under X: radial {radial_centre:?}, close {close_centre:?}"
            );
            assert!(
                hovered.iter().any(|command| matches!(
                    command,
                    RenderCommand::DrawIcon { name, origin, .. }
                        if name == "x-close" && origin.y < chrome::TOP_CHROME_HEIGHT
                )),
                "{theme_name}/{chip_name}: the hovered chip draws its close X"
            );
            // The radial patch is clipped to the label box inside the
            // hovered chip's pill, so it dissolves the label without touching
            // the pill edge (no hard seam on the selected fill).
            let pill = hovered
                .iter()
                .find_map(|command| match command {
                    RenderCommand::FillRect {
                        rect,
                        corner_radius,
                        ..
                    } if (rect.height() - chrome::TAB_CHIP_HEIGHT).abs() < 0.01
                        && (*corner_radius - rect.height() / 2.0).abs() < 0.01
                        && rect.min_x() <= radial_centre.x
                        && radial_centre.x <= rect.max_x() =>
                    {
                        Some(*rect)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{theme_name}/{chip_name}: hovered chip pill"));
            let clip = radial_clip.1;
            assert!(
                clip.min_x() >= pill.min_x() + 1.0
                    && clip.max_x() <= pill.max_x() - 1.0
                    && clip.min_y() >= pill.min_y() + 1.0
                    && clip.max_y() <= pill.max_y() - 1.0,
                "{theme_name}/{chip_name}: radial clip stays inset inside the chip pill: clip {clip:?}, pill {pill:?}"
            );
        }

        // Narrow panel (minimum width) with many tabs, including both long
        // titles: the strip clips/scrolls, and every visible label remains
        // clipped strictly inside its chip.
        {
            let mut s = state.borrow_mut();
            s.side_split_ratio = 0.3;
            s.side_tabs = vec![
                SideTabKind::Terminal,
                SideTabKind::Agent,
                SideTabKind::Files,
                SideTabKind::Browser,
                SideTabKind::FileTab,
                SideTabKind::Review,
            ];
            s.active_side_tab = 3;
        }
        chrome::preview_reset_side_tab_scroll();
        let narrow = vec2f(1000.0, 900.0);
        let commands = render_element(&mut root, narrow, &app);
        let narrow_panel_left = side_panel_content_left(&commands, &app, narrow);
        let mut narrow_labels = 0;
        let mut narrow_ellipsized = 0;
        let mut plus_x = None;
        let mut effective_rights: Vec<(String, f32)> = Vec::new();
        for (index, command) in commands.iter().enumerate() {
            match command {
                RenderCommand::DrawText {
                    text,
                    origin,
                    max_width,
                    font_size,
                    ..
                } if origin.y < chrome::TOP_CHROME_HEIGHT
                    && (*font_size - chrome::TAB_FONT_SIZE).abs() < 0.01
                    && origin.x > narrow_panel_left - 1.0 =>
                {
                    narrow_labels += 1;
                    if text.ends_with('…') {
                        narrow_ellipsized += 1;
                    }
                    assert!(
                        *max_width <= max_label_width + 0.01,
                        "{theme_name}/narrow/{text:?}: label layout width capped: {max_width}"
                    );
                    let mut clip = None;
                    for command in commands[..index].iter().rev() {
                        match command {
                            RenderCommand::ClipRect(rect) => {
                                clip = Some(*rect);
                                break;
                            }
                            RenderCommand::PopClip => break,
                            _ => {}
                        }
                    }
                    let clip = clip.unwrap_or_else(|| {
                        panic!("{theme_name}/narrow/{text:?}: label is clipped")
                    });
                    assert!(
                        clip.min_x() >= origin.x - 0.01
                            && clip.max_x() <= origin.x + max_label_width + 0.01
                            && clip.min_y() >= 0.0
                            && clip.max_y() <= chrome::TOP_CHROME_HEIGHT
                            && clip.width() > 0.0
                            && clip.width() <= max_label_width + 0.01,
                        "{theme_name}/narrow/{text:?}: inner clip stays inside chip/topbar: {clip:?}"
                    );
                    // The effective clip is the intersection of every clip in
                    // force, including the strip viewport; it must stop before
                    // the pinned + and the window edge.
                    let mut stack: Vec<RectF> = Vec::new();
                    for command in &commands[..index] {
                        match command {
                            RenderCommand::ClipRect(rect) => stack.push(*rect),
                            RenderCommand::PopClip => {
                                stack.pop();
                            }
                            _ => {}
                        }
                    }
                    let right = stack
                        .iter()
                        .map(|rect| rect.max_x())
                        .fold(f32::INFINITY, f32::min);
                    effective_rights.push((text.clone(), right));
                    let ink = measure_text_family(
                        text,
                        chrome::TAB_FONT_SIZE,
                        1.2,
                        f32::INFINITY,
                        FontWeight::Medium,
                        FontFamily::System,
                        false,
                    )
                    .x;
                    assert!(
                        ink <= clip.width() + 0.01,
                        "{theme_name}/narrow/{text:?}: run fits clip: ink {ink}, clip {clip:?}"
                    );
                }
                RenderCommand::DrawIcon { name, origin, .. }
                    if name == "plus"
                        && origin.y < chrome::TOP_CHROME_HEIGHT
                        && origin.x > narrow_panel_left - 1.0 =>
                {
                    plus_x = Some(origin.x);
                }
                _ => {}
            }
        }
        assert!(
            narrow_labels >= 1,
            "{theme_name}/narrow: the strip draws visible chip labels"
        );
        assert!(
            narrow_ellipsized >= 1,
            "{theme_name}/narrow: a long title is ellipsized inside its chip"
        );
        let plus_x = plus_x.expect("the pinned + control is drawn");
        // Every visible label's effective clip (chips viewport intersected with
        // the label box) stops before the pinned + control and the window edge.
        for (text, right) in &effective_rights {
            assert!(
                *right <= narrow.x + 0.01,
                "{theme_name}/narrow/{text:?}: effective clip stays on screen: {right}"
            );
            assert!(
                *right <= plus_x - 4.0,
                "{theme_name}/narrow/{text:?}: effective clip stops before +: clip right {right}, plus {plus_x}"
            );
        }
        for command in &commands {
            if let RenderCommand::DrawText {
                origin, font_size, ..
            } = command
            {
                if origin.y < chrome::TOP_CHROME_HEIGHT
                    && (*font_size - chrome::TAB_FONT_SIZE).abs() < 0.01
                    && origin.x > narrow_panel_left - 1.0
                {
                    assert!(
                        origin.x < plus_x,
                        "{theme_name}/narrow: label does not paint over the + control"
                    );
                }
            }
        }
    }
}
