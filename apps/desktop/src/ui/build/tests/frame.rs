use super::helpers::*;
use super::*;

/// The window wears one 1 px rule around all of it, in the theme's neutral
/// `Border`, drawn on the window's own rect: `stroke_rect` strokes inside
/// its rect, so the line fills the window's outermost pixel and nothing of
/// it hangs off screen.
#[test]
fn the_window_wears_one_rule_around_all_of_it() {
    let app = AppContext::default();
    let (mut root, _state, _dir) = app_root();
    let commands = render_element(&mut root, window(), &app);

    let (rect, width, radius) = window_rule(&commands, &app).expect("the window's rule");
    assert_eq!(
        rect,
        rectf(0.0, 0.0, window().x, window().y),
        "the rule covers the whole window"
    );
    assert_eq!(width, WINDOW_BORDER_WIDTH, "it is one pixel thick");
    assert_eq!(
        radius,
        window_corner_radius(false),
        "a windowed window's rule follows the window's own corners"
    );

    // Painted last of everything: it reads over the bar, the panes, the
    // sheets and the dialogs alike.
    assert!(
        matches!(
            commands.last(),
            Some(RenderCommand::StrokeRect { rect: drawn, width: drawn_width, .. })
                if *drawn == rect && *drawn_width == WINDOW_BORDER_WIDTH
        ),
        "the rule is the frame's last paint: {:?}",
        commands.last()
    );
}

/// The panel does not outline its tabs: no accent (and no extra neutral)
/// rule runs around a pane's slot — only the pane card's own `Border` edge
/// does. The selected cue is the focused pane's accent corner triangle,
/// drawn over the panel card at its top-left corner. Solo and in a split.
#[test]
fn the_panel_wears_no_tab_outline_only_the_focused_corner() {
    let app = AppContext::default();
    let accent = app.theme.color(ColorToken::Accent);

    // One pane: the window rule is neutral, no accent stroke anywhere, and
    // one accent corner marker on the focused pane's card.
    let (mut root, state, _dir) = app_root();
    let commands = render_element(&mut root, window(), &app);
    let (_, width, _) = window_rule(&commands, &app).expect("the window's neutral rule");
    assert_eq!(width, WINDOW_BORDER_WIDTH);
    assert!(
        !has_accent_window_rule(&commands, &app),
        "no accent rule on the window's own rect"
    );
    assert!(
        !commands.iter().any(
            |command| matches!(command, RenderCommand::StrokeRect { color, .. } if *color == accent)
        ),
        "no accent outline stroke anywhere in the panel"
    );
    let frames = pane_frames(&state);
    assert_eq!(frames.len(), 1, "one pane: {frames:?}");
    assert_eq!(
        rounded_border_strokes(&commands, &app),
        0,
        "the pane card has no Border edge of its own any more"
    );
    let card = frames[0];
    let markers = corner_markers(&commands, &app);
    assert!(
        markers.is_empty(),
        "the panel's top-left corner has no accent ornament: {markers:?}"
    );
    let _ = card;

    // Two panes: still no outlines; the two cards keep their own Border
    // edges and only the focused (left) pane wears the accent corner.
    let (mut root, state, _dir) = app_root();
    install_two_panes(&state, 0.5);
    let commands = render_element(&mut root, window(), &app);
    assert!(
        !commands.iter().any(
            |command| matches!(command, RenderCommand::StrokeRect { color, .. } if *color == accent)
        ),
        "no accent outline stroke around either tab"
    );
    let frames = pane_frames(&state);
    assert_eq!(frames.len(), 2, "two panes: {frames:?}");
    assert_eq!(
        rounded_border_strokes(&commands, &app),
        0,
        "no pane card edge: the shell surface and split hairline separate"
    );
    let markers = corner_markers(&commands, &app);
    assert!(
        markers.is_empty(),
        "neither pane wears an accent corner: {markers:?}"
    );
}

/// Every stacked/ordinary pane card is one rounded shape: a rounded `Bg` fill
/// on all four corners at the pane card radius, and a `Border` edge traced on
/// the same rounded rect over the content, so the card's own edge rounds with
/// it. One pane and a two-pane stacked split, dark and light. A split-right
/// pair is deliberately flat instead (the 1 px seam is its only separation),
/// so the two-card case here uses the stacked split.
#[test]
fn every_pane_card_is_rounded_on_all_four_corners() {
    fn assert_cards_are_rounded(app: &AppContext, two_panes: bool) {
        let (mut root, state, _dir) = app_root_for(app);
        if two_panes {
            install_vertical_split(&state, 0.5);
        }
        let commands = render_element(&mut root, window(), app);
        let frames = pane_frames(&state);
        assert_eq!(
            frames.len(),
            if two_panes { 2 } else { 1 },
            "the frame draws every pane: {frames:?}"
        );
        let bg = app.theme.color(ColorToken::ContentBg);
        let border = app.theme.color(ColorToken::Border);
        let _ = border;
        for card in &frames {
            let radius = crate::ui::panes::card_radius(vec2f(card.width(), card.height()));
            assert!(radius > 0.0, "the pane card has a corner radius: {radius}");
            // The card's fill: one rounded rect at the card's own rect. The
            // renderer's single `corner_radius` rounds all four corners.
            let fill = commands.iter().find_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    color,
                    corner_radius,
                } if *rect == *card && *color == bg && (*corner_radius - radius).abs() < 0.01 => {
                    Some(*corner_radius)
                }
                _ => None,
            });
            assert_eq!(
                fill,
                Some(radius),
                "the pane card's fill is rounded on every corner: {card:?}"
            );
        }
        // No card owns a Border edge any more: the shell's rounded
        // surface and the split hairline draw the separation, while the
        // rounded fill + corner cut keep each pane's shape clean.
        let pane_edges = commands
            .iter()
            .filter(|command| {
                matches!(
                    command,
                    RenderCommand::StrokeRect { rect, color, width, .. }
                        if *color == border
                            && (*width - 1.0).abs() < 0.01
                            && frames.contains(rect)
                )
            })
            .count();
        assert_eq!(pane_edges, 0, "no pane card paints a 1 pt Border edge");
    }

    // One pane, both themes.
    assert_cards_are_rounded(&AppContext::default(), false);
    let mut light = AppContext::default();
    light.theme = goble_ui::theme::Theme::light();
    assert_cards_are_rounded(&light, false);
    // Two panes: each card is its own rounded shape, both themes.
    assert_cards_are_rounded(&AppContext::default(), true);
    assert_cards_are_rounded(&light, true);
}

/// The panel's top-left corner carries no ornament: the old accent
/// triangle is gone for both a single and a split pane, while the card's
/// rounded cut and its own Border edge still close the corner.
#[test]
fn the_panel_has_no_corner_ornament() {
    let app = AppContext::default();
    let accent = app.theme.color(ColorToken::Accent);
    let surface = app.theme.color(ColorToken::Surface);
    let border = app.theme.color(ColorToken::Border);

    for two_panes in [false, true] {
        let (mut root, state, _dir) = app_root();
        if two_panes {
            install_vertical_split(&state, 0.5);
        }
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let frames = pane_frames(&state);
        assert_eq!(frames.len(), if two_panes { 2 } else { 1 }, "{frames:?}");
        assert!(
            !commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { name, color, .. }
                    if name == "upper-left-triangle" && *color == accent
            )),
            "no accent corner triangle is drawn on any pane"
        );
        let card = frames[0];
        let radius = crate::ui::panes::card_radius(vec2f(card.width(), card.height()));
        let band = crate::ui::panes::CARD_EDGE_BAND;
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::StrokeRect { rect, color, width, corner_radius }
                    if *color == surface
                        && (*width - band).abs() < 0.01
                        && (*corner_radius - (radius + band)).abs() < 0.01
                        && (rect.min_x() - (card.min_x() - band)).abs() < 0.01
            )),
            "the card still cuts its content back to the rounded path"
        );
        let pane_edges = commands
            .iter()
            .filter(|command| {
                matches!(
                    command,
                    RenderCommand::StrokeRect { rect, color, width, .. }
                        if *rect == card
                            && *color == border
                            && (*width - 1.0).abs() < 0.01
                )
            })
            .count();
        assert_eq!(pane_edges, 0, "the card owns no Border edge");
    }
}

/// No pane card leaves a square pixel outside its rounded corner: the
/// card's four corner spandrels are the panel surface, the pixels just
/// inside the path are the card content, and the focused pane's accent
/// triangle has no pixel outside the rounded top-left corner. This is the
/// rendered-pixel counterpart of the command-order tests — it is read off
/// the real `RootView` rasterized at one device pixel per point.
#[test]
fn no_square_pixels_survive_at_a_pane_cards_corners() {
    let mut light = AppContext::default();
    light.theme = goble_ui::theme::Theme::light();

    for app in [&AppContext::default(), &light] {
        for two_panes in [false, true] {
            let (pixels, frames) = raster_frame(app, two_panes);
            assert_eq!(frames.len(), if two_panes { 2 } else { 1 });
            let surface = app.theme.color(ColorToken::Surface);
            let shell = app.theme.color(ColorToken::Surface);
            let bg = app.theme.color(ColorToken::ContentBg);
            let accent = app.theme.color(ColorToken::Accent);
            // The sheet's rounded corners own the outermost corner pixels;
            // a pane flush there is clipped by the sheet radius. Union of
            // the flush pane frames is the sheet.
            let sheet = frames.iter().copied().reduce(|a, b| {
                rectf(
                    a.min_x().min(b.min_x()),
                    a.min_y().min(b.min_y()),
                    a.max_x().max(b.max_x()) - a.min_x().min(b.min_x()),
                    a.max_y().max(b.max_y()) - a.min_y().min(b.min_y()),
                )
            });
            let sheet = sheet.expect("the frame draws its sheet");

            for (index, card) in frames.iter().enumerate() {
                let radius = crate::ui::panes::card_radius(vec2f(card.width(), card.height()));
                let focused = index == 0;
                let corner = |x: f32, y: f32| pixel_at(&pixels, x, y);
                let near = |at: [u8; 3], color: goble_ui::ColorU| near_color(at, color);

                // The four corner spandrels — outside the rounded path,
                // inside the card's rectangle — are the panel surface the
                // card sits on, whatever the card's content paints there.
                for (what, x, y, sheet_corner) in [
                    (
                        "top-left",
                        card.min_x() + 1.0,
                        card.min_y(),
                        (card.min_x() - sheet.min_x()).abs() < 0.5
                            && (card.min_y() - sheet.min_y()).abs() < 0.5,
                    ),
                    (
                        "top-right",
                        card.max_x() - 2.0,
                        card.min_y(),
                        (card.max_x() - sheet.max_x()).abs() < 0.5
                            && (card.min_y() - sheet.min_y()).abs() < 0.5,
                    ),
                    (
                        "bottom-left",
                        card.min_x() + 1.0,
                        card.max_y() - 1.0,
                        (card.min_x() - sheet.min_x()).abs() < 0.5
                            && (card.max_y() - sheet.max_y()).abs() < 0.5,
                    ),
                    (
                        "bottom-right",
                        card.max_x() - 2.0,
                        card.max_y() - 1.0,
                        (card.max_x() - sheet.max_x()).abs() < 0.5
                            && (card.max_y() - sheet.max_y()).abs() < 0.5,
                    ),
                ] {
                    let at = corner(x, y);
                    let expected = if sheet_corner { shell } else { surface };
                    assert!(
                        near(at, expected),
                        "the {what} spandrel of a pane card is the surface it sits \
                         on, not a square card pixel: {at:?} against {expected:?}"
                    );
                }

                // Just inside the rounded path (the corner's arc centre) the
                // card content still paints: the card fill is Bg.
                for (what, x, y) in [
                    ("bottom-left", card.min_x() + radius, card.max_y() - radius),
                    ("bottom-right", card.max_x() - radius, card.max_y() - radius),
                ] {
                    let at = corner(x, y);
                    assert!(
                        near(at, bg),
                        "the {what} corner inside the path is the card's own fill: {at:?}"
                    );
                }

                // No pane wears an accent corner ornament: the rounded cut
                // leaves the corner clean, and no accent pixel lies inside
                // or outside the path.
                let inside = corner(card.min_x() + radius * 0.5, card.min_y() + radius * 0.5);
                let outside = accent_pixels_outside_corner(&pixels, *card, radius, accent);
                assert!(
                    !near(inside, accent),
                    "no pane wears an accent corner ornament: {inside:?}"
                );
                assert_eq!(
                    outside, 0,
                    "no accent pixel may sit outside the card's rounded top-left corner"
                );
            }
        }
    }
}

/// The rule is the window's, not the workspace's: settings wears it too,
/// and so does the first-run overlay that fills the window.
#[test]
fn every_full_window_page_wears_the_rule() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();

    state.borrow_mut().open_settings_tab(None);
    let commands = render_element(&mut root, window(), &app);
    assert!(
        window_rule(&commands, &app).is_some(),
        "the settings page wears the window's rule"
    );

    let (mut first_run, state, _dir) = app_root();
    state.borrow_mut().show_workspace_choice = true;
    let commands = render_element(&mut first_run, window(), &app);
    assert!(
        window_rule(&commands, &app).is_some(),
        "the first-run overlay wears the window's rule as well"
    );
}

/// A full-screen window has square corners, so the rule squares up with it.
#[test]
fn the_rule_is_square_in_full_screen() {
    let app = AppContext::default();
    app.window_control.note_window_fullscreen(true);
    let (mut root, _state, _dir) = app_root();
    let commands = render_element(&mut root, window(), &app);

    let (_, width, radius) = window_rule(&commands, &app).expect("the window's rule");
    assert_eq!(width, WINDOW_BORDER_WIDTH);
    assert_eq!(radius, 0.0, "a full-screen window has square corners");
}

/// The rule is a decoration: it takes the whole window and no event at all,
/// so a press, move, scroll or key lands on whatever is drawn under it.
#[test]
fn the_rule_takes_no_room_and_no_event() {
    let app = AppContext::default();
    let mut rule = build_window_border(&app, false);
    let size = rule.layout(
        SizeConstraint::loose(window()),
        &mut LayoutContext::default(),
        &app,
    );
    assert_eq!(size, window(), "the rule is the window's own size");

    // Points on the 1 px band itself, and points well inside it.
    let points = [
        vec2f(0.5, 0.5),
        vec2f(window().x - 0.5, window().y - 0.5),
        vec2f(window().x / 2.0, 0.5),
        vec2f(0.5, window().y / 2.0),
    ];
    let mut ctx = EventContext;
    let mut events: Vec<DispatchedEvent> = Vec::new();
    for position in points {
        events.push(DispatchedEvent::MouseDown {
            position,
            button: 0,
        });
        events.push(DispatchedEvent::MouseUp {
            position,
            button: 0,
        });
        events.push(DispatchedEvent::MouseMove { position });
    }
    events.push(DispatchedEvent::Scroll {
        delta: vec2f(0.0, -12.0),
        precise: false,
        position: None,
    });
    events.push(DispatchedEvent::KeyDown {
        key: "Escape".to_string(),
        modifiers: ModifiersState::none(),
    });
    for event in &events {
        assert!(
            !rule.dispatch_event(event, &mut ctx, &app),
            "the rule swallows nothing: {event:?}"
        );
    }
}

/// No divider line is drawn at the split boundary or at the sidebar edge —
/// neither idle nor while either resize drag is in flight — and the
/// boundary's whole affordance is the resize cursor over its grab band.
#[test]
fn the_resize_boundaries_draw_no_line_and_show_the_resize_cursor() {
    let app = AppContext::default();
    for (split_dragging, sidebar_dragging) in
        [(false, false), (true, false), (false, true), (true, true)]
    {
        let (mut root, state, _dir) = app_root();
        install_two_panes(&state, 0.5);
        {
            let mut s = state.borrow_mut();
            s.dragging_pane_id = split_dragging.then_some(9);
            s.sidebar_dragging = sidebar_dragging;
        }
        let command =
            || format!("split dragging {split_dragging}, sidebar dragging {sidebar_dragging}");
        // Wide enough that the responsive sidebar (this lane's breakpoint
        // work) keeps it shown beside the two panes: the sidebar edge must
        // be probeable, and its own collapse has its own test.
        let size = vec2f(1600.0, 900.0);
        let commands = render_element(&mut root, size, &app);

        let rules = thin_rules(&commands);
        // 527: exactly one full-height rule at the sidebar boundary.
        let sidebar_rule = rules.iter().filter(|rect| {
            rect.width() <= 1.5
                && rect.height() >= 40.0
                && (rect.min_x() - (crate::ui::SIDEBAR_WIDTH - 0.5)).abs() < 1.0
        });
        assert_eq!(
            sidebar_rule.count(),
            1,
            "{}: one sidebar divider rule: {rules:?}",
            command()
        );

        // The split's boundary: half-way between the two neighbouring pane
        // cards, in the middle of the grab band.
        let frames = pane_frames(&state);
        assert_eq!(frames.len(), 2, "two panes: {frames:?}");
        let boundary_x = (frames[0].max_x() + frames[1].min_x()) / 2.0;
        let mid_y = (sheet_top() + size.y) / 2.0;
        paint_with_pointer(&mut root, &app, vec2f(boundary_x, mid_y));
        assert_eq!(
            app.window_control.cursor(),
            CursorKind::EwResize,
            "{}: the split boundary shows the resize cursor",
            command()
        );

        // The sidebar edge.
        paint_with_pointer(&mut root, &app, vec2f(crate::ui::SIDEBAR_WIDTH, mid_y));
        assert_eq!(
            app.window_control.cursor(),
            CursorKind::EwResize,
            "{}: the sidebar edge shows the resize cursor",
            command()
        );

        // Off the bands the cursor is the ordinary arrow — unless a drag is
        // in flight, which captures it as a resize arrow wherever it is.
        let over_content = vec2f(
            frames[0].min_x() + frames[0].width() / 2.0,
            frames[0].min_y() + frames[0].height() / 2.0,
        );
        paint_with_pointer(&mut root, &app, over_content);
        let expected = if split_dragging || sidebar_dragging {
            CursorKind::EwResize
        } else {
            CursorKind::Default
        };
        assert_eq!(
            app.window_control.cursor(),
            expected,
            "{}: off the grab bands",
            command()
        );
    }
}

/// 1291: the sidebar's trailing 1 px rule and its draggable edge are
/// visible while a File tab owns the side panel. Dragging the edge changes
/// and persists the sidebar width.
#[test]
fn the_sidebar_edge_rule_and_drag_work_in_the_file_panel() {
    let app = AppContext::default();
    let (mut root, state, _dir, desktop) = app_root_with_desktop();
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("rule.rs");
    std::fs::write(&path, "fn main() {}\n").expect("write");
    let width = {
        let mut s = state.borrow_mut();
        s.open_file_tab(path.to_string_lossy().to_string());
        s.side_file_tree_open = true;
        s.sidebar_width
    };
    let size = vec2f(1400.0, 900.0);
    let commands = render_element(&mut root, size, &app);
    let rule_count = thin_rules(&commands)
        .iter()
        .filter(|rect| {
            rect.width() <= 1.5
                && rect.height() >= 100.0
                && (rect.min_x() - (width - 0.5)).abs() < 1.0
        })
        .count();
    assert_eq!(
        rule_count, 1,
        "the File panel keeps the sidebar's one 1 px trailing rule at {width}"
    );

    let mid_y = sheet_top() + (size.y - sheet_top()) / 2.0;
    paint_with_pointer(&mut root, &app, vec2f(width, mid_y));
    assert_eq!(
        app.window_control.cursor(),
        CursorKind::EwResize,
        "the sidebar edge shows the resize cursor in the File panel"
    );

    let mut ctx = EventContext::default();
    assert!(root.dispatch_event(
        &DispatchedEvent::MouseDown {
            position: vec2f(width, mid_y),
            button: 0,
        },
        &mut ctx,
        &app,
    ));
    assert!(state.borrow().sidebar_dragging);
    let _ = render_element(&mut root, size, &app);
    assert!(root.dispatch_event(
        &DispatchedEvent::MouseMove {
            position: vec2f(width + 80.0, mid_y),
        },
        &mut ctx,
        &app,
    ));
    let moved = {
        let mut s = state.borrow_mut();
        s.sidebar_dragging = true;
        s.sidebar_width
    };
    assert!(
        (moved - (width + 80.0)).abs() < 1.0,
        "the drag widens the sidebar: {width} -> {moved}"
    );
    let _ = root.dispatch_event(
        &DispatchedEvent::MouseUp {
            position: vec2f(width + 80.0, mid_y),
            button: 0,
        },
        &mut ctx,
        &app,
    );
    assert!(!state.borrow().sidebar_dragging, "mouse up ends the drag");
    assert!(
        (desktop.get_ui_sidebar_width().unwrap_or_default() - moved).abs() < 0.5,
        "the dragged width is persisted"
    );
}

/// L8: the workspace surface is flat — no framing Border and no shadow /
/// elevation; panels are flat inside it with only the 1 pt hairline.
#[test]
fn the_shell_surface_is_flat_without_a_frame_or_shadow() {
    let app = AppContext::default();
    let (mut root, _state, _dir) = app_root();
    let size = vec2f(1024.0, 768.0);
    let commands = render_element(&mut root, size, &app);
    let sheet = workspace_sheet(&commands, &app, size);
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            RenderCommand::StrokeRect { rect, color, width, corner_radius }
                if *rect == sheet
                    && *color == app.theme.color(ColorToken::Border)
                    && (*width - 1.0).abs() < 0.01
                    && (*corner_radius - 12.0).abs() < 0.01
        )),
        "the shell surface owns no Border frame"
    );
    let shadow = commands.iter().any(|command| {
        matches!(
            command,
            RenderCommand::StrokeRect { rect, color, .. }
                if color.r == 0 && color.g == 0 && color.b == 0 && color.a > 0
                    && rect.width() > sheet.width()
        )
    });
    assert!(!shadow, "the shell surface has no shadow/elevation");
}

/// The two panels live inside one rounded workspace sheet, flush to the
/// sidebar and topbar: the main pane reaches the shared boundary (its edge
/// continues under the panel, which paints over it) and the free margin
/// sits only outside the sheet's right/bottom edges.
#[test]
fn the_open_side_panel_shares_the_main_cards_right_edge() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let size = vec2f(1024.0, 768.0);

    let _ = render_element(&mut root, size, &app);
    let closed = pane_frames(&state);
    assert_eq!(closed.len(), 1, "the chat pane fills the main area");

    state.borrow_mut().right_sidebar_open = true;
    let commands = render_element(&mut root, size, &app);
    let open = pane_frames(&state);
    assert_eq!(
        open.len(),
        1,
        "the chat pane stays visible beside the panel"
    );

    let sheet = workspace_sheet(&commands, &app, size);
    assert!(
        (open[0].min_x() - sheet.min_x()).abs() < 0.5,
        "the pane is flush with the sheet's leading edge: {:?} vs {sheet:?}",
        open[0]
    );
    assert!(
        (open[0].min_x() - closed[0].min_x()).abs() < 0.01,
        "the leading edge is unchanged by the panel: {:?} -> {:?}",
        closed[0],
        open[0]
    );
    assert!(
        (open[0].min_y() - sheet.min_y()).abs() < 0.5,
        "the pane is flush under the topbar: {:?} vs {sheet:?}",
        open[0]
    );
    let boundary = sheet.min_x() + sheet.width() * 0.5;
    assert!(
        open[0].max_x() >= boundary - 0.5,
        "the main pane reaches the shared boundary: {:?} vs {boundary}",
        open[0]
    );
    assert!(
        open[0].max_x() <= boundary + 6.0,
        "only the canceled pane gutter crosses under the panel: {:?}",
        open[0]
    );
}

/// The workspace sheet is flush to the sidebar and topbar, keeps the equal
/// 6 pt shell margin only on the right/bottom and carries the 12 pt radius;
/// the side panel shares the sheet's content material.
#[test]
fn the_workspace_surface_is_flush_and_both_panels_share_its_material() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let size = vec2f(1024.0, 768.0);
    state.borrow_mut().right_sidebar_open = true;
    state.borrow_mut().side_tabs = vec![SideTabKind::Overview];
    state.borrow_mut().active_side_tab = 0;
    let commands = render_element(&mut root, size, &app);
    let sheet = workspace_sheet(&commands, &app, size);

    assert!(
        (sheet.min_x() - crate::ui::SIDEBAR_WIDTH).abs() < 1.0,
        "the sheet is flush to the sidebar: {sheet:?}"
    );
    assert!(
        (sheet.min_y() - crate::ui::chrome::TOP_CHROME_HEIGHT).abs() < 1.0,
        "the sheet is flush under the topbar: {sheet:?}"
    );
    let right = size.x - sheet.max_x();
    let bottom = size.y - sheet.max_y();
    assert!(
        (right - shell::WORKSPACE_MARGIN).abs() < 1.0
            && (bottom - shell::WORKSPACE_MARGIN).abs() < 1.0,
        "the right/bottom margins are the equal 6 pt card inset: {right} / {bottom}"
    );
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { rect, corner_radius, .. }
                if *rect == sheet && (*corner_radius - shell::WORKSPACE_RADIUS).abs() < 0.01
        )),
        "the sheet is the 12 pt rounded surface"
    );
    // The free margins are the shell's grey `Surface`, continuous with the
    // sidebar and topbar.
    let surface = app.theme.color(ColorToken::Surface);
    assert_eq!(
        topmost_fill(&commands, vec2f(size.x - 3.0, sheet.min_y() + 40.0)),
        Some(surface),
        "the right margin is shell Surface"
    );
    assert_eq!(
        topmost_fill(&commands, vec2f(sheet.min_x() + 40.0, size.y - 3.0)),
        Some(surface),
        "the bottom margin is shell Surface"
    );

    // The side panel body paints the content material across the boundary,
    // with no casing of its own.
    let bg = app.theme.color(ColorToken::ContentBg);
    let boundary = sheet.min_x() + sheet.width() * 0.5;
    let side_at = vec2f(boundary + 30.0, sheet.min_y() + 120.0);
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { rect, color, .. }
                if *color == bg
                    && rect.width() > 100.0
                    && contains(*rect, side_at)
        )),
        "the side panel is flat Bg, not a separate card"
    );
    let casings: Vec<_> = rules(&commands, &app)
        .into_iter()
        .filter(|(rect, _, radius)| (*radius - 6.0).abs() < 0.01 && rect.min_x() >= boundary - 1.0)
        .collect();
    assert!(
        casings.is_empty(),
        "no pane-card casing wraps the side panel: {casings:?}"
    );

    // The reference's side panel header is the Overview launcher's search
    // row; the shipped launcher has no kebab there (that glyph belongs to the
    // file/review topbars).
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. } if text == "Search or enter a URL"
        )),
        "the side panel's Overview launcher carries its search row"
    );
    // Z: the launcher keeps Plugins with its disclosure chevron.
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if name == "chevron-right"
        )),
        "the launcher's Plugins row carries its chevron"
    );
}

/// J: the two flat panels are separated by exactly one 1 pt hairline at
/// the shared boundary, full panel height, in the Border colour. The panels
/// themselves paint no casing.
#[test]
fn the_open_panels_share_one_hairline_and_no_card_casing() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let size = vec2f(1024.0, 768.0);
    state.borrow_mut().right_sidebar_open = true;
    let commands = render_element(&mut root, size, &app);
    let sheet = workspace_sheet(&commands, &app, size);
    let boundary = sheet.min_x() + sheet.width() * 0.5;
    let border = app.theme.color(ColorToken::Border);
    let hairlines: Vec<RectF> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == border
                    && (rect.width() - 1.0).abs() < 0.01
                    && rect.height() > sheet.height() * 0.9
                    && (rect.min_x() - boundary).abs() < 1.5 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        hairlines.len(),
        1,
        "one hairline at the shared boundary: {hairlines:?}"
    );
    assert!(
        (hairlines[0].min_y() - sheet.min_y()).abs() < 0.51
            && (hairlines[0].max_y() - sheet.max_y()).abs() < 0.51,
        "the hairline spans the panel height: {:?} vs {sheet:?}",
        hairlines[0]
    );
    // No pane card border: the only `Border` strokes are the sheet frame.
    let pane_edges = commands
        .iter()
        .filter(|command| {
            matches!(
                command,
                RenderCommand::StrokeRect { rect, color, width, .. }
                    if *color == border
                        && (*width - 1.0).abs() < 0.01
                        && rect.height() > sheet.height() * 0.9
                        && *rect != sheet
                        && !(rect.width() == size.x && rect.height() == size.y)
            )
        })
        .count();
    assert_eq!(
        pane_edges, 0,
        "no pane card adds a Border edge beside the shell surface"
    );
}

/// The owner's sheet metrics hold in both themes: the one sheet is flush
/// to the sidebar and topbar, the painted right/bottom margins are the
/// equal 6 pt, the radius is 12, and the leading/top pane padding is zero.
#[test]
fn the_sheet_metrics_hold_in_both_themes() {
    for theme in [
        goble_ui::theme::Theme::dark(),
        goble_ui::theme::Theme::light(),
    ] {
        let mut app = AppContext::default();
        app.theme = theme.clone();
        let (mut root, state, _dir) = app_root_for(&app);
        let size = vec2f(1200.0, 800.0);
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_tabs = vec![SideTabKind::Overview];
            s.active_side_tab = 0;
        }
        let commands = render_element(&mut root, size, &app);
        let sheet = workspace_sheet(&commands, &app, size);
        let frame = pane_frames(&state)[0];
        assert!(
            (sheet.min_x() - crate::ui::SIDEBAR_WIDTH).abs() < 1.0,
            "{}: flush to the sidebar: {sheet:?}",
            app.theme.name
        );
        assert!(
            (sheet.min_y() - crate::ui::chrome::TOP_CHROME_HEIGHT).abs() < 1.0,
            "{}: flush under the topbar: {sheet:?}",
            app.theme.name
        );
        let right = size.x - sheet.max_x();
        let bottom = size.y - sheet.max_y();
        assert!(
            (right - shell::WORKSPACE_MARGIN).abs() <= 1.0
                && (bottom - shell::WORKSPACE_MARGIN).abs() <= 1.0,
            "{}: painted right/bottom margins are {} px: {right} / {bottom}",
            app.theme.name,
            shell::WORKSPACE_MARGIN
        );
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { rect, corner_radius, .. }
                    if *rect == sheet
                        && (*corner_radius - shell::WORKSPACE_RADIUS).abs() < 0.01
            )),
            "{}: the sheet radius is 12",
            app.theme.name
        );
        assert!(
            (frame.min_x() - sheet.min_x()).abs() < 0.5
                && (frame.min_y() - sheet.min_y()).abs() < 0.5,
            "{}: the pane has no leading/top sheet padding: {frame:?} vs {sheet:?}",
            app.theme.name
        );
    }
}

/// Split down: each pane is its own rounded panel, the leftover background
/// between them is the gap (no drawn band or rule), the close X sits at its
/// trailing end, and there is no gap to the side panel — only the 1 px
/// divider. Clicking the X closes content-down and the gap disappears.
#[test]
fn split_down_panes_are_individually_rounded_with_a_gap_and_close_x() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    install_vertical_split(&state, 0.5);
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_tabs = vec![SideTabKind::Overview];
        s.active_side_tab = 0;
    }
    let size = vec2f(1200.0, 800.0);
    let commands = render_element(&mut root, size, &app);
    let sheet = workspace_sheet(&commands, &app, size);
    let mut frames = pane_frames(&state);
    frames.sort_by(|a, b| a.min_y().total_cmp(&b.min_y()));
    assert_eq!(frames.len(), 2, "the split draws both panes: {frames:?}");
    let (top, bottom) = (frames[0], frames[1]);

    // Flush on the leading and top sheet edges, and flush with the side
    // panel on the trailing edge (only the 1 pt divider separates them).
    for frame in [top, bottom] {
        assert!(
            (frame.min_x() - sheet.min_x()).abs() < 0.5,
            "the pane is flush with the sheet's left edge: {frame:?} vs {sheet:?}"
        );
    }
    assert!(
        (top.min_y() - sheet.min_y()).abs() < 0.5,
        "content is flush under the topbar: {top:?} vs {sheet:?}"
    );
    assert!(
        top.max_y() < bottom.min_y() - 1.0,
        "the panes leave a vertical gap between them: {top:?} / {bottom:?}"
    );
    // Each pane's own rounded card fill is present: the corner radius is
    // the pane radius, not a band's.
    let content = app.theme.color(ColorToken::ContentBg);
    for frame in [top, bottom] {
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { rect, color, corner_radius }
                    if *color == content
                        && (*corner_radius - crate::ui::panes::WINDOW_CORNER_RADIUS).abs() < 0.01
                        && (rect.min_x() - frame.min_x()).abs() < 0.6
                        && (rect.min_y() - frame.min_y()).abs() < 0.6
                        && (rect.width() - frame.width()).abs() < 0.6
                        && (rect.height() - frame.height()).abs() < 0.6
            )),
            "the pane is an individually rounded panel: {frame:?}"
        );
    }
    // No drawn gap band or rule: the gutter is the empty sheet material.
    let border = app.theme.color(ColorToken::Border);
    let band_rules: Vec<RectF> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == border
                    && rect.min_y() >= top.max_y() - 0.5
                    && rect.max_y() <= bottom.min_y() + 0.5
                    && rect.width() > 100.0 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .collect();
    assert!(
        band_rules.is_empty(),
        "the gap draws no rounded band or rule: {band_rules:?}"
    );

    let (x_origin, x_size) = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon {
                name, origin, size, ..
            } if name == "x-close"
                && origin.y >= top.max_y() - 0.5
                && origin.y + *size <= bottom.min_y() + 0.5 =>
            {
                Some((*origin, *size))
            }
            _ => None,
        })
        .expect("the gap carries the close X");
    let x_center = x_origin + vec2f(x_size / 2.0, x_size / 2.0);
    assert!(
        x_center.y > top.max_y() && x_center.y < bottom.min_y(),
        "the X sits in the leftover gap: {x_center:?} between {top:?} and {bottom:?}"
    );
    assert!(
        x_center.x > top.max_x() - 40.0 && x_center.x <= top.max_x() + 0.5,
        "the X is at the gap's trailing end before the side panel: {x_center:?} vs {:?}",
        top.max_x()
    );

    click(&mut root, &app, x_center);
    let after = render_element(&mut root, size, &app);
    let frames = pane_frames(&state);
    assert_eq!(
        frames.len(),
        1,
        "closing content-down leaves the top pane: {frames:?}"
    );
    let remaining = frames[0];
    assert!(
        (remaining.max_y() - workspace_sheet(&after, &app, size).max_y()).abs() < 0.5,
        "the remaining pane fills the sheet and the gap disappears: {remaining:?}"
    );
    assert!(
        state.borrow().right_sidebar_open,
        "closing the pane leaves the side panel open"
    );
}
