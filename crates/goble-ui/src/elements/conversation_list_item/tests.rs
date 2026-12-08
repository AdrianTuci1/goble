use super::*;

use crate::geometry::vec2f;
use crate::render::RenderCommand;

#[test]
fn conversation_list_item_layouts() {
    let app = AppContext::default();
    let ui = Rc::new(RefCell::new(AgentCardUi::default()));
    let mut item = ConversationListItem::new("c1", "Ada", "40 min ago", ui, false);
    let size = item.layout(
        SizeConstraint::loose(vec2f(260.0, 200.0)),
        &mut LayoutContext::default(),
        &app,
    );
    assert!(size.x > 0.0);
    assert!(size.y > 0.0);
}

#[test]
fn conversation_list_item_click_fires_callback() {
    let clicked = Rc::new(RefCell::new(false));
    let clicked_clone = clicked.clone();
    let app = AppContext::default();
    let ui = Rc::new(RefCell::new(AgentCardUi::default()));
    let mut item = ConversationListItem::new("c1", "Ada", "5 min ago", ui, false)
        .with_on_click(move || *clicked_clone.borrow_mut() = true);

    item.layout(
        SizeConstraint::loose(vec2f(260.0, 200.0)),
        &mut LayoutContext::default(),
        &app,
    );
    item.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);

    let mut event_ctx = EventContext::default();
    let down = DispatchedEvent::MouseDown {
        position: vec2f(10.0, 10.0),
        button: 0,
    };
    let up = DispatchedEvent::MouseUp {
        position: vec2f(10.0, 10.0),
        button: 0,
    };

    assert!(item.dispatch_event(&down, &mut event_ctx, &app));
    assert!(item.dispatch_event(&up, &mut event_ctx, &app));
    assert!(*clicked.borrow());
}

#[test]
fn hover_updates_shared_state() {
    let app = AppContext::default();
    let ui = Rc::new(RefCell::new(AgentCardUi::default()));
    let mut item = ConversationListItem::new("c1", "Ada", "5 min ago", Rc::clone(&ui), false);
    item.layout(
        SizeConstraint::loose(vec2f(260.0, 200.0)),
        &mut LayoutContext::default(),
        &app,
    );
    item.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);

    let mut event_ctx = EventContext::default();
    item.dispatch_event(
        &DispatchedEvent::MouseMove {
            position: vec2f(10.0, 10.0),
        },
        &mut event_ctx,
        &app,
    );
    assert!(ui.borrow().hover);
}

#[test]
fn fade_emits_gradient_command() {
    let app = AppContext::default();
    let ui = Rc::new(RefCell::new(AgentCardUi::default()));
    let item = ConversationListItem::new(
        "c1",
        "A subject far wider than the card it is listed in fades out",
        "5 min ago",
        ui,
        false,
    );
    let mut element: Box<dyn Element> = Box::new(item);
    let commands = crate::test_util::render_element(&mut element, vec2f(260.0, 200.0), &app);
    let counts = crate::test_util::command_counts(&commands);
    assert_eq!(
        counts.fill_rect_fade, 1,
        "idle card should emit a right fade"
    );
    assert!(counts.draw_text > 0, "card should render text");
}

/// A conversation card leads with its harness mark, and the status is a
/// badge hanging off that mark's bottom-right corner rather than a square
/// of its own. The badge has to overhang the mark by
/// [`STATUS_BADGE_OVERHANG`], carry the status colour, and keep a ring in
/// the card's own background so it cuts the mark's corner cleanly.
#[test]
fn the_card_leads_with_the_harness_mark_and_badges_its_status_on_the_corner() {
    let app = AppContext::default();
    let item = ConversationListItem::new(
        "c1",
        "Ada",
        "5 min ago",
        Rc::new(RefCell::new(AgentCardUi::default())),
        false,
    )
    .with_harness("claude")
    .with_status(ConversationStatus::Waiting);
    let mut element: Box<dyn Element> = Box::new(item);
    let commands = crate::test_util::render_element(&mut element, vec2f(260.0, 200.0), &app);

    let (mark_origin, mark_size) = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon {
                origin, name, size, ..
            } if name == "harness-claude" => Some((*origin, *size)),
            _ => None,
        })
        .expect("the card draws the Claude mark");
    assert_eq!(mark_size, HARNESS_SIZE);

    let warning = app.theme.color(ColorToken::Warning);
    let badge = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == warning && (*corner_radius - STATUS_BADGE_SIZE / 2.0).abs() < 0.01 => {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the waiting status draws its badge");
    assert!(
        (badge.min_x() - (mark_origin.x + STATUS_BADGE_OFFSET)).abs() < 0.01
            && (badge.min_y() - (mark_origin.y + STATUS_BADGE_OFFSET)).abs() < 0.01,
        "the badge sits on the mark's corner: badge {badge:?}, mark {mark_origin:?}"
    );
    assert!(
        badge.max_x() > mark_origin.x + HARNESS_SIZE
            && badge.max_y() > mark_origin.y + HARNESS_SIZE,
        "the badge overhangs the mark's corner: badge {badge:?}"
    );

    let ring = commands.iter().any(|command| match command {
        RenderCommand::StrokeRect {
            rect,
            color,
            width,
            corner_radius,
        } => {
            (*color == app.theme.color(ColorToken::Surface))
                && (*width - STATUS_BADGE_RING).abs() < 0.01
                && (*corner_radius - STATUS_BADGE_SIZE / 2.0).abs() < 0.01
                && (rect.min_x() - badge.min_x()).abs() < 0.01
        }
        _ => false,
    });
    assert!(ring, "the badge keeps a ring in the card's own background");
}

#[test]
fn harness_keys_map_to_their_marks() {
    assert_eq!(harness_icon("claude"), "harness-claude");
    assert_eq!(harness_icon("anthropic"), "harness-claude");
    assert_eq!(harness_icon("codex"), "harness-codex");
    assert_eq!(harness_icon("OpenAI"), "harness-codex");
    assert_eq!(harness_icon("xai"), "harness-grok");
    assert_eq!(harness_icon("gemini"), "harness-gemini");
    assert_eq!(harness_icon("goble"), "harness-goble");
    assert_eq!(harness_icon("ollama"), "harness-goble");
}

/// The 3-dot control's box and colour, from the icon it paints.
fn dots_box(commands: &[RenderCommand]) -> Option<RectF> {
    commands.iter().find_map(|command| match command {
        RenderCommand::DrawIcon {
            name, origin, size, ..
        } if name == "dots-horizontal" => Some(rectf(origin.x, origin.y, *size, *size)),
        _ => None,
    })
}

/// The dots are pinned to the card's trailing edge: a title wider than the
/// card — the card's text is one line, measured with nothing to wrap
/// against — cannot carry them off it, and the row is clipped clear of them
/// so the title cannot paint under them either.
#[test]
fn the_dots_are_pinned_to_the_trailing_edge_clear_of_the_title() {
    let app = AppContext::default();
    let long_title = "A conversation whose subject is far wider than the card it is listed in";

    // An idle card draws no control at all: there is nothing to anchor.
    let idle = ConversationListItem::new(
        "c1",
        long_title,
        "5 min ago",
        Rc::new(RefCell::new(AgentCardUi::default())),
        false,
    );
    let mut element: Box<dyn Element> = Box::new(idle);
    let width = 200.0;
    let commands = crate::test_util::render_element(&mut element, vec2f(width, 200.0), &app);
    assert!(dots_box(&commands).is_none(), "an idle card draws no dots");
    let idle_clips: Vec<RectF> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::ClipRect(rect) => Some(*rect),
            _ => None,
        })
        .collect();
    assert!(
        idle_clips
            .iter()
            .all(|clip| clip.max_x() >= width - CARD_CONTENT_INSET - 0.01),
        "an idle card needs no gutter clip: nothing cuts inside the content box {idle_clips:?}"
    );
    assert!(
        idle_clips
            .iter()
            .any(|clip| (clip.max_x() - (width - CARD_CONTENT_INSET)).abs() < 0.01),
        "and cuts its row at the content's edge: {idle_clips:?}"
    );

    // The hovered card pins its control to its trailing edge, inset by the
    // gap it was given.
    let hovered = ConversationListItem::new(
        "c1",
        long_title,
        "5 min ago",
        Rc::new(RefCell::new(AgentCardUi {
            hover: true,
            menu_open: false,
            ..Default::default()
        })),
        false,
    )
    .with_dots_inset(1.0);
    let mut element: Box<dyn Element> = Box::new(hovered);
    let commands = crate::test_util::render_element(&mut element, vec2f(width, 200.0), &app);

    let dots = dots_box(&commands).expect("a hovered card draws its dots");
    assert_eq!(
        dots.width(),
        DOTS_SIZE,
        "the control's box is the glyph's box"
    );
    assert_eq!(
        dots.max_x(),
        width - 1.0,
        "the control is inset from the card's own trailing edge: {dots:?}"
    );

    // The same card with a subject that fits draws its control in the same
    // place: the title's width is not what positions it.
    let narrow = ConversationListItem::new(
        "c1",
        "Ada",
        "5 min ago",
        Rc::new(RefCell::new(AgentCardUi {
            hover: true,
            menu_open: false,
            ..Default::default()
        })),
        false,
    )
    .with_dots_inset(1.0);
    let mut element: Box<dyn Element> = Box::new(narrow);
    let commands = crate::test_util::render_element(&mut element, vec2f(width, 200.0), &app);
    assert_eq!(
        dots_box(&commands).map(|dots| dots.max_x()),
        Some(width - 1.0),
        "a title that fits does not change where the control sits"
    );

    // The narrowest clip in the frame is the row's, and it stops short of
    // the control over the control's own band.
    let row_clip = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::ClipRect(rect) => Some(*rect),
            _ => None,
        })
        .min_by(|a, b| a.max_x().total_cmp(&b.max_x()))
        .expect("the card paints its content clipped");
    assert!(
        row_clip.max_x() <= dots.min_x(),
        "the row is clipped clear of the dots: {row_clip:?} vs {dots:?}"
    );
    assert!(
        row_clip.min_y() <= dots.min_y() && row_clip.max_y() >= dots.max_y(),
        "and the clip covers the control's band: {row_clip:?}"
    );
}

/// The hovered card draws its 3-dot control, and an open menu draws its
/// actions in a card of its own: beside the dots, opening into the space
/// right of the sidebar rather than over the cards below, and wide enough
/// that its rows span the tray.
#[test]
fn hover_renders_dots_and_menu_renders_delete() {
    let app = AppContext::default();
    let ui = Rc::new(RefCell::new(AgentCardUi {
        hover: true,
        menu_open: true,
        ..Default::default()
    }));
    let mut item =
        ConversationListItem::new("c1", "Ada", "5 min ago", ui, false).with_on_toggle_star(|| {});
    let card = item.layout(
        SizeConstraint::loose(vec2f(260.0, 200.0)),
        &mut LayoutContext::default(),
        &app,
    );
    let mut paint_ctx = PaintContext::new(crate::render::Renderer::new());
    item.paint(vec2f(0.0, 0.0), &mut paint_ctx, &app);
    let commands = paint_ctx
        .renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default();

    let has_dots = commands.iter().any(|c| {
            matches!(c, crate::render::RenderCommand::DrawIcon { name, .. } if name == "dots-horizontal")
        });
    let has_star = commands.iter().any(
        |c| matches!(c, crate::render::RenderCommand::DrawText { text, .. } if text == "Star"),
    );
    let has_delete = commands.iter().any(|c| {
            matches!(c, crate::render::RenderCommand::DrawText { text, .. } if text == "Delete conversation")
        });
    assert!(has_dots, "hover/menu card should render the 3-dot icon");
    assert!(has_star, "open menu should render a 'Star' action");
    assert!(
        has_delete,
        "open menu should render a 'Delete conversation' action"
    );

    let dots = item.dots_bounds().expect("the menu draws the control");
    let tray = item
        .menu_bounds()
        .expect("the open menu is placed beside the control");
    assert!(
        tray.min_x() >= dots.max_x(),
        "the tray opens to the right of the dots: {tray:?} vs dots {dots:?}"
    );
    assert!(
        (tray.min_y() - dots.min_y()).abs() < 0.01,
        "the tray is anchored to the dots' top: {tray:?} vs dots {dots:?}"
    );
    assert!(
        tray.width() >= TRAY_MAX_WIDTH - 0.01,
        "the tray takes its full width so its rows span it: {tray:?}"
    );
    assert!(
        tray.max_x() > card.x,
        "the tray opens into the space beside the sidebar: {tray:?} vs card {card:?}"
    );
}

/// The card's menu carries the star toggle, and clicking it stars the
/// conversation and puts the menu away: the card and the sidebar's Starred
/// section are where the choice now shows.
#[test]
fn the_menus_star_row_stars_the_conversation_and_closes_the_menu() {
    let app = AppContext::default();
    let ui = Rc::new(RefCell::new(AgentCardUi {
        hover: true,
        menu_open: true,
        ..Default::default()
    }));
    let toggled = Rc::new(RefCell::new(0usize));
    let ran = Rc::clone(&toggled);
    let item = ConversationListItem::new("c1", "Ada", "5 min ago", Rc::clone(&ui), false)
        .with_on_toggle_star(move || *ran.borrow_mut() += 1);
    let mut element: Box<dyn Element> = Box::new(item);
    let commands = crate::test_util::render_element(&mut element, vec2f(260.0, 200.0), &app);

    let offers_star = commands.iter().any(|command| {
            matches!(command, crate::render::RenderCommand::DrawText { text, .. } if text == "Star")
        });
    assert!(offers_star, "the open menu should offer Star");

    let origin = commands
        .iter()
        .find_map(|command| match command {
            crate::render::RenderCommand::DrawIcon { name, origin, .. } if name == "star" => {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the star row's icon is drawn");
    let at = origin + vec2f(7.0, 7.0);
    let mut event_ctx = EventContext::default();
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
        element.dispatch_event(&event, &mut event_ctx, &app);
    }

    assert_eq!(*toggled.borrow(), 1, "the star row ran the toggle");
    assert!(!ui.borrow().menu_open, "starring closes the menu");
}

/// A key press the way the window sends it.
fn press(key: &str) -> DispatchedEvent {
    DispatchedEvent::KeyDown {
        key: key.to_string(),
        modifiers: crate::event::ModifiersState::none(),
    }
}

/// A card with both tray actions, laid out and painted so it has bounds to
/// dispatch keys into. The counters are the two actions' runs.
fn open_tray_card(
    app: &AppContext,
    ui: AgentCardUi,
) -> (
    Box<dyn Element>,
    Rc<RefCell<AgentCardUi>>,
    Rc<RefCell<usize>>,
    Rc<RefCell<usize>>,
) {
    let ui = Rc::new(RefCell::new(ui));
    let stars = Rc::new(RefCell::new(0usize));
    let deletes = Rc::new(RefCell::new(0usize));
    let on_star = Rc::clone(&stars);
    let on_delete = Rc::clone(&deletes);
    let item = ConversationListItem::new("c1", "Ada", "5 min ago", Rc::clone(&ui), false)
        .with_on_toggle_star(move || *on_star.borrow_mut() += 1)
        .with_on_delete(move || *on_delete.borrow_mut() += 1);
    let mut element: Box<dyn Element> = Box::new(item);
    let _ = crate::test_util::render_element(&mut element, vec2f(260.0, 200.0), app);
    (element, ui, stars, deletes)
}

/// The tray's own rounded card, around its rows.
fn tray_box(commands: &[RenderCommand], app: &AppContext) -> RectF {
    commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == app.theme.color(ColorToken::SurfaceRaised) && *corner_radius > 0.0 => {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the open tray draws its card")
}

/// The square band a row paints: the tray's selection, or its hover.
fn row_band(commands: &[RenderCommand], color: crate::color::ColorU) -> Option<RectF> {
    commands.iter().find_map(|command| match command {
        RenderCommand::FillRect {
            rect,
            color: fill,
            corner_radius,
        } if *fill == color && *corner_radius == 0.0 => Some(*rect),
        _ => None,
    })
}

fn icon_box(commands: &[RenderCommand], name: &str) -> Option<RectF> {
    commands.iter().find_map(|command| match command {
        RenderCommand::DrawIcon {
            name: icon,
            origin,
            size,
            ..
        } if icon == name => Some(rectf(origin.x, origin.y, *size, *size)),
        _ => None,
    })
}

/// Paint the card with the pointer at `cursor`, so its tray rows answer
/// hover the way they do in the window.
fn paint_with_cursor(
    element: &mut Box<dyn Element>,
    app: &AppContext,
    cursor: Vector2F,
) -> Vec<RenderCommand> {
    let _ = element.layout(
        SizeConstraint::loose(vec2f(260.0, 200.0)),
        &mut LayoutContext::default(),
        app,
    );
    let mut ctx = PaintContext::new(crate::render::Renderer::new());
    ctx.cursor_inside = true;
    ctx.cursor_position = cursor;
    element.paint(vec2f(0.0, 0.0), &mut ctx, app);
    ctx.renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default()
}

#[test]
fn the_trays_arrows_move_the_highlight_between_its_rows() {
    let app = AppContext::default();
    let (mut element, ui, _, _) = open_tray_card(
        &app,
        AgentCardUi {
            menu_open: true,
            ..Default::default()
        },
    );
    let mut ctx = EventContext::default();

    assert!(element.dispatch_event(&press("ArrowDown"), &mut ctx, &app));
    assert_eq!(ui.borrow().highlight, DELETE_ROW, "Down moves to delete");
    assert!(element.dispatch_event(&press("ArrowDown"), &mut ctx, &app));
    assert_eq!(
        ui.borrow().highlight,
        DELETE_ROW,
        "the highlight stops at the last row"
    );
    assert!(element.dispatch_event(&press("ArrowUp"), &mut ctx, &app));
    assert_eq!(ui.borrow().highlight, STAR_ROW, "Up moves back to star");
    assert!(element.dispatch_event(&press("ArrowUp"), &mut ctx, &app));
    assert_eq!(
        ui.borrow().highlight,
        STAR_ROW,
        "and stops at the first row"
    );
    assert!(ui.borrow().menu_open, "moving the highlight leaves it open");
}

#[test]
fn the_tray_answers_its_keys_only_while_it_is_open() {
    let app = AppContext::default();
    let (mut element, ui, stars, deletes) = open_tray_card(&app, AgentCardUi::default());
    let mut ctx = EventContext::default();

    for key in ["ArrowUp", "ArrowDown", "Enter", "Escape"] {
        assert!(
            !element.dispatch_event(&press(key), &mut ctx, &app),
            "{key} is left to the card while the tray is closed"
        );
    }
    assert_eq!(ui.borrow().highlight, STAR_ROW);
    assert_eq!(*stars.borrow(), 0, "Enter runs no row while it is closed");
    assert_eq!(*deletes.borrow(), 0);
}

#[test]
fn enter_runs_the_highlighted_star_row_and_closes_the_tray() {
    let app = AppContext::default();
    let (mut element, ui, stars, deletes) = open_tray_card(
        &app,
        AgentCardUi {
            menu_open: true,
            ..Default::default()
        },
    );
    let mut ctx = EventContext::default();

    assert!(element.dispatch_event(&press("Enter"), &mut ctx, &app));
    assert_eq!(*stars.borrow(), 1, "Enter ran Star");
    assert_eq!(*deletes.borrow(), 0);
    assert!(!ui.borrow().menu_open, "and put the tray away");
    assert_eq!(
        ui.borrow().highlight,
        STAR_ROW,
        "closing resets the highlight for the next open"
    );
}

#[test]
fn enter_runs_the_highlighted_delete_row_and_closes_the_tray() {
    let app = AppContext::default();
    let (mut element, ui, stars, deletes) = open_tray_card(
        &app,
        AgentCardUi {
            menu_open: true,
            highlight: DELETE_ROW,
            ..Default::default()
        },
    );
    let mut ctx = EventContext::default();

    assert!(element.dispatch_event(&press("Enter"), &mut ctx, &app));
    assert_eq!(*deletes.borrow(), 1, "Enter ran Delete conversation");
    assert_eq!(*stars.borrow(), 0);
    assert!(!ui.borrow().menu_open, "and put the tray away");
    assert_eq!(ui.borrow().highlight, STAR_ROW);
}

#[test]
fn escape_closes_the_tray_and_resets_the_highlight() {
    let app = AppContext::default();
    let (mut element, ui, stars, deletes) = open_tray_card(
        &app,
        AgentCardUi {
            menu_open: true,
            highlight: DELETE_ROW,
            ..Default::default()
        },
    );
    let mut ctx = EventContext::default();

    assert!(element.dispatch_event(&press("Escape"), &mut ctx, &app));
    assert!(!ui.borrow().menu_open);
    assert_eq!(ui.borrow().highlight, STAR_ROW);
    assert_eq!(*stars.borrow(), 0, "Escape runs neither row");
    assert_eq!(*deletes.borrow(), 0);
}

/// The highlighted row's band spans the tray's full inner width, with no
/// padding around it, while its icon keeps the row's own inset. The row
/// under the pointer paints the same band.
#[test]
fn the_trays_highlight_band_spans_the_tray_edge_to_edge() {
    let app = AppContext::default();
    let (mut element, ui, _, _) = open_tray_card(
        &app,
        AgentCardUi {
            hover: true,
            menu_open: true,
            ..Default::default()
        },
    );
    assert_eq!(ui.borrow().highlight, STAR_ROW);
    let commands = crate::test_util::render_element(&mut element, vec2f(260.0, 200.0), &app);

    let tray = tray_box(&commands, &app);
    let band = row_band(&commands, app.theme.color(ColorToken::Selected))
        .expect("the highlighted row paints a selection band");
    assert!(
        (band.min_x() - tray.min_x()).abs() < 0.01 && (band.max_x() - tray.max_x()).abs() < 0.01,
        "the band spans the tray edge to edge: band {band:?} tray {tray:?}"
    );
    assert!(
        (band.width() - tray.width()).abs() < 0.01,
        "and no inset narrows it: band {band:?} tray {tray:?}"
    );

    let icon = icon_box(&commands, "star").expect("the star row draws its icon");
    let inset = TRAY_PADDING + app.theme.spacing_px(SpacingToken::Md);
    assert!(
        (icon.min_x() - band.min_x() - inset).abs() < 0.01,
        "the row's label keeps its horizontal inset: icon {icon:?} band {band:?}"
    );

    // The pointer's row: the same full-bleed band, in the hover colour. A
    // card that is not hovered keeps its own band out of the way.
    let delete = icon_box(&commands, "trash-02").expect("the delete row draws its icon");
    let cursor = vec2f(delete.min_x() + 2.0, delete.min_y() + 2.0);
    let (mut hovered, _, _, _) = open_tray_card(
        &app,
        AgentCardUi {
            menu_open: true,
            ..Default::default()
        },
    );
    let commands = paint_with_cursor(&mut hovered, &app, cursor);
    let hover = row_band(&commands, app.theme.color(ColorToken::Hover))
        .expect("the row under the pointer paints its hover band");
    assert!(
        (hover.min_x() - tray.min_x()).abs() < 0.01 && (hover.max_x() - tray.max_x()).abs() < 0.01,
        "the hovered row uses the same geometry: hover {hover:?} tray {tray:?}"
    );
}

/// The tray opens on its first row unless the shared state already names a
/// row it draws, and closing puts the highlight back on row 0 for the next
/// open.
#[test]
fn opening_the_tray_keeps_a_valid_highlight_and_closing_resets_it() {
    let app = AppContext::default();
    let (mut element, ui, _, _) = open_tray_card(
        &app,
        AgentCardUi {
            hover: true,
            highlight: DELETE_ROW,
            ..Default::default()
        },
    );
    let commands = crate::test_util::render_element(&mut element, vec2f(260.0, 200.0), &app);
    let dots = icon_box(&commands, "dots-horizontal").expect("a hovered card draws its dots");
    let at = vec2f(
        dots.min_x() + dots.width() / 2.0,
        dots.min_y() + dots.height() / 2.0,
    );
    let click = DispatchedEvent::MouseUp {
        position: at,
        button: 0,
    };
    let mut ctx = EventContext::default();

    assert!(element.dispatch_event(&click, &mut ctx, &app));
    assert!(ui.borrow().menu_open);
    assert_eq!(
        ui.borrow().highlight,
        DELETE_ROW,
        "a valid highlight survives the open"
    );

    assert!(element.dispatch_event(&click, &mut ctx, &app));
    assert!(!ui.borrow().menu_open);
    assert_eq!(
        ui.borrow().highlight,
        STAR_ROW,
        "closing resets the highlight to row 0"
    );

    assert!(element.dispatch_event(&click, &mut ctx, &app));
    assert_eq!(
        ui.borrow().highlight,
        STAR_ROW,
        "and the next open starts there"
    );
}

/// The status badge the card paints: its box and its fill. It is the one
/// small rounded fill on the card — the badge's ring is a stroke, not a
/// fill, and the band's own fill has no radius.
fn status_badge(commands: &[RenderCommand]) -> Option<(RectF, crate::color::ColorU)> {
    commands.iter().find_map(|command| match command {
        RenderCommand::FillRect {
            rect,
            color,
            corner_radius,
        } if rect.width() == STATUS_BADGE_SIZE
            && rect.height() == STATUS_BADGE_SIZE
            && (*corner_radius - STATUS_BADGE_SIZE / 2.0).abs() < 0.01 =>
        {
            Some((*rect, *color))
        }
        _ => None,
    })
}

/// The harness mark's box: the atlas glyph for a provider, or the
/// full-colour Goble artwork the card draws as an image.
fn harness_box(commands: &[RenderCommand]) -> Option<RectF> {
    commands.iter().find_map(|command| match command {
        RenderCommand::DrawIcon {
            name, origin, size, ..
        } if name.starts_with("harness-") => Some(rectf(origin.x, origin.y, *size, *size)),
        RenderCommand::DrawImage { rect, source, .. } if source == "harness-goble-mark" => {
            Some(*rect)
        }
        _ => None,
    })
}

/// The box a drawn run occupies: its origin and the height it measured to,
/// which is the band its line is centred in.
fn run_box(commands: &[RenderCommand], run: &str) -> Option<RectF> {
    commands.iter().find_map(|command| match command {
        RenderCommand::DrawText {
            text,
            origin,
            font_size,
            line_height,
            max_width,
            ..
        } if text == run => {
            let size =
                crate::elements::text::measure_text(text, *font_size, *line_height, *max_width);
            Some(rectf(origin.x, origin.y, size.x, size.y))
        }
        _ => None,
    })
}

/// Every conversation's card leads with its harness mark, and the status is
/// an 8x8 badge on that mark's bottom-right corner: gray when idle or
/// stopped, yellow while the agent works or waits, red for a failed turn and
/// green for a finished one.
#[test]
fn the_card_badges_its_status_on_the_harness_marks_corner() {
    let app = AppContext::default();

    for (status, token) in [
        (ConversationStatus::Default, ColorToken::Muted),
        (ConversationStatus::Stopped, ColorToken::Muted),
        (ConversationStatus::Waiting, ColorToken::Warning),
        (ConversationStatus::Error, ColorToken::Error),
        // The shipped badge takes the Appearance accent (the custom-accent
        // done state), not the neutral success green.
        (ConversationStatus::Success, ColorToken::Accent),
    ] {
        let item = ConversationListItem::new(
            "c1",
            "Ada",
            "40 min ago",
            Rc::new(RefCell::new(AgentCardUi::default())),
            false,
        )
        .with_status(status);
        let mut element: Box<dyn Element> = Box::new(item);
        let commands = crate::test_util::render_element(&mut element, vec2f(260.0, 200.0), &app);

        let (badge, color) =
            status_badge(&commands).unwrap_or_else(|| panic!("{status:?}: no badge"));
        assert_eq!(
            (badge.width(), badge.height()),
            (STATUS_BADGE_SIZE, STATUS_BADGE_SIZE)
        );
        assert_eq!(color, app.theme.color(token), "{status:?} colour");
        assert_eq!(
            badge.min_x(),
            CARD_CONTENT_INSET + STATUS_BADGE_OFFSET,
            "{status:?}: the badge hangs off the mark's corner"
        );
        assert!(
            badge.max_x() > CARD_CONTENT_INSET + HARNESS_SIZE,
            "{status:?}: the badge overhangs the mark: {badge:?}"
        );
        let mark = harness_box(&commands).expect("the card draws its harness mark");
        assert_eq!(mark.width(), HARNESS_SIZE, "{status:?}: mark size");
        assert_eq!(mark.min_x(), CARD_CONTENT_INSET, "{status:?}: mark inset");
        assert!(
            !commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { name, .. } if name.starts_with("conversation-")
            )),
            "{status:?}: the environment icon is not drawn any more"
        );
    }
}

/// The harness mark belongs to the title line: its centre is the subject's
/// centre. A mark centred on the card's whole text column instead lands
/// between the title and the path under it, which is the placement this
/// pins against; the badge then hangs off the mark's corner.
#[test]
fn the_harness_mark_sits_on_the_title_line() {
    let app = AppContext::default();
    let item = ConversationListItem::new(
        "c1",
        "Ada",
        "40 min ago",
        Rc::new(RefCell::new(AgentCardUi::default())),
        false,
    )
    .with_directory("~/Projects/goble");
    let mut element: Box<dyn Element> = Box::new(item);
    let commands = crate::test_util::render_element(&mut element, vec2f(260.0, 200.0), &app);
    let card = element.size().expect("the card laid out");

    let mark = harness_box(&commands).expect("the card draws its harness mark");
    let title = run_box(&commands, "Ada").expect("the card draws its subject");
    let path = run_box(&commands, "~/Projects/goble").expect("the card draws its path");

    let centre = |box_: RectF| box_.min_y() + box_.height() / 2.0;
    assert!(
        (centre(mark) - centre(title)).abs() <= 0.5,
        "the mark is centred on the title: mark {mark:?} title {title:?}"
    );
    assert!(
        (centre(mark) - card.y / 2.0).abs() > 1.0,
        "and no longer on the whole card: mark {mark:?} card {card:?}"
    );
    assert!(
        centre(title) < centre(path),
        "the path sits under the title: title {title:?} path {path:?}"
    );
    // The mark keeps its size, and the title starts past its gutter: the
    // content's inset, then the mark, then the gap.
    assert_eq!(mark.width(), HARNESS_SIZE);
    assert_eq!(
        title.min_x(),
        CARD_CONTENT_INSET + HARNESS_SIZE + HARNESS_GAP,
        "the subject's first character starts past the mark's gutter"
    );
    assert_eq!(
        title.min_x(),
        TEXT_INSET,
        "which is the one inset the card's rows are placed from"
    );
    assert_eq!(
        icon_box(&commands, "folder").map(|icon| icon.min_x()),
        Some(TEXT_INSET),
        "and the path row under it starts at the same inset"
    );
}

/// The card draws its subject and, when the conversation has a directory,
/// the path under it — and no third line: the last response is not a row of
/// the card, so the height it took is gone with it.
#[test]
fn the_card_draws_only_its_subject_and_its_path() {
    let app = AppContext::default();

    let card = |directory: Option<&str>| {
        let mut item = ConversationListItem::new(
            "c1",
            "Ada",
            "40 min ago",
            Rc::new(RefCell::new(AgentCardUi::default())),
            false,
        );
        if let Some(directory) = directory {
            item = item.with_directory(directory);
        }
        let mut element: Box<dyn Element> = Box::new(item);
        let commands = crate::test_util::render_element(&mut element, vec2f(260.0, 200.0), &app);
        let size = element.size().expect("the card laid out");
        let runs: Vec<String> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        (size, runs, commands)
    };

    let (plain, plain_runs, _) = card(None);
    assert_eq!(
        plain_runs,
        ["Ada", "40 min ago"],
        "a card without a directory draws its subject line only"
    );

    let (with_path, runs, commands) = card(Some("~/Projects/goble"));
    assert_eq!(
        runs,
        ["Ada", "40 min ago", "~/Projects/goble"],
        "a card with a directory draws the path under the subject and nothing else"
    );

    let path = run_box(&commands, "~/Projects/goble").expect("the card draws its path");
    assert!(
        (with_path.y - plain.y - (path.height() + 2.0)).abs() < 0.01,
        "the path row and its spacing are the whole height difference: \
             card {with_path:?} plain {plain:?} path {path:?}"
    );
}

/// The card keeps content padding of its own: the content starts 12 pt in
/// from the band's left edge, the way a warp-new list item's does, while the
/// band — the hover/selected fill and with it the hit area — still spans the
/// sidebar's full width.
#[test]
fn the_cards_content_is_inset_while_its_band_stays_full_width() {
    let app = AppContext::default();
    let width = 260.0;
    let item = ConversationListItem::new(
        "c1",
        "Ada",
        "40 min ago",
        Rc::new(RefCell::new(AgentCardUi {
            hover: true,
            menu_open: false,
            ..Default::default()
        })),
        false,
    )
    .with_dots_inset(1.0);
    let mut element: Box<dyn Element> = Box::new(item);
    let commands = crate::test_util::render_element(&mut element, vec2f(width, 200.0), &app);
    let card = element.size().expect("the card laid out");
    assert_eq!(card.x, width, "the card is the sidebar's full width");

    // The band: the hover fill covers the whole card, edge to edge.
    let band = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == app.theme.color(ColorToken::Hover) =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the hovered card paints its band");
    assert_eq!(band.min_x(), 0.0, "the band starts at the card's own edge");
    assert_eq!(
        band.max_x(),
        card.x,
        "and spans its full width: {band:?} card {card:?}"
    );
    assert_eq!(
        band.height(),
        card.y,
        "over the card's full height: {band:?} card {card:?}"
    );

    // The content: the harness mark starts at the inset, the subject past
    // the mark's gutter.
    let mark = harness_box(&commands).expect("the card draws its harness mark");
    assert_eq!(
        mark.min_x(),
        CARD_CONTENT_INSET,
        "the mark starts the content's inset in: {mark:?}"
    );
    let title = run_box(&commands, "Ada").expect("the card draws its subject");
    assert_eq!(
        title.min_x(),
        CARD_CONTENT_INSET + HARNESS_SIZE + HARNESS_GAP,
        "the subject starts past the mark's gutter: {title:?}"
    );

    // The dots are placed from the band's trailing edge, so the right side's
    // content inset does not push them a second time.
    let dots = dots_box(&commands).expect("the hovered card draws its dots");
    assert_eq!(
        dots.max_x(),
        card.x - 1.0,
        "the dots keep their own inset from the band's edge: {dots:?}"
    );

    // The selected conversation's band is the same full-width rectangle.
    let selected = ConversationListItem::new(
        "c1",
        "Ada",
        "40 min ago",
        Rc::new(RefCell::new(AgentCardUi::default())),
        true,
    );
    let mut element: Box<dyn Element> = Box::new(selected);
    let commands = crate::test_util::render_element(&mut element, vec2f(width, 200.0), &app);
    // 471/remote: a selected row is flat at rest; the surface appears only
    // on hover, matching the Review rows.
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { color, .. }
                if *color == app.theme.color(ColorToken::Hover)
                    || *color == app.theme.color(ColorToken::Selected)
        )),
        "the selected card paints no rest band: {commands:?}"
    );
}

/// 1554: the legacy card no longer marks the directory row with a cloud.
/// A remote conversation's single mark belongs beside its title (the
/// sidebar row); the path is plain text on this card.
#[test]
fn the_legacy_card_does_not_mark_the_directory_with_a_cloud() {
    let app = AppContext::default();
    let item = ConversationListItem::new(
        "c1",
        "Ada",
        "40 min ago",
        Rc::new(RefCell::new(AgentCardUi::default())),
        false,
    )
    .with_directory("~/workspaces/goble");
    let mut element: Box<dyn Element> = Box::new(item);
    let commands = crate::test_util::render_element(&mut element, vec2f(260.0, 200.0), &app);
    assert!(
        run_box(&commands, "~/workspaces/goble").is_some(),
        "the card still draws its path"
    );
    assert!(
        icon_box(&commands, "cloud").is_none(),
        "the directory row carries no cloud: {commands:?}"
    );
}

/// A directory wider than the card is cut at the content's trailing edge,
/// not at the band's: the inset holds on the right too, so a long path does
/// not run into the strip the band keeps clear of its own edge.
#[test]
fn a_long_directory_is_clipped_at_the_contents_trailing_edge() {
    let app = AppContext::default();
    let width = 260.0;
    let directory = "~/Projects/goble/crates/goble-ui/src/elements/conversation_list_item";
    let item = ConversationListItem::new(
        "c1",
        "Ada",
        "40 min ago",
        Rc::new(RefCell::new(AgentCardUi::default())),
        false,
    )
    .with_directory(directory);
    let mut element: Box<dyn Element> = Box::new(item);
    let commands = crate::test_util::render_element(&mut element, vec2f(width, 200.0), &app);

    let run = run_box(&commands, directory).expect("the card draws its path");
    assert!(
        run.max_x() > width - CARD_CONTENT_INSET,
        "the path is wider than the content box: {run:?}"
    );

    let narrowest = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::ClipRect(rect) => Some(*rect),
            _ => None,
        })
        .min_by(|a, b| a.max_x().total_cmp(&b.max_x()))
        .expect("the card paints its row clipped");
    assert_eq!(
        narrowest.max_x(),
        width - CARD_CONTENT_INSET,
        "the row is cut at the content's edge, not the band's: {narrowest:?}"
    );
}
