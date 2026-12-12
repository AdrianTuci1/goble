use super::helpers::*;
use super::*;

/// The drag math lives in the app: symmetric about the centre, with the
/// same `resolve_content_width` the lane lays out with, and it writes only
/// the dragged pane's preference.
#[test]
fn the_lane_drag_is_symmetric_per_pane_and_clamped() {
    let state = Rc::new(RefCell::new(UiState::mock()));
    let actions = lane_actions(&state);
    let pref = |pane: u64| state.borrow().content_lane_prefs.get(&pane).copied();

    // Pane 7, right edge, column 1600, content 920: 50 px outward widens
    // by 100.
    (actions.on_content_lane_drag_start.borrow_mut())(7, 1289.0, LaneEdge::Right, 920.0, 1600.0);
    {
        let s = state.borrow();
        assert!(
            s.content_lane_dragging,
            "a press on the handle starts the drag"
        );
        assert_eq!(s.content_lane_drag_pane, Some(7), "the drag names its pane");
        assert_eq!(s.content_lane_drag_edge, Some(LaneEdge::Right));
    }
    (actions.on_content_lane_drag_move.borrow_mut())(1339.0);
    assert_eq!(pref(7), Some(1020.0));
    assert_eq!(pref(8), None, "another pane's width is never touched");
    // Past the margin budget: the pane's column margin wins.
    (actions.on_content_lane_drag_move.borrow_mut())(1800.0);
    assert_eq!(pref(7), Some(1424.0));
    // Past the floor: 640 wins.
    (actions.on_content_lane_drag_move.borrow_mut())(100.0);
    assert_eq!(pref(7), Some(640.0));
    (actions.on_content_lane_drag_end.borrow_mut())();
    {
        let s = state.borrow();
        assert_eq!(
            s.content_lane_prefs.get(&7),
            Some(&640.0),
            "the last resolved width is the committed preference"
        );
        assert!(!s.content_lane_dragging && s.content_lane_drag_pane.is_none());
        assert_eq!(s.content_lane_drag_edge, None);
    }

    // The left edge is mirrored: outward is pointer-left. Pane 8's drag
    // leaves pane 7's committed width alone.
    (actions.on_content_lane_drag_start.borrow_mut())(8, 311.0, LaneEdge::Left, 920.0, 1600.0);
    (actions.on_content_lane_drag_move.borrow_mut())(261.0);
    assert_eq!(
        pref(8),
        Some(1020.0),
        "dragging the left edge left widens, like the right edge right"
    );
    assert_eq!(pref(7), Some(640.0), "the sibling pane keeps its own width");
    (actions.on_content_lane_drag_move.borrow_mut())(411.0);
    assert_eq!(
        pref(8),
        Some(720.0),
        "dragging the left edge inward narrows"
    );
    (actions.on_content_lane_drag_end.borrow_mut())();

    // A narrow column is a full-width pass-through whatever is dragged.
    (actions.on_content_lane_drag_start.borrow_mut())(7, 400.0, LaneEdge::Right, 800.0, 800.0);
    (actions.on_content_lane_drag_move.borrow_mut())(500.0);
    assert_eq!(pref(7), Some(800.0), "a narrow lane stays full width");
    (actions.on_content_lane_drag_end.borrow_mut())();
}

/// A drag in one pane resizes only that pane: with two panes carrying
/// DIFFERENT committed widths, the sibling's content column is
/// byte-identical before and after the drag.
#[test]
fn a_lane_drag_resizes_only_the_pane_it_is_in() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    install_two_panes(&state, 0.6);
    let size = vec2f(2600.0, 900.0);
    // Learn each pane's width first, then give the two panes different
    // committed widths (844 and 680) — the shape the owner drags in.
    let commands = render_element(&mut root, size, &app);
    let frames = pane_frames(&state);
    assert_eq!(frames.len(), 2);
    let expected_left = lane_column(frames[0].width(), None).1;
    let expected_right = lane_column(frames[1].width(), None).1;
    {
        let mut s = state.borrow_mut();
        s.content_lane_prefs.insert(7, expected_left - 34.0);
        s.content_lane_prefs.insert(8, expected_right);
    }
    let commands = render_element(&mut root, size, &app);
    let frames = pane_frames(&state);
    let before_left = content_column(&commands, &app, frames[0]);
    let before_right = content_column(&commands, &app, frames[1]);
    assert!(
        (before_left.width() - (expected_left - 34.0)).abs() < 0.5,
        "the left pane starts on its own committed width: {before_left:?}"
    );
    assert!(
        (before_right.width() - expected_right).abs() < 0.5,
        "the right pane starts on its own (different) committed width: {before_right:?}"
    );

    // The LEFT pane's right strip: 24 px outside its content column, 10 px
    // wide, under the pane header.
    let column_right =
        frames[0].min_x() + (frames[0].width() - before_left.width()) / 2.0 + before_left.width();
    let press = vec2f(column_right + 24.0 + 5.0, 400.0);
    let mut ctx = EventContext::default();
    assert!(
        root.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: press,
                button: 0,
            },
            &mut ctx,
            &app,
        ),
        "the press lands on the left pane's invisible edge"
    );
    {
        let s = state.borrow();
        assert_eq!(
            s.active_pane_id, 7,
            "the press focuses the pane it lands in"
        );
        assert_eq!(
            s.content_lane_drag_pane,
            Some(7),
            "only the left pane owns the drag"
        );
        let left = s
            .content_lane_prefs
            .get(&7)
            .copied()
            .expect("the dragged pane freezes its width");
        assert!(
            (left - (expected_left - 34.0)).abs() < 0.5,
            "frozen at the pane's committed width: {left}"
        );
        assert_eq!(
            s.content_lane_prefs.get(&8),
            Some(&expected_right),
            "the right pane keeps its own committed width"
        );
    }

    // 50 px outward widens the left pane's content by 2*50 = 100.
    let moved = vec2f(press.x + 50.0, 400.0);
    assert!(root.dispatch_event(
        &DispatchedEvent::MouseMove { position: moved },
        &mut ctx,
        &app,
    ));
    let dragged = resolve_content_width(frames[0].width(), Some(expected_left - 34.0 + 100.0));
    {
        let s = state.borrow();
        let left = s.content_lane_prefs.get(&7).copied().unwrap();
        assert!(
            (left - dragged).abs() < 0.5,
            "the left pane follows the pointer: {left} against {dragged}"
        );
        assert_eq!(
            s.content_lane_prefs.get(&8),
            Some(&expected_right),
            "the right pane's committed width is untouched"
        );
    }
    assert!(root.dispatch_event(
        &DispatchedEvent::MouseUp {
            position: moved,
            button: 0,
        },
        &mut ctx,
        &app,
    ));
    {
        let s = state.borrow();
        assert!(!s.content_lane_dragging && s.content_lane_drag_pane.is_none());
        assert!((s.content_lane_prefs.get(&7).copied().unwrap() - dragged).abs() < 0.5);
    }

    // The next frame lays the left pane out at the committed width; the
    // right pane's content column is exactly where it was.
    let commands = render_element(&mut root, size, &app);
    let frames = pane_frames(&state);
    let left = content_column(&commands, &app, frames[0]);
    let right = content_column(&commands, &app, frames[1]);
    assert!(
        (left.width() - dragged).abs() < 0.5,
        "the dragged pane's content follows its preference: {left:?} against {dragged}"
    );
    assert!(
        left.width() > before_left.width() + 99.0,
        "the dragged pane widened: {left:?} against {before_left:?}"
    );
    assert_eq!(
        right, before_right,
        "the sibling pane's content column did not move or change size"
    );
    assert!((right.width() - expected_right).abs() < 0.5);
}

/// Grabbing a pane's handle and letting go without moving anything does not
/// switch that pane from its ratio to a committed preference (and never
/// touches a sibling's).
#[test]
fn a_lane_click_without_motion_leaves_the_panes_ratio_alone() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    install_two_panes(&state, 0.6);
    let commands = render_element(&mut root, vec2f(2600.0, 900.0), &app);
    let frames = pane_frames(&state);
    let (gutter, width) = lane_column(frames[0].width(), None);
    let press = vec2f(frames[0].min_x() + gutter + width + 24.0 + 5.0, 400.0);
    let mut ctx = EventContext::default();

    let _ = root.dispatch_event(
        &DispatchedEvent::MouseDown {
            position: press,
            button: 0,
        },
        &mut ctx,
        &app,
    );
    assert!(
        state.borrow().content_lane_prefs.contains_key(&7),
        "the pressed pane freezes its width while held"
    );
    let _ = root.dispatch_event(
        &DispatchedEvent::MouseUp {
            position: press,
            button: 0,
        },
        &mut ctx,
        &app,
    );
    {
        let s = state.borrow();
        assert_eq!(
            s.content_lane_prefs.get(&7),
            None,
            "no motion: the pane's ratio is restored"
        );
        assert_eq!(
            s.content_lane_prefs.get(&8),
            None,
            "the sibling was never touched"
        );
    }
}

/// Below the second breakpoint the secondary surfaces leave the view: the
/// dashboard (which would otherwise replace the panes) and the agent panel
/// sheet are hidden, and the panes with the active one stay.
#[test]
fn the_secondary_panels_leave_the_view_below_the_second_breakpoint() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    install_two_panes(&state, 0.5);
    {
        let mut s = state.borrow_mut();
        s.agent_dashboard.open = true;
        s.right_sidebar_open = true;
    }
    let wide = vec2f(1600.0, 900.0);
    let commands = render_element(&mut root, wide, &app);
    assert!(
        dashboard_drawn(&commands),
        "a wide window keeps the dashboard"
    );
    assert!(!state.borrow().responsive.secondary_hidden);

    let narrow = vec2f(760.0, 900.0);
    let commands = render_element(&mut root, narrow, &app);
    assert!(
        !dashboard_drawn(&commands),
        "below 768 the dashboard leaves the view"
    );
    assert!(state.borrow().responsive.secondary_hidden);
    assert!(
        !state.borrow().responsive.focused_only,
        "two panes still fit 760"
    );
    let frames = pane_frames(&state);
    assert_eq!(
        frames.len(),
        2,
        "the panes and the active one stay: {frames:?}"
    );
    assert!(
        frames.iter().any(|f| {
            let point = vec2f(400.0, 500.0);
            point.x >= f.min_x()
                && point.x <= f.max_x()
                && point.y >= f.min_y()
                && point.y <= f.max_y()
        }),
        "the active pane is visible"
    );

    // Growing restores the secondary surfaces in reverse order: the
    // dashboard comes back with the width.
    let commands = render_element(&mut root, wide, &app);
    assert!(dashboard_drawn(&commands), "growing restores the dashboard");
    assert!(!state.borrow().responsive.secondary_hidden);
}

/// The last responsive step: when even the collapsed window cannot give
/// every pane its minimum width, only the active pane is drawn (over the
/// whole pane area), and the rest restore when the window grows.
#[test]
fn only_the_active_pane_is_drawn_below_the_panes_minimum() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    install_two_panes(&state, 0.5);
    let active = state.borrow().active_pane_id;

    let size = vec2f(700.0, 900.0);
    let _ = render_element(&mut root, size, &app);
    assert!(
        state.borrow().responsive.focused_only,
        "700 cannot give two 360 pt panes their minimum"
    );
    let frames = pane_frames(&state);
    assert_eq!(frames.len(), 1, "only the active pane is drawn: {frames:?}");
    assert!(
        state.borrow().pane_bounds.borrow().contains_key(&active),
        "the active pane is the one kept"
    );
    assert_eq!(frames[0].min_x(), first_card_left());

    let _ = render_element(&mut root, vec2f(900.0, 900.0), &app);
    assert!(!state.borrow().responsive.focused_only);
    assert_eq!(pane_frames(&state).len(), 2, "both panes come back");
}

/// A split drag stops at the pane minimum: the dragged pane keeps its 360 pt
/// (the split floor includes the panes' frame gutters) and the neighbour
/// keeps the rest of the pane area.
#[test]
fn a_split_drag_stops_at_the_pane_minimum_width() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    install_two_panes(&state, 0.5);
    let size = vec2f(900.0, 900.0);
    let _ = render_element(&mut root, size, &app);
    let frames = pane_frames(&state);
    assert_eq!(frames.len(), 2);
    let boundary = (frames[0].max_x() + frames[1].min_x()) / 2.0;
    let mid_y = (sheet_top() + size.y) / 2.0;
    let mut ctx = EventContext::default();
    assert!(root.dispatch_event(
        &DispatchedEvent::MouseDown {
            position: vec2f(boundary, mid_y),
            button: 0,
        },
        &mut ctx,
        &app,
    ));
    assert_eq!(state.borrow().dragging_pane_id, Some(9));
    // The drag is live in the tree rebuilt after the press; move the
    // boundary to the window's left edge.
    let _ = render_element(&mut root, size, &app);
    assert!(root.dispatch_event(
        &DispatchedEvent::MouseMove {
            position: vec2f(4.0, mid_y),
        },
        &mut ctx,
        &app,
    ));
    let _ = render_element(&mut root, size, &app);
    let frames = pane_frames(&state);
    assert_eq!(frames.len(), 2);
    assert!(
        frames[0].width() >= crate::state::PANE_MIN_WIDTH - 0.5,
        "the dragged pane stops at its minimum, got {:?}",
        frames[0]
    );
    assert!(
        frames[1].width() > frames[0].width(),
        "the neighbour keeps the rest: {:?}",
        frames[1]
    );
    let _ = root.dispatch_event(
        &DispatchedEvent::MouseUp {
            position: vec2f(4.0, mid_y),
            button: 0,
        },
        &mut ctx,
        &app,
    );
}

/// Dragging the shared boundary writes the side panel's trailing ratio,
/// clamps it to the `0.25..=0.75` range at a wide window, and keeps both
/// panels above their 320 pt minimum when the content area is narrower.
#[test]
fn dragging_the_side_split_changes_and_clamps_the_ratio() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let size = vec2f(1600.0, 900.0);
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_split_ratio = 0.5;
    }
    let commands = render_element(&mut root, size, &app);
    let sheet = workspace_sheet(&commands, &app, size);
    let boundary = sheet.min_x() + sheet.width() * 0.5;
    let mid_y = sheet.min_y() + sheet.height() / 2.0;
    let mut ctx = EventContext::default();
    assert!(root.dispatch_event(
        &DispatchedEvent::MouseDown {
            position: vec2f(boundary, mid_y),
            button: 0,
        },
        &mut ctx,
        &app,
    ));
    assert!(state.borrow().side_split_dragging);
    let _ = render_element(&mut root, size, &app);

    // Far right: the side panel is the trailing share, so it shrinks to
    // its 0.25 floor while the boundary follows the pointer.
    assert!(root.dispatch_event(
        &DispatchedEvent::MouseMove {
            position: vec2f(size.x - 1.0, mid_y),
        },
        &mut ctx,
        &app,
    ));
    assert!(
        (state.borrow().side_split_ratio - 0.25).abs() < 0.001,
        "the right drag clamps at the 0.25 side share, got {}",
        state.borrow().side_split_ratio
    );
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let sheet = workspace_sheet(&commands, &app, size);
    let main = pane_frames(&state)[0];
    assert!(
        (main.width() - sheet.width() * 0.75).abs() < 12.0,
        "the main panel keeps the three-quarter share: {main:?} in {sheet:?}"
    );

    let _ = root.dispatch_event(
        &DispatchedEvent::MouseUp {
            position: vec2f(size.x - 1.0, mid_y),
            button: 0,
        },
        &mut ctx,
        &app,
    );
    assert!(
        !state.borrow().side_split_dragging,
        "mouse up ends the drag"
    );

    // Narrower content: the side share can reach 0.75, but the main panel
    // never falls below 320 pt; dragging left/right hits those bounds.
    let narrow = vec2f(1400.0, 900.0);
    state.borrow_mut().side_split_ratio = 0.5;
    let _ = render_element(&mut root, narrow, &app);
    let commands = render_element(&mut root, narrow, &app);
    let sheet = workspace_sheet(&commands, &app, narrow);
    let main = pane_frames(&state)[0];
    // The invisible grab band is centred on the shared boundary; keep
    // the press inside its 4 pt half-width.
    let boundary = main.max_x() - 1.0;
    let mid_y = main.min_y() + main.height() / 2.0;
    assert!(root.dispatch_event(
        &DispatchedEvent::MouseDown {
            position: vec2f(boundary, mid_y),
            button: 0,
        },
        &mut ctx,
        &app,
    ));
    let _ = render_element(&mut root, narrow, &app);
    assert!(root.dispatch_event(
        &DispatchedEvent::MouseMove {
            position: vec2f(0.0, mid_y),
        },
        &mut ctx,
        &app,
    ));
    assert!(
        state.borrow().side_split_ratio > 0.69,
        "the left drag takes the side panel to its width-aware maximum, got {}",
        state.borrow().side_split_ratio
    );
    let _ = render_element(&mut root, narrow, &app);
    let main = pane_frames(&state)[0];
    assert!(
        main.width() >= 320.0 - 10.0,
        "the main panel holds its 320 pt minimum: {main:?}"
    );
    let min_side = (320.0 / sheet.width()).min(0.75);
    assert!(
        state.borrow().side_split_ratio >= min_side - 0.001,
        "the side panel keeps its minimum too"
    );
}

/// Both panels fill the same sheet height: one top edge, one bottom edge,
/// flush inside the workspace sheet.
#[test]
fn the_side_split_cards_share_one_top_and_bottom() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let size = vec2f(1024.0, 768.0);
    state.borrow_mut().right_sidebar_open = true;
    let commands = render_element(&mut root, size, &app);
    let sheet = workspace_sheet(&commands, &app, size);
    let main = pane_frames(&state)[0];
    let top = main.min_y() - sheet.min_y();
    let bottom = sheet.max_y() - main.max_y();
    assert!(top.abs() < 0.5, "the pane is flush under the topbar: {top}");
    assert!(
        bottom.abs() < 0.5,
        "the pane is flush with the sheet's bottom edge: {bottom}"
    );
}

/// At the default 0.5 ratio the sheet is split in equal halves with no
/// casing at the boundary: the main pane reaches the middle and the panel
/// starts from the same line, both on one surface.
#[test]
fn the_side_split_cards_meet_with_no_gap_at_the_default_ratio() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let size = vec2f(1024.0, 768.0);
    state.borrow_mut().right_sidebar_open = true;
    assert!((state.borrow().side_split_ratio - 0.5).abs() < f32::EPSILON);
    let commands = render_element(&mut root, size, &app);
    let sheet = workspace_sheet(&commands, &app, size);
    let boundary = sheet.min_x() + sheet.width() * 0.5;
    let main = pane_frames(&state)[0];
    assert!(
        (main.max_x() - boundary).abs() < 6.0,
        "the main pane meets the boundary: {main:?} vs {boundary}"
    );
    // The side panel's first row starts to the right of the boundary on the
    // same sheet; no second rounded casing splits it.
    let panel_text = commands.iter().find_map(|command| match command {
        RenderCommand::DrawText { text, origin, .. } if text == "Review" => Some(*origin),
        _ => None,
    });
    let panel_text = panel_text.expect("the Overview rows draw");
    assert!(
        panel_text.x > boundary,
        "the panel content starts right of the boundary: {panel_text:?}"
    );
}
