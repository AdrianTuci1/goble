use super::*;

use crate::geometry::vec2f;
use crate::render::RenderCommand;
use crate::test_util::render_element;

fn app() -> AppContext {
    AppContext::default()
}

fn texts(commands: &[RenderCommand]) -> Vec<(String, f32)> {
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText {
                text, font_size, ..
            } => Some((text.clone(), *font_size)),
            _ => None,
        })
        .collect()
}

fn icons(commands: &[RenderCommand]) -> Vec<String> {
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawIcon { name, .. } => Some(name.clone()),
            _ => None,
        })
        .collect()
}

/// The boxes of every drawn instance of one atlas glyph, left to right.
fn icon_boxes(commands: &[RenderCommand], name: &str) -> Vec<RectF> {
    let mut boxes: Vec<RectF> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawIcon {
                name: icon,
                origin,
                size,
                ..
            } if icon == name => Some(rectf(origin.x, origin.y, *size, *size)),
            _ => None,
        })
        .collect();
    boxes.sort_by(|a, b| a.min_x().total_cmp(&b.min_x()));
    boxes
}

/// The box one drawn run occupies, measured the way the renderer will draw
/// it. `None` when the run is not painted.
fn drawn_text_box(commands: &[RenderCommand], run: &str) -> Option<RectF> {
    commands.iter().find_map(|command| match command {
        RenderCommand::DrawText {
            text,
            origin,
            font_size,
            line_height,
            max_width,
            ..
        } if text == run => {
            let size = measure_text(text, *font_size, *line_height, *max_width);
            Some(rectf(origin.x, origin.y, size.x, size.y))
        }
        _ => None,
    })
}

/// DSH's compact buckets: now / 4min / 17h / 2d / 3mo / 1y.
#[test]
fn the_compact_relative_time_uses_dsh_buckets() {
    let now = chrono::DateTime::parse_from_rfc3339("2026-11-17T12:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let at = |s: &str| sidebar_relative_time_at(now, s);
    assert_eq!(at("2026-11-17T11:59:30Z"), "now");
    assert_eq!(at("2026-11-17T11:56:00Z"), "4min");
    assert_eq!(at("2026-11-16T19:00:00Z"), "17h");
    assert_eq!(at("2026-11-15T12:00:00Z"), "2d");
    assert_eq!(at("2026-08-17T12:00:00Z"), "3mo");
    assert_eq!(at("2025-01-01T12:00:00Z"), "1y");
}

#[test]
fn a_long_title_is_truncated_with_an_ellipsis() {
    let wide = truncate_with_ellipsis("Redesign the sidebar", 14.0, 20.0, 400.0);
    assert_eq!(wide, "Redesign the sidebar");
    let cut = truncate_with_ellipsis("Redesign the sidebar", 14.0, 20.0, 60.0);
    assert!(
        cut.ends_with('…'),
        "the cut title ends in an ellipsis: {cut:?}"
    );
    assert!(cut.chars().count() < "Redesign the sidebar".chars().count());
}

/// 1554/1556: a remote conversation draws EXACTLY ONE cloud, immediately to
/// the right of the title. The elapsed timer carries no cloud and keeps the
/// same right-aligned slot a local row's timer uses; a local row draws no
/// cloud at all.
#[test]
fn a_remote_session_row_clouds_only_the_title() {
    use crate::theme::Theme;

    let long_title =
        "Open-source project for a self-hosted virtual private server with a very long name";
    for theme in [Theme::dark(), Theme::light()] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let render = |title: &str, remote: bool| {
            let mut row: Box<dyn Element> = SidebarSessionRow::new("c1", title, "4min")
                .with_remote(remote)
                .finish();
            render_element(&mut row, vec2f(300.0, 1000.0), &app)
        };

        // The short remote row: one title cloud, then the timer.
        let remote = render("Redesign the sidebar", true);
        let title =
            drawn_text_box(&remote, "Redesign the sidebar").expect("the row draws its title");
        let time = drawn_text_box(&remote, "4min").expect("the row draws its timer");
        let clouds = icon_boxes(&remote, SIDEBAR_ICON_CLOUD);
        assert_eq!(
            clouds.len(),
            1,
            "a remote row draws exactly one cloud, beside the title: {:?}",
            icons(&remote)
        );
        let title_cloud = clouds[0];
        assert!(
            title_cloud.min_x() >= title.max_x() - 0.01,
            "the title cloud follows the title: title {title:?} cloud {title_cloud:?}"
        );
        assert!(
            (title_cloud.min_x() - title.max_x() - SIDEBAR_TITLE_CLOUD_GAP).abs() <= 1.0,
            "and sits immediately after it: title {title:?} cloud {title_cloud:?}"
        );
        assert!(
            title_cloud.max_x() < time.min_x() - SIDEBAR_TRAILING_GAP,
            "the only cloud is the title's, not the timer's: cloud {title_cloud:?} time {time:?}"
        );

        // A local row draws no cloud, and its timer sits at the same
        // right-aligned x as the remote row's.
        let local = render("Redesign the sidebar", false);
        assert!(
            icon_boxes(&local, SIDEBAR_ICON_CLOUD).is_empty(),
            "a local row draws no cloud: {:?}",
            icons(&local)
        );
        let local_time = drawn_text_box(&local, "4min").expect("the local row draws its timer");
        assert!(
            (local_time.max_x() - time.max_x()).abs() <= 0.01,
            "the timer keeps its right-aligned slot: local {local_time:?} remote {time:?}"
        );

        // A title too long for the cell clips before the title cloud, never
        // under it: the ellipsized run ends at the icon's lead edge.
        let clipped = render(long_title, true);
        let (drawn, boxed) = clipped
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    text,
                    origin,
                    font_size,
                    line_height,
                    max_width,
                    ..
                } if (*font_size - SIDEBAR_TITLE_SIZE).abs() < 0.01 => {
                    let size = measure_text(text, *font_size, *line_height, *max_width);
                    Some((text.clone(), rectf(origin.x, origin.y, size.x, size.y)))
                }
                _ => None,
            })
            .expect("the clipped row draws its title");
        assert!(
            drawn.ends_with('…'),
            "the long title is truncated with an ellipsis: {drawn:?}"
        );
        let clipped_cloud = icon_boxes(&clipped, SIDEBAR_ICON_CLOUD)[0];
        assert!(
            boxed.max_x() <= clipped_cloud.min_x() + 0.01,
            "the clipped title ends before the cloud: title {boxed:?} cloud {clipped_cloud:?}"
        );
        assert!(
            (clipped_cloud.min_x() - boxed.max_x() - SIDEBAR_TITLE_CLOUD_GAP).abs() <= 1.0,
            "and the cloud follows the clipped title: title {boxed:?} cloud {clipped_cloud:?}"
        );
    }
}

/// The group row is 32pt, leads with the stroke folder and swaps it for the
/// filled disclosure triangle while hovered.
#[test]
fn a_group_row_swaps_its_folder_for_the_triangle_on_hover() {
    let app = app();
    let mut rest: Box<dyn Element> = SidebarGroupRow::new("goble", false).finish();
    let resting = render_element(&mut rest, vec2f(240.0, 32.0), &app);
    assert!(icons(&resting)
        .iter()
        .any(|name| name == SIDEBAR_ICON_FOLDER_CLOSE));
    assert!(!icons(&resting)
        .iter()
        .any(|name| name == SIDEBAR_ICON_TRIANGLE_RIGHT));

    let mut hovered: Box<dyn Element> = SidebarGroupRow::new("goble", false)
        .with_hovered(true)
        .finish();
    let drawn = render_element(&mut hovered, vec2f(240.0, 32.0), &app);
    assert!(icons(&drawn)
        .iter()
        .any(|name| name == SIDEBAR_ICON_TRIANGLE_RIGHT));
    assert!(!icons(&drawn)
        .iter()
        .any(|name| name == SIDEBAR_ICON_FOLDER_CLOSE));
    let band = drawn
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                corner_radius,
                ..
            } if (*corner_radius - SIDEBAR_ROW_RADIUS).abs() < 0.01 => Some(*rect),
            _ => None,
        })
        .expect("the hovered group paints its rounded card");
    assert!((band.height() - SIDEBAR_ROW_HEIGHT).abs() < 0.01);
    assert!((band.min_x() - SIDEBAR_PAINT_INSET).abs() < 0.01);
}

/// 1555: the active project/folder NAME keeps the previous normal label
/// colour (not the live accent / blue) in both dark and light, while the
/// folder glyph keeps its previous Focus blue. A custom accent does not
/// repaint the name either. Selection/hover remain the row's own band.
#[test]
fn an_active_workspace_folder_keeps_the_previous_label_colour() {
    use crate::theme::Theme;

    for theme in [Theme::dark(), Theme::light()] {
        for accent in [None, Some(ColorU::hex(0x8b5cf6))] {
            let mut theme = theme.clone();
            theme.custom_accent = accent;
            let app = AppContext {
                theme,
                ..AppContext::default()
            };
            let mut row: Box<dyn Element> = SidebarGroupRow::new("goble", false)
                .with_active(true)
                .finish();
            let commands = render_element(&mut row, vec2f(240.0, 32.0), &app);

            let folder = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawIcon { name, color, .. }
                        if name == SIDEBAR_ICON_FOLDER_CLOSE =>
                    {
                        Some(*color)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("the active folder is drawn: {commands:?}"));
            assert_eq!(
                folder,
                app.theme.color(ColorToken::Focus),
                "{}: the folder glyph keeps the previous Focus blue",
                app.theme.name
            );
            let label = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, color, .. } if text == "goble" => Some(*color),
                    _ => None,
                })
                .expect("the group label is drawn");
            assert_eq!(
                label,
                app.theme.color(ColorToken::Text),
                "{}: the folder name is the normal label ink, never the accent",
                app.theme.name
            );
        }
    }
}

/// 1555: the restored name colour is per theme, and the row still paints
/// the same hover and open-menu (selected) bands it did before the colour
/// change, with the name staying the normal label ink in each.
#[test]
fn the_normal_folder_name_keeps_the_selection_and_hover_bands() {
    use crate::theme::Theme;

    for theme in [Theme::dark(), Theme::light()] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        for (menu_open, token) in [(false, ColorToken::Hover), (true, ColorToken::Selected)] {
            let mut ui = SidebarGroupUi::default();
            ui.menu_open = menu_open;
            let mut row: Box<dyn Element> = SidebarGroupRow::new("goble", false)
                .with_active(true)
                .with_hovered(true)
                .with_ui(Rc::new(RefCell::new(ui)))
                .finish();
            let commands = render_element(&mut row, vec2f(240.0, 32.0), &app);
            assert!(
                commands.iter().any(|command| matches!(
                    command,
                    RenderCommand::FillRect { color, .. }
                        if *color == app.theme.color(token)
                )),
                "{}: the row keeps its {token:?} band",
                app.theme.name
            );
            let label = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, color, .. } if text == "goble" => Some(*color),
                    _ => None,
                })
                .expect("the group label is drawn");
            assert_eq!(
                label,
                app.theme.color(ColorToken::Text),
                "{}: the selected/hovered name stays the normal label ink",
                app.theme.name
            );
        }
    }
}

/// A resting session row draws the 10pt relative time and no action button;
/// hovering swaps the time for the vertical ellipsis menu trigger and paints
/// the Hover band; the selected row paints the Selected band.
#[test]
fn a_session_row_swaps_its_time_for_the_action_button_on_hover() {
    let app = app();
    let mut rest: Box<dyn Element> =
        SidebarSessionRow::new("c1", "Redesign the sidebar", "4min").finish();
    let resting = render_element(&mut rest, vec2f(240.0, 32.0), &app);
    assert!(texts(&resting)
        .iter()
        .any(|(text, size)| text == "4min" && (*size - 10.0).abs() < 0.01));
    assert!(!icons(&resting)
        .iter()
        .any(|name| name == SIDEBAR_ICON_ELLIPSIS_VERTICAL));

    let mut hovered: Box<dyn Element> =
        SidebarSessionRow::new("c1", "Redesign the sidebar", "4min")
            .with_hovered(true)
            .finish();
    let drawn = render_element(&mut hovered, vec2f(240.0, 32.0), &app);
    assert!(icons(&drawn)
        .iter()
        .any(|name| name == SIDEBAR_ICON_ELLIPSIS_VERTICAL));
    assert!(
        !icons(&drawn)
            .iter()
            .any(|name| name == SIDEBAR_ICON_ELLIPSIS),
        "the conversation card's menu trigger is the vertical ellipsis, not the horizontal dots"
    );
    assert!(!texts(&drawn).iter().any(|(text, _)| text == "4min"));
    assert!(drawn.iter().any(|command| matches!(
        command,
        RenderCommand::FillRect { color, .. } if *color == app.theme.color(ColorToken::Hover)
    )));

    let mut selected: Box<dyn Element> =
        SidebarSessionRow::new("c1", "Redesign the sidebar", "4min")
            .with_selected(true)
            .finish();
    let drawn = render_element(&mut selected, vec2f(240.0, 32.0), &app);
    assert!(drawn.iter().any(|command| matches!(
        command,
        RenderCommand::FillRect { color, .. } if *color == app.theme.color(ColorToken::Selected)
    )));
}

/// 1387/1388: the live status lives in the trailing slot where the elapsed
/// time rests; it replaces the label. Done is one plain dot in the live
/// Appearance accent, with no success colour or check icon.
#[test]
fn the_far_right_slot_shows_status_instead_of_the_elapsed_time() {
    let app = app();
    let time = "4min";
    let mut rest: Box<dyn Element> = SidebarSessionRow::new("c1", "Work", time).finish();
    let resting = render_element(&mut rest, vec2f(284.0, 32.0), &app);
    assert!(texts(&resting).iter().any(|(text, _)| text == time));

    let mut running: Box<dyn Element> = SidebarSessionRow::new("c1", "Work", time)
        .with_status(ConversationStatus::Running)
        .finish();
    let drawn = render_element(&mut running, vec2f(284.0, 32.0), &app);
    assert!(
        drawn.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { color, .. }
                if *color == app.theme.color(ColorToken::Muted)
        )),
        "the running spinner paints its muted arc"
    );
    assert!(
        !texts(&drawn).iter().any(|(text, _)| text == time),
        "the status replaces the elapsed time: {:?}",
        texts(&drawn)
    );

    let mut waiting: Box<dyn Element> = SidebarSessionRow::new("c1", "Work", time)
        .with_status(ConversationStatus::Waiting)
        .finish();
    let drawn = render_element(&mut waiting, vec2f(284.0, 32.0), &app);
    assert!(!icons(&drawn)
        .iter()
        .any(|name| name == SIDEBAR_ICON_STATUS_RUNNING));
    assert!(
        !texts(&drawn).iter().any(|(text, _)| text == time),
        "the waiting dot replaces the elapsed time"
    );
    assert!(drawn.iter().any(|command| matches!(
        command,
        RenderCommand::FillRect { color, .. } if *color == app.theme.color(ColorToken::Warning)
    )));

    // Done: a simple accent dot, far to the right, and no green fill.
    let mut done: Box<dyn Element> = SidebarSessionRow::new("c1", "Work", time)
        .with_status(ConversationStatus::Success)
        .finish();
    let drawn = render_element(&mut done, vec2f(284.0, 32.0), &app);
    assert!(
        !texts(&drawn).iter().any(|(text, _)| text == time),
        "the done dot replaces the elapsed time"
    );
    let accent = crate::elements::live_accent(&app);
    assert_eq!(
        accent,
        crate::ColorU::hex(crate::elements::DEFAULT_SWITCH_ACCENT),
        "the default done dot is the Appearance accent, not the neutral built-in token"
    );
    let dot = drawn
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. } if *color == accent => Some(*rect),
            _ => None,
        })
        .find(|rect| (rect.width() - SIDEBAR_STATUS_DOT * 0.6).abs() < 0.01)
        .expect("the done row paints one accent dot");
    assert!(
        dot.min_x() > 200.0,
        "the status sits in the far-right slot: {dot:?}"
    );
    assert!(
        !drawn.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { color, .. }
                if *color == app.theme.color(ColorToken::Success)
        )),
        "Done no longer paints the success colour"
    );
}

/// 1455: a custom Appearance accent (red/purple) is the colour the done
/// dot's pixels take, exactly like the Update pill and the Teamwork track.
/// The neutral built-in `Accent` token and the success green must not leak
/// into the dot.
#[test]
fn the_done_dot_pixels_take_a_custom_appearance_accent() {
    for (name, hex) in [("red", 0xe11d48u32), ("purple", 0x8b5cf6)] {
        let mut app = app();
        app.theme.custom_accent = Some(crate::ColorU::hex(hex));
        let mut row: Box<dyn Element> = SidebarSessionRow::new("c1", "Work", "4min")
            .with_status(ConversationStatus::Success)
            .finish();
        let drawn = render_element(&mut row, vec2f(284.0, 32.0), &app);
        let expected = crate::ColorU::hex(hex);
        let dot = drawn
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. } if *color == expected => Some(*rect),
                _ => None,
            })
            .find(|rect| (rect.width() - SIDEBAR_STATUS_DOT * 0.6).abs() < 0.01)
            .unwrap_or_else(|| panic!("the {name} custom accent dot is painted: {drawn:?}"));
        assert!(
            dot.min_x() > 200.0,
            "the custom {name} dot keeps the far-right status slot: {dot:?}"
        );
        for forbidden in [
            app.theme.color(ColorToken::Accent),
            app.theme.color(ColorToken::Success),
            app.theme.color(ColorToken::Muted),
        ]
        .into_iter()
        .filter(|forbidden| *forbidden != expected)
        {
            assert!(
                !drawn.iter().any(|command| matches!(
                    command,
                    RenderCommand::FillRect { rect, color, .. }
                        if *color == forbidden
                            && (rect.width() - SIDEBAR_STATUS_DOT * 0.6).abs() < 0.01
                )),
                "the {name} dot is not neutral/green/other ink: {drawn:?}"
            );
        }
    }
}

/// 1387: a conversation with no project drops the leading indent and starts
/// flush with the row's content edge, while a project row keeps it.
#[test]
fn a_no_project_row_is_flush_while_a_project_row_keeps_its_indent() {
    let app = app();
    let title_x = |row: &mut Box<dyn Element>| -> f32 {
        let drawn = render_element(row, vec2f(240.0, 32.0), &app);
        drawn
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { origin, text, .. } if text == "Work" => Some(origin.x),
                _ => None,
            })
            .expect("the row draws its title")
    };
    let mut project: Box<dyn Element> = SidebarSessionRow::new("c1", "Work", "4min").finish();
    let mut loose: Box<dyn Element> = SidebarSessionRow::new("c2", "Work", "4min")
        .without_leading_mark()
        .finish();
    let project_x = title_x(&mut project);
    let loose_x = title_x(&mut loose);
    assert!(
        (loose_x - (SIDEBAR_PAINT_INSET + SIDEBAR_ROW_PADDING_START)).abs() < 0.5,
        "the no-project row starts at the content edge: {loose_x}"
    );
    assert!(
        project_x > loose_x + SIDEBAR_LEADING_SLOT_W,
        "the project row keeps the leading slot: {project_x} vs {loose_x}"
    );
}

/// The drag insert marker: a 2pt accent rule plus the DSH arrow head.
#[test]
fn the_drag_insert_marker_paints_an_accent_rule_and_arrow() {
    let app = app();
    let drag = std::rc::Rc::new(std::cell::RefCell::new(SidebarDrag {
        press: None,
        active: true,
        marker: Some(("c1".to_string(), true)),
    }));
    let mut row: Box<dyn Element> = SidebarSessionRow::new("c1", "Work", "now")
        .with_drag(drag)
        .finish();
    let drawn = render_element(&mut row, vec2f(240.0, 32.0), &app);
    // The spec cue colour is the cyan focus/accent cue (web palette.accent).
    let accent = app.theme.color(ColorToken::Focus);
    assert!(drawn.iter().any(|command| matches!(
        command,
        RenderCommand::FillRect { rect, color, .. }
            if *color == accent && (rect.height() - 2.0).abs() < 0.01
    )));
    assert!(drawn.iter().any(|command| matches!(
        command,
        RenderCommand::DrawIcon { name, color, .. }
            if name == SIDEBAR_ICON_TRIANGLE_RIGHT && *color == accent
    )));
}

#[test]
fn the_header_icon_button_is_twenty_eight_points() {
    let app = app();
    let mut button: Box<dyn Element> = SidebarIconButton::new(SIDEBAR_ICON_SLIDERS).finish();
    let size = button.layout(
        crate::elements::SizeConstraint::loose(vec2f(200.0, 200.0)),
        &mut LayoutContext::default(),
        &app,
    );
    assert!((size.x - 28.0).abs() < 0.01 && (size.y - 28.0).abs() < 0.01);
}

/// The "New conversation" row: the list rows' 32pt anatomy, but its painted
/// card spans the whole sidebar column (no 3pt paint inset) so it reads as
/// the sidebar's own button. Its content still starts where the list rows'
/// content starts, so the glyphs and labels line up.
#[test]
fn the_new_conversation_row_is_a_full_width_rounded_action() {
    let app = app();
    let mut row: Box<dyn Element> =
        SidebarActionRow::new(SIDEBAR_ICON_NEW_CHAT, "New conversation")
            .with_paint_inset(0.0)
            .with_hovered(true)
            .finish();
    let drawn = render_element(&mut row, vec2f(284.0, 40.0), &app);

    let band = drawn
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == app.theme.color(ColorToken::Hover)
                && (*corner_radius - SIDEBAR_ROW_RADIUS).abs() < 0.01 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the hovered action row paints its rounded band");
    assert!(
        band.min_x().abs() < 0.01 && (band.width() - 284.0).abs() < 0.01,
        "the band spans the column's content width: {band:?}"
    );
    assert!(
        (band.height() - SIDEBAR_ROW_HEIGHT).abs() < 0.01,
        "and it is one 32pt row high: {band:?}"
    );
    assert!(icons(&drawn)
        .iter()
        .any(|name| name == SIDEBAR_ICON_NEW_CHAT));
    assert!(texts(&drawn).iter().any(
        |(text, size)| text == "New conversation" && (*size - SIDEBAR_TITLE_SIZE).abs() < 0.01
    ));

    // The glyph starts where a list row's leading slot starts: the card is
    // 3 further out, so its padding is 3 further in.
    let glyph = drawn
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon { name, origin, .. } if name == SIDEBAR_ICON_NEW_CHAT => {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the leading glyph");
    assert!(
        (glyph.x - (SIDEBAR_PAINT_INSET + SIDEBAR_ROW_PADDING_START)).abs() < 0.01,
        "the glyph sits in the list rows' leading column: {glyph:?}"
    );
}

/// The hover card is a fixed 244pt box. A long conversation title wraps to
/// two lines and is ellipsized past that instead of widening the card (the
/// width cap used to be defeated: the title laid out at its natural width
/// and pushed the card past its canvas slot).
#[test]
fn the_hover_card_never_grows_past_its_244_point_width() {
    let app = app();
    let long_name = "Open-source project for a self-hosted virtual private \
                         server with a very long name that will not fit";
    let mut ui = AgentCardUi::default();
    ui.hover_card_open = true;
    let mut row: Box<dyn Element> = SidebarSessionRow::new("c1", long_name, "4min")
        .with_status(ConversationStatus::Success)
        .with_hovered(true)
        .with_directory("/Users/adrian.tucicovencogmail.com/Projects/goble/very/deep/path")
        .with_updated_at("2026-11-17T01:00:00Z")
        .with_ui(std::rc::Rc::new(std::cell::RefCell::new(ui)))
        .finish();
    let drawn = render_element(&mut row, vec2f(300.0, 400.0), &app);
    // The card is the raised fill that sits to the right of the row (the
    // row's own hover band is the same token in the dark theme, so the
    // position is what tells them apart).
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
    assert!(
        (card.width() - HOVER_CARD_WIDTH).abs() < 0.01,
        "the card is its fixed 244 width: {card:?}"
    );
    let border = drawn
        .iter()
        .find_map(|command| match command {
            RenderCommand::StrokeRect {
                rect,
                corner_radius,
                ..
            } if (*corner_radius - SIDEBAR_ROW_RADIUS).abs() < 0.01 && rect.min_x() > 300.0 => {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the hover card paints its border");
    assert!(
        border.width() <= HOVER_CARD_WIDTH + 0.01,
        "the card's box never exceeds its width: {border:?}"
    );
    // The card hangs 8pt off the row's painted fill (its layout box ends 3
    // in from the row's own edge), not off the row's box.
    assert!(
        (card.min_x() - (300.0 - SIDEBAR_PAINT_INSET + 8.0)).abs() < 0.5,
        "the card starts 8pt right of the row's painted fill: {card:?}"
    );
    // Two-line wrap with an ellipsis: the title is cut, and the card's Done
    // dot is muted like the web's (not a success badge).
    assert!(
        drawn.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. } if text.ends_with('…')
        )),
        "the long title is ellipsized: {drawn:?}"
    );
    assert!(
        !drawn.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { color, .. }
                if *color == app.theme.color(ColorToken::Success)
        )),
        "the finished state reads muted, not as a success fill"
    );
}

/// The hover card's title wraps to two lines like the web's
/// `numberOfLines={2}`, and only the *second* line is cut with an ellipsis:
/// a title that fits two lines is shown whole, a longer one keeps two lines
/// of text before the cut (it used to collapse to one line).
#[test]
fn the_hover_card_title_wraps_to_two_lines() {
    let app = app();
    let inner = HOVER_CARD_WIDTH - 2.0 * HOVER_CARD_PADDING;
    let line_height = SIDEBAR_TITLE_LINE / SIDEBAR_TITLE_SIZE;
    let lines = |text: &str| {
        crate::platform::text_atlas::wrapped_lines(
            text,
            SIDEBAR_TITLE_SIZE,
            line_height,
            inner,
            FontWeight::Regular,
            FontFamily::System,
            false,
        )
        .len()
    };
    let drawn_title = |title: &str| {
        let mut ui = AgentCardUi::default();
        ui.hover_card_open = true;
        let mut row: Box<dyn Element> = SidebarSessionRow::new("c1", title, "4min")
            .with_status(ConversationStatus::Running)
            .with_hovered(true)
            .with_ui(std::rc::Rc::new(std::cell::RefCell::new(ui)))
            .finish();
        let drawn = render_element(&mut row, vec2f(300.0, 400.0), &app);
        drawn
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    text,
                    origin,
                    font_size,
                    ..
                } if origin.x > 300.0 && (*font_size - SIDEBAR_TITLE_SIZE).abs() < 0.01 => {
                    Some(text.clone())
                }
                _ => None,
            })
            .expect("the hover card draws its title")
    };

    // A title that fits two lines is drawn whole and occupies both of them.
    let fitting = "Open-source project for a self-hosted VPS";
    let drawn = drawn_title(fitting);
    assert_eq!(drawn, fitting, "a two-line title is shown whole: {drawn:?}");
    assert_eq!(lines(&drawn), 2, "and it wraps onto two lines: {drawn:?}");

    // A longer title keeps two lines of text and cuts the second one with
    // the ellipsis — never a single ellipsized line.
    let long = "Open-source project for a self-hosted virtual private server \
                    with a very long name that will not fit in two lines";
    let drawn = drawn_title(long);
    assert!(
        drawn.ends_with('…'),
        "the cut second line ends in an ellipsis: {drawn:?}"
    );
    assert_eq!(
        lines(&drawn),
        2,
        "the cut keeps two lines of text, not one: {drawn:?}"
    );
    assert!(
        lines(&drawn) > 1,
        "the title is not collapsed to one line: {drawn:?}"
    );
}

// ------------------------------------------------------------------
// The session row's tray/menu + the hover no-resize invariant
// ------------------------------------------------------------------

/// A bare row, not boxed, so the private `title_width` can be read.
fn session_row(time: &str, remote: bool, starred: bool) -> SidebarSessionRow {
    // The app's rows carry the hover strip's quick actions, so the fixtures
    // do too: the strip is then DSH's three controls (More, Archive, Pin).
    SidebarSessionRow::new("c1", "Redesign the sidebar", time)
        .with_remote(remote)
        .with_starred(starred)
        .with_on_quick_archive(|| {})
}

fn default_group_ui() -> Rc<RefCell<SidebarGroupUi>> {
    Rc::new(RefCell::new(SidebarGroupUi::default()))
}

/// One workspace row with the app's tray rows and create control, the shape
/// `sidebar.rs` builds. The tray state is passed in because the app builds a
/// fresh row every frame and the row caches its child after its first
/// layout — so a test that opens the tray re-renders a row built over the
/// same cell, exactly like the app's next frame.
fn workspace_row(hovered: bool, ui: Rc<RefCell<SidebarGroupUi>>) -> SidebarGroupRow {
    SidebarGroupRow::new("goble", true)
        .with_hovered(hovered)
        .with_ui(ui)
        .with_viewport_height(1000.0)
        .with_menu_items(vec![
            SidebarMenuItem::new("Rename", "edit", || {}),
            SidebarMenuItem::new("Show in Finder", "folder-open", || {}),
            SidebarMenuItem::new("Delete workspace", "trash-02", || {})
                .with_separator_before(true)
                .with_danger(true),
        ])
        .with_on_create_session(|| {})
        .with_on_menu_open(|| {})
}

fn lay_out_row(row: &mut dyn Element, width: f32) -> Vector2F {
    row.layout(
        SizeConstraint::loose(vec2f(width, 1000.0)),
        &mut LayoutContext::default(),
        &app(),
    )
}

fn lay_out_boxed(row: &mut Box<dyn Element>, width: f32) -> Vector2F {
    row.layout(
        SizeConstraint::loose(vec2f(width, 1000.0)),
        &mut LayoutContext::default(),
        &app(),
    )
}

/// The title cell width the spec's formula pins for a row.
fn expected_title_width(
    time: &str,
    status: ConversationStatus,
    remote: bool,
    starred: bool,
    row_w: f32,
    leading_mark: bool,
) -> f32 {
    (row_w
            - 2.0 * SIDEBAR_PAINT_INSET
            - SIDEBAR_ROW_PADDING_START
            - SIDEBAR_ROW_PADDING_END
            - if leading_mark {
                SIDEBAR_LEADING_SLOT_W + SIDEBAR_LABEL_GAP
            } else {
                0.0
            }
            - 6.0
            - trailing_slot_width(time, status, starred)
            // A remote title shares its cell with the cloud after the text.
            - if remote {
                SIDEBAR_CLOUD_SIZE + SIDEBAR_TITLE_CLOUD_GAP
            } else {
                0.0
            })
    .max(0.0)
}

/// The rounded card the row paints for a given fill token.
fn row_band(commands: &[RenderCommand], app: &AppContext, token: ColorToken) -> Option<RectF> {
    commands.iter().find_map(|command| match command {
        RenderCommand::FillRect {
            rect,
            color,
            corner_radius,
        } if *color == app.theme.color(token)
            && (*corner_radius - SIDEBAR_ROW_RADIUS).abs() < 0.01 =>
        {
            Some(*rect)
        }
        _ => None,
    })
}

include!("sidebar_workspaces_flow.rs");
