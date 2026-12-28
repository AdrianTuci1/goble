/// The spec's §3.4 invariant: a session row is 32pt in every state — rest,
/// hovered, tray open, selected — for every time label and trailing-cluster
/// combination, and its painted card stays one 32pt band at the 3pt inset.
#[test]
fn the_session_row_stays_thirty_two_points_on_hover_and_menu_open() {
    let app = app();
    for (remote, starred) in [(false, false), (true, false), (false, true), (true, true)] {
        for time in ["now", "4min", "17h", "2d", "3mo", "1y"] {
            let mut rest = session_row(time, remote, starred);
            let rest_size = lay_out_row(&mut rest, 284.0);
            assert!(
                (rest_size.y - SIDEBAR_ROW_HEIGHT).abs() < 0.01,
                "[{time} remote={remote} starred={starred}] resting row is 32: {rest_size:?}"
            );

            let mut hover = session_row(time, remote, starred).with_hovered(true);
            let hover_size = lay_out_row(&mut hover, 284.0);
            assert!(
                (hover_size.y - SIDEBAR_ROW_HEIGHT).abs() < 0.01,
                "[{time} remote={remote} starred={starred}] hovered row is 32: {hover_size:?}"
            );

            let ui = Rc::new(RefCell::new(AgentCardUi {
                menu_open: true,
                ..Default::default()
            }));
            let mut menu = session_row(time, remote, starred).with_ui(ui);
            let menu_size = lay_out_row(&mut menu, 284.0);
            assert!(
                (menu_size.y - SIDEBAR_ROW_HEIGHT).abs() < 0.01,
                "[{time} remote={remote} starred={starred}] tray-open row is 32: {menu_size:?}"
            );

            // The painted card is one band, inset by 3 and one row high, in
            // each state (rest paints its fill only while selected).
            let mut selected_box: Box<dyn Element> = session_row(time, remote, starred)
                .with_selected(true)
                .finish();
            let drawn = render_element(&mut selected_box, vec2f(284.0, 1000.0), &app);
            let band = row_band(&drawn, &app, ColorToken::Selected)
                .unwrap_or_else(|| panic!("[{time}] the selected row paints its band"));
            assert!(
                (band.height() - SIDEBAR_ROW_HEIGHT).abs() < 0.01,
                "{band:?}"
            );
            assert!(
                (band.min_x() - SIDEBAR_PAINT_INSET).abs() < 0.01,
                "{band:?}"
            );

            let mut hovered_box: Box<dyn Element> = session_row(time, remote, starred)
                .with_hovered(true)
                .finish();
            let drawn = render_element(&mut hovered_box, vec2f(284.0, 1000.0), &app);
            let band = row_band(&drawn, &app, ColorToken::Hover)
                .unwrap_or_else(|| panic!("[{time}] the hovered row paints its band"));
            assert!(
                (band.height() - SIDEBAR_ROW_HEIGHT).abs() < 0.01,
                "{band:?}"
            );
            assert!(
                (band.min_x() - SIDEBAR_PAINT_INSET).abs() < 0.01,
                "{band:?}"
            );
        }
    }
}

/// The title cell keeps the resting cluster's slot at rest and hands that
/// room to the hover strip while it is shown — DSH's own row behaviour (its
/// `rowActions` appear as the `rowResting` cells drop, so the title clips
/// instead of the row moving). The row stays 32pt and every row below keeps
/// its place; only which cell owns the trailing room changes.
#[test]
fn the_title_cell_gives_its_trailing_room_to_the_hover_strip() {
    for (remote, starred) in [(false, false), (true, false), (false, true), (true, true)] {
        for time in ["now", "4min", "17h", "2d", "3mo", "1y"] {
            let mut rest = session_row(time, remote, starred);
            let rest_size = lay_out_row(&mut rest, 284.0);

            let mut hover = session_row(time, remote, starred).with_hovered(true);
            lay_out_row(&mut hover, 284.0);

            let ui = Rc::new(RefCell::new(AgentCardUi {
                menu_open: true,
                ..Default::default()
            }));
            let mut menu = session_row(time, remote, starred).with_ui(ui);
            lay_out_row(&mut menu, 284.0);

            assert!(
                (rest_size.x - 284.0).abs() < 0.01,
                "the row takes the sidebar's width: {rest_size:?}"
            );
            assert!(
                (rest.title_width
                    - expected_title_width(
                        time,
                        ConversationStatus::Default,
                        remote,
                        starred,
                        284.0,
                        true,
                    ))
                .abs()
                    < 0.01,
                "[{time} remote={remote} starred={starred}] the resting slot in the formula: {}",
                rest.title_width
            );
            // The app's rows carry Archive/Unarchive plus the vertical
            // ellipsis tray trigger, so the hover strip is two buttons; the
            // tray-open row keeps the same strip (the menu holds the row's
            // hover state, DSH's menuOpen).
            let strip = session_quick_strip_width(session_quick_buttons(false));
            let hover_expected = (284.0
                - 2.0 * SIDEBAR_PAINT_INSET
                - SIDEBAR_ROW_PADDING_START
                - SIDEBAR_ROW_PADDING_END
                - SIDEBAR_LEADING_SLOT_W
                - SIDEBAR_LABEL_GAP
                - 6.0
                - strip
                - if remote {
                    SIDEBAR_CLOUD_SIZE + SIDEBAR_TITLE_CLOUD_GAP
                } else {
                    0.0
                })
            .max(0.0);
            assert!(
                    (hover.title_width - hover_expected).abs() < 0.01,
                    "[{time} remote={remote} starred={starred}] the hover strip owns the trailing room: {}",
                    hover.title_width
                );
            assert_eq!(
                hover.title_width, menu.title_width,
                "[{time} remote={remote} starred={starred}] the tray keeps the strip shown"
            );
        }
    }
}

/// The hover action keeps a 20pt hit target (the 16pt glyph slot plus the 4pt
/// gap to its neighbour): a press 2pt inside the box's trailing edge (outside
/// the glyph) opens the tray; 2pt outside the box does not.
#[test]
fn the_hover_action_keeps_its_twenty_point_target() {
    let app = app();
    let ui = Rc::new(RefCell::new(AgentCardUi::default()));
    let mut row: Box<dyn Element> = SidebarSessionRow::new("c1", "Work", "4min")
        .with_hovered(true)
        .with_ui(Rc::clone(&ui))
        .finish();
    let size = render_element(&mut row, vec2f(284.0, 1000.0), &app)
        .first()
        .map(|_| ());
    let _ = size;
    let action = rectf(
        284.0 - SIDEBAR_PAINT_INSET - SIDEBAR_ROW_PADDING_END - SIDEBAR_SESSION_QUICK_HIT,
        (SIDEBAR_ROW_HEIGHT - SIDEBAR_SESSION_QUICK_HIT) / 2.0,
        SIDEBAR_SESSION_QUICK_HIT,
        SIDEBAR_SESSION_QUICK_HIT,
    );
    // Inside the 20pt box, outside the 16pt glyph box the row lays out.
    let inside = vec2f(action.max_x() - 2.0, action.min_y() + 11.0);
    let mut event_ctx = EventContext::default();
    for event in [
        DispatchedEvent::MouseDown {
            position: inside,
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: inside,
            button: 0,
        },
    ] {
        row.dispatch_event(&event, &mut event_ctx, &app);
    }
    assert!(
        ui.borrow().menu_open,
        "the 20pt target extends past the 16pt glyph footprint"
    );

    // Two points further out is outside the target: no tray.
    let ui = Rc::new(RefCell::new(AgentCardUi::default()));
    let mut row: Box<dyn Element> = SidebarSessionRow::new("c1", "Work", "4min")
        .with_hovered(true)
        .with_ui(Rc::clone(&ui))
        .finish();
    let _ = render_element(&mut row, vec2f(284.0, 1000.0), &app);
    let outside = vec2f(action.min_x() - 2.0, inside.y);
    for event in [
        DispatchedEvent::MouseDown {
            position: outside,
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: outside,
            button: 0,
        },
    ] {
        row.dispatch_event(&event, &mut event_ctx, &app);
    }
    assert!(
        !ui.borrow().menu_open,
        "a press outside the 20pt target leaves the tray closed"
    );
}

/// The tray hangs off the row's new 32pt bottom, not the old 36pt one.
#[test]
fn the_tray_opens_at_the_thirty_two_point_row_bottom() {
    let app = app();
    let ui = Rc::new(RefCell::new(AgentCardUi {
        menu_open: true,
        ..Default::default()
    }));
    let mut row = SidebarSessionRow::new("c1", "Work", "4min").with_ui(ui);
    let size = lay_out_row(&mut row, 284.0);
    assert!((size.y - SIDEBAR_ROW_HEIGHT).abs() < 0.01);
    row.paint(vec2f(0.0, 10.0), &mut PaintContext::default(), &app);
    let tray = row.tray_bounds().expect("the open tray has bounds");
    assert!(
        (tray.min_y() - (10.0 + SIDEBAR_ROW_HEIGHT + TRAY_GAP)).abs() < 0.01,
        "the tray starts 4pt under the row's 32pt bottom: {tray:?}"
    );
    assert!(
        (tray.width() - SIDEBAR_MENU_MIN_WIDTH).abs() < 0.01,
        "an itemless tray still keeps DSH's 144pt menu minimum: {tray:?}"
    );
}

/// The tray's casing is DSH's context-menu card: a 16pt radius, 4pt padding,
/// a 34pt row with a 12pt band, a 14pt icon and a 13/20 label, and a 0.5pt
/// separator inset to the row content. Both sidebar trays are built by the
/// same app-supplied items.
#[test]
fn the_sidebar_tray_wears_the_dsh_menu_metrics() {
    let app = app();
    let ui = Rc::new(RefCell::new(AgentCardUi {
        menu_open: true,
        ..Default::default()
    }));
    let mut row: Box<dyn Element> = SidebarSessionRow::new("c1", "Work", "4min")
        .with_hovered(true)
        .with_ui(Rc::clone(&ui))
        .with_menu_items(vec![
            SidebarMenuItem::new("Pin session", SIDEBAR_ICON_PIN_OUTLINE, || {}),
            SidebarMenuItem::new("Copy Session ID", "copy", || {}).with_separator_before(true),
            SidebarMenuItem::new("Delete conversation", "trash-02", || {}),
        ])
        .finish();
    let commands = render_element(&mut row, vec2f(284.0, 1000.0), &app);

    // The casing: the raised surface with a 16pt radius.
    let casing = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == app.theme.color(ColorToken::SurfaceRaised)
                && (*corner_radius - SIDEBAR_MENU_RADIUS).abs() < 0.01 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the tray paints DSH's 16pt-radius card");
    assert!(
        (casing.width()
            - sidebar_menu_width(&[
                SidebarMenuItem::new("Pin session", SIDEBAR_ICON_PIN_OUTLINE, || {}),
                SidebarMenuItem::new("Copy Session ID", "copy", || {}).with_separator_before(true),
                SidebarMenuItem::new("Delete conversation", "trash-02", || {}),
            ]))
        .abs()
            < 0.01,
        "the card takes its contents' width between DSH's bounds: {casing:?}"
    );

    // The rows: 34pt tall, a 13pt label, a 12pt band radius, the visible
    // hover fill and a 14pt icon.
    let label = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText {
                text,
                font_size,
                origin,
                ..
            } if text == "Copy Session ID" => Some((*font_size, *origin)),
            _ => None,
        })
        .expect("the tray draws its row labels");
    assert!(
        (label.0 - SIDEBAR_MENU_LABEL_SIZE).abs() < 0.01,
        "the row label is DSH's 13pt menu type: {label:?}"
    );
    let bands: Vec<RectF> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                corner_radius,
                ..
            } if (*corner_radius - SIDEBAR_MENU_ROW_RADIUS).abs() < 0.01
                && rect.min_y() > SIDEBAR_ROW_HEIGHT =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .collect();
    assert!(
        !bands.is_empty(),
        "a row paints its 12pt-radius band: {commends:?}",
        commends = commands
    );
    for band in &bands {
        assert!(
            (band.height() - SIDEBAR_MENU_ROW_HEIGHT).abs() < 0.01,
            "a row is DSH's 34pt tall: {band:?}"
        );
    }
    let icon = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon { name, size, .. } if name == "copy" => Some(*size),
            _ => None,
        })
        .expect("the row draws its icon");
    assert!(
        (icon - SIDEBAR_MENU_ICON_SIZE).abs() < 0.01,
        "the row icon is DSH's 14pt: {icon}"
    );

    // The separator: a 0.5pt rule inset 8pt inside the row content's width.
    let rule = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == app.theme.color(ColorToken::Border)
                    && (rect.height() - SIDEBAR_MENU_SEPARATOR_HEIGHT).abs() < 0.01 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the separator draws DSH's 0.5pt rule");
    assert!(
        (rule.min_x() - (casing.min_x() + SIDEBAR_MENU_PADDING + SIDEBAR_MENU_SEPARATOR_INSET))
            .abs()
            < 0.01,
        "the rule is inset to the row content: {rule:?} in {casing:?}"
    );
    assert!(
        (rule.width()
            - (casing.width() - 2.0 * SIDEBAR_MENU_PADDING - 2.0 * SIDEBAR_MENU_SEPARATOR_INSET))
            .abs()
            < 0.01,
        "the rule spans the inset content width: {rule:?}"
    );

    // Delete conversation is a normal row: the label uses Text ink and its
    // trash icon uses the usual Muted icon ink, never the Error red.
    let delete_label = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, color, .. } if text == "Delete conversation" => {
                Some(*color)
            }
            _ => None,
        })
        .expect("the Delete row is drawn");
    assert_eq!(
        delete_label,
        app.theme.color(ColorToken::Text),
        "Delete conversation uses the normal text ink"
    );
    let delete_icon = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon { name, color, .. } if name == "trash-02" => Some(*color),
            _ => None,
        })
        .expect("the Delete row draws its trash icon");
    assert_eq!(
        delete_icon,
        app.theme.color(ColorToken::Muted),
        "the Delete icon uses the normal icon ink, never red"
    );
    assert_ne!(
        delete_label,
        app.theme.color(ColorToken::Error),
        "Delete conversation is not painted in Error red"
    );
}

/// The group row is 32pt rested and hovered (its folder→triangle swap keeps
/// a 16pt leading slot either way).
#[test]
fn a_group_row_stays_thirty_two_points_on_hover() {
    let mut rest: Box<dyn Element> = SidebarGroupRow::new("goble", false).finish();
    let rest_size = lay_out_boxed(&mut rest, 284.0);
    assert!(
        (rest_size.y - SIDEBAR_ROW_HEIGHT).abs() < 0.01,
        "{rest_size:?}"
    );
    let mut hover: Box<dyn Element> = SidebarGroupRow::new("goble", false)
        .with_hovered(true)
        .finish();
    let hover_size = lay_out_boxed(&mut hover, 284.0);
    assert!(
        (hover_size.y - SIDEBAR_ROW_HEIGHT).abs() < 0.01,
        "{hover_size:?}"
    );
}

/// The "New conversation" action row is 32pt rested and hovered.
#[test]
fn a_sidebar_action_row_stays_thirty_two_points_on_hover() {
    let mut rest: Box<dyn Element> =
        SidebarActionRow::new(SIDEBAR_ICON_NEW_CHAT, "New conversation").finish();
    let rest_size = lay_out_boxed(&mut rest, 284.0);
    assert!(
        (rest_size.y - SIDEBAR_ROW_HEIGHT).abs() < 0.01,
        "{rest_size:?}"
    );
    let mut hover: Box<dyn Element> =
        SidebarActionRow::new(SIDEBAR_ICON_NEW_CHAT, "New conversation")
            .with_hovered(true)
            .finish();
    let hover_size = lay_out_boxed(&mut hover, 284.0);
    assert!(
        (hover_size.y - SIDEBAR_ROW_HEIGHT).abs() < 0.01,
        "{hover_size:?}"
    );
}

/// A row near the window's bottom flips its tall tray above itself (and the
/// tray's hit area follows) instead of opening under the window's edge.
#[test]
fn the_tray_flips_above_a_row_near_the_window_bottom() {
    let app = app();
    let ui = Rc::new(RefCell::new(AgentCardUi {
        menu_open: true,
        ..Default::default()
    }));
    let mut items = Vec::new();
    for label in [
        "Pin session",
        "Rename",
        "Fork session",
        "Copy Session ID",
        "Archive session",
        "Delete conversation",
    ] {
        items.push(SidebarMenuItem::new(label, SIDEBAR_ICON_PIN_OUTLINE, || {}));
    }
    let mut row = SidebarSessionRow::new("c1", "Work", "4min")
        .with_ui(ui)
        .with_menu_items(items)
        .with_viewport_height(600.0);
    lay_out_row(&mut row, 284.0);
    row.paint(vec2f(0.0, 560.0), &mut PaintContext::default(), &app);
    let tray = row.tray_bounds().expect("the open tray has bounds");
    assert!(
        tray.max_y() <= 600.0,
        "the flipped tray stays inside the window: {tray:?}"
    );
    assert!(
        tray.max_y() <= 560.0,
        "the flipped tray sits above the row: {tray:?}"
    );
    assert!(tray.min_y() >= 0.0, "and not off the top: {tray:?}");
    let at = vec2f(
        tray.min_x() + tray.width() / 2.0,
        tray.min_y() + tray.height() / 2.0,
    );
    assert!(
        row.pointer_on_tray(at),
        "the hit area follows the flipped tray"
    );
}

/// An archived row keeps the normal 32pt metrics in both states. The app
/// hides it from the default list, but the row itself still lays out and
/// paints like any other.
#[test]
fn an_archived_row_keeps_its_metrics() {
    let mut rest = SidebarSessionRow::new("c1", "Work", "4min").with_archived(true);
    let rest_size = lay_out_row(&mut rest, 284.0);
    assert!(
        (rest_size.y - SIDEBAR_ROW_HEIGHT).abs() < 0.01,
        "{rest_size:?}"
    );
    assert!((rest_size.x - 284.0).abs() < 0.01, "{rest_size:?}");
    let mut hover = SidebarSessionRow::new("c1", "Work", "4min")
        .with_archived(true)
        .with_hovered(true);
    let hover_size = lay_out_row(&mut hover, 284.0);
    assert!(
        (hover_size.y - SIDEBAR_ROW_HEIGHT).abs() < 0.01,
        "{hover_size:?}"
    );
}

/// An archived row drops the live status glyph, the resting pin and the
/// normal title ink: it reads as history, not as a running conversation.
#[test]
fn an_archived_row_paints_no_status_and_no_pin() {
    let app = app();
    let mut row: Box<dyn Element> = SidebarSessionRow::new("c1", "Work", "4min")
        .with_archived(true)
        .with_starred(true)
        .with_status(ConversationStatus::Running)
        .finish();
    let drawn = render_element(&mut row, vec2f(284.0, 32.0), &app);
    assert!(
        !icons(&drawn)
            .iter()
            .any(|name| name == SIDEBAR_ICON_STATUS_RUNNING),
        "no running ring in the leading slot: {:?}",
        icons(&drawn)
    );
    assert!(
        !icons(&drawn)
            .iter()
            .any(|name| name == SIDEBAR_ICON_PIN_FILL),
        "no resting pin on an archived row: {:?}",
        icons(&drawn)
    );
    let title_color = drawn.iter().find_map(|command| match command {
        RenderCommand::DrawText {
            text,
            color,
            font_size,
            ..
        } if text == "Work" && (*font_size - SIDEBAR_TITLE_SIZE).abs() < 0.01 => Some(*color),
        _ => None,
    });
    assert_eq!(
        title_color,
        Some(app.theme.color(ColorToken::Muted)),
        "the archived title reads muted"
    );
}

/// The hover card reports the archived state on its own line (and keeps its
/// fixed 244pt width).
#[test]
fn the_hover_card_reports_archived() {
    let app = app();
    let ui = Rc::new(RefCell::new(AgentCardUi {
        hover_card_open: true,
        ..Default::default()
    }));
    let mut row: Box<dyn Element> = SidebarSessionRow::new("c1", "Work", "4min")
        .with_archived(true)
        .with_hovered(true)
        .with_ui(ui)
        .finish();
    let drawn = render_element(&mut row, vec2f(300.0, 400.0), &app);
    let archived = drawn.iter().any(|command| {
        matches!(
            command,
            RenderCommand::DrawText { text, origin, .. }
                if text == "Archived" && origin.x > 300.0
        )
    });
    assert!(
        archived,
        "the hover card carries the Archived line: {drawn:?}"
    );
    let card = drawn
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == app.theme.color(ColorToken::SurfaceRaised)
                && (*corner_radius - SIDEBAR_ROW_RADIUS).abs() < 0.01
                && rect.min_x() > 300.0 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the hover card paints its raised fill");
    assert!((card.width() - 244.0).abs() < 0.01, "{card:?}");
}

/// Six app-supplied rows (with three group separators) draw in order; the
/// keyboard walks only the actionable rows, Enter runs the highlighted one
/// exactly once, and Escape closes without running anything.
#[test]
fn the_session_tray_lists_the_app_supplied_rows_in_order() {
    let app = app();

    let build = || {
        let labels = [
            ("Pin session", SIDEBAR_ICON_PIN_OUTLINE, false, false),
            ("Rename", "edit", false, false),
            ("Fork session", "branch", false, false),
            ("Copy Session ID", "copy", true, false),
            ("Archive session", "archive", true, false),
            ("Delete conversation", "trash-02", true, false),
        ];
        let counters: Vec<Rc<RefCell<usize>>> = (0..labels.len())
            .map(|_| Rc::new(RefCell::new(0usize)))
            .collect();
        let items: Vec<SidebarMenuItem> = labels
            .iter()
            .zip(counters.iter())
            .map(|((label, icon, separator, danger), counter)| {
                let counter = Rc::clone(counter);
                SidebarMenuItem::new(*label, icon, move || *counter.borrow_mut() += 1)
                    .with_separator_before(*separator)
                    .with_danger(*danger)
            })
            .collect();
        let ui = Rc::new(RefCell::new(AgentCardUi {
            menu_open: true,
            ..Default::default()
        }));
        let row: Box<dyn Element> = SidebarSessionRow::new("c1", "Work", "4min")
            .with_hovered(true)
            .with_ui(Rc::clone(&ui))
            .with_menu_items(items)
            .finish();
        (row, ui, counters)
    };

    let (mut row, _ui, counters) = build();
    let drawn = render_element(&mut row, vec2f(284.0, 500.0), &app);
    let tray_labels: Vec<String> = drawn
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText {
                text,
                origin,
                font_size,
                ..
            } if (*font_size - SIDEBAR_MENU_LABEL_SIZE).abs() < 0.01
                && origin.y > SIDEBAR_ROW_HEIGHT =>
            {
                Some(text.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        tray_labels,
        vec![
            "Pin session",
            "Rename",
            "Fork session",
            "Copy Session ID",
            "Archive session",
            "Delete conversation",
        ],
        "the tray draws the app's rows in order"
    );
    let separators = drawn
        .iter()
        .filter(|command| {
            matches!(
                command,
                RenderCommand::FillRect { rect, color, .. }
                    if *color == app.theme.color(ColorToken::Border)
                        && (rect.height() - SIDEBAR_MENU_SEPARATOR_HEIGHT).abs() < 0.01
            )
        })
        .count();
    assert_eq!(separators, 3, "one hairline per separator_before row");

    // ArrowDown walks the rows; Enter runs the highlighted one exactly once
    // and puts the tray away.
    for target in 0..counters.len() {
        let (mut row, ui, counters) = build();
        let _ = render_element(&mut row, vec2f(284.0, 500.0), &app);
        let mut event_ctx = EventContext::default();
        for _ in 0..target {
            assert!(row.dispatch_event(&key_event("ArrowDown"), &mut event_ctx, &app));
        }
        assert_eq!(
            ui.borrow().highlight,
            target,
            "the highlight walks actionable rows only"
        );
        assert!(row.dispatch_event(&key_event("Enter"), &mut event_ctx, &app));
        assert_eq!(
            *counters[target].borrow(),
            1,
            "Enter runs the highlighted row once"
        );
        assert!(!ui.borrow().menu_open, "and closes the tray");
        for (index, counter) in counters.iter().enumerate() {
            if index != target {
                assert_eq!(*counter.borrow(), 0, "no other row ran");
            }
        }
    }

    // Escape closes the tray and runs nothing.
    let (mut row, ui, counters) = build();
    let _ = render_element(&mut row, vec2f(284.0, 500.0), &app);
    let mut event_ctx = EventContext::default();
    row.dispatch_event(&key_event("ArrowDown"), &mut event_ctx, &app);
    row.dispatch_event(&key_event("ArrowDown"), &mut event_ctx, &app);
    assert!(row.dispatch_event(&key_event("Escape"), &mut event_ctx, &app));
    assert!(!ui.borrow().menu_open);
    assert!(counters.iter().all(|counter| *counter.borrow() == 0));
}

fn key_event(key: &str) -> DispatchedEvent {
    DispatchedEvent::KeyDown {
        key: key.to_string(),
        modifiers: crate::event::ModifiersState::none(),
    }
}

/// One workspace row's hover strip is DSH's `ProjectRow` pair: the
/// context-menu trigger and the New-session control, in that order, and the
/// create control runs the app's callback without opening the tray.
#[test]
fn a_workspace_row_draws_its_hover_strip_and_runs_its_controls() {
    let app = app();
    let mut row: Box<dyn Element> = workspace_row(true, default_group_ui()).finish();
    let commands = render_element(&mut row, vec2f(284.0, 1000.0), &app);
    let drawn: Vec<String> = icons(&commands);
    assert!(
        drawn.iter().any(|name| name == SIDEBAR_ICON_ELLIPSIS),
        "the row draws its context-menu trigger: {drawn:?}"
    );
    assert!(
        drawn.iter().any(|name| name == SIDEBAR_ICON_NEW_CHAT),
        "the row draws its New-session control: {drawn:?}"
    );
    // DSH's order: the trigger first, the create control last.
    let origin = |name: &str| {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon {
                    name: drawn,
                    origin,
                    ..
                } if drawn == name => Some(*origin),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the row draws {name:?}: {commands:?}"))
    };
    assert!(
        origin(SIDEBAR_ICON_ELLIPSIS).x < origin(SIDEBAR_ICON_NEW_CHAT).x,
        "the menu trigger leads the create control"
    );

    // A press on the New-session control runs its action and leaves the
    // tray closed.
    let created = Rc::new(RefCell::new(false));
    let flag = Rc::clone(&created);
    let mut row: Box<dyn Element> = SidebarGroupRow::new("goble", true)
        .with_hovered(true)
        .with_ui(Rc::new(RefCell::new(SidebarGroupUi::default())))
        .with_menu_items(vec![SidebarMenuItem::new("Rename", "edit", || {})])
        .with_on_create_session(move || *flag.borrow_mut() = true)
        .finish();
    let commands = render_element(&mut row, vec2f(284.0, 1000.0), &app);
    let new_chat = origin(SIDEBAR_ICON_NEW_CHAT);
    let at = new_chat + vec2f(8.0, 8.0);
    let mut ctx = EventContext::default();
    for event in [
        DispatchedEvent::MouseDown {
            position: at,
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: at,
            button: 0,
        },
    ] {
        row.dispatch_event(&event, &mut ctx, &app);
    }
    assert!(
        *created.borrow(),
        "the create control runs the app's action"
    );
}

/// The workspace tray is the app-supplied list (Rename, Show in Finder, then
/// Delete behind a separator); the dots toggle it, its rows run, and the row keeps the
/// strip on screen while the menu is up.
#[test]
fn a_workspace_row_opens_its_tray_and_keeps_the_strip_shown() {
    let app = app();
    let ui = default_group_ui();
    let mut row: Box<dyn Element> = workspace_row(true, Rc::clone(&ui)).finish();
    let commands = render_element(&mut row, vec2f(284.0, 1000.0), &app);
    let dots = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon { name, origin, .. } if name == SIDEBAR_ICON_ELLIPSIS => {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the hovered row draws its dots");
    let at = dots + vec2f(8.0, 8.0);
    let mut ctx = EventContext::default();
    for event in [
        DispatchedEvent::MouseDown {
            position: at,
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: at,
            button: 0,
        },
    ] {
        row.dispatch_event(&event, &mut ctx, &app);
    }
    assert!(ui.borrow().menu_open, "the dots open the workspace tray");
    // The app rebuilds the row every frame: build the frame the next one
    // would, over the same tray cell.
    let mut row: Box<dyn Element> = workspace_row(true, Rc::clone(&ui)).finish();
    let commands = render_element(&mut row, vec2f(284.0, 1000.0), &app);
    let labels = texts(&commands);
    assert!(
        labels
            .iter()
            .any(|(text, size)| text == "Rename" && (*size - SIDEBAR_MENU_LABEL_SIZE).abs() < 0.01),
        "the tray lists its rows: {labels:?}"
    );
    assert!(
        labels.iter().any(|(text, _)| text == "Show in Finder"),
        "the tray lists the reveal row: {labels:?}"
    );
    assert!(
        labels.iter().any(|(text, _)| text == "Delete workspace"),
        "the tray lists the destructive row: {labels:?}"
    );

    // The tray-open row keeps its strip: DSH's `menuOpen` keeps the
    // affordances up, so the dots do not vanish from under the pointer.
    let open = render_element(
        &mut workspace_row(
            true,
            Rc::new(RefCell::new(SidebarGroupUi {
                menu_open: true,
                highlight: 0,
            })),
        )
        .finish(),
        vec2f(284.0, 1000.0),
        &app,
    );
    assert!(
        icons(&open)
            .iter()
            .any(|name| name == SIDEBAR_ICON_ELLIPSIS),
        "the open row still draws its strip"
    );
}

/// DSH opens a context menu unfilled: the first row is focused but paints
/// no fill until the pointer or the keyboard reaches it. The sidebar trays
/// follow that, and the first arrow key enters the row walk at row 0.
#[test]
fn a_sidebar_tray_opens_unfilled_and_the_first_arrow_enters_the_walk() {
    let app = app();
    let ui = default_group_ui();
    let mut row: Box<dyn Element> = workspace_row(true, Rc::clone(&ui)).finish();
    let commands = render_element(&mut row, vec2f(284.0, 1000.0), &app);
    let dots = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon { name, origin, .. } if name == SIDEBAR_ICON_ELLIPSIS => {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the hovered row draws its dots");
    let at = dots + vec2f(8.0, 8.0);
    let mut ctx = EventContext::default();
    for event in [
        DispatchedEvent::MouseDown {
            position: at,
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: at,
            button: 0,
        },
    ] {
        row.dispatch_event(&event, &mut ctx, &app);
    }
    assert!(ui.borrow().menu_open, "the dots open the tray");
    assert_eq!(
        ui.borrow().highlight,
        NO_HIGHLIGHT,
        "opening paints no row: DSH's menu opens unfilled"
    );

    // The frame the next one would build: no selection band below the row.
    let frame = || {
        let mut row: Box<dyn Element> = workspace_row(true, Rc::clone(&ui)).finish();
        render_element(&mut row, vec2f(284.0, 1000.0), &app)
    };
    let bands = |commands: &[RenderCommand]| -> usize {
        commands
            .iter()
            .filter(|command| {
                matches!(
                    command,
                    RenderCommand::FillRect { rect, color, corner_radius }
                        if *color == app.theme.color(ColorToken::Selected)
                            && (*corner_radius - SIDEBAR_MENU_ROW_RADIUS).abs() < 0.01
                            && rect.min_y() > SIDEBAR_ROW_HEIGHT
                )
            })
            .count()
    };
    let unfilled = frame();
    assert_eq!(bands(&unfilled), 0, "no row is filled on open");

    // The first ArrowDown enters the walk at the first row.
    let mut row: Box<dyn Element> = workspace_row(true, Rc::clone(&ui)).finish();
    let _ = render_element(&mut row, vec2f(284.0, 1000.0), &app);
    assert!(row.dispatch_event(&key_event("ArrowDown"), &mut ctx, &app));
    assert_eq!(ui.borrow().highlight, 0, "Down enters at the first row");
    assert_eq!(bands(&frame()), 1, "and the first row paints its fill");
}

/// Enter on a freshly opened tray runs its first row even though no row is
/// painted: DSH focuses the first item on open, so keyboard activation does
/// not need an arrow first.
#[test]
fn enter_on_a_freshly_opened_tray_runs_the_first_row() {
    let app = app();
    let ui = default_group_ui();
    let runs = Rc::new(RefCell::new(0usize));
    let counter = Rc::clone(&runs);
    let items = vec![
        SidebarMenuItem::new("Rename", "edit", move || *counter.borrow_mut() += 1),
        SidebarMenuItem::new("Delete workspace", "trash-02", || {})
            .with_separator_before(true)
            .with_danger(true),
    ];
    let mut row: Box<dyn Element> = SidebarGroupRow::new("goble", true)
        .with_hovered(true)
        .with_ui(Rc::clone(&ui))
        .with_viewport_height(1000.0)
        .with_menu_items(items.clone())
        .with_on_create_session(|| {})
        .with_on_menu_open(|| {})
        .finish();
    let commands = render_element(&mut row, vec2f(284.0, 1000.0), &app);
    let dots = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon { name, origin, .. } if name == SIDEBAR_ICON_ELLIPSIS => {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the hovered row draws its dots");
    let at = dots + vec2f(8.0, 8.0);
    let mut ctx = EventContext::default();
    for event in [
        DispatchedEvent::MouseDown {
            position: at,
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: at,
            button: 0,
        },
    ] {
        row.dispatch_event(&event, &mut ctx, &app);
    }
    assert!(ui.borrow().menu_open);
    let mut next: Box<dyn Element> = SidebarGroupRow::new("goble", true)
        .with_hovered(true)
        .with_ui(Rc::clone(&ui))
        .with_viewport_height(1000.0)
        .with_menu_items(items)
        .with_on_create_session(|| {})
        .with_on_menu_open(|| {})
        .finish();
    let _ = render_element(&mut next, vec2f(284.0, 1000.0), &app);
    assert!(next.dispatch_event(&key_event("Enter"), &mut ctx, &app));
    assert_eq!(*runs.borrow(), 1, "Enter runs the first row straight away");
    assert!(!ui.borrow().menu_open, "and closes the tray");
}

/// A conversation row's hover strip is two controls in order — Archive, then
/// the vertical ellipsis tray trigger in the pin's old right-hand slot — and
/// Archive runs its callback without opening the tray. Pin is no longer a
/// quick button; `Pin session` lives in the ellipsis tray.
#[test]
fn a_session_row_draws_archive_and_a_vertical_ellipsis_tray_trigger() {
    let app = app();
    let mut row: Box<dyn Element> = session_row("4min", false, false)
        .with_hovered(true)
        .finish();
    let commands = render_element(&mut row, vec2f(284.0, 1000.0), &app);
    let drawn: Vec<String> = icons(&commands);
    let position = |name: &str| {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon {
                    name: drawn,
                    origin,
                    ..
                } if drawn == name => Some(*origin),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the row draws {name:?}: {commands:?}"))
    };
    for icon in [SIDEBAR_ICON_ELLIPSIS_VERTICAL, SIDEBAR_ICON_ARCHIVE] {
        assert!(
            drawn.iter().any(|name| name == icon),
            "the strip draws {icon:?}"
        );
    }
    assert!(
        !drawn.iter().any(|name| name == SIDEBAR_ICON_PIN_OUTLINE),
        "Pin is no longer a quick control: {drawn:?}"
    );
    assert!(
        !drawn.iter().any(|name| name == SIDEBAR_ICON_PIN_FILL),
        "a pinned row's hover strip does not draw the pin quick button: {drawn:?}"
    );
    assert!(
        !drawn.iter().any(|name| name == SIDEBAR_ICON_ELLIPSIS),
        "the conversation card's tray trigger is the vertical ellipsis, not horizontal dots"
    );
    assert!(
        position(SIDEBAR_ICON_ARCHIVE).x < position(SIDEBAR_ICON_ELLIPSIS_VERTICAL).x,
        "the vertical ellipsis occupies the pin's old right-hand slot"
    );

    let archived = Rc::new(RefCell::new(false));
    let archive_flag = Rc::clone(&archived);
    let mut row: Box<dyn Element> = SidebarSessionRow::new("c1", "Work", "4min")
        .with_hovered(true)
        .with_on_quick_archive(move || *archive_flag.borrow_mut() = true)
        .finish();
    let commands = render_element(&mut row, vec2f(284.0, 1000.0), &app);
    let archive = position(SIDEBAR_ICON_ARCHIVE);
    let mut ctx = EventContext::default();
    for event in [
        DispatchedEvent::MouseDown {
            position: archive + vec2f(8.0, 8.0),
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: archive + vec2f(8.0, 8.0),
            button: 0,
        },
    ] {
        row.dispatch_event(&event, &mut ctx, &app);
    }
    assert!(*archived.borrow(), "the Archive control runs its action");
    let _ = commands;
}

/// An archived conversation row offers the restore instead of Archive and no
/// Pin quick control; its vertical ellipsis tray trigger still occupies the
/// right-hand slot.
#[test]
fn an_archived_session_row_offers_only_the_restore() {
    let app = app();
    let mut row: Box<dyn Element> = SidebarSessionRow::new("c1", "Work", "4min")
        .with_archived(true)
        .with_hovered(true)
        .with_on_quick_archive(|| {})
        .finish();
    let commands = render_element(&mut row, vec2f(284.0, 1000.0), &app);
    let drawn: Vec<String> = icons(&commands);
    assert!(drawn.iter().any(|name| name == SIDEBAR_ICON_UNARCHIVE));
    assert!(!drawn.iter().any(|name| name == SIDEBAR_ICON_ARCHIVE));
    assert!(!drawn.iter().any(|name| name == SIDEBAR_ICON_PIN_OUTLINE));
    assert!(!drawn.iter().any(|name| name == SIDEBAR_ICON_PIN_FILL));
    assert!(drawn
        .iter()
        .any(|name| name == SIDEBAR_ICON_ELLIPSIS_VERTICAL));
}

/// Dark+light: in the conversation card's ellipsis popover the Pin and Delete
/// rows both read in normal ink (Pin label Text / icon Muted; Delete label
/// Text / icon Muted — never Error red), and hovering Delete paints the usual
/// menu row hover band with no red tint anywhere on that row.
#[test]
fn the_conversation_popover_pin_and_delete_use_normal_ink_dark_and_light() {
    use crate::theme::Theme;

    for theme in [Theme::dark(), Theme::light()] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let items = vec![
            SidebarMenuItem::new("Pin session", SIDEBAR_ICON_PIN_OUTLINE, || {}),
            SidebarMenuItem::new("Delete conversation", "trash-02", || {})
                .with_separator_before(true),
        ];
        let ui = Rc::new(RefCell::new(AgentCardUi {
            menu_open: true,
            highlight: usize::MAX,
            ..Default::default()
        }));
        let mut row: Box<dyn Element> = SidebarSessionRow::new("c1", "Work", "4min")
            .with_hovered(true)
            .with_ui(Rc::clone(&ui))
            .with_menu_items(items)
            .with_viewport_height(1000.0)
            .finish();
        let commands = render_element(&mut row, vec2f(284.0, 1000.0), &app);

        let label_ink = |label: &str| {
            commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText {
                        text,
                        color,
                        origin,
                        ..
                    } if text == label && origin.y > SIDEBAR_ROW_HEIGHT => Some(*color),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{}: the popover draws {label:?}", app.theme.name))
        };
        assert_eq!(
            label_ink("Pin session"),
            app.theme.color(ColorToken::Text),
            "{}: Pin session uses normal text ink",
            app.theme.name
        );
        assert_eq!(
            label_ink("Delete conversation"),
            app.theme.color(ColorToken::Text),
            "{}: Delete conversation uses normal text ink",
            app.theme.name
        );
        assert_ne!(
            label_ink("Delete conversation"),
            app.theme.color(ColorToken::Error),
            "{}: Delete is not red",
            app.theme.name
        );

        let icon_ink = |icon: &str| {
            commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawIcon {
                        name,
                        color,
                        origin,
                        ..
                    } if name == icon && origin.y > SIDEBAR_ROW_HEIGHT => Some(*color),
                    _ => None,
                })
                .unwrap_or_else(|| {
                    panic!("{}: the popover draws the {icon:?} icon", app.theme.name)
                })
        };
        assert_eq!(
            icon_ink(SIDEBAR_ICON_PIN_OUTLINE),
            app.theme.color(ColorToken::Muted),
            "{}: the Pin icon uses the normal icon ink",
            app.theme.name
        );
        assert_eq!(
            icon_ink("trash-02"),
            app.theme.color(ColorToken::Muted),
            "{}: the Delete icon uses the normal icon ink",
            app.theme.name
        );
        assert_ne!(
            icon_ink("trash-02"),
            app.theme.color(ColorToken::Error),
            "{}: no red Delete icon",
            app.theme.name
        );

        // Hovering the Delete row still paints the usual menu-row hover band
        // (ColorToken::Selected on the raised tray surface), not a red fill.
        let delete_y = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "Delete conversation" => {
                    Some(origin.y)
                }
                _ => None,
            })
            .expect("Delete conversation row origin");
        let mut hovered: Box<dyn Element> = SidebarSessionRow::new("c1", "Work", "4min")
            .with_hovered(true)
            .with_ui(Rc::clone(&ui))
            .with_menu_items(vec![
                SidebarMenuItem::new("Pin session", SIDEBAR_ICON_PIN_OUTLINE, || {}),
                SidebarMenuItem::new("Delete conversation", "trash-02", || {})
                    .with_separator_before(true),
            ])
            .with_viewport_height(1000.0)
            .finish();
        let _ = hovered.layout(
            SizeConstraint::loose(vec2f(284.0, 1000.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = PaintContext::new(crate::render::Renderer::new());
        ctx.cursor_inside = true;
        ctx.cursor_position = vec2f(150.0, delete_y + 8.0);
        hovered.paint(vec2f(0.0, 0.0), &mut ctx, &app);
        let hovered_commands = ctx
            .renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default();
        assert!(
            hovered_commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { rect, color, corner_radius }
                    if *color == app.theme.color(ColorToken::Selected)
                        && (*corner_radius - SIDEBAR_MENU_ROW_RADIUS).abs() < 0.01
                        && rect.min_y() <= delete_y
                        && rect.max_y() >= delete_y
            )),
            "{}: hovering Delete paints the usual row hover band: {hovered_commands:?}",
            app.theme.name
        );
        assert!(
            hovered_commands.iter().all(|command| !matches!(
                command,
                RenderCommand::FillRect { color, .. }
                    if *color == app.theme.color(ColorToken::Error)
            )),
            "{}: no red fill on the Delete row",
            app.theme.name
        );
    }
}

/// LW (TODOs 2353-2354): the conversation card's archive and vertical
/// ellipsis controls sit as one compact pair — the archive glyph is closer to
/// the ellipsis than the old 13pt workspace gap, and their hit boxes still
/// meet without overlapping.
#[test]
fn the_session_card_actions_are_one_compact_cluster() {
    let app = app();
    let mut row: Box<dyn Element> = SidebarSessionRow::new("c1", "Work", "4min")
        .with_hovered(true)
        .with_on_quick_archive(|| {})
        .finish();
    let commands = render_element(&mut row, vec2f(284.0, 1000.0), &app);
    let icon = |name: &str| {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon {
                    name: drawn,
                    origin,
                    size,
                    ..
                } if drawn == name => Some((*origin, *size)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the row draws {name:?}: {commands:?}"))
    };
    let (archive, archive_size) = icon(SIDEBAR_ICON_ARCHIVE);
    let (ellipsis, ellipsis_size) = icon(SIDEBAR_ICON_ELLIPSIS_VERTICAL);
    assert!(
        ellipsis.x > archive.x,
        "archive stays left of the ellipsis trigger: {archive:?} / {ellipsis:?}"
    );
    let origin_gap = ellipsis.x - archive.x;
    assert!(
        origin_gap < 22.0,
        "the two actions read as one compact cluster: origin gap {origin_gap}"
    );
    let centre_gap = (ellipsis.x + ellipsis_size / 2.0) - (archive.x + archive_size / 2.0);
    assert!(
        (centre_gap - 20.0).abs() < 0.01,
        "the slots are 16pt plus the compact 4pt gap: centre gap {centre_gap}"
    );
    assert!(
        SIDEBAR_QUICK_SLOT + SIDEBAR_SESSION_QUICK_GAP >= SIDEBAR_SESSION_QUICK_HIT,
        "the compact hit targets do not overlap"
    );
    assert!(
        (session_quick_strip_width(2) - (2.0 * SIDEBAR_QUICK_SLOT + SIDEBAR_SESSION_QUICK_GAP))
            .abs()
            < 0.01
    );
}

/// LW (TODOs 2354-2355): while the chord modifier is held a conversation card
/// shows its modifier-digit shortcut chip — `⌘3` on macOS (Command glyph
/// immediately followed by the digit, no `+`), `Ctrl+3` on Linux/Windows — in
/// place of the time, and its hover actions are not drawn. Releasing the
/// modifier restores the time / regular action strip.
#[test]
fn a_command_held_card_shows_its_digit_chip_and_hides_its_actions() {
    use crate::shortcut_platform::ShortcutPlatform;
    use crate::theme::Theme;

    let platform = ShortcutPlatform::CURRENT;

    for theme in [Theme::dark(), Theme::light()] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let render = |held: bool, hovered: bool| {
            let mut row: Box<dyn Element> = SidebarSessionRow::new("c1", "Work", "4min")
                .with_on_quick_archive(|| {})
                .with_command_held(held)
                .with_shortcut_digit(3)
                .with_hovered(hovered)
                .finish();
            render_element(&mut row, vec2f(284.0, 1000.0), &app)
        };
        let modifier_present = |commands: &[RenderCommand]| -> bool {
            if platform.is_mac() {
                icons(commands).iter().any(|name| name == "key-command")
            } else {
                texts(commands)
                    .iter()
                    .any(|(text, _)| text == platform.command_prefix())
            }
        };

        // Resting while the modifier is held: the chip replaces the time.
        let held = render(true, false);
        let digit = held
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    text,
                    origin,
                    color,
                    ..
                } if text == "3" => Some((*origin, *color)),
                _ => None,
            })
            .expect("the shortcut chip draws its digit");
        assert_eq!(
            digit.1,
            app.theme.color(ColorToken::Muted),
            "the chip uses the quiet muted ink"
        );
        if platform.is_mac() {
            let command = held
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawIcon {
                        name,
                        origin,
                        size,
                        color,
                        ..
                    } if name == "key-command" => Some((*origin, *size, *color)),
                    _ => None,
                })
                .expect("the Command shortcut chip draws its glyph");
            assert_eq!(
                command.2,
                app.theme.color(ColorToken::Muted),
                "the chip uses the quiet muted ink"
            );
            assert_eq!(digit.1, command.2);
            assert!(
                (digit.0.x - (command.0.x + command.1)).abs() < 0.01,
                "the Command icon and key glyph have no gap between them: icon {:?}+{}, digit {:?}",
                command.0,
                command.1,
                digit.0
            );
            let command_icons = icons(&held)
                .iter()
                .filter(|name| *name == "key-command")
                .count();
            assert_eq!(command_icons, 1, "one Command icon per card chip");
            assert!(
                !texts(&held).iter().any(|(text, _)| text.contains('+')),
                "the macOS shortcut chip draws no plus sign: {:?}",
                texts(&held)
            );
        } else {
            let modifier = held
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText {
                        text,
                        origin,
                        color,
                        ..
                    } if text == platform.command_prefix() => Some((*origin, *color)),
                    _ => None,
                })
                .expect("the non-macOS chip draws its Ctrl+ prefix");
            assert_eq!(
                modifier.1,
                app.theme.color(ColorToken::Muted),
                "the chip uses the quiet muted ink"
            );
            assert_eq!(digit.1, modifier.1);
            assert!(
                digit.0.x > modifier.0.x && (digit.0.y - modifier.0.y).abs() < 2.0,
                "the Ctrl+ prefix and key sit on one line: modifier {:?}, digit {:?}",
                modifier.0,
                digit.0
            );
            assert!(
                !icons(&held).iter().any(|name| name == "key-command"),
                "non-macOS chips never draw the Command glyph"
            );
        }
        assert!(
            !texts(&held).iter().any(|(text, _)| text == "4min"),
            "the time is replaced by the shortcut chip: {:?}",
            texts(&held)
        );

        // Hovering while the modifier is held keeps the chip and hides both actions.
        let held_hover = render(true, true);
        assert!(
            modifier_present(&held_hover),
            "the shortcut chip stays visible under the pointer"
        );
        let hover_icons = icons(&held_hover);
        assert!(
            !hover_icons.iter().any(|name| name == SIDEBAR_ICON_ARCHIVE),
            "Archive is not rendered while the modifier is held: {hover_icons:?}"
        );
        assert!(
            !hover_icons
                .iter()
                .any(|name| name == SIDEBAR_ICON_ELLIPSIS_VERTICAL),
            "the ellipsis is not rendered while the modifier is held: {hover_icons:?}"
        );
        assert!(
            !hover_icons.iter().any(|name| name == SIDEBAR_ICON_PIN_FILL),
            "the resting pin is replaced by the chip too: {hover_icons:?}"
        );

        // Release with the pointer still on the card: regular actions return.
        let released_hover = render(false, true);
        let released_icons = icons(&released_hover);
        assert!(
            released_icons
                .iter()
                .any(|name| name == SIDEBAR_ICON_ARCHIVE),
            "releasing the modifier restores Archive: {released_icons:?}"
        );
        assert!(
            released_icons
                .iter()
                .any(|name| name == SIDEBAR_ICON_ELLIPSIS_VERTICAL),
            "releasing the modifier restores the ellipsis: {released_icons:?}"
        );
        assert!(
            !modifier_present(&released_hover),
            "the shortcut chip is gone after release: {released_icons:?}"
        );
        assert!(
            !texts(&released_hover).iter().any(|(text, _)| text == "3"),
            "no shortcut digit remains after release"
        );

        // Release at rest: the time is restored.
        let released = render(false, false);
        assert!(
            texts(&released).iter().any(|(text, _)| text == "4min"),
            "releasing the modifier restores the time: {:?}",
            texts(&released)
        );
        assert!(
            !modifier_present(&released),
            "no chip at rest without the chord modifier"
        );
    }
}

/// LW (TODO 2354): the New conversation row advertises its modifier+N shortcut
/// as a chip at the trailing edge — `⌘N` on macOS (Command icon, no `+`, no
/// gap), `Ctrl+N` on Linux/Windows.
#[test]
fn the_new_conversation_row_shows_command_n_without_plus_or_gap() {
    use crate::shortcut_platform::ShortcutPlatform;
    use crate::theme::Theme;

    let platform = ShortcutPlatform::CURRENT;
    for theme in [Theme::dark(), Theme::light()] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let mut row: Box<dyn Element> =
            SidebarActionRow::new(SIDEBAR_ICON_NEW_CHAT, "New conversation")
                .with_paint_inset(0.0)
                .with_selected(true)
                .with_shortcut("N")
                .finish();
        let commands = render_element(&mut row, vec2f(284.0, 1000.0), &app);
        let label_at = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "New conversation" => {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the New conversation row draws its label");
        let n_at = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "N" => Some(*origin),
                _ => None,
            })
            .expect("the New conversation row draws the N shortcut key");
        assert!(
            n_at.x > label_at.x,
            "the shortcut chip sits at the trailing end of the row"
        );
        if platform.is_mac() {
            let command_at = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawIcon {
                        name, origin, size, ..
                    } if name == "key-command" => Some((*origin, *size)),
                    _ => None,
                })
                .expect("the New conversation row draws the Command icon");
            assert!(
                (n_at.x - (command_at.0.x + command_at.1)).abs() < 0.01,
                "the Command icon and N have no gap: icon {command_at:?}, N {n_at:?}"
            );
            assert!(
                !texts(&commands).iter().any(|(text, _)| text.contains('+')),
                "the macOS shortcut chip draws no plus sign: {:?}",
                texts(&commands)
            );
            assert_eq!(
                icons(&commands)
                    .iter()
                    .filter(|name| *name == "key-command")
                    .count(),
                1,
                "one Command glyph for the row's chip"
            );
        } else {
            let modifier_at = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. }
                        if text == platform.command_prefix() =>
                    {
                        Some(*origin)
                    }
                    _ => None,
                })
                .expect("the non-macOS row draws its Ctrl+ prefix");
            assert!(
                n_at.x > modifier_at.x && (n_at.y - modifier_at.y).abs() < 0.5,
                "the Ctrl+ prefix and N share the chip line: modifier {modifier_at:?}, N {n_at:?}"
            );
            assert!(
                !icons(&commands).iter().any(|name| name == "key-command"),
                "non-macOS rows never draw the Command icon"
            );
        }
    }

    // Without the chord modifier the row draws no shortcut chip.
    let app = app();
    let mut plain: Box<dyn Element> =
        SidebarActionRow::new(SIDEBAR_ICON_NEW_CHAT, "New conversation")
            .with_paint_inset(0.0)
            .finish();
    let commands = render_element(&mut plain, vec2f(284.0, 1000.0), &app);
    assert!(
        !icons(&commands).iter().any(|name| name == "key-command"),
        "no Command chip with the modifier released"
    );
    assert!(
        !texts(&commands).iter().any(|(text, _)| text == "N"),
        "no N shortcut key with the modifier released"
    );
    assert!(
        !texts(&commands)
            .iter()
            .any(|(text, _)| text == platform.command_prefix()),
        "no modifier prefix with the modifier released"
    );
}
