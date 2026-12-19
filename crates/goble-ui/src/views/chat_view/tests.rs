use super::*;
use crate::elements::chat_content::{ChatFragment, ChatRole};
use crate::elements::{
    AppContext, HistoryLoadStatus, HoverChipLayer, LayoutContext, PaintContext, SizeConstraint,
};
use crate::event::DispatchedEvent;
use crate::geometry::vec2f;
use crate::render::{RenderCommand, Renderer};
use crate::theme::{ColorToken, SpacingToken};

/// A frame's own tree plus the last-painted layer: the composer overlays (the
/// slash/@ list and the queued card) draw there, so a test that wants to see
/// the whole frame reads both.
fn render_chat_with_layer(
    view: &mut Box<dyn Element>,
    size: Vector2F,
    app: &AppContext,
) -> Vec<RenderCommand> {
    let (mut frame, layer) = chat_frame_and_layer(view, size, app);
    frame.extend(layer);
    frame
}

#[test]
fn a_failed_turn_draws_its_reason_in_the_transcript() {
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let messages = vec![ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text("Partial answer")],
    )];
    let mut view = ChatView::new()
        .with_messages(messages)
        .with_turn_error(Some("Incorrect API key provided".to_string()))
        .finish();
    let commands = render_element(&mut view, vec2f(600.0, 480.0), &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(texts.iter().any(|text| *text == "Agent turn failed"));
    assert!(
        texts
            .iter()
            .any(|text| text.contains("Incorrect API key provided")),
        "the reason the turn failed is drawn in the transcript"
    );
}

#[test]
fn chat_view_layouts_with_messages() {
    let app = AppContext::default();
    let messages = vec![ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text("Hi")],
    )];
    let mut view = ChatView::new().with_messages(messages);
    let size = view.layout(
        SizeConstraint::loose(vec2f(600.0, 800.0)),
        &mut LayoutContext::default(),
        &app,
    );
    assert!(size.x > 0.0);
    assert!(size.y > 0.0);
}

#[test]
fn chat_view_renders_markdown_message() {
    let app = AppContext::default();
    let messages = vec![ChatMessage::from_markdown(
        ChatRole::Assistant,
        "**bold** and `code`",
    )];
    let mut view = ChatView::new().with_messages(messages);
    let size = view.layout(
        SizeConstraint::loose(vec2f(600.0, 800.0)),
        &mut LayoutContext::default(),
        &app,
    );
    assert!(size.x > 0.0);
    assert!(size.y > 0.0);
}

/// The transcript's rows are full-width, not pills: the agent's reply paints
/// no box and keeps DSH's 16 px inset, while the user's own message is the one
/// surface — a right-aligned, capped bubble at 20 px radius with a 10 × 16
/// inset.
#[test]
fn the_transcript_rows_span_the_pane_with_ten_to_fifteen_px_of_padding() {
    use crate::render::RenderCommand;
    use crate::test_util::{command_counts, render_element};

    let app = AppContext::default();
    let width = 600.0;
    let messages = vec![
        ChatMessage::new(ChatRole::User, vec![ChatFragment::text("Salut")]),
        ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text("Bine ai venit")],
        ),
    ];
    let mut view = ChatView::new().with_messages(messages).finish();
    let commands = render_element(&mut view, vec2f(width, 480.0), &app);
    // The composer is borderless (owner feedback): no row of the pane — and no
    // composer surface — draws an outline. The composer's two surfaces are
    // rounded *fills*: the `Surface` card at `COMPOSER_CARD_RADIUS` and its
    // `SurfaceRaised` input segment at `COMPOSER_INPUT_RADIUS`, so a rounded box
    // in the command list is the composer, never a transcript row's pill.
    let outlines = commands
        .iter()
        .filter(|command| matches!(command, RenderCommand::StrokeRect { .. }))
        .count();
    assert_eq!(
        outlines, 0,
        "no pane row or composer surface draws a border"
    );
    let rounded: Vec<f32> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { corner_radius, .. } if *corner_radius > 0.0 => {
                Some(*corner_radius)
            }
            _ => None,
        })
        .collect();
    assert!(
        rounded
            .iter()
            .any(|radius| (*radius - crate::elements::COMPOSER_CARD_RADIUS).abs() < 0.01),
        "the composer card is a rounded fill: {rounded:?}"
    );
    assert!(
        rounded
            .iter()
            .any(|radius| (*radius - crate::elements::COMPOSER_INPUT_RADIUS).abs() < 0.01),
        "the composer's input segment is a rounded fill: {rounded:?}"
    );
    let _ = command_counts(&commands);

    // The user's message is DSH's right-aligned bubble: capped, rounded at
    // 20 and carrying the 10 × 16 inset.
    let band = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == app.theme.color(ColorToken::SurfaceRaised)
                && (*corner_radius - crate::elements::chat_typography::USER_BUBBLE_RADIUS)
                    .abs()
                    < 0.01 =>
            {
                Some((*rect, *corner_radius))
            }
            _ => None,
        })
        .expect("the user's message paints its bubble");
    assert_eq!(
        band.1,
        crate::elements::chat_typography::USER_BUBBLE_RADIUS,
        "the user's bubble is rounded at DSH's 20 px"
    );
    assert!(
        band.0.width() <= width * 0.82 + 0.01,
        "the user's bubble is capped at the lane's share: {} against {width}",
        band.0.width()
    );
    assert_eq!(
        band.0.height(),
        14.0 * crate::elements::chat_typography::USER_LH
            + 2.0 * crate::elements::chat_typography::BAND_PADDING_Y,
        "the bubble is inset 10 px over and under its 14 / 22 line"
    );

    let text_x = |label: &str| {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    origin,
                    text: drawn,
                    ..
                } if drawn == label => Some(origin.x),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{label:?} is drawn"))
    };
    let user_x = text_x("Salut");
    let reply_x = text_x("Bine ai venit");
    assert!(
        (29.0..=32.0).contains(&reply_x),
        "the agent's row keeps DSH's 16 px band inset, got {reply_x}"
    );

    // No prompt marker: the user's text starts one bubble inset in from the
    // right-aligned bubble's edge.
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if name == "prompt-arrow"
        )),
        "the user's message draws no prompt marker"
    );
    assert!(
        (user_x - (band.0.min_x() + crate::elements::chat_typography::BAND_PADDING_X)).abs() < 0.01,
        "the user's text starts at the bubble's 16 px inset: {user_x} against {:?}",
        band.0
    );
}

#[test]
fn chat_view_empty_state_layouts() {
    let app = AppContext::default();
    let mut view = ChatView::new().with_empty_state("Start chatting", "Type below");
    let size = view.layout(
        SizeConstraint::loose(vec2f(600.0, 800.0)),
        &mut LayoutContext::default(),
        &app,
    );
    assert!(size.x > 0.0);
    assert!(size.y > 0.0);
}

/// A cloud agent's landing leads the empty state with the cloud, keeps the
/// worker connection's notice above it, and its composer invites the run it
/// starts. A pane without a landing icon keeps the notice alone, as before.
#[test]
fn the_cloud_landing_draws_its_mark_over_the_notice() {
    use crate::elements::{Container, Text};
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let draw = |landing: bool| {
        let notice = Container::new(Text::new("Connected to worker dev").finish()).finish();
        let mut view = ChatView::new()
            .with_empty_state("New cloud agent", "It runs on the worker.")
            .with_composer_placeholder("Kick off a cloud agent")
            .with_notice(Some(notice));
        if landing {
            view = view.with_empty_state_icon("cloud");
        }
        render_element(
            &mut view.finish(),
            vec2f(600.0, 800.0),
            &AppContext::default(),
        )
    };

    let cloud = draw(true);
    assert!(
        cloud.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if name == "cloud"
        )),
        "the landing leads with the cloud: {cloud:?}"
    );
    assert!(
        cloud.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. } if text == "Connected to worker dev"
        )),
        "the worker's state stays above the landing: {cloud:?}"
    );
    assert!(
        cloud.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. } if text == "Kick off a cloud agent"
        )),
        "the composer invites the run: {cloud:?}"
    );

    let plain = draw(false);
    assert!(
        !plain.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if name == "cloud"
        )),
        "a pane without a landing draws no cloud: {plain:?}"
    );
}

/// The welcome surface: faint mark, title and invitation, no frame/card,
/// centred on the conversation page above the composer.
#[test]
fn the_empty_state_is_a_frameless_welcome_surface() {
    use crate::elements::text::measure_text;
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    const TITLE: &str = "New conversation";
    const SUBTITLE: &str = "Ask anything to get started.";

    let app = AppContext::default();
    let mut view = ChatView::new().with_empty_state(TITLE, SUBTITLE).finish();
    let commands = render_element(&mut view, vec2f(900.0, 800.0), &app);

    let origin = |needle: &str| {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == needle => Some(*origin),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{needle:?} is drawn"))
    };
    let title = origin(TITLE);
    let subtitle = origin(SUBTITLE);
    assert!(title.y < subtitle.y, "title sits above the invitation");
    let title_middle = title.x + measure_text(TITLE, 24.0, 1.2, f32::INFINITY).x / 2.0;
    assert!(
        (title_middle - 450.0).abs() <= 2.0,
        "the title is centred in the pane: {title_middle}"
    );
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawImage { source, .. } if source.contains("octopus")
        )),
        "the faded mark is drawn"
    );
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            RenderCommand::StrokeRect { rect, .. } if rect.width() > 300.0
        )),
        "the welcome surface has no frame"
    );
}

#[test]
fn chat_view_transcript_clips_to_the_viewport_and_follows_the_stream() {
    use crate::test_util::{command_counts, render_element};

    let app = AppContext::default();
    let scroll = Rc::new(RefCell::new(ScrollState::following()));
    let messages = (0..40)
        .map(|i| {
            ChatMessage::new(
                ChatRole::Assistant,
                vec![ChatFragment::text(format!("streamed line {i}"))],
            )
        })
        .collect();
    let mut view = ChatView::new()
        .with_messages(messages)
        .with_scroll_state(scroll.clone())
        .finish();
    let commands = render_element(&mut view, vec2f(600.0, 480.0), &app);
    let counts = command_counts(&commands);
    assert!(
        counts.clip_rect > 0 && counts.pop_clip > 0,
        "the transcript clips to its viewport"
    );
    assert!(
        scroll.borrow().max_offset() > 0.0,
        "40 messages are taller than the pane"
    );
    assert_eq!(
        scroll.borrow().offset(),
        scroll.borrow().max_offset(),
        "the transcript opens on the latest message"
    );
}

/// The transcript takes the height it is given and the composer stays at the
/// bottom of the pane: a long conversation scrolls under the input instead of
/// carrying it out of the view. The outer column must claim its height
/// (`MainAxisSize::Max`); without that the `Expanded` transcript is laid out
/// unbounded, the column reports the whole conversation's height and the input
/// lands below the pane (measured at y=5964 in a 480 px view before the fix).
#[test]
fn the_composer_stays_at_the_bottom_of_the_pane_with_a_long_transcript() {
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let height = 480.0;
    let messages: Vec<ChatMessage> = (0..40)
        .map(|i| {
            ChatMessage::new(
                ChatRole::Assistant,
                vec![ChatFragment::text(format!("streamed line {i}"))],
            )
        })
        .collect();
    let mut view = ChatView::new()
        .with_messages(messages)
        .with_scroll_state(Rc::new(RefCell::new(ScrollState::following())))
        .finish();
    let commands = render_element(&mut view, vec2f(600.0, height), &app);
    let editor = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "Ask anything..." => {
                Some(origin.y)
            }
            _ => None,
        })
        .expect("the composer's editor is drawn");
    assert!(
        editor > height * 0.5 && editor < height,
        "the input stays at the bottom of the pane: {editor} of {height}"
    );
    let lowest = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { origin, .. } => Some(origin.y),
            _ => None,
        })
        .fold(0.0_f32, f32::max);
    assert!(
        lowest < height,
        "nothing is drawn below the pane: {lowest} of {height}"
    );
}

/// The pane's topbar is an overlay, not the transcript's first row: with the
/// dots' tray open, the panel is painted after the messages, so it covers the
/// text, and it opens leftwards from a trigger at the pane's right edge, so it
/// stays inside the view instead of spilling past it.
#[test]
fn the_pane_header_tray_paints_over_the_transcript_and_fits_the_view() {
    use crate::elements::{
        Container, Empty, Fill, Flex, MainAxisSize, PopupMenu, PopupMenuItem, PopupMenuPosition,
        Spacer,
    };
    use crate::render::RenderCommand;
    use crate::test_util::render_element;
    use std::cell::RefCell;
    use std::rc::Rc;

    let app = AppContext::default();
    let width = 600.0;
    let messages = vec![ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text("the transcript under the tray")],
    )];

    // The pane's topbar: the trigger pushed to the right end, as the header's
    // own row does with its spacer, and the tray open.
    let open = Rc::new(RefCell::new(true));
    let menu = PopupMenu::new(
        Empty::new().with_size(vec2f(32.0, 32.0)).finish(),
        vec![
            PopupMenuItem::new("Copy"),
            PopupMenuItem::new("Clear transcript"),
        ],
    )
    .with_open(open)
    .with_position(PopupMenuPosition::BelowEnd)
    .finish();
    let header = Container::new(
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_child(Spacer::new().finish())
            .with_child(menu)
            .finish(),
    )
    .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
    .finish();

    let mut view = ChatView::new()
        .with_messages(messages)
        .with_header(header)
        .finish();
    let commands = render_element(&mut view, vec2f(width, 480.0), &app);

    let raised = app.theme.color(ColorToken::SurfaceRaised);
    // The tray hangs under the pane header, in the top of the view; the
    // composer's input segment is also a raised fill, so the panel is picked by
    // where it is, not by being the first raised fill in the frame.
    let (panel_index, panel) = commands
        .iter()
        .enumerate()
        .find_map(|(index, command)| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == raised && rect.height() > 40.0 && rect.min_y() < 200.0 =>
            {
                Some((index, *rect))
            }
            _ => None,
        })
        .expect("the open tray paints its panel");
    let text_index = commands
        .iter()
        .position(|command| {
            matches!(
                command,
                RenderCommand::DrawText { text, .. } if text.contains("the transcript under the tray")
            )
        })
        .expect("the transcript paints its message");
    assert!(
        panel_index > text_index,
        "the tray paints after the transcript, so it covers it: panel {panel_index}, text {text_index}"
    );
    // The trigger is flush with the view's right edge, so a leftwards panel
    // stops exactly there and extends back into the view.
    assert!(
        (panel.max_x() - width).abs() < 0.01 && panel.min_x() >= 0.0 && panel.max_y() <= 480.0,
        "the tray opens leftwards and stays inside the view: {panel:?}"
    );
}

/// The pane's work dock is chrome around the transcript: it takes the row
/// directly under the header the column reserved and hands the rest to the
/// conversation, so it never scrolls with the messages.
#[test]
fn the_work_dock_sits_under_the_header_and_above_the_transcript() {
    use crate::elements::chat_content::{SubAgentPanel, SubAgentRow, SubAgentRowStatus};
    use crate::elements::Empty;
    use crate::render::RenderCommand;
    use crate::test_util::render_element;
    use std::time::Duration;

    let app = AppContext::default();
    let header_height = 44.0;
    let record = SubAgentRow {
        child_id: "conv-child-1".to_string(),
        subagent_type: "worker".to_string(),
        description: "Write simple slugify function".to_string(),
        status: SubAgentRowStatus::Running,
        activity: String::new(),
        elapsed: Duration::from_millis(8700),
        turns: 1,
        tool_calls: 2,
        tokens: 300,
        outcome: None,
        background: false,
    };
    let panel = SubAgentPanel::new(vec![record], "deepseek", true).finish();
    let messages = vec![ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text("transcript marker")],
    )];
    let mut view = ChatView::new()
        .with_messages(messages)
        .with_header(Empty::new().with_size(vec2f(0.0, header_height)).finish())
        .with_work_dock(Some(panel))
        .finish();
    let commands = render_element(&mut view, vec2f(600.0, 480.0), &app);

    let origin_of = |label: &str| {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { origin, text, .. } if text == label => Some(*origin),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the pane draws {label:?}"))
    };
    let strip = origin_of("Subagents");
    let transcript = origin_of("transcript marker");
    assert!(
        strip.y >= header_height - 0.5,
        "the strip starts under the reserved header, at {} of {header_height}",
        strip.y
    );
    assert!(
        transcript.y > strip.y,
        "the transcript starts below the strip: strip {} transcript {}",
        strip.y,
        transcript.y
    );
    // The strip continues the bar rather than sitting under it as a separate
    // band: its surface starts exactly where the bar's reserved height ends and
    // spans the pane, so no seam shows between the two.
    let band = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == app.theme.color(ColorToken::Surface) && rect.height() > 10.0 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the strip paints its own band");
    assert!(
        (band.min_y() - header_height).abs() < 0.5,
        "the strip's band starts where the bar ends ({header_height}), got {band:?}"
    );
    assert!(
        (band.width() - 600.0).abs() < 0.5,
        "the strip's band spans the pane, got {band:?}"
    );
}

#[test]
fn the_queued_messages_card_sits_above_the_composer_at_the_composer_width() {
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let messages = vec![ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text("working…")],
    )];
    let mut view = ChatView::new()
        .with_messages(messages)
        .with_queued_messages(vec!["run the tests".to_string()])
        .finish();
    let commands = render_chat_with_layer(&mut view, vec2f(600.0, 800.0), &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    for text in [
        "Queued Messages",
        "Sends after agent finishes working",
        "1",
        "run the tests",
    ] {
        assert!(
            texts.iter().any(|drawn| *drawn == text),
            "the card draws {text:?}: {texts:?}"
        );
    }

    // The card's own border is the one outline in the pane (the composer is
    // borderless), and its fill is the rounded card shape.
    let card = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::StrokeRect { rect, width, .. } if *width <= 1.5 => Some(*rect),
            _ => None,
        })
        .expect("the queued card draws its hairline border");
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { rect, corner_radius, .. }
                if rect == &card && (*corner_radius - crate::elements::COMPOSER_CARD_RADIUS).abs() < 0.01
        )),
        "the card's fill is the composer card's radius"
    );

    // The card and the composer card share their left and right edges: the
    // card is inset by the composer's own gutter, not a differently sized sheet.
    let composer = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                corner_radius,
                ..
            } if (*corner_radius - crate::elements::COMPOSER_CARD_RADIUS).abs() < 0.01
                && rect.min_y() > card.max_y() =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the composer card below the queue");
    assert!(
        (composer.min_x() - card.min_x()).abs() < 0.5
            && (composer.width() - card.width()).abs() < 0.5,
        "the queue card matches the composer's width: card {card:?}, composer {composer:?}"
    );
}

/// A collapsed card keeps the header (and count) and hides every prompt row;
/// the fold is the caller's flag, so a rebuild with the same flag stays folded.
#[test]
fn the_queued_messages_card_folds_to_its_header() {
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let messages = vec![ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text("working…")],
    )];
    let mut view = ChatView::new()
        .with_messages(messages)
        .with_queued_messages(vec!["run the tests".to_string()])
        .with_queued_messages_collapsed(true)
        .finish();
    let commands = render_chat_with_layer(&mut view, vec2f(600.0, 800.0), &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(texts.iter().any(|text| *text == "Queued Messages"));
    assert!(texts.iter().any(|text| *text == "1"));
    assert!(texts
        .iter()
        .any(|text| *text == "Sends after agent finishes working"));
    assert!(
        !texts.iter().any(|text| *text == "run the tests"),
        "the folded card hides its prompt rows: {texts:?}"
    );
}

/// The pointer's row reveals the three trailing controls; they are laid out in
/// the reserved action column instead of over the prompt's text.
#[test]
fn hovering_a_queued_row_reveals_its_three_actions() {
    use crate::elements::EventContext;
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let hover = Rc::new(RefCell::new(None));
    let focus = Rc::new(RefCell::new(None));
    let messages = vec![ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text("working…")],
    )];
    let mut view = ChatView::new()
        .with_messages(messages)
        .with_queued_messages(vec![
            "run the tests".to_string(),
            "then the linter".to_string(),
        ])
        .with_queued_messages_interaction(Rc::clone(&hover), Rc::clone(&focus))
        .finish();
    let first = render_chat_with_layer(&mut view, vec2f(600.0, 800.0), &app);
    let row_text = first
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "run the tests" => {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the first queued row draws its text");
    let _ = view.dispatch_event(
        &DispatchedEvent::MouseMove {
            position: row_text + vec2f(4.0, 3.0),
        },
        &mut EventContext::default(),
        &app,
    );
    assert_eq!(*hover.borrow(), Some(0), "the pointer names the first row");
    let revealed = render_chat_with_layer(&mut view, vec2f(600.0, 800.0), &app);
    let icons: Vec<String> = revealed
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawIcon { name, .. } => Some(name.clone()),
            _ => None,
        })
        .collect();
    for icon in ["arrow-up", "pencil", "trash-02"] {
        assert!(
            icons.iter().any(|name| name == icon),
            "the hovered row reveals {icon:?}: {icons:?}"
        );
    }
}

/// The row controls answer the pointer with their own row index, and the
/// keyboard can send / edit / delete the focused row as well.
#[test]
fn the_queued_row_controls_report_their_row_and_answer_the_keyboard() {
    use crate::elements::EventContext;
    use crate::event::ModifiersState;
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let hover = Rc::new(RefCell::new(Some(1)));
    let focus = Rc::new(RefCell::new(None));
    let sent = Rc::new(RefCell::new(Vec::new()));
    let edited = Rc::new(RefCell::new(Vec::new()));
    let deleted = Rc::new(RefCell::new(Vec::new()));
    let messages = vec![ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text("working…")],
    )];
    let with_callbacks = |view: ChatView| {
        let s = Rc::clone(&sent);
        let e = Rc::clone(&edited);
        let d = Rc::clone(&deleted);
        view.with_on_send_queued(move |index| s.borrow_mut().push(index))
            .with_on_edit_queued(move |index| e.borrow_mut().push(index))
            .with_on_delete_queued(move |index| d.borrow_mut().push(index))
    };
    let mut view = with_callbacks(
        ChatView::new()
            .with_messages(messages.clone())
            .with_queued_messages(vec![
                "run the tests".to_string(),
                "then the linter".to_string(),
            ])
            .with_composer_focused(true)
            .with_queued_messages_interaction(Rc::clone(&hover), Rc::clone(&focus)),
    )
    .finish();
    let commands = render_chat_with_layer(&mut view, vec2f(600.0, 800.0), &app);
    let icon_at = |name: &str| {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon {
                    name: drawn,
                    origin,
                    ..
                } if *drawn == name => Some(*origin + vec2f(7.0, 7.0)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the hovered row draws {name:?}"))
    };
    let click = |view: &mut Box<dyn Element>, at: Vector2F| {
        let mut ctx = EventContext::default();
        let _ = view.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: at,
                button: 0,
            },
            &mut ctx,
            &app,
        );
        let _ = view.dispatch_event(
            &DispatchedEvent::MouseUp {
                position: at,
                button: 0,
            },
            &mut ctx,
            &app,
        );
    };
    click(&mut view, icon_at("arrow-up"));
    assert_eq!(
        sent.borrow().as_slice(),
        &[1],
        "the send control names the row it belongs to"
    );
    click(&mut view, icon_at("pencil"));
    assert_eq!(edited.borrow().as_slice(), &[1]);
    click(&mut view, icon_at("trash-02"));
    assert_eq!(deleted.borrow().as_slice(), &[1]);

    // Keyboard: the focused row answers Enter / E / Delete, and each action
    // takes the queue's focus away so the composer can own the keyboard again.
    let key = |key: &str| DispatchedEvent::KeyDown {
        key: key.to_string(),
        modifiers: ModifiersState::none(),
    };
    let mut ctx = EventContext::default();
    for pressed in ["Enter", "e", "Delete"] {
        *focus.borrow_mut() = Some(1);
        assert!(
            view.dispatch_event(&key(pressed), &mut ctx, &app),
            "the queued row consumes {pressed:?}"
        );
        assert_eq!(
            *focus.borrow(),
            None,
            "the row action releases the queue focus after {pressed:?}"
        );
    }
}

/// `e` advances every tool call in the transcript through
/// `Collapsed -> Truncated -> Expanded -> Collapsed`, and the app-owned map
/// is what a rebuild reads back.
#[test]
fn e_cycles_the_transcript_tool_folds_and_survives_a_rebuild() {
    use crate::elements::chat_content::ToolCall;
    use crate::event::{DispatchedEvent, ModifiersState};
    use crate::test_util::render_element;
    use goble_core::harness::ToolCallStatus;

    let app = AppContext::default();
    let call = ToolCall {
        id: "call_command".to_string(),
        name: "run_command".to_string(),
        arguments: r#"{"command":"cargo test"}"#.to_string(),
        status: ToolCallStatus::Finished,
        result: Some(
            (1..=12)
                .map(|i| format!("line {i}"))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        diff: None,
        auto_approved_sensitive: false,
    };
    let messages =
        vec![ChatMessage::new(ChatRole::Assistant, Vec::new()).with_tool_calls(vec![call])];
    let fold = Rc::new(RefCell::new(HashMap::new()));

    // A builder so every "frame" is a fresh view over the same app-owned map
    // and messages, exactly as the app rebuilds it.
    let build = |fold: &Rc<RefCell<HashMap<String, ToolDisplayMode>>>| -> Box<dyn Element> {
        ChatView::new()
            .with_messages(messages.clone())
            .with_tool_fold(fold.clone())
            .finish()
    };
    let has_text = |commands: &[crate::render::RenderCommand], needle: &str| {
        // A highlighted body arrives as several runs, so the needle is
        // matched against the whole drawn text, not one run.
        let drawn: String = commands
            .iter()
            .filter_map(|c| match c {
                crate::render::RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        drawn.contains(needle)
    };
    let press_e = |view: &mut Box<dyn Element>| {
        view.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "e".to_string(),
                modifiers: ModifiersState::none(),
            },
            &mut crate::elements::EventContext::default(),
            &app,
        );
    };

    let mut view = build(&fold);
    let collapsed = render_element(&mut view, vec2f(600.0, 800.0), &app);
    assert!(
        has_text(&collapsed, "Ran 1 command"),
        "the folded command stacks into its run's aggregated header"
    );
    assert!(
        !has_text(&collapsed, "line 1"),
        "the command output is hidden while folded"
    );

    press_e(&mut view);
    let mut view = build(&fold);
    let truncated = render_element(&mut view, vec2f(600.0, 800.0), &app);
    assert!(
        has_text(&truncated, "Ran command cargo test"),
        "the first press draws the command row"
    );
    assert!(
        has_text(&truncated, "line 1") && has_text(&truncated, "line 12"),
        "truncated shows the head and tail of the output"
    );
    assert!(
        !has_text(&truncated, "line 7"),
        "truncated elides the middle"
    );

    press_e(&mut view);
    let mut view = build(&fold);
    let expanded = render_element(&mut view, vec2f(600.0, 800.0), &app);
    assert!(
        has_text(&expanded, "line 7"),
        "expanded shows the whole output"
    );

    press_e(&mut view);
    let mut view = build(&fold);
    let folded_again = render_element(&mut view, vec2f(600.0, 800.0), &app);
    assert!(
        !has_text(&folded_again, "line 1"),
        "a fourth press folds the command's body back"
    );
}

/// The transcript has no cursor, so Right opens the newest foldable row the
/// tail carries — first the folded run, then the call inside it — and Left
/// closes the same rows back. grok-build's arrow pair, on the row the pane
/// tails.
#[test]
fn right_opens_the_newest_fold_and_left_closes_it() {
    use crate::elements::chat_content::ToolCall;
    use crate::event::{DispatchedEvent, ModifiersState};
    use crate::test_util::render_element;
    use goble_core::harness::ToolCallStatus;

    let app = AppContext::default();
    let call = |id: &str, command: &str| ToolCall {
        id: id.to_string(),
        name: "run_command".to_string(),
        arguments: format!(r#"{{"command":"{command}"}}"#),
        status: ToolCallStatus::Finished,
        result: Some(
            (1..=12)
                .map(|i| format!("{command} line {i}"))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        diff: None,
        auto_approved_sensitive: false,
    };
    let messages = vec![ChatMessage::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![call("call_a", "cmd-a"), call("call_b", "cmd-b")])];
    let fold = Rc::new(RefCell::new(HashMap::new()));

    let build = |fold: &Rc<RefCell<HashMap<String, ToolDisplayMode>>>| -> Box<dyn Element> {
        ChatView::new()
            .with_messages(messages.clone())
            .with_tool_fold(fold.clone())
            .finish()
    };
    let press = |view: &mut Box<dyn Element>, key: &str| {
        view.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: key.to_string(),
                modifiers: ModifiersState::none(),
            },
            &mut crate::elements::EventContext::default(),
            &app,
        );
    };
    let drawn = |view: &mut Box<dyn Element>| -> String {
        render_element(view, vec2f(600.0, 800.0), &app)
            .iter()
            .filter_map(|command| match command {
                crate::render::RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    };

    let mut view = build(&fold);
    let folded = drawn(&mut view);
    assert!(
        folded.contains("Ran 2 commands"),
        "the two commands start as one folded run: {folded}"
    );
    assert!(
        !folded.contains("Ran command cmd-a"),
        "the folded run hides its members: {folded}"
    );

    // Right opens the run: its member rows appear, bodies still folded.
    press(&mut view, "ArrowRight");
    let mut view = build(&fold);
    let run = drawn(&mut view);
    assert!(
        run.contains("Ran command cmd-a") && run.contains("Ran command cmd-b"),
        "the run opens to its members: {run}"
    );
    assert!(
        !run.contains("cmd-b line 7"),
        "opening the run does not open the call's body: {run}"
    );

    // The next Right opens the newest command in full.
    press(&mut view, "ArrowRight");
    let mut view = build(&fold);
    let opened = drawn(&mut view);
    assert!(
        opened.contains("cmd-b line 7"),
        "the newest command opens whole: {opened}"
    );
    assert!(
        !opened.contains("cmd-a line 7"),
        "the older command stays folded: {opened}"
    );

    // Left closes that command, then the run.
    press(&mut view, "ArrowLeft");
    let mut view = build(&fold);
    let closed = drawn(&mut view);
    assert!(
        !closed.contains("cmd-b line 7") && closed.contains("Ran command cmd-b"),
        "Left closes the command's body, not the run: {closed}"
    );

    press(&mut view, "ArrowLeft");
    let mut view = build(&fold);
    let folded_again = drawn(&mut view);
    assert!(
        folded_again.contains("Ran 2 commands") && !folded_again.contains("Ran command cmd-a"),
        "Left closes the run back to its header: {folded_again}"
    );
}

/// A background chat pane sharing the tree does not take the fold key.
#[test]
fn a_background_chat_pane_does_not_take_the_fold_key() {
    use crate::elements::chat_content::ToolCall;
    use crate::event::{DispatchedEvent, ModifiersState};
    use goble_core::harness::ToolCallStatus;

    let app = AppContext::default();
    let call = ToolCall {
        id: "call_read".to_string(),
        name: "read_file".to_string(),
        arguments: r#"{"path":"src/lib.rs"}"#.to_string(),
        status: ToolCallStatus::Finished,
        result: Some("line 1\nline 2".to_string()),
        diff: None,
        auto_approved_sensitive: false,
    };
    let messages =
        vec![ChatMessage::new(ChatRole::Assistant, Vec::new()).with_tool_calls(vec![call])];
    let fold = Rc::new(RefCell::new(HashMap::new()));
    let mut view: Box<dyn Element> = ChatView::new()
        .with_messages(messages)
        .with_tool_fold(fold.clone())
        .with_pane_active(false)
        .finish();

    let consumed = view.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: "e".to_string(),
            modifiers: ModifiersState::none(),
        },
        &mut crate::elements::EventContext::default(),
        &app,
    );
    assert!(!consumed, "a background pane must not consume the key");
    assert!(
        fold.borrow().is_empty(),
        "a background pane must not fold its calls"
    );
}

/// The turn-status footer is drawn above the composer's divider when work is
/// in flight; it is information only, so the view relays no click from it.
/// The whole agent transcript, painted as one frame: the user's message, the
/// agent's prose and reasoning, a tool call of every family in every fold — one
/// of them still in flight — a sub-agent's row, an interrupted turn and the
/// footer. Not one pill, anywhere: the pane's rows are square and borderless,
/// and the only bordered box is the shared terminal command block. The
/// approval card that closes a suspended turn is a control block of its own,
/// so it is checked apart from the row lock.
#[test]
fn the_agent_transcript_paints_no_pill() {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;
    use std::time::Duration;

    use crate::elements::chat_content::{
        tool_fold_key, SubAgentRow, SubAgentRowStatus, ToolCall, ToolDisplayMode,
    };
    use crate::elements::{
        AskUserUi, CommandProposalUi, Element as _, TurnStatus, WorkKind, WorkKindCount,
    };
    use crate::test_util::{assert_no_row_border, assert_pill_free, render_element};
    use goble_core::harness::ToolCallStatus;

    let app = AppContext::default();
    let call =
        |name: &str, arguments: &str, status: ToolCallStatus, result: Option<&str>| ToolCall {
            id: format!("call_{name}"),
            name: name.to_string(),
            arguments: arguments.to_string(),
            status,
            result: result.map(str::to_string),
            diff: None,
            auto_approved_sensitive: false,
        };

    let read = call(
        "read_file",
        r#"{"path":"src/lib.rs","start_line":1,"end_line":3}"#,
        ToolCallStatus::Finished,
        Some("1: one\n2: two"),
    );
    let command = call(
        "run_command",
        r#"{"command":"cargo test"}"#,
        ToolCallStatus::Error,
        Some("2 tests failed"),
    );
    let edit = call(
        "edit_file",
        r#"{"path":"src/lib.rs","old_text":"let a = 1;","new_text":"let a = 2;"}"#,
        ToolCallStatus::Finished,
        Some("edited"),
    );
    let in_flight = call(
        "codebase_search",
        r#"{"pattern":"fn main","path":"src"}"#,
        ToolCallStatus::Running,
        None,
    );
    let spawn = call(
        "spawn_subagent",
        r#"{"subagent_type":"reviewer","input":"audit the migration"}"#,
        ToolCallStatus::Running,
        None,
    );

    let calls = vec![read, command, edit, in_flight, spawn.clone()];
    // Every fold is drawn at once: each call is painted in its default fold,
    // and the ones a user opened are in the app-owned map.
    let fold: HashMap<String, ToolDisplayMode> = calls
        .iter()
        .enumerate()
        .map(|(index, call)| {
            let mode = match index {
                0 => ToolDisplayMode::Truncated,
                1 => ToolDisplayMode::Expanded,
                2 => ToolDisplayMode::Expanded,
                _ => ToolDisplayMode::Truncated,
            };
            (tool_fold_key(call, index), mode)
        })
        .collect();

    // The user's rounded bubble is the deliberate exception to the no-pill
    // rule; this test is about every agent row around it.
    let messages = vec![ChatMessage::new(
        ChatRole::Assistant,
        vec![
            ChatFragment::reasoning("step-0", "Thinking", "the build fails on the parser", true),
            ChatFragment::text("Reading the parser's own row, then running the tests."),
        ],
    )
    .with_tool_calls(calls)];

    let record = SubAgentRow {
        child_id: "conv-child-1".to_string(),
        subagent_type: "reviewer".to_string(),
        description: "audit the migration".to_string(),
        status: SubAgentRowStatus::Running,
        activity: "reading the schema".to_string(),
        elapsed: Duration::from_millis(4500),
        turns: 2,
        tool_calls: 4,
        tokens: 1234,
        outcome: None,
        background: true,
    };

    let mut view = ChatView::new()
        .with_messages(messages)
        .with_tool_fold(Rc::new(RefCell::new(fold)))
        .with_sub_agents(HashMap::from([(spawn.id.clone(), record)]))
        // An interrupted turn: the agent asked a question and another prompt
        // is queued behind it.
        .with_pending_ask(Some(AskUserUi::new(
            "Which environment?",
            vec!["staging".to_string(), "production".to_string()],
        )))
        .with_queued_messages(vec!["then run the linter".to_string()])
        .with_turn_status(TurnStatus::still_running(vec![WorkKindCount {
            kind: WorkKind::Execution,
            count: 1,
        }]))
        .without_composer()
        .finish();

    let commands = render_element(&mut view, vec2f(600.0, 800.0), &app);
    assert_pill_free(&commands, "the agent transcript");
    assert_no_row_border(&commands, "the agent transcript");

    // The approval card is a control block, the way the terminal command block
    // is: it closes the same transcript and brings its own decision buttons.
    let mut with_card = ChatView::new()
        .with_messages(vec![ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text("Running the suite.")],
        )])
        .with_command_proposal(Some(CommandProposalUi::new(
            "cmd-1",
            vec!["cargo test".to_string()],
            "~/Projects/goble",
        )))
        .without_composer()
        .finish();
    let drawn: Vec<String> = render_element(&mut with_card, vec2f(600.0, 400.0), &app)
        .iter()
        .filter_map(|command| match command {
            crate::render::RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    for expected in [
        "OK if I run this command and read the output?",
        "cargo",
        " test",
        "DECISION",
        "Submit",
    ] {
        assert!(
            drawn.iter().any(|text| text == expected),
            "the transcript closes with the approval card drawing {expected:?}, got {drawn:?}"
        );
    }
    for old in ["Run", "Reject"] {
        assert!(
            !drawn.iter().any(|text| text == old),
            "the old {old:?} button is gone: {drawn:?}"
        );
    }
}

/// The child takeover draws no work dock, so the spinner on the sub-agent card
/// and in its title band is the only animation there. It keeps the frame clock
/// running only while the child still works.
#[test]
fn a_live_sub_agent_keeps_the_transcript_animating() {
    use std::collections::HashMap;
    use std::time::Duration;

    use crate::elements::chat_content::{SubAgentRow, SubAgentRowStatus, ToolCall};
    use goble_core::harness::ToolCallStatus;

    let spawn = ToolCall {
        id: "call_subagent".to_string(),
        name: "spawn_subagent".to_string(),
        arguments: r#"{"subagent_type":"reviewer","input":"audit the migration"}"#.to_string(),
        status: ToolCallStatus::Running,
        result: None,
        diff: None,
        auto_approved_sensitive: false,
    };
    let messages = vec![ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text("Auditing the migration.")],
    )
    .with_tool_calls(vec![spawn.clone()])];
    let record = |status| SubAgentRow {
        child_id: "conv-child-1".to_string(),
        subagent_type: "reviewer".to_string(),
        description: "audit the migration".to_string(),
        status,
        activity: "reading the schema".to_string(),
        elapsed: Duration::from_millis(4500),
        turns: 2,
        tool_calls: 4,
        tokens: 1234,
        outcome: None,
        background: true,
    };
    let view = |row| {
        ChatView::new()
            .with_messages(messages.clone())
            .with_sub_agents(HashMap::from([(spawn.id.clone(), row)]))
            .without_composer()
            .finish()
    };

    assert!(
        view(record(SubAgentRowStatus::Running)).wants_animation(),
        "a running child keeps the spinner turning"
    );
    assert!(
        !view(record(SubAgentRowStatus::Completed)).wants_animation(),
        "a finished child leaves the pane at rest"
    );
    assert!(
        !ChatView::new().with_messages(messages).wants_animation(),
        "no child record asks for no frames"
    );
}

/// The pending ask closes the transcript as grok-new's "Agent questions" band:
/// a titled header with Skip all and Next, then the question and one numbered
/// row per answer, ending in "Other…".
#[test]
fn the_pending_ask_closes_the_transcript_as_the_agent_questions_band() {
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let mut view = ChatView::new()
        .with_messages(vec![ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text("Which host should I query?")],
        )])
        .with_pending_ask(Some(AskUserUi::new(
            "Which environment?",
            vec!["staging".to_string(), "production".to_string()],
        )))
        .without_composer()
        .finish();
    let drawn: Vec<String> = render_element(&mut view, vec2f(600.0, 500.0), &app)
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();

    for expected in [
        "Agent questions",
        "Skip all",
        "Next",
        "Which environment?",
        "1",
        "staging",
        "2",
        "production",
        "3",
        "Other...",
    ] {
        assert!(
            drawn.iter().any(|text| text == expected),
            "the transcript closes with the ask panel drawing {expected:?}, got {drawn:?}"
        );
    }
    assert!(
        !drawn
            .iter()
            .any(|text| text == "Agent asks" || text == "Send answer"),
        "the old ask surface is gone: {drawn:?}"
    );
}

/// While the approval card waits, the whole rich input is gone: the card is
/// the pane's only typing surface until Run or Reject settles the decision.
#[test]
fn a_pending_command_hides_the_rich_input() {
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let mut view = ChatView::new()
        .with_messages(vec![ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text("Running the suite.")],
        )])
        .with_composer_focused(true)
        .with_composer_value("a half-written prompt")
        .with_composer_caret(Rc::new(RefCell::new(
            "a half-written prompt".chars().count(),
        )))
        .with_command_proposal(Some(CommandProposalUi::new(
            "cmd-1",
            vec!["cargo test".to_string()],
            "~/Projects/goble",
        )))
        .finish();
    let drawn: Vec<String> = render_element(&mut view, vec2f(600.0, 500.0), &app)
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    for hidden in [
        "Ask anything...",
        "Waiting for your decision…",
        "Message the agent while it waits…",
        "a half-written prompt",
    ] {
        assert!(
            !drawn.iter().any(|text| text == hidden),
            "the rich input is not drawn at all while the card waits ({hidden:?}): {drawn:?}"
        );
    }
    assert!(
        drawn
            .iter()
            .any(|text| text == "OK if I run this command and read the output?"),
        "the approval card is the only input surface: {drawn:?}"
    );
}

/// The question panel takes the same slot as the approval card: while it waits
/// the rich input is gone, so a digit pressed at the pane picks an answer
/// instead of being typed into a composer.
#[test]
fn a_pending_ask_hides_the_rich_input_and_takes_the_digits() {
    use crate::elements::EventContext;
    use crate::event::{DispatchedEvent, ModifiersState};
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let ask = AskUserUi::new(
        "Which environment?",
        vec!["staging".to_string(), "production".to_string()],
    );
    let probe = ask.clone();
    let mut view = ChatView::new()
        .with_messages(vec![ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text("Ready when you are.")],
        )])
        // The composer held the keyboard before the question arrived.
        .with_composer_focused(true)
        .with_composer_value("a half-written prompt")
        .with_pending_ask(Some(ask))
        .finish();
    let drawn: Vec<String> = render_element(&mut view, vec2f(600.0, 500.0), &app)
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    for hidden in ["Ask anything...", "a half-written prompt"] {
        assert!(
            !drawn.iter().any(|text| text == hidden),
            "the rich input is not drawn while the question waits ({hidden:?}): {drawn:?}"
        );
    }
    assert!(
        drawn.iter().any(|text| text == "Agent questions"),
        "the question panel is the only input surface: {drawn:?}"
    );

    let digit = DispatchedEvent::KeyDown {
        key: "1".to_string(),
        modifiers: ModifiersState::none(),
    };
    assert!(
        view.dispatch_event(&digit, &mut EventContext::default(), &app),
        "the panel takes the digit"
    );
    assert_eq!(
        probe.selected_index(),
        Some(0),
        "the digit picks the first answer instead of typing into a composer"
    );
}

/// The card keeps the keys while it waits, whatever the composer's last focus
/// state was: typing edits the command Enter will run.
#[test]
fn a_pending_command_keeps_the_keys_on_the_card() {
    use crate::elements::EventContext;
    use crate::event::{DispatchedEvent, ModifiersState};
    use crate::test_util::render_element;

    let app = AppContext::default();
    let changed: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let log = changed.clone();
    let draft = Rc::new(RefCell::new("cargo test".to_string()));
    let mut view = ChatView::new()
        .with_messages(vec![ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text("Running the suite.")],
        )])
        // The composer held the keyboard before the proposal arrived.
        .with_composer_focused(true)
        .with_composer_value("a half-written prompt")
        .with_composer_caret(Rc::new(RefCell::new(
            "a half-written prompt".chars().count(),
        )))
        .with_composer_on_change(move |text| log.borrow_mut().push(text))
        .with_command_proposal(Some(CommandProposalUi::new(
            "cmd-1",
            vec!["cargo test".to_string()],
            "~/Projects/goble",
        )))
        .with_command_proposal_draft(
            draft.clone(),
            Rc::new(RefCell::new("cargo test".chars().count())),
            Rc::new(RefCell::new(ScrollState::default())),
        )
        // The command block is open: the block is click-to-edit, and an open
        // editor holds the keys exactly as the old always-open field did.
        .with_command_proposal_editing(
            Rc::new(RefCell::new(true)),
            Rc::default(),
            Rc::default(),
            Rc::default(),
            Rc::default(),
        )
        .finish();
    render_element(&mut view, vec2f(600.0, 500.0), &app);

    view.dispatch_event(
        &DispatchedEvent::KeyDown {
            // `e` is also the transcript's fold key; the card owns it while a
            // command waits, so it must land in the command field.
            key: "e".to_string(),
            modifiers: ModifiersState::none(),
        },
        &mut EventContext::default(),
        &app,
    );

    assert!(
        changed.borrow().is_empty(),
        "the hidden composer takes no draft: {:?}",
        changed.borrow()
    );
    assert_eq!(
        draft.borrow().as_str(),
        "cargo teste",
        "the keys belong to the card's command"
    );
}

/// The transcript's own rows keep a real tool call drawn in every fold, so the
/// pane-level pill lock above is not vacuous.
#[test]
fn the_transcript_draws_the_tool_rows_the_lock_covers() {
    use crate::elements::chat_content::ToolCall;
    use crate::render::RenderCommand;
    use crate::test_util::render_element;
    use goble_core::harness::ToolCallStatus;

    let app = AppContext::default();
    let read = ToolCall {
        id: "call_read".to_string(),
        name: "read_file".to_string(),
        arguments: r#"{"path":"src/lib.rs"}"#.to_string(),
        status: ToolCallStatus::Finished,
        result: Some("1: fn main() {}".to_string()),
        diff: None,
        auto_approved_sensitive: false,
    };
    let edit = ToolCall {
        id: "call_edit".to_string(),
        name: "edit_file".to_string(),
        arguments: r#"{"path":"src/main.rs","old_text":"a","new_text":"b"}"#.to_string(),
        status: ToolCallStatus::Running,
        result: None,
        diff: None,
        auto_approved_sensitive: false,
    };
    let messages = vec![ChatMessage::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![read.clone(), edit.clone()])];
    let mut view = ChatView::new()
        .with_messages(messages)
        .without_composer()
        .finish();
    let texts: Vec<String> = render_element(&mut view, vec2f(600.0, 400.0), &app)
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    for expected in ["Reading 1 file, Editing 1 file +1/-1"] {
        assert!(
            texts.iter().any(|text| text == expected),
            "the transcript draws {expected:?}, got {texts:?}"
        );
    }
    assert!(
        !texts
            .iter()
            .any(|text| text.contains('◈') || text.contains('◆') || text.contains('❯')),
        "the transcript's tool rows draw no glyph, got {texts:?}"
    );
}

/// The still-running footer is information without a cue: it states the work in
/// flight and takes no pointer event.
#[test]
fn chat_view_draws_the_turn_status_footer_without_a_cue() {
    use crate::elements::{TurnStatus, WorkKind, WorkKindCount};
    use crate::test_util::render_element;

    let app = AppContext::default();
    let status = TurnStatus::still_running(vec![WorkKindCount {
        kind: WorkKind::Execution,
        count: 1,
    }]);
    let mut view: Box<dyn Element> = ChatView::new().with_turn_status(status.clone()).finish();
    let commands = render_element(&mut view, vec2f(600.0, 800.0), &app);
    // Remote chat removed the footer's still-running cue; the view must not
    // draw it any more.
    assert!(
        !commands.iter().any(|c| match c {
            crate::render::RenderCommand::DrawText { text, .. } => text.contains("still running"),
            _ => false,
        }),
        "the removed still-running cue is not drawn"
    );

    // An idle footer is not added to the column at all, so an idle view
    // draws no footer.
    let mut idle: Box<dyn Element> = ChatView::new().finish();
    let idle_commands = render_element(&mut idle, vec2f(600.0, 800.0), &app);
    assert!(
        !idle_commands.iter().any(|c| matches!(
            c,
            crate::render::RenderCommand::DrawText { text, .. } if text.contains("still running")
        )),
        "an idle view draws no footer"
    );
}

/// A read-only transcript drops the composer and takes Escape as its way
/// back; without the hook Escape stays unconsumed.
#[test]
fn a_composerless_view_shows_no_input_line_and_hands_escape_to_its_handler() {
    use crate::event::{DispatchedEvent, ModifiersState};
    use crate::test_util::render_element;

    let app = AppContext::default();
    let messages = vec![ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text("child says hello")],
    )];
    let escape = |view: &mut Box<dyn Element>| {
        view.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "Escape".to_string(),
                modifiers: ModifiersState::none(),
            },
            &mut crate::elements::EventContext::default(),
            &app,
        )
    };

    let fired = Rc::new(RefCell::new(0));
    let fired_clone = fired.clone();
    let mut view: Box<dyn Element> = ChatView::new()
        .with_messages(messages.clone())
        .without_composer()
        .with_on_escape(move || *fired_clone.borrow_mut() += 1)
        .finish();
    let commands = render_chat_with_layer(&mut view, vec2f(600.0, 800.0), &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|c| match c {
            crate::render::RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        texts.iter().any(|t| t.contains("child says hello")),
        "the transcript still renders: {texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t.contains("Ask anything")),
        "a read-only transcript draws no composer: {texts:?}"
    );
    assert!(escape(&mut view), "the hook consumes Escape");
    assert_eq!(*fired.borrow(), 1, "the hook fires once per press");
    assert!(escape(&mut view), "and again on the next trip");
    assert_eq!(*fired.borrow(), 2, "the round trip can be made twice");

    // The default view keeps its composer and its old Escape behaviour.
    let mut with_composer: Box<dyn Element> = ChatView::new().with_messages(messages).finish();
    let commands = render_element(&mut with_composer, vec2f(600.0, 800.0), &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|c| match c {
            crate::render::RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        texts.iter().any(|t| t.contains("Ask anything")),
        "the chat pane keeps its input line: {texts:?}"
    );
    assert!(
        !escape(&mut with_composer),
        "without a hook Escape is left for someone else"
    );
}

/// The transcript's closing footer: the branch row (branch glyph + branch name,
/// no `Fork`/`Branch` word) and the usage row (usage glyph + `490 tok`, no
/// `Usage` word), both 28 px rows that rest without a band and band under the
/// pointer, with the muted finish time trailing the same baseline. A press opens
/// the standard details popover above the pill; the panel carries only the
/// fields the provider reported and lists the Goble additions (Consumed = spend,
/// Total = call size) rather than inventing DSH's routes, cache write or
/// reasoning buckets.
#[test]
fn the_transcript_footer_shows_fork_and_the_reported_token_usage() {
    use crate::elements::interactive::contains;
    use crate::elements::{HoverChipLayer, LayoutContext, PaintContext, SizeConstraint};
    use crate::geometry::RectF;
    use crate::render::{RenderCommand, Renderer};
    use goble_core::llm::TokenUsage;

    /// Lay the view out and paint it, optionally with the pointer at `cursor`,
    /// returning the frame's commands.
    fn paint_with(
        view: &mut Box<dyn crate::elements::Element>,
        cursor: Option<Vector2F>,
        app: &AppContext,
    ) -> Vec<RenderCommand> {
        let size = vec2f(600.0, 800.0);
        let _ = view.layout(SizeConstraint::loose(size), &mut LayoutContext, app);
        let mut ctx = PaintContext::new(Renderer::new());
        if let Some(position) = cursor {
            ctx.cursor_inside = true;
            ctx.cursor_position = position;
        }
        view.paint(vec2f(0.0, 0.0), &mut ctx, app);
        ctx.renderer
            .take()
            .map(|r| r.commands().to_vec())
            .unwrap_or_default()
    }

    /// The frame's last layer: the floating boxes queued during paint (the
    /// usage panel rides this, above the transcript's clip).
    fn paint_layer(app: &AppContext) -> Vec<RenderCommand> {
        let mut ctx = PaintContext::new(Renderer::new());
        HoverChipLayer::new().paint(vec2f(0.0, 0.0), &mut ctx, app);
        ctx.renderer
            .take()
            .map(|r| r.commands().to_vec())
            .unwrap_or_default()
    }

    fn fills(commands: &[RenderCommand]) -> Vec<RectF> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect { rect, .. } => Some(*rect),
                _ => None,
            })
            .collect()
    }

    fn texts(commands: &[RenderCommand]) -> Vec<String> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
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

    fn text_origin(commands: &[RenderCommand], needle: &str) -> Vector2F {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == needle => Some(*origin),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{needle:?} is drawn: {:?}", texts(commands)))
    }

    fn icon_origin(commands: &[RenderCommand], name: &str) -> Vector2F {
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
            .unwrap_or_else(|| panic!("the {name:?} icon is drawn: {:?}", icons(commands)))
    }

    /// The fills that could be a row's band: the frame's own background and the
    /// 1px rules are not candidates for a control's hover band.
    fn bands(commands: &[RenderCommand]) -> Vec<RectF> {
        fills(commands)
            .into_iter()
            .filter(|rect| rect.height() <= 40.0)
            .collect()
    }

    /// The band the pointer at `point` sits in: the frame draws a row-height
    /// fill under it that the rest frame did not, and no band at all when the
    /// pointer is over a control with no resting chrome.
    fn band_at(rest: &[RenderCommand], hovered: &[RenderCommand], point: Vector2F) -> RectF {
        let rest = bands(rest);
        let band = bands(hovered)
            .into_iter()
            .find(|candidate| contains(*candidate, point) && !rest.contains(candidate));
        band.unwrap_or_else(|| panic!("the pointer at {point:?} is inside a hovered band"))
    }

    let app = AppContext::default();
    let finished_at = "2026-01-01T14:32:00Z";
    let messages = vec![
        ChatMessage::new(ChatRole::Assistant, vec![ChatFragment::text("Hi")])
            .with_timestamp(finished_at),
    ];
    let forked = std::rc::Rc::new(std::cell::RefCell::new(0usize));
    let forked_clone = forked.clone();
    let open = std::rc::Rc::new(std::cell::RefCell::new(false));
    let mut view = ChatView::new()
        .with_messages(messages.clone())
        .with_composer_branch_label("feat/desktop-redesign")
        .with_usage(TokenUsage {
            input: 1_234,
            cached: Some(800),
            output: 56,
        })
        .with_usage_open(open.clone())
        .with_on_fork(move || *forked_clone.borrow_mut() += 1)
        .finish();

    // 1408: at rest the branch row is its glyph only and the usage pill is its
    // value only, with the finish time trailing the same row. Neither the git
    // branch name nor the old Fork label reaches the chrome.
    let rest = paint_with(&mut view, None, &app);
    let drawn = texts(&rest);
    let drawn_icons = icons(&rest);
    assert!(
        !drawn.iter().any(|t| t == "feat/desktop-redesign"),
        "the branch row draws no GitHub branch name: {drawn:?}"
    );
    assert!(
        !drawn.iter().any(|t| t == "Fork" || t == "Branch"),
        "the branch row carries no Fork/Branch word: {drawn:?}"
    );
    assert!(
        drawn.iter().any(|t| t == "490 tok"),
        "the usage pill is the value only: {drawn:?}"
    );
    assert!(
        !drawn.iter().any(|t| t.starts_with("Usage ")),
        "the usage row carries no Usage word: {drawn:?}"
    );
    let clock = super::transcript::local_clock(finished_at).expect("the finish time parses");
    assert!(
        drawn.iter().any(|t| *t == clock),
        "the footer shows the turn's local finish time {clock:?}: {drawn:?}"
    );
    assert!(
        !drawn.iter().any(|t| t == "490 tokens"),
        "the old accent readout is gone: {drawn:?}"
    );
    assert!(
        !drawn
            .iter()
            .any(|t| t.contains("cached") || t.contains("Input")),
        "the details panel stays closed until asked for: {drawn:?}"
    );
    assert!(
        drawn_icons.iter().any(|name| name == "branch"),
        "the Fork row carries the DSH branch glyph: {drawn_icons:?}"
    );
    assert!(
        drawn_icons.iter().any(|name| name == "database"),
        "the pill carries the usage glyph: {drawn_icons:?}"
    );
    assert!(
        !drawn_icons.iter().any(|name| name == "activity"),
        "the old activity glyph is gone from the footer: {drawn_icons:?}"
    );
    assert!(
        !drawn_icons.iter().any(|name| name == "git-branch"),
        "the git-graph glyph is not the fork mark: {drawn_icons:?}"
    );

    let fork_origin = icon_origin(&rest, "branch");
    let usage_origin = text_origin(&rest, "490 tok");
    let clock_origin = text_origin(&rest, &clock);
    assert_eq!(
        clock_origin.y, usage_origin.y,
        "the finish time shares the usage baseline"
    );
    assert!(
        clock_origin.x > usage_origin.x,
        "the finish time trails the row: {clock_origin:?} against {usage_origin:?}"
    );
    let probe = |origin: Vector2F| origin + vec2f(1.0, 1.0);
    let resting = bands(&rest);
    assert!(
        !resting
            .iter()
            .any(|band| contains(*band, probe(fork_origin))),
        "a resting fork draws no band: {resting:?}"
    );
    assert!(
        !resting
            .iter()
            .any(|band| contains(*band, probe(usage_origin))),
        "a resting usage pill draws no band: {resting:?}"
    );

    // The pointer over one draws that one's 28 px band, and the other keeps none.
    let _ = paint_layer(&app);
    let over_fork = paint_with(&mut view, Some(probe(fork_origin)), &app);
    let fork_band = band_at(&rest, &over_fork, probe(fork_origin));
    assert!(
        (fork_band.height() - 28.0).abs() < 0.05,
        "the band is DSH's 28 px pill, got {}",
        fork_band.height()
    );
    assert!(
        !contains(fork_band, probe(usage_origin)),
        "the band belongs to the fork row: {fork_band:?}"
    );
    assert_eq!(
        bands(&over_fork)
            .into_iter()
            .find(|band| contains(*band, probe(usage_origin))),
        None,
        "the fork's band does not reach the usage pill"
    );

    let _ = paint_layer(&app);
    let over_usage = paint_with(&mut view, Some(probe(usage_origin)), &app);
    let usage_band = band_at(&rest, &over_usage, probe(usage_origin));
    assert_eq!(usage_band.height(), 28.0);
    assert!(
        !contains(usage_band, probe(fork_origin)),
        "the band belongs to the usage row: {usage_band:?}"
    );

    // Expanding the disclosure reveals DSH's accounting panel above the pill.
    *open.borrow_mut() = true;
    let _expanded = paint_with(&mut view, None, &app);
    assert!(
        app.hover_chips.borrow().len() == 1,
        "the open panel queued itself for the frame's last layer"
    );
    let layer = paint_layer(&app);
    assert!(
        app.hover_chips.borrow().is_empty(),
        "the last layer drains the queue every frame"
    );
    let drawn = texts(&layer);
    for needle in [
        "Session usage",
        "Cache hit",
        "64.8%",
        "Input (uncached)",
        "434",
        "Cache read",
        "800",
        "Output",
        "56",
        "Session total",
        "1,290",
    ] {
        assert!(
            drawn.iter().any(|text| text == needle),
            "the panel shows {needle:?}: {drawn:?}"
        );
    }
    // The panel hangs above the pill on the shared 6 px popover gap. The
    // shadow layers are wider than the casing, so select the casing's own
    // width rather than the outermost shadow.
    let panel = fills(&layer)
        .into_iter()
        .find(|rect| {
            (rect.width() - super::usage_popover::PANEL_WIDTH).abs() < 0.05 && rect.height() > 100.0
        })
        .expect("the panel's raised surface is drawn");
    assert!(
        panel.max_y() <= usage_origin.y - 6.0,
        "the panel opens above the pill on the shared 6 px gap: {panel:?} against {usage_origin:?}"
    );
    assert!(
        panel.min_y() >= 0.0,
        "and inside the pane's top edge: {panel:?}"
    );
    // A conversation whose provider has reported nothing keeps the slot and
    // says so, with no number invented to fill it, and no disclosure to open.
    let mut bare = ChatView::new()
        .with_messages(messages)
        .with_composer_branch_label("main")
        .with_usage_open(std::rc::Rc::new(std::cell::RefCell::new(false)))
        .with_on_fork(|| {})
        .finish();
    let rest = paint_with(&mut bare, None, &app);
    let drawn = texts(&rest);
    assert!(
        !drawn.iter().any(|t| t == "main"),
        "the branch row draws no branch name: {drawn:?}"
    );
    assert!(
        drawn.iter().any(|t| t == "no usage yet"),
        "the usage slot states that nothing was reported: {drawn:?}"
    );
    assert!(
        !drawn.iter().any(|t| t.contains("tok")),
        "no fabricated zero: {drawn:?}"
    );
    let usage_origin = text_origin(&rest, "no usage yet");
    let over_usage = paint_with(&mut bare, Some(probe(usage_origin)), &app);
    assert_eq!(
        bands(&over_usage)
            .into_iter()
            .find(|band| contains(*band, probe(usage_origin))),
        None,
        "the empty slot is a reading, not a control: no hover band"
    );
}

/// 1402/1404: the closing row is icon + value/name only, all on one baseline,
/// with the finish time muted at the trailing end. The exact "35.4K tok" form
/// is the one the owner asked to see.
#[test]
fn the_footer_is_icon_only_with_a_35_4k_usage_and_a_finish_time() {
    use crate::render::RenderCommand;
    use crate::test_util::render_element;
    use goble_core::llm::TokenUsage;

    let app = AppContext::default();
    let finished_at = "2026-01-01T14:32:00Z";
    let mut view: Box<dyn Element> = ChatView::new()
        .with_messages(vec![ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text("Done.")],
        )
        .with_timestamp(finished_at)])
        .with_composer_branch_label("feat/desktop-redesign")
        .with_usage(TokenUsage {
            input: 30_000,
            cached: Some(5_000),
            output: 10_400,
        })
        .with_on_fork(|| {})
        .finish();
    let commands = render_element(&mut view, vec2f(640.0, 520.0), &app);
    let texts: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    let origin = |needle: &str| -> Vector2F {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == needle => Some(*origin),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{needle:?} is drawn: {texts:?}"))
    };

    assert!(
        !texts.iter().any(|text| text == "feat/desktop-redesign"),
        "the branch row draws no branch name: {texts:?}"
    );
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if name == "branch"
        )),
        "the branch row is its glyph: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == "35.4K tok"),
        "the usage row is the compact value only: {texts:?}"
    );
    assert!(
        !texts
            .iter()
            .any(|text| text == "Fork" || text == "Branch" || text.starts_with("Usage ")),
        "no Fork/Branch/Usage words on the row: {texts:?}"
    );
    let clock = super::transcript::local_clock(finished_at).expect("the finish time parses");
    assert!(
        texts.iter().any(|text| *text == clock),
        "the footer shows the finish time {clock:?}: {texts:?}"
    );

    let usage = origin("35.4K tok");
    let finish = origin(&clock);
    assert_eq!(finish.y, usage.y, "the finish time shares the baseline");
    assert!(
        finish.x > usage.x,
        "the finish time trails the row: {finish:?} against {usage:?}"
    );
    // The finish time is the muted ink, not the main text tier.
    let finish_color = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, color, .. } if text == &clock => Some(*color),
            _ => None,
        })
        .expect("the finish time is drawn");
    assert_eq!(
        finish_color,
        app.theme.color(ColorToken::Muted),
        "the finish time is muted"
    );
}

/// 1403: a press on the usage value really opens the standard popover above
/// the footer, with the shared casing/shadow and the aligned rows. A second
/// press closes it again.
#[test]
fn a_press_on_the_usage_value_opens_the_standard_popover() {
    use crate::elements::{HoverChipLayer, LayoutContext, PaintContext, SizeConstraint};
    use crate::event::DispatchedEvent;
    use crate::render::{RenderCommand, Renderer};
    use goble_core::llm::TokenUsage;

    fn frame(
        view: &mut Box<dyn Element>,
        app: &AppContext,
        cursor: Option<Vector2F>,
    ) -> (Vec<RenderCommand>, Vec<RenderCommand>, Option<RectF>) {
        let size = vec2f(640.0, 620.0);
        let _ = view.layout(
            SizeConstraint::loose(size),
            &mut LayoutContext::default(),
            app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        view.paint(vec2f(0.0, 0.0), &mut ctx, app);
        let main = ctx
            .renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default();
        let mut layer_ctx = PaintContext::new(Renderer::new());
        if let Some(position) = cursor {
            layer_ctx.cursor_inside = true;
            layer_ctx.cursor_position = position;
        }
        HoverChipLayer::new().paint(vec2f(0.0, 0.0), &mut layer_ctx, app);
        let layer = layer_ctx
            .renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default();
        let panel = layer
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. }
                    if *color == app.theme.color(ColorToken::Surface)
                        && rect.width() > 300.0
                        && rect.height() > 100.0 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .max_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())));
        (main, layer, panel)
    }

    let app = AppContext::default();
    app.set_window_size(vec2f(640.0, 620.0));
    let open = Rc::new(RefCell::new(false));
    let mut view: Box<dyn Element> = ChatView::new()
        .with_messages(vec![ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text("Done.")],
        )
        .with_timestamp("2026-01-01T14:32:00Z")])
        .with_composer_branch_label("feat/desktop-redesign")
        .with_usage(TokenUsage {
            input: 30_000,
            cached: Some(5_000),
            output: 10_400,
        })
        .with_usage_open(open.clone())
        .with_on_fork(|| {})
        .finish();

    let (main, layer, panel) = frame(&mut view, &app, None);
    assert!(panel.is_none(), "a closed pill queues no panel");
    assert!(
        !layer
            .iter()
            .any(|command| matches!(command, RenderCommand::DrawText { text, .. } if text == "Session usage")),
        "no details before the press"
    );
    let usage = main
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "35.4K tok" => Some(*origin),
            _ => None,
        })
        .expect("the usage value is drawn");
    let press = usage + vec2f(2.0, 2.0);
    let mut ctx = crate::elements::EventContext;
    for event in [
        DispatchedEvent::MouseDown {
            position: press,
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: press,
            button: 0,
        },
    ] {
        let _ = view.dispatch_event(&event, &mut ctx, &app);
    }
    assert!(*open.borrow(), "the press on the value opens the popover");

    let (main, layer, panel) = frame(&mut view, &app, None);
    let panel = panel.expect("the open popover paints its casing");
    assert!(
        panel.max_y() <= usage.y - 6.0,
        "the popover opens above the footer: {panel:?} against {usage:?}"
    );
    assert!(
        panel.min_x() >= 0.0 && panel.max_x() <= 640.0,
        "the popover stays inside the window: {panel:?}"
    );
    let panel_texts: Vec<&str> = layer
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    for needle in [
        "Session usage",
        "40,400",
        "Model",
        "Input (uncached)",
        "Output",
    ] {
        assert!(
            panel_texts.iter().any(|text| *text == needle),
            "the popover shows {needle:?}: {panel_texts:?}"
        );
    }
    assert!(
        layer.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { color, .. }
                if color.a == 24
        )),
        "the standard soft shadow is painted under the casing"
    );
    assert!(
        layer.iter().any(|command| matches!(
            command,
            RenderCommand::StrokeRect { rect, .. } if rect.width() > 300.0
        )),
        "the casing carries its 1 px border"
    );

    // The popover rows hover like every standard popover row: the pointer over
    // the Model row paints the shared hover band.
    let model = layer
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "Model" => Some(*origin),
            _ => None,
        })
        .expect("the Model row is drawn");
    let (_, hovered_layer, _) = frame(&mut view, &app, Some(model + vec2f(2.0, 2.0)));
    assert!(
        hovered_layer.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { color, .. }
                if *color == app.theme.color(ColorToken::SurfaceRaised)
        )),
        "a hovered popover row bands with the standard raised hover fill"
    );

    // A second press on the value closes it.
    let _ = view.dispatch_event(
        &DispatchedEvent::MouseDown {
            position: press,
            button: 0,
        },
        &mut ctx,
        &app,
    );
    let _ = view.dispatch_event(
        &DispatchedEvent::MouseUp {
            position: press,
            button: 0,
        },
        &mut ctx,
        &app,
    );
    assert!(!*open.borrow(), "the second press closes the popover");
}

/// 1404/1405: in a narrow window the footer keeps its items on one baseline and
/// the open popover stays inside the window instead of spilling past an edge.
#[test]
fn the_footer_and_open_popover_fit_a_narrow_window() {
    use crate::elements::{HoverChipLayer, LayoutContext, PaintContext, SizeConstraint};
    use crate::render::{RenderCommand, Renderer};
    use goble_core::llm::TokenUsage;

    let app = AppContext::default();
    let window = vec2f(360.0, 620.0);
    app.set_window_size(window);
    let open = Rc::new(RefCell::new(true));
    let mut view: Box<dyn Element> = ChatView::new()
        .with_messages(vec![ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text("Done.")],
        )
        .with_timestamp("2026-01-01T14:32:00Z")])
        .with_composer_branch_label("feat/desktop-redesign")
        .with_usage(TokenUsage {
            input: 30_000,
            cached: Some(5_000),
            output: 10_400,
        })
        .with_usage_open(open)
        .with_on_fork(|| {})
        .finish();
    let _ = view.layout(
        SizeConstraint::loose(window),
        &mut LayoutContext::default(),
        &app,
    );
    let mut ctx = PaintContext::new(Renderer::new());
    view.paint(vec2f(0.0, 0.0), &mut ctx, &app);
    let main = ctx
        .renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default();
    let mut layer_ctx = PaintContext::new(Renderer::new());
    HoverChipLayer::new().paint(vec2f(0.0, 0.0), &mut layer_ctx, &app);
    let layer = layer_ctx
        .renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default();

    let text_origin = |commands: &[RenderCommand], needle: &str| -> Vector2F {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == needle => Some(*origin),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{needle:?} is drawn"))
    };
    let icon_origin = |commands: &[RenderCommand], name: &str| -> Vector2F {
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
            .unwrap_or_else(|| panic!("the {name:?} icon is drawn"))
    };
    let clock = super::transcript::local_clock("2026-01-01T14:32:00Z").expect("the clock parses");
    let branch = icon_origin(&main, "branch");
    let usage = text_origin(&main, "35.4K tok");
    let finish = text_origin(&main, &clock);
    assert!(
        branch.x >= 0.0 && branch.x + 14.0 <= window.x,
        "the icon-only branch row stays inside the narrow window: {branch:?}"
    );
    assert_eq!(finish.y, usage.y, "the finish time stays on the baseline");
    assert!(finish.x > usage.x, "the finish time still trails the row");
    assert!(
        finish.x + 40.0 <= window.x,
        "the finish time stays inside the narrow window: {finish:?}"
    );

    let panel = layer
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == app.theme.color(ColorToken::Surface)
                    && rect.width() > 250.0
                    && rect.height() > 100.0 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .max_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())))
        .expect("the open popover paints its casing");
    assert!(
        panel.min_x() >= 0.0 && panel.max_x() <= window.x,
        "the popover is clamped inside the narrow window: {panel:?}"
    );
    assert!(
        panel.min_y() >= 0.0 && panel.max_y() <= window.y,
        "the popover is inside the window vertically: {panel:?}"
    );
    assert!(
        panel.max_y() <= usage.y - 6.0,
        "and above the footer: {panel:?} against {usage:?}"
    );
}

/// The details panel names only the fields the provider actually reported: a
/// provider with no cache accounting gets the plain `Input` label and no cache
/// rows (unknown is not a miss), while a reported miss is drawn as `0%` / `0`.
#[test]
fn the_details_panel_names_only_the_fields_the_provider_reported() {
    use crate::elements::{HoverChipLayer, LayoutContext, PaintContext, SizeConstraint};
    use crate::render::{RenderCommand, Renderer};
    use goble_core::llm::TokenUsage;

    fn paint_panel(usage: TokenUsage) -> Vec<String> {
        let app = AppContext::default();
        let open = std::rc::Rc::new(std::cell::RefCell::new(true));
        let mut view = ChatView::new()
            .with_messages(vec![ChatMessage::new(
                ChatRole::Assistant,
                vec![ChatFragment::text("Hi")],
            )])
            .with_usage(usage)
            .with_usage_open(open)
            .with_on_fork(|| {})
            .finish();
        let size = vec2f(600.0, 800.0);
        let _ = view.layout(SizeConstraint::loose(size), &mut LayoutContext, &app);
        let mut ctx = PaintContext::new(Renderer::new());
        view.paint(vec2f(0.0, 0.0), &mut ctx, &app);
        let mut layer_ctx = PaintContext::new(Renderer::new());
        HoverChipLayer::new().paint(vec2f(0.0, 0.0), &mut layer_ctx, &app);
        layer_ctx
            .renderer
            .take()
            .map(|renderer| {
                renderer
                    .commands()
                    .iter()
                    .filter_map(|command| match command {
                        RenderCommand::DrawText { text, .. } => Some(text.clone()),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    let unknown = paint_panel(TokenUsage {
        input: 1_234,
        cached: None,
        output: 56,
    });
    for needle in [
        "Session usage",
        "Input",
        "1,234",
        "Output",
        "56",
        "Session total",
        "1,290",
    ] {
        assert!(
            unknown.iter().any(|text| text == needle),
            "the uncached panel shows {needle:?}: {unknown:?}"
        );
    }
    for gone in [
        "Cache hit",
        "Cached input",
        "Cache read",
        "Uncached input",
        "Cache write",
        "Provider / model",
    ] {
        assert!(
            !unknown.iter().any(|text| text == gone),
            "the panel does not invent {gone:?}: {unknown:?}"
        );
    }

    // A reported miss is a figure, not an omission.
    let reported = paint_panel(TokenUsage {
        input: 1_000,
        cached: Some(0),
        output: 10,
    });
    for needle in ["Cache hit", "0%", "Cache read"] {
        assert!(
            reported.iter().any(|text| text == needle),
            "a reported cache miss shows {needle:?}: {reported:?}"
        );
    }
}

/// The pill and its panel are drawn from theme tokens, so the same anatomy
/// reads on the light palette as on the default dark one.
#[test]
fn the_usage_dialog_shows_per_call_and_session_numbers() {
    use crate::elements::{HoverChipLayer, LayoutContext, PaintContext, SizeConstraint};
    use crate::render::{RenderCommand, Renderer};
    use goble_core::llm::TokenUsage;

    let app = AppContext::default();
    let open = Rc::new(RefCell::new(false));
    let mut view = ChatView::new()
        .with_messages(vec![ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text("hello")],
        )])
        .with_usage(TokenUsage {
            input: 900,
            cached: Some(600),
            output: 100,
        })
        .with_usage_detail(
            Some(TokenUsage {
                input: 500,
                cached: Some(400),
                output: 20,
            }),
            3,
            Some(8_000),
        )
        .with_usage_open(open.clone())
        .finish();
    let _ = view.layout(
        SizeConstraint::loose(vec2f(700.0, 800.0)),
        &mut LayoutContext::default(),
        &app,
    );
    *open.borrow_mut() = true;
    let _ = view.layout(
        SizeConstraint::loose(vec2f(700.0, 800.0)),
        &mut LayoutContext::default(),
        &app,
    );
    let mut ctx = PaintContext::new(Renderer::new());
    view.paint(vec2f(0.0, 0.0), &mut ctx, &app);
    let _ = ctx.renderer.take();
    let mut layer_ctx = PaintContext::new(Renderer::new());
    HoverChipLayer::new().paint(vec2f(0.0, 0.0), &mut layer_ctx, &app);
    let layer = layer_ctx
        .renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default();
    let drawn: Vec<String> = layer
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    for needle in [
        "Session usage",
        "Calls",
        "3",
        "Context",
        "500 / 8K · 6.2%",
        "Last call",
        "Session total",
        "1,000",
    ] {
        assert!(
            drawn.iter().any(|text| text == needle),
            "the dialog shows {needle:?}: {drawn:?}"
        );
    }
    assert!(
        drawn.iter().any(|text| text.contains("per model call")),
        "the per-call attribution is stated: {drawn:?}"
    );
}

#[test]
fn the_usage_dialog_says_when_numbers_are_unknown() {
    use crate::elements::{HoverChipLayer, LayoutContext, PaintContext, SizeConstraint};
    use crate::render::{RenderCommand, Renderer};
    use goble_core::llm::TokenUsage;

    let app = AppContext::default();
    let open = Rc::new(RefCell::new(false));
    let mut view = ChatView::new()
        .with_messages(vec![ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text("hello")],
        )])
        .with_usage(TokenUsage {
            input: 10,
            cached: None,
            output: 2,
        })
        .with_usage_open(open.clone())
        .finish();
    let _ = view.layout(
        SizeConstraint::loose(vec2f(700.0, 800.0)),
        &mut LayoutContext::default(),
        &app,
    );
    *open.borrow_mut() = true;
    let _ = view.layout(
        SizeConstraint::loose(vec2f(700.0, 800.0)),
        &mut LayoutContext::default(),
        &app,
    );
    let mut ctx = PaintContext::new(Renderer::new());
    view.paint(vec2f(0.0, 0.0), &mut ctx, &app);
    let _ = ctx.renderer.take();
    let mut layer_ctx = PaintContext::new(Renderer::new());
    HoverChipLayer::new().paint(vec2f(0.0, 0.0), &mut layer_ctx, &app);
    let layer = layer_ctx
        .renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default();
    let drawn: Vec<String> = layer
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        drawn.iter().filter(|text| *text == "—").count() >= 2,
        "unknown model/context/calls read as an honest dash: {drawn:?}"
    );
    assert!(
        drawn
            .iter()
            .any(|text| text.contains("not reported") || text.contains("No model call")),
        "the dialog names what the host does not report: {drawn:?}"
    );
}

#[test]
fn the_usage_area_follows_the_light_theme_too() {
    use crate::elements::{HoverChipLayer, LayoutContext, PaintContext, SizeConstraint};
    use crate::render::{RenderCommand, Renderer};
    use goble_core::llm::TokenUsage;

    let app = AppContext {
        theme: crate::theme::Theme::light(),
        ..AppContext::default()
    };
    let open = std::rc::Rc::new(std::cell::RefCell::new(true));
    let mut view: Box<dyn Element> = ChatView::new()
        .with_messages(vec![ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text("Hi")],
        )])
        .with_usage(TokenUsage {
            input: 1_234,
            cached: Some(800),
            output: 56,
        })
        .with_usage_open(open)
        .with_on_fork(|| {})
        .finish();
    let _ = view.layout(
        SizeConstraint::loose(vec2f(600.0, 800.0)),
        &mut LayoutContext::default(),
        &app,
    );
    let mut ctx = PaintContext::new(Renderer::new());
    view.paint(vec2f(0.0, 0.0), &mut ctx, &app);
    let _ = ctx
        .renderer
        .take()
        .map(|renderer| renderer.commands().to_vec());

    let mut layer_ctx = PaintContext::new(Renderer::new());
    HoverChipLayer::new().paint(vec2f(0.0, 0.0), &mut layer_ctx, &app);
    let layer = layer_ctx
        .renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default();
    let drawn: Vec<String> = layer
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        drawn.iter().any(|text| text == "Session usage"),
        "{drawn:?}"
    );
    assert!(drawn.iter().any(|text| text == "64.8%"), "{drawn:?}");
    assert!(
        layer.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { color, .. }
                if *color == app.theme.color(ColorToken::Surface)
        )),
        "the light theme's standard popover surface is the panel fill"
    );
    assert!(
        layer.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { color, .. } if *color == app.theme.color(ColorToken::Text)
        )),
        "the panel's values use the light theme's text colour"
    );
}

/// The usage disclosure closes without a second press on the pill: an outside
/// pointer press, Escape (consumed only while open) and a scroll of its anchor
/// each put it away.
#[test]
fn the_usage_popover_closes_without_a_second_click() {
    use crate::elements::{Element, EventContext, LayoutContext, PaintContext, SizeConstraint};
    use crate::event::{DispatchedEvent, ModifiersState};
    use crate::render::Renderer;
    use goble_core::llm::TokenUsage;

    let app = AppContext::default();
    let open = std::rc::Rc::new(std::cell::RefCell::new(true));
    let mut view: Box<dyn Element> = ChatView::new()
        .with_messages(vec![ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text("Hi")],
        )])
        .with_usage(TokenUsage {
            input: 1_234,
            cached: Some(800),
            output: 56,
        })
        .with_usage_open(open.clone())
        .with_on_fork(|| {})
        .finish();
    let size = vec2f(600.0, 800.0);
    let _ = view.layout(
        SizeConstraint::loose(size),
        &mut LayoutContext::default(),
        &app,
    );
    let mut paint_ctx = PaintContext::new(Renderer::new());
    view.paint(vec2f(0.0, 0.0), &mut paint_ctx, &app);
    let mut ctx = EventContext;

    // A press anywhere outside the panel and the pill closes it, and keeps its
    // own meaning.
    assert!(!view.dispatch_event(
        &DispatchedEvent::MouseDown {
            position: vec2f(10.0, 40.0),
            button: 0,
        },
        &mut ctx,
        &app,
    ));
    assert!(!*open.borrow(), "an outside press closes the panel");

    *open.borrow_mut() = true;
    let _ = view.layout(
        SizeConstraint::loose(size),
        &mut LayoutContext::default(),
        &app,
    );
    let mut paint_ctx = PaintContext::new(Renderer::new());
    view.paint(vec2f(0.0, 0.0), &mut paint_ctx, &app);
    let handled = view.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: "Escape".to_string(),
            modifiers: ModifiersState::default(),
        },
        &mut ctx,
        &app,
    );
    assert!(handled, "the open panel consumes Escape");
    assert!(!*open.borrow(), "and closes itself");

    *open.borrow_mut() = true;
    let _ = view.layout(
        SizeConstraint::loose(size),
        &mut LayoutContext::default(),
        &app,
    );
    let mut paint_ctx = PaintContext::new(Renderer::new());
    view.paint(vec2f(0.0, 0.0), &mut paint_ctx, &app);
    let handled = view.dispatch_event(
        &DispatchedEvent::Scroll {
            delta: vec2f(0.0, -10.0),
            precise: false,
            position: None,
        },
        &mut ctx,
        &app,
    );
    assert!(!handled, "the wheel keeps its own meaning");
    assert!(!*open.borrow(), "the panel closes when its anchor scrolls");
}

/// The pure formatting helpers: DSH's compact counts and its cache-hit share,
/// which never rounds a partial hit to 100%.
#[test]
fn usage_formatting_helpers_match_the_reference() {
    use super::transcript::{cache_hit_percent, compact_tokens};

    assert_eq!(compact_tokens(490), "490");
    assert_eq!(compact_tokens(12_345), "12.3K");
    assert_eq!(compact_tokens(517_000), "517K");
    assert_eq!(compact_tokens(1_234_567), "1.2M");

    assert_eq!(cache_hit_percent(0, 0), None, "no prompt input, no share");
    assert_eq!(cache_hit_percent(1_234, 1_234), Some("100".to_string()));
    assert_eq!(cache_hit_percent(0, 1_000), Some("0%".to_string()));
    assert_eq!(
        cache_hit_percent(999_999, 1_000_000),
        Some("99.9".to_string()),
        "a partial hit never rounds up to a full one"
    );
    assert_eq!(cache_hit_percent(800, 1_234), Some("64.8%".to_string()));
}

/// The closing row waits for the turn: while the agent is still working, or
/// suspended on a command decision, the conversation has no fork and no token
/// count to read yet.
#[test]
fn the_footer_waits_until_the_turn_finishes() {
    use crate::elements::{TurnActivity, TurnStatus};
    use crate::render::RenderCommand;
    use crate::test_util::render_element;
    use goble_core::llm::TokenUsage;

    let app = AppContext::default();
    let usage = TokenUsage {
        input: 1_234,
        cached: Some(800),
        output: 56,
    };
    let messages = vec![ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text("Working on it")],
    )];
    let drawn = |view: &mut Box<dyn Element>| -> Vec<String> {
        render_element(view, vec2f(600.0, 480.0), &app)
            .into_iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text),
                _ => None,
            })
            .collect()
    };

    let mut busy = ChatView::new()
        .with_messages(messages.clone())
        .with_composer_branch_label("main")
        .with_usage(usage)
        .with_on_fork(|| {})
        .with_turn_status(TurnStatus::busy(TurnActivity::Thinking, None, 0))
        .finish();
    let labels = drawn(&mut busy);
    assert!(
        !labels
            .iter()
            .any(|text| text == "main" || text.contains("tok")),
        "a running turn draws no closing row: {labels:?}"
    );

    let mut waiting = ChatView::new()
        .with_messages(messages.clone())
        .with_composer_branch_label("main")
        .with_usage(usage)
        .with_on_fork(|| {})
        .with_command_proposal(Some(CommandProposalUi::new(
            "call-1",
            vec!["git status".to_string()],
            "~/Projects/goble",
        )))
        .finish();
    let labels = drawn(&mut waiting);
    assert!(
        !labels
            .iter()
            .any(|text| text == "main" || text.contains("tok")),
        "a pending decision draws no closing row: {labels:?}"
    );

    // A stale disclosure flag is put away while the footer is not drawn, so a
    // turn that ends later does not open a panel nobody asked for.
    let open = std::rc::Rc::new(std::cell::RefCell::new(true));
    let mut busy = ChatView::new()
        .with_messages(messages.clone())
        .with_composer_branch_label("main")
        .with_usage(usage)
        .with_usage_open(open.clone())
        .with_on_fork(|| {})
        .with_turn_status(TurnStatus::busy(TurnActivity::Thinking, None, 0))
        .finish();
    let _ = drawn(&mut busy);
    assert!(
        !*open.borrow(),
        "a footer-less frame resets the disclosure flag"
    );

    let mut done = ChatView::new()
        .with_messages(messages)
        .with_composer_branch_label("main")
        .with_usage(usage)
        .with_on_fork(|| {})
        .finish();
    let labels = drawn(&mut done);
    assert!(
        labels.iter().any(|text| text == "490 tok"),
        "once the turn is over the usage row is back: {labels:?}"
    );
    assert!(
        !labels.iter().any(|text| text == "main"),
        "the branch row keeps its icon but no branch name: {labels:?}"
    );
    let branch_icon = render_element(&mut done, vec2f(600.0, 480.0), &app)
        .iter()
        .any(|command| {
            matches!(
                command,
                RenderCommand::DrawIcon { name, .. } if name == "branch"
            )
        });
    assert!(
        branch_icon,
        "once the turn is over the icon-only branch row is back"
    );
    assert!(
        !labels
            .iter()
            .any(|text| text == "Fork" || text.starts_with("Usage ")),
        "the row has no Fork/Usage words: {labels:?}"
    );
}

/// The instructions the caller hands the view are the composer's **fixed row
/// under the card**, aligned to the right (owner: Enter send, Cmd+Enter send to
/// cloud, tasks… belong below the card). A view handed none draws no strip and
/// no gap where one would have been, and no rule separates the content from the
/// card.
#[test]
fn the_composer_hints_sit_below_the_composer_and_only_when_given() {
    use crate::elements::ShortcutHint;
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let width = 600.0;
    let messages = vec![ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text("Hi")],
    )];
    let line_of = |commands: &[RenderCommand], needle: &str| -> Option<f32> {
        commands.iter().find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == needle => Some(origin.y),
            _ => None,
        })
    };
    // The composer is a floating, borderless card now, so its rounded
    // `Surface` fill is what locates the input block.
    let composer_card = |commands: &[RenderCommand]| -> crate::geometry::RectF {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    color,
                    corner_radius,
                } if *color == app.theme.color(ColorToken::Surface)
                    && (*corner_radius - crate::elements::COMPOSER_CARD_RADIUS).abs() < 0.01 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .expect("the composer draws its card")
    };
    let rules = |commands: &[RenderCommand]| -> Vec<f32> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect { rect, .. }
                    if rect.height() <= 2.0 && rect.width() >= width - 0.5 =>
                {
                    Some(rect.min_y())
                }
                _ => None,
            })
            .collect()
    };

    let mut plain = ChatView::new().with_messages(messages.clone()).finish();
    let plain_commands = render_element(&mut plain, vec2f(width, 520.0), &app);
    for text in ["commands", "tasks", "⌘"] {
        assert!(
            line_of(&plain_commands, text).is_none(),
            "a view with no hints draws no strip ({text:?})"
        );
    }
    assert!(
        rules(&plain_commands).is_empty(),
        "no separator divides the input from the content: {:?}",
        rules(&plain_commands)
    );
    let plain_card = composer_card(&plain_commands);

    let mut view = ChatView::new()
        .with_messages(messages)
        .with_composer_hints(vec![
            ShortcutHint::new(&["⌘", "K"], "commands"),
            ShortcutHint::new(&["⌘", "⇧", "W"], "tasks"),
        ])
        .finish();
    let commands = render_element(&mut view, vec2f(width, 520.0), &app);
    let strip = line_of(&commands, "commands").expect("the strip is drawn");
    let tasks = line_of(&commands, "tasks").expect("the whole strip is drawn");
    assert_eq!(strip, tasks, "the strip is one line");

    // The strip is **under** the card now, and over nothing but its own row.
    let card = composer_card(&commands);
    let editor = line_of(&commands, "Ask anything...").expect("the editor is drawn");
    assert!(
        strip > card.max_y(),
        "the strip is under the input card: strip {strip}, card bottom {}",
        card.max_y()
    );
    assert!(
        card.min_y() < editor && editor < card.max_y(),
        "the editor stays inside the card: card {card:?}, editor {editor}"
    );
    // Right-aligned: the first hint's label starts in the right half.
    let strip_x = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. } if text == "commands" => Some(origin.x),
            _ => None,
        })
        .expect("the strip is drawn");
    assert!(
        strip_x > width / 2.0,
        "the hint row is aligned right: {strip_x} of {width}"
    );
    assert!(
        rules(&commands).is_empty(),
        "no rule separates the strip from the composer: {:?}",
        rules(&commands)
    );
    // The hint row is outside the card: the card keeps exactly the height it
    // had in the view handed no hints.
    assert!(
        (card.height() - plain_card.height()).abs() < 0.5,
        "the hint row does not change the card's height: {} against {}",
        card.height(),
        plain_card.height()
    );
}

/// The fixed row is right-aligned and pinned under the card, not inside it:
/// the card's bottom edge is above the caps and the caps' trailing edge sits at
/// the card's trailing gutter, so no hint can grow the card.
#[test]
fn the_hint_row_sits_under_the_card_on_the_right() {
    use crate::elements::ShortcutHint;
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let width = 600.0;
    let messages = vec![ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text("Hi")],
    )];
    let build = |hints: Vec<ShortcutHint>| {
        ChatView::new()
            .with_messages(messages.clone())
            .with_composer_hints(hints)
            .finish()
    };
    let mut empty = build(Vec::new());
    let empty_commands = render_element(&mut empty, vec2f(width, 520.0), &app);
    let mut stated = build(vec![
        ShortcutHint::new(&["⌘", "K"], "commands"),
        ShortcutHint::new(&["⌘", "⇧", "W"], "tasks"),
    ]);
    let commands = render_element(&mut stated, vec2f(width, 520.0), &app);

    let card_of = |commands: &[RenderCommand]| -> crate::geometry::RectF {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    color,
                    corner_radius,
                } if *color == app.theme.color(ColorToken::Surface)
                    && (*corner_radius - crate::elements::COMPOSER_CARD_RADIUS).abs() < 0.01 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .expect("the composer draws its card")
    };
    let stated_card = card_of(&commands);
    let empty_card = card_of(&empty_commands);
    assert!(
        (stated_card.height() - empty_card.height()).abs() < 0.5,
        "the row is outside the card, so the card keeps its height: {} against {}",
        stated_card.height(),
        empty_card.height()
    );
    // 424: hints are plain icons/text, so their bounds come from the key
    // glyphs rather than a cap stroke.
    let caps: Vec<crate::geometry::RectF> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawIcon {
                origin, name, size, ..
            } if name.starts_with("key-") => {
                Some(crate::geometry::rectf(origin.x, origin.y, *size, *size))
            }
            _ => None,
        })
        .collect();
    assert!(
        !caps.is_empty(),
        "the strip draws its key glyphs: {commands:?}"
    );
    let caps_top = caps
        .iter()
        .map(|rect| rect.min_y())
        .fold(f32::INFINITY, f32::min);
    let caps_right = caps
        .iter()
        .map(|rect| rect.max_x())
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        caps_top > stated_card.max_y(),
        "the caps are under the card: caps {caps_top}, card bottom {}",
        stated_card.max_y()
    );
    assert!(
        caps_right > width - 80.0,
        "the caps sit in the row's trailing half: {caps_right} of {width}"
    );
}

/// The agent input keeps the chat view's tighter bottom gutter: the card's
/// lower edge sits 7 pt above the pane's bottom, five points lower than the
/// shared card's standard 12 pt gutter, while its lane and width are unchanged.
#[test]
fn the_chat_composer_sits_on_the_tight_bottom_gutter() {
    use crate::elements::chat_composer::AGENT_COMPOSER_BOTTOM_GUTTER;
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let width = 600.0;
    let height = 520.0;
    let mut view = ChatView::new().finish();
    let commands = render_element(&mut view, vec2f(width, height), &app);
    let card = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == app.theme.color(ColorToken::Surface)
                && (*corner_radius - crate::elements::COMPOSER_CARD_RADIUS).abs() < 0.01 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the composer draws its card");
    assert!(
        (card.max_y() - (height - AGENT_COMPOSER_BOTTOM_GUTTER)).abs() < 0.5,
        "the card's bottom edge is the tight gutter: card {:?} in a {height} tall view",
        card
    );
    assert!(
        (card.min_x() - crate::elements::COMPOSER_CARD_GUTTER).abs() < 0.5
            && (card.max_x() - (width - crate::elements::COMPOSER_CARD_GUTTER)).abs() < 0.5,
        "the card keeps the standard side gutters (the lane is untouched): {:?}",
        card
    );
}

/// The composer card is the pane's bottom block and no rule sits between it
/// and the content: the floating input is its own surface (the old separator
/// over the rich input is gone), and it pins to the pane's bottom edge.
#[test]
fn the_input_card_is_the_bottom_block_with_no_rule_over_it() {
    use crate::elements::ShortcutHint;
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let width = 600.0;
    let height = 520.0;
    let mut view = ChatView::new()
        .with_composer_path("~/Projects/goble")
        .with_composer_hints(vec![ShortcutHint::new(&["⌘", "↵"], "new conversation")])
        .finish();
    let commands = render_element(&mut view, vec2f(width, height), &app);

    let editor = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. } if text == "Ask anything..." => {
                Some(origin.y)
            }
            _ => None,
        })
        .expect("the rich input is drawn");
    // No horizontal rule anywhere over the input: the old separator between
    // the content and the rich input is gone.
    let rules: Vec<f32> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, .. }
                if rect.height() <= 2.0 && rect.width() >= width - 0.5 && rect.min_y() < editor =>
            {
                Some(rect.min_y())
            }
            _ => None,
        })
        .collect();
    assert!(
        rules.is_empty(),
        "no rule separates the input from the content: {rules:?}"
    );

    // The composer card's rounded top edge is the input's top edge, and the
    // card pins the pane's bottom.
    let composer_card = commands
        .iter()
        .find_map(|command| match command {
            // The card is a `Surface` fill at the card radius: the composer is
            // borderless now, so the outline that used to locate it is gone.
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == app.theme.color(ColorToken::Surface)
                && (*corner_radius - crate::elements::COMPOSER_CARD_RADIUS).abs() < 0.01 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the composer draws its card");
    // The card is the block above the fixed instruction row: the row is the
    // last line of the pane, under the card, and nothing paints past the pane.
    assert!(
        composer_card.max_y() > height - 80.0 && composer_card.max_y() < height - 10.0,
        "the input card sits above its instruction row: card {:?} in a {height} tall view",
        composer_card
    );
    let below = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. }
                if origin.y > composer_card.max_y() + 0.5 =>
            {
                Some((text.clone(), *origin))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(
        below.iter().any(|(text, _)| text == "new conversation"),
        "the instruction row is the only thing under the card: {below:?}"
    );
    assert!(
        below.iter().all(|(_, origin)| origin.y < height),
        "the instruction row stays inside the pane: {below:?}"
    );
    assert!(
        composer_card.min_y() < editor && editor < composer_card.max_y(),
        "the card's top edge is over the editor and its bottom under it: card {:?}, editor {editor}",
        composer_card
    );

    // There is no context band any more: the retired directory control never
    // draws, and the input segment fills the card's content under its casing.
    assert!(
        !commands.iter().any(
            |command| matches!(command, RenderCommand::DrawIcon { name, .. } if name == "folder")
        ),
        "the retired directory band never draws: {commands:?}"
    );
    let segment = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == app.theme.color(ColorToken::SurfaceRaised)
                && (*corner_radius - crate::elements::COMPOSER_INPUT_RADIUS).abs() < 0.01 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the composer draws its input segment");
    assert!(
        (segment.min_x() - composer_card.min_x() - crate::elements::COMPOSER_CARD_INSET).abs() < 0.5
            && (segment.min_y() - composer_card.min_y() - crate::elements::COMPOSER_CARD_INSET)
                .abs()
                < 0.5,
        "the input segment is the card's one content box: segment {segment:?}, card {composer_card:?}"
    );
}

/// The models the model control opens are drawn exactly where the draft's
/// commands are: one band in the one slot directly over the composer card. The
/// instruction row moved under the card, so both bands sit above the card and
/// the hints sit below it. Which band is up is the composer's open flags, and
/// the slot does not move between them.
#[test]
fn the_model_band_opens_over_the_strip_like_the_command_list() {
    use crate::elements::{
        HoverChipLayer, PaintContext, PopupMenuItem, ShortcutHint, SlashMenuItem,
    };
    use crate::render::{RenderCommand, Renderer};
    use crate::test_util::render_element;
    use std::cell::RefCell;
    use std::rc::Rc;

    let app = AppContext::default();
    let width = 600.0;
    let messages = vec![ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text("Hi")],
    )];
    let hints = vec![ShortcutHint::new(&["⌘", "K"], "commands")];
    let models = vec![
        PopupMenuItem::new("gpt-4o").selected(),
        PopupMenuItem::new("o3-mini"),
    ];
    let commands = vec![
        SlashMenuItem::new("help", "List the commands"),
        SlashMenuItem::new("clear", "Clear the transcript"),
    ];
    let line_of = |commands: &[RenderCommand], needle: &str| -> f32 {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == needle => Some(origin.y),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{needle:?} is drawn"))
    };

    // Closed, the model list is nowhere on the frame: its rows are not drawn.
    let open = Rc::new(RefCell::new(false));
    let index = Rc::new(RefCell::new(0));
    let build = |open: Rc<RefCell<bool>>, index: Rc<RefCell<usize>>| {
        ChatView::new()
            .with_messages(messages.clone())
            .with_composer_hints(hints.clone())
            .with_composer_value("hi")
            .with_composer_model_label("gpt-4o")
            .with_composer_model_menu(models.clone(), open, index, |_| {})
    };
    let mut closed = build(open.clone(), index.clone()).finish();
    let frame = render_element(&mut closed, vec2f(width, 520.0), &app);
    assert!(
        !frame.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. } if text == "o3-mini"
        )),
        "a closed model list draws no rows: {frame:?}"
    );

    // Open: the rows are above the composer card; the instruction row is under
    // the card now.
    *open.borrow_mut() = true;
    let mut opened = build(open.clone(), index.clone()).finish();
    let frame = render_element(&mut opened, vec2f(width, 520.0), &app);
    let model_row = line_of(&frame, "o3-mini");
    let strip = line_of(&frame, "commands");
    // The draft the composer was handed, drawn by the editor under the strip.
    let editor = line_of(&frame, "hi");
    // The composer card is the input block under the strip (borderless, so its
    // rounded `Surface` fill is its top edge).
    let card_top = frame
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == app.theme.color(ColorToken::Surface)
                && (*corner_radius - crate::elements::COMPOSER_CARD_RADIUS).abs() < 0.01 =>
            {
                Some(rect.min_y())
            }
            _ => None,
        })
        .expect("the composer draws its card");
    assert!(
        model_row < card_top,
        "the list opens above the input card: {model_row} against {card_top}"
    );
    assert!(
        card_top < editor && editor < strip,
        "the editor is inside the card and the instruction row is under it: \
         {card_top} {editor} {strip}"
    );

    // The same view with a command draft: the command list is the anchored
    // popover, so it rides the frame's last-painted layer, and it starts exactly
    // where the model list did — one slot, not two placements that look alike.
    let dismissed = Rc::new(RefCell::new(false));
    let mut commanded = ChatView::new()
        .with_messages(messages)
        .with_composer_hints(hints)
        .with_composer_value("/")
        .with_composer_model_label("gpt-4o")
        .with_composer_model_menu(models, open.clone(), index, |_| {})
        .with_composer_slash_menu(commands, Rc::new(RefCell::new(0)), dismissed)
        .finish();
    let mut frame = render_element(&mut commanded, vec2f(width, 520.0), &app);
    let mut layer_ctx = PaintContext::new(Renderer::new());
    HoverChipLayer::new().paint(vec2f(0.0, 0.0), &mut layer_ctx, &app);
    frame.extend(
        layer_ctx
            .renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default(),
    );
    let command_row = line_of(&frame, "/clear");
    // The slash card is an overlay with the shared popover gap; the model list
    // still takes the in-flow slot with its own tail air. They sit within one
    // gap of each other rather than on the same pixel, and both are above the
    // composer.
    assert!(
        (command_row - model_row).abs() <= 12.5,
        "the two bands share the slot above the input: command row at {command_row}, \
         model row at {model_row}"
    );
}

/// The slash-command list is an overlay, not a row of the pane: opening it must
/// leave the composer's rect and the transcript's content origin exactly where
/// they were closed. The panel itself is queued on the frame's last-painted
/// layer, above the composer, and its keys still move/take/dismiss the menu.
#[test]
fn the_slash_menu_opens_above_the_composer_without_moving_anything() {
    use crate::elements::{EventContext, HoverChipLayer, PaintContext, SlashMenuItem};
    use crate::event::{DispatchedEvent, ModifiersState};
    use crate::geometry::RectF;
    use crate::render::{RenderCommand, Renderer};
    use crate::test_util::render_element;

    fn composer_card(commands: &[RenderCommand], app: &AppContext) -> RectF {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    color,
                    corner_radius,
                } if *color == app.theme.color(ColorToken::Surface)
                    && (*corner_radius - crate::elements::COMPOSER_CARD_RADIUS).abs() < 0.01 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("the composer card is drawn: {commands:?}"))
    }

    fn text_origin(commands: &[RenderCommand], needle: &str) -> Vector2F {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == needle => Some(*origin),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{needle:?} is drawn: {commands:?}"))
    }

    let app = AppContext::default();
    let width = 600.0;
    let height = 520.0;
    let messages = vec![
        ChatMessage::new(ChatRole::User, vec![ChatFragment::text("Hello there")]),
        ChatMessage::new(ChatRole::Assistant, vec![ChatFragment::text("Hi")]),
    ];
    let commands = vec![
        SlashMenuItem::new("help", "List the commands"),
        SlashMenuItem::new("clear", "Clear the transcript"),
    ];
    let index = Rc::new(RefCell::new(0));
    let caret = Rc::new(RefCell::new(1));
    // Start closed: Escape has already put the list away for this draft.
    let dismissed = Rc::new(RefCell::new(true));
    let accepted: Rc<RefCell<Vec<usize>>> = Rc::new(RefCell::new(Vec::new()));
    let changed: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let dismiss_for_key = dismissed.clone();
    let accepted_for_key = accepted.clone();
    let changed_for_key = changed.clone();
    let mut view = ChatView::new()
        .with_messages(messages)
        .with_composer_focused(true)
        .with_composer_value("/")
        .with_composer_caret(caret.clone())
        .with_composer_slash_menu(commands, index.clone(), dismissed.clone())
        .with_composer_on_slash_accept(move |row| accepted_for_key.borrow_mut().push(row))
        .with_composer_on_slash_dismiss(move || *dismiss_for_key.borrow_mut() = true)
        .with_composer_on_change(move |text| changed_for_key.borrow_mut().push(text))
        .finish();

    // Closed frame. The same view is rendered again open below, so everything
    // but the menu's open flag is byte-for-byte the same input.
    let closed_frame = render_element(&mut view, vec2f(width, height), &app);
    let closed_card = composer_card(&closed_frame, &app);
    let closed_message = text_origin(&closed_frame, "Hi");
    assert!(
        app.hover_chips.borrow().is_empty(),
        "a closed list queues no overlay"
    );

    // Open the same draft's list and render the same view at the same width.
    *dismissed.borrow_mut() = false;
    let open_frame = render_element(&mut view, vec2f(width, height), &app);
    assert_eq!(
        format!("{closed_frame:?}"),
        format!("{open_frame:?}"),
        "the menu is an overlay: the frame's own tree (composer rect, transcript \
         origin, caret) is identical open and closed"
    );
    assert_eq!(
        composer_card(&open_frame, &app),
        closed_card,
        "the composer keeps its rect when the menu opens"
    );
    assert_eq!(
        text_origin(&open_frame, "Hi"),
        closed_message,
        "the transcript content keeps its origin when the menu opens"
    );
    assert_eq!(
        *caret.borrow(),
        1,
        "the editor keeps its caret when the menu opens"
    );

    // The menu rides the last layer, after the composer painted.
    let mut layer_ctx = PaintContext::new(Renderer::new());
    let queued = app.hover_chips.borrow().len();
    app.open_menus.begin_paint();
    HoverChipLayer::new().paint(vec2f(0.0, 0.0), &mut layer_ctx, &app);
    app.open_menus.end_paint();
    let layer = layer_ctx
        .renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default();
    assert_eq!(queued, 1, "the open list queues itself for the last layer");
    assert!(
        app.hover_chips.borrow().is_empty(),
        "the last layer drains the queue every frame"
    );

    let panel_card = layer
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == app.theme.color(ColorToken::SurfaceRaised)
                && (*corner_radius - crate::elements::popover::RADIUS).abs() < 0.01 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the menu panel is drawn by the last layer");
    assert!(
        panel_card.max_y() <= closed_card.min_y(),
        "the panel is anchored above the composer: {panel_card:?} against {closed_card:?}"
    );
    assert!(
        panel_card.min_y() >= 0.0 && panel_card.min_x() >= 0.0 && panel_card.max_x() <= width,
        "the panel is clamped inside the pane/window: {panel_card:?}"
    );
    assert!(
        layer.iter().any(
            |command| matches!(command, RenderCommand::DrawText { text, .. } if text == "/help")
        ),
        "the list's rows are drawn in the overlay: {layer:?}"
    );
    assert_eq!(
        app.open_menus.id(),
        Some("composer.slash"),
        "the overlay is the window's open menu, so an outside press dismisses it"
    );
    // Command order: the panel is painted after (above) the composer card.
    let mut combined = open_frame.clone();
    combined.extend(layer.clone());
    let composer_at = combined
        .iter()
        .position(|command| {
            matches!(command, RenderCommand::FillRect { rect, color, corner_radius }
                if *rect == closed_card
                    && *color == app.theme.color(ColorToken::Surface)
                    && (*corner_radius - crate::elements::COMPOSER_CARD_RADIUS).abs() < 0.01)
        })
        .expect("the composer card is in the frame");
    let panel_at = combined
        .iter()
        .position(|command| {
            matches!(command, RenderCommand::FillRect { rect, color, corner_radius }
                if *rect == panel_card
                    && *color == app.theme.color(ColorToken::SurfaceRaised)
                    && (*corner_radius - crate::elements::popover::RADIUS).abs() < 0.01)
        })
        .expect("the menu panel is in the last layer");
    assert!(
        panel_at > composer_at,
        "the menu panel paints above the composer (commands {panel_at} vs {composer_at})"
    );
    // A press on the panel's surface is the menu's, not an outside dismissal.
    assert!(
        app.open_menus
            .pointer_on_surface(vec2f(panel_card.min_x() + 20.0, panel_card.min_y() + 20.0)),
        "the open menu owns the pointer over its own panel"
    );

    // The panel is out of the tree, so the wrapper must forward its press to
    // the menu's rows: click the first row (heading 22 + row 34, padded 4).
    let first_row = vec2f(
        panel_card.min_x() + 100.0,
        panel_card.min_y() + 4.0 + 22.0 + 17.0,
    );
    let mut event_ctx = EventContext::default();
    for event in [
        DispatchedEvent::MouseDown {
            position: first_row,
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: first_row,
            button: 0,
        },
    ] {
        assert!(
            view.dispatch_event(&event, &mut event_ctx, &app),
            "the overlay takes the press on its row"
        );
    }
    assert_eq!(
        *accepted.borrow(),
        vec![0],
        "a click on the menu's row takes that row"
    );
    accepted.borrow_mut().clear();

    // Keyboard navigation still runs through the composer: Down/Up move the
    // highlight, Enter takes the row, Escape puts the list away.
    let key = |key: &str| DispatchedEvent::KeyDown {
        key: key.to_string(),
        modifiers: ModifiersState::none(),
    };
    assert!(
        view.dispatch_event(&key("ArrowDown"), &mut event_ctx, &app),
        "Down belongs to the open list"
    );
    assert_eq!(*index.borrow(), 1, "Down moves the highlight");
    assert!(
        view.dispatch_event(&key("ArrowUp"), &mut event_ctx, &app),
        "Up belongs to the open list"
    );
    assert_eq!(*index.borrow(), 0, "Up moves the highlight back");

    // Filtering is the editor's job while the list is up: a letter still lands
    // in the draft (which the host re-filters) instead of being eaten by the
    // menu or moving the caret.
    assert!(
        view.dispatch_event(&key("c"), &mut event_ctx, &app),
        "a plain letter is still the editor's"
    );
    assert_eq!(
        changed.borrow().last().map(String::as_str),
        Some("/c"),
        "the typed letter is the next query"
    );
    assert_eq!(
        *caret.borrow(),
        2,
        "typing into the menu's query keeps the caret with the draft"
    );
    assert!(
        !*dismissed.borrow(),
        "typing does not dismiss the list; the host re-filters it"
    );

    assert!(
        view.dispatch_event(&key("Enter"), &mut event_ctx, &app),
        "Enter takes the selected row"
    );
    assert_eq!(*accepted.borrow(), vec![0], "Enter accepts the highlight");
    assert!(
        view.dispatch_event(&key("Escape"), &mut event_ctx, &app),
        "Escape belongs to the open list"
    );
    assert!(*dismissed.borrow(), "Escape puts the list away");
    // And the closed list takes no layer space again.
    let _ = render_element(&mut view, vec2f(width, height), &app);
    assert!(
        app.hover_chips.borrow().is_empty(),
        "a dismissed list queues no overlay"
    );
}

/// A card at `radius` in `color`: the composer card is the `Surface` 26pt
/// rounding, the menu card the `SurfaceRaised` 12pt popover casing.
fn composer_surface_card(
    commands: &[RenderCommand],
    app: &AppContext,
    color: ColorToken,
    radius: f32,
) -> RectF {
    commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color: command_color,
                corner_radius,
            } if *command_color == app.theme.color(color)
                && (*corner_radius - radius).abs() < 0.01 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("the {color:?} {radius}pt card is drawn: {commands:?}"))
}

/// Render the view's own tree and then the last-painted layer the composer
/// overlay queues, returning both command lists so a test reads what a frame
/// really painted.
fn chat_frame_and_layer(
    view: &mut Box<dyn Element>,
    size: Vector2F,
    app: &AppContext,
) -> (Vec<RenderCommand>, Vec<RenderCommand>) {
    let frame = crate::test_util::render_element(view, size, app);
    let mut layer_ctx = PaintContext::new(Renderer::new());
    HoverChipLayer::new().paint(vec2f(0.0, 0.0), &mut layer_ctx, app);
    let layer = layer_ctx
        .renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default();
    (frame, layer)
}

fn menu_labels(commands: &[RenderCommand]) -> Vec<String> {
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. }
                if text.starts_with('/') || text.starts_with('@') =>
            {
                Some(text.clone())
            }
            _ => None,
        })
        .collect()
}

/// The `/` and `@` suggestion popovers take the composer card's exact width,
/// not a content sheet: same left/right edges, directly above it with the
/// shared gap, on a wide and a narrow pane, while the composer keeps its rect.
#[test]
fn the_slash_and_mention_popovers_match_the_composer_card_edges() {
    use crate::elements::{popover, SlashMenuItem};
    use crate::render::{RenderCommand, Renderer};
    use std::cell::RefCell;
    use std::rc::Rc;

    for width in [600.0_f32, 380.0] {
        for (prefix, heading) in [('/', "Commands"), ('@', "Paths")] {
            let items: Vec<SlashMenuItem> = (0..12)
                .map(|index| {
                    SlashMenuItem::new(
                        format!("item-{index}"),
                        format!("Long description for row {index} that clips"),
                    )
                    .with_prefix(prefix)
                    .with_icon("file")
                })
                .collect();
            let build = |dismissed: bool| {
                ChatView::new()
                    .with_messages(vec![ChatMessage::new(
                        ChatRole::Assistant,
                        vec![ChatFragment::text("Type / to run a command.")],
                    )])
                    .with_composer_hints(vec![crate::elements::ShortcutHint::new(
                        &["⌘", "K"],
                        "commands",
                    )])
                    .with_composer_focused(true)
                    .with_composer_value(prefix.to_string())
                    .with_composer_slash_menu(
                        items.clone(),
                        Rc::new(RefCell::new(0)),
                        Rc::new(RefCell::new(dismissed)),
                    )
                    .finish()
            };
            let app = AppContext::default();
            let mut closed = build(true);
            let (closed_frame, _) = chat_frame_and_layer(&mut closed, vec2f(width, 520.0), &app);
            let composer = composer_surface_card(
                &closed_frame,
                &app,
                ColorToken::Surface,
                crate::elements::COMPOSER_CARD_RADIUS,
            );

            let mut open = build(false);
            let (open_frame, layer) = chat_frame_and_layer(&mut open, vec2f(width, 520.0), &app);
            let open_composer = composer_surface_card(
                &open_frame,
                &app,
                ColorToken::Surface,
                crate::elements::COMPOSER_CARD_RADIUS,
            );
            assert_eq!(
                composer, open_composer,
                "{prefix} popover at {width}: opening it must not move the composer"
            );
            let menu =
                composer_surface_card(&layer, &app, ColorToken::SurfaceRaised, popover::RADIUS);
            assert!(
                (menu.min_x() - open_composer.min_x()).abs() < 0.5
                    && (menu.max_x() - open_composer.max_x()).abs() < 0.5,
                "{prefix} popover at {width}: the card's edges are the composer card's \
                 ({menu:?} vs {open_composer:?})"
            );
            assert!(
                (menu.max_y() - (open_composer.min_y() - popover::GAP)).abs() < 0.5,
                "{prefix} popover at {width}: it hangs off the composer by the shared gap \
                 ({menu:?} vs {open_composer:?})"
            );
            assert!(
                menu.min_y() >= 0.5 && menu.max_x() <= width + 0.5,
                "{prefix} popover at {width}: the card stays inside the window: {menu:?}"
            );
            let labels = menu_labels(&layer);
            assert!(
                labels
                    .iter()
                    .any(|label| *label == format!("{prefix}item-0")),
                "{prefix} popover at {width}: its rows are drawn: {labels:?}"
            );
            assert!(
                !labels
                    .iter()
                    .any(|label| *label == format!("{prefix}item-11")),
                "{prefix} popover at {width}: a many-row list is capped, not grown: {labels:?}"
            );
            assert!(
                layer.iter().any(
                    |command| matches!(command, RenderCommand::DrawText { text, .. } if text == heading)
                ),
                "{prefix} popover at {width}: the source heading is drawn: {layer:?}"
            );
        }
    }
}

/// The queued-messages card is an overlay too: a conversation with queued
/// prompts paints exactly the same composer and transcript frame as one without
/// them, and the card rides the last-painted layer instead of taking a row.
#[test]
fn the_queued_card_overlays_without_moving_the_composer() {
    use crate::elements::popover;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let build = |queued: bool| {
        let mut view = ChatView::new()
            .with_messages(vec![
                ChatMessage::new(ChatRole::User, vec![ChatFragment::text("Run the tests")]),
                ChatMessage::new(ChatRole::Assistant, vec![ChatFragment::text("Working…")]),
            ])
            .with_composer_focused(true)
            .with_composer_value("keep this draft");
        if queued {
            view = view.with_queued_messages(vec![
                "run the tests".to_string(),
                "then the linter".to_string(),
            ]);
        }
        view.finish()
    };

    let mut closed = build(false);
    let closed_frame = render_element(&mut closed, vec2f(600.0, 800.0), &app);
    let closed_composer = composer_surface_card(
        &closed_frame,
        &app,
        ColorToken::Surface,
        crate::elements::COMPOSER_CARD_RADIUS,
    );

    let mut queued = build(true);
    let (open_frame, layer) = chat_frame_and_layer(&mut queued, vec2f(600.0, 800.0), &app);
    assert_eq!(
        format!("{closed_frame:?}"),
        format!("{open_frame:?}"),
        "the queued card is an overlay: the transcript and composer frame is          identical with and without it"
    );
    let open_composer = composer_surface_card(
        &open_frame,
        &app,
        ColorToken::Surface,
        crate::elements::COMPOSER_CARD_RADIUS,
    );
    assert_eq!(
        closed_composer, open_composer,
        "the composer keeps its rect while the card is up"
    );
    assert!(
        layer.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. } if text == "Queued Messages"
        )),
        "the card draws on the overlay layer: {layer:?}"
    );
    let card = composer_surface_card(
        &layer,
        &app,
        ColorToken::SurfaceRaised,
        crate::elements::COMPOSER_CARD_RADIUS,
    );
    assert!(
        (card.min_x() - open_composer.min_x()).abs() < 0.5
            && (card.max_x() - open_composer.max_x()).abs() < 0.5,
        "the queue card takes the composer's exact edges: {card:?} vs {open_composer:?}"
    );
    assert!(
        (card.max_y() - (open_composer.min_y() - popover::GAP)).abs() < 0.5,
        "the card hangs directly above the composer: {card:?} vs {open_composer:?}"
    );
}

/// Every suggestion draft leaves the composer, caret and transcript exactly
/// where they were closed, on a wide and a narrow pane, for `/` and `@`.
#[test]
fn suggestion_overlays_leave_closed_open_closed_frames_identical() {
    use crate::elements::SlashMenuItem;

    for width in [920.0_f32, 380.0] {
        for prefix in ['/', '@'] {
            let items: Vec<SlashMenuItem> = (0..14)
                .map(|index| {
                    SlashMenuItem::new(
                        format!("item-{index}"),
                        format!("Long description for row {index} that clips"),
                    )
                    .with_prefix(prefix)
                    .with_icon("file")
                })
                .collect();
            let dismissed = Rc::new(RefCell::new(true));
            let mut view = ChatView::new()
                .with_messages(vec![
                    ChatMessage::new(ChatRole::User, vec![ChatFragment::text("Hello there")]),
                    ChatMessage::new(ChatRole::Assistant, vec![ChatFragment::text("Hi")]),
                ])
                .with_composer_focused(true)
                .with_composer_value(prefix.to_string())
                .with_composer_caret(Rc::new(RefCell::new(1)))
                .with_composer_slash_menu(items, Rc::new(RefCell::new(0)), Rc::clone(&dismissed))
                .finish();
            let app = AppContext::default();
            let (before, _) = chat_frame_and_layer(&mut view, vec2f(width, 650.0), &app);
            let before_composer = composer_surface_card(
                &before,
                &app,
                ColorToken::Surface,
                crate::elements::COMPOSER_CARD_RADIUS,
            );

            *dismissed.borrow_mut() = false;
            let (open, layer) = chat_frame_and_layer(&mut view, vec2f(width, 650.0), &app);
            let open_composer = composer_surface_card(
                &open,
                &app,
                ColorToken::Surface,
                crate::elements::COMPOSER_CARD_RADIUS,
            );
            assert_eq!(
                before_composer, open_composer,
                "{prefix} at {width}: opening the list must not move the composer"
            );
            assert_eq!(
                format!("{before:?}"),
                format!("{open:?}"),
                "{prefix} at {width}: the whole tree (transcript, composer, caret) is \
                 identical open and closed"
            );
            assert!(!layer.is_empty(), "{prefix} at {width}: the list is open");

            *dismissed.borrow_mut() = true;
            let (after, _) = chat_frame_and_layer(&mut view, vec2f(width, 650.0), &app);
            assert_eq!(
                format!("{before:?}"),
                format!("{after:?}"),
                "{prefix} at {width}: closing leaves no gap and moves nothing"
            );
        }
    }
}

/// The wheel belongs to the overlay only inside its own rect. Over the
/// transcript the transcript keeps it: a wheel above the open card does not
/// move the list's rows.
#[test]
fn a_wheel_over_the_transcript_does_not_scroll_the_suggestion_card() {
    use crate::elements::{popover, SlashMenuItem};

    let app = AppContext::default();
    let items: Vec<SlashMenuItem> = (0..18)
        .map(|index| SlashMenuItem::new(format!("item-{index}"), format!("Row {index}")))
        .collect();
    let mut view = ChatView::new()
        .with_messages(vec![
            ChatMessage::new(ChatRole::User, vec![ChatFragment::text("Hello")]),
            ChatMessage::new(ChatRole::Assistant, vec![ChatFragment::text("Hi")]),
        ])
        .with_composer_focused(true)
        .with_composer_value("/")
        .with_composer_slash_menu(
            items,
            Rc::new(RefCell::new(0)),
            Rc::new(RefCell::new(false)),
        )
        .finish();
    let (frame, layer) = chat_frame_and_layer(&mut view, vec2f(600.0, 520.0), &app);
    let card = composer_surface_card(&layer, &app, ColorToken::SurfaceRaised, popover::RADIUS);
    let labels = menu_labels(&layer);
    assert!(labels.iter().any(|label| label == "/item-0"), "{labels:?}");

    // The pointer is on the transcript above the card, not on the card.
    let above = vec2f(card.min_x() + 12.0, (card.min_y() - 24.0).max(1.0));
    assert!(!crate::elements::interactive::contains(card, above));
    let _ = view.dispatch_event(
        &DispatchedEvent::scroll_at(vec2f(0.0, -popover::ROW_HEIGHT * 7.0), above),
        &mut crate::elements::EventContext::default(),
        &app,
    );
    let (_, layer) = chat_frame_and_layer(&mut view, vec2f(600.0, 520.0), &app);
    let after_outside = menu_labels(&layer);
    assert!(
        after_outside.iter().any(|label| label == "/item-0"),
        "the transcript's wheel did not move the card's rows: {after_outside:?}"
    );

    // Now the pointer is on the card: the same wheel scrolls its list.
    let inside = vec2f(card.min_x() + 12.0, card.min_y() + 12.0);
    assert!(view.dispatch_event(
        &DispatchedEvent::scroll_at(vec2f(0.0, -popover::ROW_HEIGHT * 7.0), inside,),
        &mut crate::elements::EventContext::default(),
        &app,
    ));
    let (_, layer) = chat_frame_and_layer(&mut view, vec2f(600.0, 520.0), &app);
    let after_inside = menu_labels(&layer);
    assert!(
        !after_inside.iter().any(|label| label == "/item-0"),
        "the card's own wheel scrolled its rows: {after_inside:?}"
    );
    assert!(
        after_inside.iter().any(|label| label == "/item-7"),
        "later rows came into the card: {after_inside:?}"
    );
}

/// A many-result list stops at the room above the composer and scrolls inside
/// the card: the wheel shows later rows instead of moving the transcript.
#[test]
fn a_long_suggestion_popover_scrolls_inside_its_card() {
    use crate::elements::{popover, SlashMenuItem};
    use crate::event::{DispatchedEvent, ModifiersState};
    use std::cell::RefCell;
    use std::rc::Rc;

    let app = AppContext::default();
    let items: Vec<SlashMenuItem> = (0..14)
        .map(|index| SlashMenuItem::new(format!("item-{index}"), format!("Row {index}")))
        .collect();
    let mut view = ChatView::new()
        .with_composer_focused(true)
        .with_composer_value("/")
        .with_composer_slash_menu(
            items,
            Rc::new(RefCell::new(0)),
            Rc::new(RefCell::new(false)),
        )
        .finish();
    let (frame, layer) = chat_frame_and_layer(&mut view, vec2f(600.0, 520.0), &app);
    let composer = composer_surface_card(
        &frame,
        &app,
        ColorToken::Surface,
        crate::elements::COMPOSER_CARD_RADIUS,
    );
    let first = composer_surface_card(&layer, &app, ColorToken::SurfaceRaised, popover::RADIUS);
    assert!(
        first.height() < 14.0 * popover::ROW_HEIGHT,
        "a many-row list is shorter than its rows: {first:?}"
    );
    assert!(
        first.max_y() <= composer.min_y() - popover::GAP + 0.5,
        "the capped card still hangs above the composer: {first:?} vs {composer:?}"
    );
    let labels = menu_labels(&layer);
    assert!(labels.iter().any(|label| label == "/item-0"), "{labels:?}");
    assert!(
        !labels.iter().any(|label| label == "/item-13"),
        "the last row starts below the fold: {labels:?}"
    );

    // A wheel with no pointer position still reaches the open card's list.
    assert!(
        view.dispatch_event(
            &DispatchedEvent::scroll(vec2f(0.0, -popover::ROW_HEIGHT * 6.0)),
            &mut crate::elements::EventContext::default(),
            &app,
        ),
        "the open card takes the wheel"
    );
    let (_, layer) = chat_frame_and_layer(&mut view, vec2f(600.0, 520.0), &app);
    let labels = menu_labels(&layer);
    assert!(
        !labels.iter().any(|label| label == "/item-0"),
        "the first rows scrolled away: {labels:?}"
    );
    assert!(
        labels.iter().any(|label| label == "/item-6"),
        "later rows came into the card: {labels:?}"
    );

    // Escape still dismisses; the wheel route must not have taken the keys.
    let key = |key: &str| DispatchedEvent::KeyDown {
        key: key.to_string(),
        modifiers: ModifiersState::none(),
    };
    assert!(
        view.dispatch_event(
            &key("Escape"),
            &mut crate::elements::EventContext::default(),
            &app
        ),
        "Escape belongs to the open list"
    );
}

/// The files the app hands the view draw as chips over the editor, above the
/// draft they belong to: what the attach control's picker returned is visible
/// where it was attached, and a view handed none draws no chip row.
#[test]
fn the_attachments_draw_as_chips_over_the_editor() {
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let width = 600.0;
    let messages = vec![ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text("Hi")],
    )];
    let line_of = |commands: &[RenderCommand], needle: &str| -> Option<f32> {
        commands.iter().find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == needle => Some(origin.y),
            _ => None,
        })
    };

    let mut bare = ChatView::new().with_messages(messages.clone()).finish();
    let frame = render_element(&mut bare, vec2f(width, 520.0), &app);
    assert!(
        line_of(&frame, "/tmp/notes.md").is_none(),
        "a view handed no attachments draws no chip: {frame:?}"
    );

    let mut attached = ChatView::new()
        .with_messages(messages)
        .with_composer_attachments(vec!["/tmp/notes.md".to_string()])
        .finish();
    let frame = render_element(&mut attached, vec2f(width, 520.0), &app);
    let chip = line_of(&frame, "/tmp/notes.md").expect("the attachment is drawn");
    let editor = line_of(&frame, "Ask anything...").expect("the editor is drawn");
    assert!(
        chip < editor,
        "the chip is over the editor it belongs to: {chip} against {editor}"
    );
}

/// The whole-transcript filter is a real bar, not an always-on tray: it draws
/// nothing while it is down, and raising it shows the query field, names what it
/// filters and counts the terminal lines the query keeps.
#[test]
fn the_transcript_filter_bar_stays_down_until_it_is_raised() {
    use crate::elements::{TerminalData, TerminalFilter, TerminalLine};
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let width = 600.0;
    let filter = TerminalFilter::default();
    let block = TerminalData {
        title: "printf hi".to_string(),
        lines: vec![
            TerminalLine::command("printf hi"),
            TerminalLine::output("alpha line"),
            TerminalLine::output("beta line"),
        ],
        status: None,
        meta: None,
    };
    let messages = vec![ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::terminal(block)],
    )];
    let mut view = ChatView::new()
        .with_messages(messages)
        .with_global_terminal_filter(Some(filter.clone()))
        .finish();

    let texts = |commands: &[RenderCommand]| -> Vec<String> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    };

    let down = render_element(&mut view, vec2f(width, 520.0), &app);
    assert!(
        !texts(&down).iter().any(|t| t == "Filter terminal output"),
        "a filter that is down draws no bar: {:?}",
        texts(&down)
    );
    assert!(
        texts(&down).iter().any(|t| t == "alpha line")
            && texts(&down).iter().any(|t| t == "beta line"),
        "the block draws its whole output: {:?}",
        texts(&down)
    );

    filter.open_bar();
    let up = render_element(&mut view, vec2f(width, 520.0), &app);
    let drawn = texts(&up);
    assert!(
        drawn.iter().any(|t| t == "Filter terminal output"),
        "a raised filter draws its field: {drawn:?}"
    );
    assert!(
        drawn.iter().any(|t| t == "3 of 3"),
        "an empty query keeps every line the block carries: {drawn:?}"
    );

    // Typing narrows the transcript: the count follows the query, and the lines
    // the query drops are not drawn at all.
    filter.set_query("beta");
    let typed = render_element(&mut view, vec2f(width, 520.0), &app);
    let drawn = texts(&typed);
    assert!(
        drawn.iter().any(|t| t == "1 of 3"),
        "the count follows the query: {drawn:?}"
    );
    assert!(
        drawn.iter().any(|t| t == "beta line"),
        "the kept line stays drawn: {drawn:?}"
    );
    assert!(
        !drawn.iter().any(|t| t == "alpha line"),
        "the dropped line is not drawn: {drawn:?}"
    );
}

/// What "Fork and usage keep their place under the last message" means, read
/// off the drawn frame rather than asserted by hand: the footer is the closing
/// row of the *scrolled* transcript content — one column gap below the last
/// message's own row, inside the viewport the transcript clips to, moving with
/// that message when the transcript scrolls, and holding the transcript's room
/// under itself so it never sits on the input's separator.
mod the_footers_place {
    use super::*;
    use crate::elements::interactive::contains;
    use crate::elements::{LayoutContext, PaintContext, SizeConstraint};
    use crate::geometry::RectF;
    use crate::render::{RenderCommand, Renderer};
    use goble_core::llm::TokenUsage;

    /// One user turn (so the last message paints a measurable row band), the
    /// repo's own fold/scroll state, and a footer with both affordances wired.
    fn pane(last_message: &str, scroll: Rc<RefCell<ScrollState>>) -> Box<dyn Element> {
        ChatView::new()
            .with_messages(vec![ChatMessage::new(
                ChatRole::User,
                vec![ChatFragment::text(last_message)],
            )])
            .with_composer_branch_label("main")
            .with_scroll_state(scroll)
            .with_usage(TokenUsage {
                input: 1_234,
                cached: Some(800),
                output: 56,
            })
            .with_on_fork(|| {})
            .finish()
    }

    /// The same pane over a conversation long enough to scroll.
    fn long_pane(scroll: Rc<RefCell<ScrollState>>) -> Box<dyn Element> {
        let messages = (0..40)
            .map(|i| {
                ChatMessage::new(
                    ChatRole::User,
                    vec![ChatFragment::text(format!("streamed line {i}"))],
                )
            })
            .collect();
        ChatView::new()
            .with_messages(messages)
            .with_composer_branch_label("main")
            .with_scroll_state(scroll)
            .with_usage(TokenUsage {
                input: 1_234,
                cached: Some(800),
                output: 56,
            })
            .with_on_fork(|| {})
            .finish()
    }

    /// One frame at `size`, the way the app draws it, with the pointer at
    /// `cursor` while painting when one is given.
    fn frame(
        view: &mut Box<dyn Element>,
        size: Vector2F,
        app: &AppContext,
        cursor: Option<Vector2F>,
    ) -> Vec<RenderCommand> {
        let _ = view.layout(SizeConstraint::loose(size), &mut LayoutContext, app);
        let mut ctx = PaintContext::new(Renderer::new());
        if let Some(position) = cursor {
            ctx.cursor_inside = true;
            ctx.cursor_position = position;
        }
        view.paint(vec2f(0.0, 0.0), &mut ctx, app);
        ctx.renderer
            .take()
            .map(|r| r.commands().to_vec())
            .unwrap_or_default()
    }

    fn text_origin(commands: &[RenderCommand], needle: &str) -> Vector2F {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == needle => Some(*origin),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{needle:?} is drawn"))
    }

    fn icon_origin(commands: &[RenderCommand], name: &str) -> Vector2F {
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
            .unwrap_or_else(|| panic!("the {name:?} icon is drawn"))
    }

    fn texts(commands: &[RenderCommand]) -> Vec<String> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    /// The last message's own row: the pane-wide band it paints behind its text,
    /// taken as the bottom-most one that starts above `above` (the footer's ink).
    fn last_row(commands: &[RenderCommand], app: &AppContext, above: f32) -> RectF {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. }
                    if *color == app.theme.color(ColorToken::SurfaceRaised)
                        && rect.max_y() <= above =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .max_by(|a, b| a.max_y().total_cmp(&b.max_y()))
            .unwrap_or_else(|| panic!("the last message paints its row band"))
    }

    /// The rect of the affordance the pointer at `point` is inside: the band
    /// that frame draws and the resting frame does not.
    fn hovered_row(rest: &[RenderCommand], hovered: &[RenderCommand], point: Vector2F) -> RectF {
        let bands = |commands: &[RenderCommand]| -> Vec<RectF> {
            commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::FillRect { rect, .. } if rect.height() <= 40.0 => Some(*rect),
                    _ => None,
                })
                .collect()
        };
        let resting = bands(rest);
        bands(hovered)
            .into_iter()
            .find(|band| contains(*band, point) && !resting.contains(band))
            .unwrap_or_else(|| {
                panic!("the affordance at {point:?} paints a band under the pointer")
            })
    }

    /// The viewport the transcript clips its content to.
    fn viewport(commands: &[RenderCommand]) -> RectF {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::ClipRect(rect) => Some(*rect),
                _ => None,
            })
            .expect("the transcript clips to its viewport")
    }

    fn assert_close(what: &str, got: f32, want: f32) {
        assert!((got - want).abs() < 0.05, "{what}: got {got}, want {want}");
    }

    /// The two affordances close the transcript as one row, directly under the
    /// last message, inside the scrolled viewport rather than over the input.
    #[test]
    fn the_footer_is_the_closing_row_of_the_scrolled_content() {
        let app = AppContext::default();
        let size = vec2f(600.0, 520.0);
        let md = app.theme.spacing_px(SpacingToken::Md);
        let scroll = Rc::new(RefCell::new(ScrollState::following()));
        let mut view = pane("Salut", scroll);

        let rest = frame(&mut view, size, &app, None);
        let fork = icon_origin(&rest, "branch");
        let usage = text_origin(&rest, "490 tok");
        assert!(
            (fork.y - usage.y).abs() <= 8.0,
            "the two affordances are one closing row: {fork:?} against {usage:?}"
        );
        assert!(
            usage.x > fork.x,
            "the usage disclosure follows the fork on that row: {usage:?} against {fork:?}"
        );

        let row = last_row(&rest, &app, fork.y);
        assert!(
            fork.y > row.max_y(),
            "the footer is under the last message: {fork:?} against {row:?}"
        );

        let probe = fork + vec2f(1.0, 1.0);
        let hovered = frame(&mut view, size, &app, Some(probe));
        let footer = hovered_row(&rest, &hovered, probe);
        assert_close(
            "the footer sits one column gap under the last message",
            footer.min_y() - row.max_y(),
            md,
        );

        let viewport = viewport(&rest);
        assert!(
            footer.min_y() >= viewport.min_y() && footer.max_y() <= viewport.max_y(),
            "the footer is inside the scrolled viewport: {footer:?} in {viewport:?}"
        );
        assert!(
            footer.max_y() < viewport.max_y(),
            "the transcript keeps its room under that closing row: {footer:?} in {viewport:?}"
        );
    }

    /// Short content is still flushed to the end of the viewport, and the slack
    /// that does it lands above the message: the footer keeps the same `md` gap
    /// under the last message at two pane heights, and the room below it is the
    /// footer's own — so it does not read as part of the input under it.
    #[test]
    fn the_footer_keeps_its_gap_under_the_last_message_when_the_content_is_short() {
        let app = AppContext::default();
        let md = app.theme.spacing_px(SpacingToken::Md);
        for height in [520.0_f32, 900.0] {
            let size = vec2f(600.0, height);
            let scroll = Rc::new(RefCell::new(ScrollState::following()));
            let mut view = pane("Salut", scroll.clone());
            let rest = frame(&mut view, size, &app, None);
            let fork = icon_origin(&rest, "branch");
            let row = last_row(&rest, &app, fork.y);
            let probe = fork + vec2f(1.0, 1.0);
            let hovered = frame(&mut view, size, &app, Some(probe));
            let footer = hovered_row(&rest, &hovered, probe);
            let viewport = viewport(&rest);
            assert_eq!(
                scroll.borrow().max_offset(),
                0.0,
                "one message is shorter than a {height} px pane, so nothing scrolls"
            );
            assert_close(
                &format!("the gap under the last message at {height}"),
                footer.min_y() - row.max_y(),
                md,
            );
            assert_close(
                &format!("the transcript's room under its closing row at {height}"),
                viewport.max_y() - footer.max_y(),
                md,
            );
            assert!(
                row.min_y() - viewport.min_y() > 0.0,
                "the anchor's slack is above the message, not between it and the footer"
            );
        }
    }

    /// The footer is inside the scrolled content: a scroll delta carries it by
    /// exactly that much, and reading the history from the top takes it out of
    /// the viewport with the last message instead of stranding it.
    #[test]
    fn scrolling_the_transcript_carries_the_footer_with_the_last_message() {
        let app = AppContext::default();
        let size = vec2f(600.0, 480.0);
        let scroll = Rc::new(RefCell::new(ScrollState::following()));
        let mut view = long_pane(scroll.clone());

        let pinned = frame(&mut view, size, &app, None);
        let viewport = viewport(&pinned);
        let pinned_fork = icon_origin(&pinned, "branch");
        assert!(
            scroll.borrow().max_offset() > 0.0,
            "40 messages are taller than the pane"
        );
        assert!(
            pinned_fork.y >= viewport.min_y() && pinned_fork.y <= viewport.max_y(),
            "the footer is in view at the end of the stream: {pinned_fork:?} in {viewport:?}"
        );

        // The user scrolls up through the conversation. The delta stays small
        // enough that the footer is still on screen: a run outside the
        // viewport is culled, so its geometry cannot be read from the frame.
        scroll.borrow_mut().scroll_by(-8.0);
        let scrolled = frame(&mut view, size, &app, None);
        assert_close(
            "the footer moves with the transcript's scroll offset",
            icon_origin(&scrolled, "branch").y - pinned_fork.y,
            8.0,
        );

        // All the way back: the footer has left the viewport, with the message.
        scroll.borrow_mut().scroll_by(-10_000.0);
        let top = frame(&mut view, size, &app, None);
        assert_eq!(
            scroll.borrow().offset(),
            0.0,
            "the transcript is at its start"
        );
        assert!(
            top.iter().all(|command| !matches!(
                command,
                RenderCommand::DrawIcon { name, origin, .. }
                    if name == "branch" && origin.y <= viewport.max_y()
            )),
            "at the start of the history the footer is out of the viewport, not stranded over \
             the composer"
        );
    }

    /// While the last message is still growing the footer stays under it: the
    /// anchored transcript ends on the same row in every frame, at the same
    /// `md` gap from the row above, rather than jumping between frames.
    #[test]
    fn the_footer_stays_under_the_last_message_while_it_streams() {
        let app = AppContext::default();
        let size = vec2f(600.0, 520.0);
        let md = app.theme.spacing_px(SpacingToken::Md);
        let scroll = Rc::new(RefCell::new(ScrollState::following()));

        let mut first = pane("Salut", scroll.clone());
        let rest = frame(&mut first, size, &app, None);
        let fork = icon_origin(&rest, "branch");
        let row = last_row(&rest, &app, fork.y);
        let probe = fork + vec2f(1.0, 1.0);
        let hovered = frame(&mut first, size, &app, Some(probe));
        let footer = hovered_row(&rest, &hovered, probe);

        // The same conversation, frame after frame, with the last message's
        // text still arriving: each frame is a rebuild with more of it.
        for (frame_index, chunk) in [120_usize, 260, 400].into_iter().enumerate() {
            let mut streaming = pane(&"x".repeat(chunk), scroll.clone());
            let grown = frame(&mut streaming, size, &app, None);
            let grown_fork = icon_origin(&grown, "branch");
            let grown_row = last_row(&grown, &app, grown_fork.y);
            assert!(
                grown_row.height() > row.height(),
                "the last message grew by frame {frame_index}: {:?} against {row:?}",
                grown_row
            );
            let probe = grown_fork + vec2f(1.0, 1.0);
            let hovered = frame(&mut streaming, size, &app, Some(probe));
            let grown_footer = hovered_row(&grown, &hovered, probe);
            let viewport = viewport(&grown);
            assert_eq!(
                scroll.borrow().offset(),
                0.0,
                "the growing message does not move the transcript's offset"
            );
            assert!(
                grown_footer.min_y() >= viewport.min_y()
                    && grown_footer.max_y() <= viewport.max_y(),
                "the footer stays inside the scrolled viewport while the message grows: \
                 {grown_footer:?} in {viewport:?}"
            );
            assert_close(
                "the footer does not jump while the message grows",
                grown_footer.min_y(),
                footer.min_y(),
            );
            assert_close(
                "the footer is still the row under the growing message",
                grown_footer.min_y() - grown_row.max_y(),
                md,
            );
        }
    }

    /// A transcript with no message draws no footer at all: a fresh
    /// conversation is the empty state, and the footer arrives with the first
    /// message it belongs under.
    #[test]
    fn an_empty_transcript_draws_no_footer() {
        let app = AppContext::default();
        let scroll = Rc::new(RefCell::new(ScrollState::following()));
        let mut view = ChatView::new()
            .with_scroll_state(scroll)
            .with_composer_branch_label("main")
            .with_usage(TokenUsage {
                input: 1_234,
                cached: Some(800),
                output: 56,
            })
            .with_on_fork(|| {})
            .finish();
        let commands = frame(&mut view, vec2f(600.0, 520.0), &app, None);
        let drawn = texts(&commands);
        assert!(
            drawn
                .iter()
                .any(|text| text.to_lowercase().contains("what")),
            "the welcome greeting is what a fresh pane shows: {drawn:?}"
        );
        assert!(
            !drawn.iter().any(|text| text == "main"),
            "no message to sit under, so no branch row: {drawn:?}"
        );
        assert!(
            !drawn
                .iter()
                .any(|text| text.contains("tokens") || text.contains("usage")),
            "and no usage disclosure: {drawn:?}"
        );
    }
}

/// Drag-to-copy over the agent transcript: the press freezes the rows the last
/// paint recorded, the drag extends the selection, and the release copies what
/// it covered. A click with no drag copies nothing and leaves no highlight.
mod drag_to_copy {
    use super::*;
    use crate::elements::chat_content::ChatAction;
    use crate::elements::{Element, PaintContext, TranscriptSelection};
    use crate::event::{DispatchedEvent, ModifiersState};
    use crate::geometry::Vector2F;
    use crate::render::{RenderCommand, Renderer};

    /// Lay the view out and paint it, returning the commands. Painting is what
    /// fills the transcript's text recording, so every test here paints once
    /// before it presses.
    fn paint(view: &mut ChatView, size: Vector2F, app: &AppContext) -> Vec<RenderCommand> {
        let _ = view.layout(SizeConstraint::loose(size), &mut LayoutContext, app);
        let mut ctx = PaintContext::new(Renderer::new());
        view.paint(vec2f(0.0, 0.0), &mut ctx, app);
        ctx.renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default()
    }

    fn two_messages() -> Vec<ChatMessage> {
        vec![
            ChatMessage::new(ChatRole::Assistant, vec![ChatFragment::text("alpha beta")]),
            ChatMessage::new(ChatRole::Assistant, vec![ChatFragment::text("gamma delta")]),
        ]
    }

    fn copy_sink() -> (Rc<RefCell<Vec<String>>>, Rc<RefCell<dyn FnMut(String)>>) {
        let copied = Rc::new(RefCell::new(Vec::new()));
        let sink = copied.clone();
        (
            copied,
            Rc::new(RefCell::new(move |text: String| {
                sink.borrow_mut().push(text);
            })),
        )
    }

    fn drag(view: &mut ChatView, start: Vector2F, end: Vector2F, app: &AppContext) {
        let mut ctx = crate::elements::EventContext;
        for event in [
            DispatchedEvent::MouseDown {
                position: start,
                button: 0,
            },
            DispatchedEvent::MouseMove { position: end },
            DispatchedEvent::MouseUp {
                position: end,
                button: 0,
            },
        ] {
            view.dispatch_event(&event, &mut ctx, app);
        }
    }

    #[test]
    fn a_drag_across_the_transcript_copies_it_on_release() {
        let app = AppContext::default();
        let (copied, on_copy) = copy_sink();
        let selection = Rc::new(RefCell::new(TranscriptSelection::default()));
        let mut view = ChatView::new()
            .with_messages(two_messages())
            .with_transcript_selection(selection.clone())
            .with_on_copy_terminal(Some(on_copy));

        paint(&mut view, vec2f(600.0, 480.0), &app);
        let recording = view.text_recording.borrow().clone();
        assert!(
            recording.lines.len() >= 2,
            "both messages record their rows: {:?}",
            recording
                .lines
                .iter()
                .map(|line| line.text())
                .collect::<Vec<_>>()
        );
        let first = &recording.lines[0];
        let last = recording.lines.last().unwrap();
        let start = vec2f(first.left + 1.0, first.top + first.height / 2.0);
        let end = vec2f(last.left + 400.0, last.top + last.height / 2.0);

        drag(&mut view, start, end, &app);

        let copied = copied.borrow();
        assert_eq!(copied.len(), 1, "the release copies once");
        assert!(
            copied[0].starts_with("alpha beta"),
            "the copy starts at the press: {:?}",
            copied[0]
        );
        assert!(
            copied[0].ends_with("gamma delta"),
            "and runs through the release: {:?}",
            copied[0]
        );
        assert!(selection.borrow().has_selection());

        // The highlight is painted over the transcript on the next frame, and
        // the glyphs under it are redrawn in the readable contrast colour so
        // selected text changes colour instead of keeping its own.
        let commands = paint(&mut view, vec2f(600.0, 480.0), &app);
        let band = crate::elements::accent::highlight_band(&app);
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { rect, color, .. }
                    if *color == band && rect.height() > 1.0
            )),
            "the selection is drawn over the text it covers"
        );
        let contrast = crate::elements::accent::highlight_ink(&app, band);
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawText { text, color, .. }
                    if *color == contrast && text.starts_with("alpha")
            )),
            "the selected glyphs are repainted in the contrast colour"
        );
    }

    /// GN: the highlight band is the live Appearance accent, not a fixed
    /// selection tint. A custom red accent in either theme repaints the band
    /// and keeps the selected glyphs readable on it.
    #[test]
    fn the_highlight_follows_the_live_custom_accent() {
        use crate::theme::Theme;

        for theme in [Theme::dark(), Theme::light()] {
            let accent = crate::ColorU::hex(0xef4444);
            let theme = theme.with_overrides(None, None, Some(accent), None, None);
            let app = AppContext {
                theme,
                ..AppContext::default()
            };
            let (_, on_copy) = copy_sink();
            let selection = Rc::new(RefCell::new(TranscriptSelection::default()));
            let mut view = ChatView::new()
                .with_messages(two_messages())
                .with_transcript_selection(selection.clone())
                .with_on_copy_terminal(Some(on_copy));

            paint(&mut view, vec2f(600.0, 480.0), &app);
            let recording = view.text_recording.borrow().clone();
            let first = &recording.lines[0];
            let last = recording.lines.last().unwrap();
            drag(
                &mut view,
                vec2f(first.left + 1.0, first.top + first.height / 2.0),
                vec2f(last.left + 400.0, last.top + last.height / 2.0),
                &app,
            );

            let commands = paint(&mut view, vec2f(600.0, 480.0), &app);
            let band = crate::elements::accent::highlight_band(&app);
            assert_eq!(
                band,
                accent.mix(
                    &app.theme.color(ColorToken::Bg),
                    crate::elements::accent::HIGHLIGHT_BG_MIX
                ),
                "{}: the highlight is the custom accent mixed toward the background",
                app.theme.name
            );
            assert!(
                commands.iter().any(|command| matches!(
                    command,
                    RenderCommand::FillRect { color, .. } if *color == band
                )),
                "{}: the custom-accent band is painted",
                app.theme.name
            );
            let ink = crate::elements::accent::highlight_ink(&app, band);
            assert!(
                ink.contrast_ratio(&band) >= crate::elements::accent::MIN_ACCENT_CONTRAST,
                "{}: the selected glyphs stay readable on the custom band",
                app.theme.name
            );
        }
    }

    #[test]
    fn a_click_without_a_drag_copies_nothing() {
        let app = AppContext::default();
        let (copied, on_copy) = copy_sink();
        let selection = Rc::new(RefCell::new(TranscriptSelection::default()));
        let mut view = ChatView::new()
            .with_messages(two_messages())
            .with_transcript_selection(selection.clone())
            .with_on_copy_terminal(Some(on_copy));

        paint(&mut view, vec2f(600.0, 480.0), &app);
        let recording = view.text_recording.borrow().clone();
        let line = &recording.lines[0];
        let point = vec2f(line.left + 4.0, line.top + line.height / 2.0);

        drag(&mut view, point, point, &app);

        assert!(
            copied.borrow().is_empty(),
            "a click never replaces the clipboard"
        );
        assert!(
            !selection.borrow().has_selection(),
            "and leaves no one-character highlight behind"
        );
    }

    #[test]
    fn a_press_on_a_terminal_block_starts_no_app_text_selection() {
        use crate::elements::{TerminalData, TerminalLine};

        let app = AppContext::default();
        let (copied, on_copy) = copy_sink();
        let selection = Rc::new(RefCell::new(TranscriptSelection::default()));
        let terminal = TerminalData::new(
            "terminal",
            vec![
                TerminalLine::output("alpha line"),
                TerminalLine::output("beta line"),
            ],
        );
        let mut view = ChatView::new()
            .with_messages(vec![
                ChatMessage::new(ChatRole::Assistant, vec![ChatFragment::text("prose above")]),
                ChatMessage::new(ChatRole::Tool, vec![ChatFragment::terminal(terminal)]),
                ChatMessage::new(ChatRole::Assistant, vec![ChatFragment::text("prose below")]),
            ])
            .with_transcript_selection(selection.clone())
            .with_on_copy_terminal(Some(on_copy));

        let commands = paint(&mut view, vec2f(600.0, 520.0), &app);
        let terminal_line = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { origin, text, .. } if text == "alpha line" => {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the terminal block draws its output");
        let press = terminal_line + vec2f(2.0, 6.0);

        // A press on the terminal's own text area is the terminal's gesture:
        // the app selection would otherwise snap to the nearest prose row and
        // drag a highlight across a surface that owns its own cursor.
        let mut ctx = crate::elements::EventContext;
        view.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: press,
                button: 0,
            },
            &mut ctx,
            &app,
        );
        assert!(
            !selection.borrow().has_selection(),
            "the app selection is not started over terminal output"
        );

        // A drag that stays over the terminal block copies nothing and paints
        // no app highlight over it.
        for event in [
            DispatchedEvent::MouseMove {
                position: press + vec2f(120.0, 0.0),
            },
            DispatchedEvent::MouseUp {
                position: press + vec2f(120.0, 0.0),
                button: 0,
            },
        ] {
            view.dispatch_event(&event, &mut ctx, &app);
        }
        assert!(
            copied.borrow().is_empty(),
            "a terminal drag is not an app text copy: {copied:?}"
        );
        assert!(
            !selection.borrow().has_selection(),
            "and leaves no app selection behind"
        );

        let commands = paint(&mut view, vec2f(600.0, 520.0), &app);
        let band = crate::elements::accent::highlight_band(&app);
        let highlights_over_terminal = commands
            .iter()
            .filter(|command| {
                matches!(
                    command,
                    RenderCommand::FillRect { rect, color, .. }
                        if *color == band
                            && rect.max_y() >= terminal_line.y
                            && rect.min_y() <= terminal_line.y + 20.0
                )
            })
            .count();
        assert_eq!(
            highlights_over_terminal, 0,
            "no app selection band is painted over the terminal block"
        );
    }

    #[test]
    fn a_press_outside_the_transcript_puts_the_highlight_away() {
        let app = AppContext::default();
        let selection = Rc::new(RefCell::new(TranscriptSelection::default()));
        let (_, on_copy) = copy_sink();
        let mut view = ChatView::new()
            .with_messages(two_messages())
            .with_transcript_selection(selection.clone())
            .with_on_copy_terminal(Some(on_copy));

        paint(&mut view, vec2f(600.0, 480.0), &app);
        let recording = view.text_recording.borrow().clone();
        let first = &recording.lines[0];
        let last = recording.lines.last().unwrap();
        let start = vec2f(first.left + 1.0, first.top + first.height / 2.0);
        let end = vec2f(last.left + 400.0, last.top + last.height / 2.0);
        drag(&mut view, start, end, &app);
        assert!(selection.borrow().has_selection());

        // A press on the composer band is not a text gesture.
        let mut ctx = crate::elements::EventContext;
        view.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: vec2f(300.0, 470.0),
                button: 0,
            },
            &mut ctx,
            &app,
        );
        assert!(!selection.borrow().has_selection());
    }

    /// A drag over recorded prose also covers the inline chip text inside it:
    /// the chip is part of the paragraph's recorded run, not a dead zone.
    #[test]
    fn a_drag_covers_inline_chip_text_and_bold_prose() {
        let app = AppContext::default();
        let (copied, on_copy) = copy_sink();
        let selection = Rc::new(RefCell::new(TranscriptSelection::default()));
        let mut view = ChatView::new()
            .with_messages(vec![ChatMessage::from_markdown(
                ChatRole::Assistant,
                "Drag across this **bold** sentence and its `inline chip` text, then release.",
            )])
            .with_transcript_selection(selection.clone())
            .with_on_copy_terminal(Some(on_copy));

        paint(&mut view, vec2f(700.0, 480.0), &app);
        let recording = view.text_recording.borrow().clone();
        let line = recording.lines.first().expect("the paragraph is recorded");
        let start = vec2f(line.left + 1.0, line.top + line.height / 2.0);
        let end = vec2f(line.left + 600.0, line.top + line.height / 2.0);
        drag(&mut view, start, end, &app);

        let copied = copied.borrow();
        assert_eq!(copied.len(), 1, "the release copies once");
        assert!(
            copied[0].contains("bold") && copied[0].contains("inline chip"),
            "the drag covers both the bold prose and the inline chip: {:?}",
            copied[0]
        );
        assert!(selection.borrow().has_selection());
    }

    /// Keyboard selection: a click leaves the caret, Shift+End selects from
    /// it, Shift+Left/Right walk the end, and Cmd/Ctrl+C puts the selected
    /// text on the same clipboard path a drag uses without dropping the
    /// highlight.
    #[test]
    fn shift_arrows_select_and_cmd_c_copies_without_clearing_the_highlight() {
        let app = AppContext::default();
        let (copied, on_copy) = copy_sink();
        let selection = Rc::new(RefCell::new(TranscriptSelection::default()));
        let mut view = ChatView::new()
            .with_messages(two_messages())
            .with_transcript_selection(selection.clone())
            .with_on_copy_terminal(Some(on_copy));

        paint(&mut view, vec2f(600.0, 480.0), &app);
        let recording = view.text_recording.borrow().clone();
        let line = &recording.lines[0];
        let caret = vec2f(line.left + 1.0, line.top + line.height / 2.0);

        // A plain click copies nothing but leaves the caret where it landed.
        let mut ctx = crate::elements::EventContext;
        for event in [
            DispatchedEvent::MouseDown {
                position: caret,
                button: 0,
            },
            DispatchedEvent::MouseUp {
                position: caret,
                button: 0,
            },
        ] {
            view.dispatch_event(&event, &mut ctx, &app);
        }
        assert!(!selection.borrow().has_selection());
        assert!(copied.borrow().is_empty());

        // Shift+End extends from that caret to the row's end.
        let shift = ModifiersState {
            shift: true,
            ..Default::default()
        };
        view.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "End".to_string(),
                modifiers: shift,
            },
            &mut ctx,
            &app,
        );
        assert!(
            selection.borrow().has_selection(),
            "Shift+End starts and extends a keyboard selection"
        );
        let selected = selection
            .borrow()
            .selected_text()
            .expect("the keyboard selection covers text");
        assert_eq!(
            selected, "alpha beta",
            "the click caret is the anchor and End is the new end"
        );

        // Cmd/Ctrl+C copies through the same handler as the drag release and
        // leaves the highlight in place.
        view.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "c".to_string(),
                modifiers: ModifiersState {
                    command: true,
                    ..Default::default()
                },
            },
            &mut ctx,
            &app,
        );
        assert_eq!(*copied.borrow(), vec![selected.clone()]);
        assert!(
            selection.borrow().has_selection(),
            "copying from the keyboard keeps the selection highlighted"
        );

        // Shift+Left pulls the end back one character without dropping the
        // anchor: the key path extends, it does not start over.
        view.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "ArrowLeft".to_string(),
                modifiers: shift,
            },
            &mut ctx,
            &app,
        );
        assert_eq!(
            selection.borrow().selected_text().as_deref(),
            Some("alpha bet"),
            "Shift+Left moves the selection end"
        );

        // A press outside the transcript clears the highlight.
        view.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: vec2f(300.0, 470.0),
                button: 0,
            },
            &mut ctx,
            &app,
        );
        assert!(!selection.borrow().has_selection());
    }

    /// The transcript's key handling must not turn a link into selection-only:
    /// a click on the link still reaches its own action target.
    #[test]
    fn a_link_click_still_opens_with_transcript_selection_wired() {
        let app = AppContext::default();
        let fired = Rc::new(RefCell::new(Vec::<ChatAction>::new()));
        let recorder = fired.clone();
        let selection = Rc::new(RefCell::new(TranscriptSelection::default()));
        let mut view = ChatView::new()
            .with_messages(vec![ChatMessage::from_markdown(
                ChatRole::Assistant,
                "see [Goble](https://goble.dev) for details",
            )])
            .with_transcript_selection(selection.clone())
            .with_on_action(move |action| recorder.borrow_mut().push(action));

        let commands = paint(&mut view, vec2f(600.0, 480.0), &app);
        let origin = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { origin, text, .. } if text == "Goble" => Some(*origin),
                _ => None,
            })
            .expect("the link is painted as its own run");
        let mut ctx = crate::elements::EventContext;
        for event in [
            DispatchedEvent::MouseDown {
                position: origin + vec2f(2.0, 4.0),
                button: 0,
            },
            DispatchedEvent::MouseUp {
                position: origin + vec2f(2.0, 4.0),
                button: 0,
            },
        ] {
            view.dispatch_event(&event, &mut ctx, &app);
        }
        assert_eq!(
            *fired.borrow(),
            vec![ChatAction::OpenUrl("https://goble.dev".to_string())],
            "a click on the link is still the link's own action"
        );
        assert!(!selection.borrow().has_selection());
    }

    /// A drag parked at the transcript's bottom edge keeps scrolling while
    /// the pointer rests there, and the selection grows from the press anchor
    /// through the rows that scroll into view.
    #[test]
    fn a_drag_at_the_bottom_edge_autoscrolls_and_extends_the_selection() {
        let app = AppContext::default();
        let (copied, on_copy) = copy_sink();
        let selection = Rc::new(RefCell::new(TranscriptSelection::default()));
        let scroll = Rc::new(RefCell::new(crate::elements::ScrollState::following()));
        let messages: Vec<ChatMessage> = (0..30)
            .map(|index| {
                ChatMessage::new(
                    ChatRole::Assistant,
                    vec![ChatFragment::text(format!(
                        "autoscroll marker line {index}: this row is long enough to fill the width"
                    ))],
                )
            })
            .collect();
        let mut view = ChatView::new()
            .without_composer()
            .with_messages(messages)
            .with_scroll_state(scroll.clone())
            .with_transcript_selection(selection.clone())
            .with_on_copy_terminal(Some(on_copy));

        paint(&mut view, vec2f(600.0, 280.0), &app);
        // Start at the top so the drag has somewhere to travel.
        scroll.borrow_mut().scroll_by(-100_000.0);
        paint(&mut view, vec2f(600.0, 280.0), &app);
        let viewport = view
            .transcript_viewport
            .borrow()
            .expect("the transcript painted its viewport");
        let recording = view.text_recording.borrow().clone();
        let first = recording
            .lines
            .iter()
            .find(|line| line.top >= viewport.min_y() - 1.0)
            .expect("a row starts at the top of the transcript");
        let start = vec2f(first.left + 2.0, first.top + first.height / 2.0);
        let bottom = vec2f(first.left + 40.0, viewport.max_y() - 1.0);

        let mut ctx = crate::elements::EventContext;
        view.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: start,
                button: 0,
            },
            &mut ctx,
            &app,
        );
        view.dispatch_event(
            &DispatchedEvent::MouseMove { position: bottom },
            &mut ctx,
            &app,
        );
        assert!(
            selection.borrow().is_dragging(),
            "the press over the first row starts the drag"
        );
        let parked = scroll.borrow().offset();

        // No further pointer events: the frames alone must keep the scroll
        // moving and the selection growing.
        for _ in 0..20 {
            paint(&mut view, vec2f(600.0, 280.0), &app);
        }
        assert!(
            scroll.borrow().offset() > parked + 100.0,
            "the drag scrolls while the pointer rests at the bottom edge"
        );

        view.dispatch_event(
            &DispatchedEvent::MouseUp {
                position: bottom,
                button: 0,
            },
            &mut ctx,
            &app,
        );
        let copied = copied.borrow();
        assert_eq!(copied.len(), 1, "the release copies once");
        assert!(
            copied[0].contains("line 0"),
            "the selection starts at the press anchor: {:?}",
            copied[0]
        );
        assert!(
            copied[0].contains("line 10") || copied[0].contains("line 20"),
            "autoscroll pulls the later rows into the selection: {:?}",
            copied[0]
        );
        assert!(selection.borrow().has_selection());
    }

    /// The app rebuilds the view every frame and reuses rows through the app's
    /// row cache.

    /// The app rebuilds the view every frame and reuses rows through the app's
    /// row cache. A cached row must keep recording into the recording its
    /// current view paints into; otherwise the first frame fills the cache and
    /// every later frame records nothing, which is the regression that made a
    /// drag over the transcript select nothing.
    #[test]
    fn a_cached_row_records_into_the_frame_that_paints_it() {
        let app = AppContext::default();
        let cache = Rc::new(RefCell::new(crate::elements::ChatRowCache::default()));
        let selection = Rc::new(RefCell::new(TranscriptSelection::default()));
        let messages = two_messages();

        // Frame one: the rows are built and cached while the first view's
        // recording is current.
        let mut first = ChatView::new()
            .with_messages(messages.clone())
            .with_transcript_selection(selection.clone())
            .with_row_cache(cache.clone());
        paint(&mut first, vec2f(600.0, 480.0), &app);
        assert!(!first.text_recording.borrow().is_empty());

        // Frame two: a fresh view paints the same cached rows. Its own
        // recording is the one a press will read.
        let mut second = ChatView::new()
            .with_messages(messages)
            .with_transcript_selection(selection.clone())
            .with_row_cache(cache.clone());
        paint(&mut second, vec2f(600.0, 480.0), &app);
        let recording = second.text_recording.borrow().clone();
        assert!(
            !recording.is_empty(),
            "a reused row still records into the painting frame"
        );
    }

    #[test]
    fn a_bulleted_reply_wraps_inside_the_pane_at_every_width() {
        use crate::elements::chat_content::ListItem;
        use crate::platform::text_atlas::advance_width;
        use crate::render::RenderCommand;
        use crate::test_util::render_element;

        let app = AppContext::default();
        let items = ["Agents", "Teams & Workflows", "MCP servers"]
            .into_iter()
            .map(|name| {
                ListItem::new(vec![ChatFragment::text(format!(
                    "{name} — create or update agents with specific prompts and tool \
                     access, then let them run on the work you describe in the \
                     conversation."
                ))])
            })
            .collect();
        let messages = vec![ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::list(items, None)],
        )];
        let mut view = ChatView::new().with_messages(messages).finish();

        let widest = |commands: &[RenderCommand]| {
            commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawText {
                        origin,
                        text,
                        font_size,
                        font_weight,
                        font_family,
                        font_italic,
                        max_width,
                        ..
                    } => {
                        let advance = advance_width(
                            text,
                            *font_size,
                            *font_weight,
                            *font_family,
                            *font_italic,
                        );
                        Some(origin.x + advance.min(*max_width))
                    }
                    _ => None,
                })
                .fold(0.0f32, f32::max)
        };

        // A wide frame first, then a series of shrinks: a cached tree would
        // keep the wide run's lines and draw them past the new edge.
        let _ = render_element(&mut view, vec2f(900.0, 600.0), &app);
        for width in [600.0, 400.0, 260.0, 180.0] {
            let commands = render_element(&mut view, vec2f(width, 600.0), &app);
            let marker = commands.iter().any(|command| {
                matches!(
                    command,
                    RenderCommand::DrawText { text, .. } if text == "• "
                )
            });
            assert!(
                marker,
                "the reply is drawn as a list in a {width}-wide pane"
            );
            let ink = widest(&commands);
            assert!(
                ink <= width + 0.5,
                "the list's ink ends at {ink} in a {width}-wide pane"
            );
        }
    }
}

/// Grok Build's sticky turn: the latest user message pins to the transcript's
/// top edge while its own bubble has scrolled above it, and stays for the whole
/// turn that bubble opens — through every reply and tool row — until the next
/// user prompt reaches that edge. Only the latest user message ever pins, and
/// the pinned row is the user's own prompt band: the same grey fill, the same
/// `❯` marker and the same 14 px line as the bubble it names.

/// The in-chat notice surfaces — the queued prompt band, the failed-turn block
/// and the footer pills — draw DSH's type at defaults: the queued prompt is the
/// user's own 14 / 22 line over a 13 / 24 label, the failure title is 13 / 20
/// semibold in the error ink over a 13 / 20 quiet reason, and the usage pill is
/// a 12 / 20 quiet label with a 14 px glyph in DSH's 28 px pill.
#[test]
fn the_notice_surfaces_draw_dsh_type() {
    use crate::elements::chat_typography;
    use crate::render::RenderCommand;
    use crate::test_util::render_element;
    use goble_core::llm::TokenUsage;

    let app = AppContext::default();
    let messages = vec![ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text("Partial answer")],
    )];
    let mut view = ChatView::new()
        .with_messages(messages)
        .with_queued_messages(vec!["run the tests".to_string()])
        .with_turn_error(Some("Incorrect API key provided".to_string()))
        .with_usage(TokenUsage {
            input: 400,
            cached: Some(100),
            output: 90,
        })
        .finish();
    let commands = render_chat_with_layer(&mut view, vec2f(600.0, 900.0), &app);

    let run = |prefix: &str| {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    text,
                    font_size,
                    line_height,
                    color,
                    font_weight,
                    font_family,
                    ..
                } if text.starts_with(prefix) => {
                    Some((*font_size, *line_height, *color, *font_weight, *font_family))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("the run {prefix:?} is drawn"))
    };

    // The queued card: a 13 px row, a 13 px header and the 12 px sends-after
    // line. The card's own ink is the text colour, its explanation muted.
    let prompt = run("run the tests");
    assert_eq!(prompt.0, 13.0, "the queued row is the process tier");
    assert!(
        (prompt.1 - 1.35).abs() < 1e-5,
        "the queued row is a single 13 / 18 line, got {}",
        prompt.1
    );
    assert_eq!(prompt.2, app.theme.color(ColorToken::Text));
    let header = run("Queued Messages");
    assert_eq!(header.0, 13.0, "the queued header is the process tier");
    assert_eq!(header.2, app.theme.color(ColorToken::Text));
    let explanation = run("Sends after agent finishes working");
    assert_eq!(explanation.0, 12.0);
    assert_eq!(explanation.2, app.theme.color(ColorToken::Muted));

    // The failed turn: 13 / 20 semibold error title, 13 / 20 quiet reason.
    let title = run("Agent turn failed");
    assert_eq!(title.0, 13.0);
    assert!((title.1 - chat_typography::ROW_TIGHT_LH).abs() < 1e-5);
    assert_eq!(title.2, app.theme.color(ColorToken::Error));
    assert_eq!(title.3, crate::platform::text_atlas::FontWeight::SemiBold);
    let reason = run("Incorrect API key provided");
    assert_eq!(reason.0, 13.0);
    assert!((reason.1 - chat_typography::ROW_TIGHT_LH).abs() < 1e-5);
    assert_eq!(reason.2, app.theme.color(ColorToken::Muted));

    // The usage pill: a 12 / 20 value and a 14 px glyph in a 28 px pill.
    let label = run("390 tok");
    assert_eq!(label.0, 12.0);
    assert!((label.1 - chat_typography::PILL_LH).abs() < 1e-5);
    assert_eq!(label.2, app.theme.color(ColorToken::Muted));
    let icons: Vec<f32> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawIcon { name, size, .. } if name == "database" => Some(*size),
            _ => None,
        })
        .collect();
    assert!(
        icons.iter().any(|size| (*size - 14.0).abs() < 1e-5),
        "the usage pill's glyph is 14 px, got {icons:?}"
    );
}

// ---- Per-pane content lane: the content column, the full-width header ------

/// A stand-in for the pane's header overlay in the lane tests: it takes the
/// whole width it is given and paints it in `color`, `height` tall.
struct ProbeHeader {
    height: f32,
    color: crate::color::ColorU,
    size: Option<Vector2F>,
    origin: Option<crate::elements::Point>,
}

impl Element for ProbeHeader {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        let size = vec2f(constraint.max.x, self.height);
        self.size = Some(size);
        size
    }

    fn paint(
        &mut self,
        origin: Vector2F,
        ctx: &mut crate::elements::PaintContext,
        _app: &AppContext,
    ) {
        self.origin = Some(crate::elements::Point::from_vec2f(
            origin,
            Default::default(),
        ));
        let size = self.size.unwrap_or(Vector2F::zero());
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.fill_rect(
                crate::geometry::rectf(origin.x, origin.y, size.x, size.y),
                self.color,
            );
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<crate::elements::Point> {
        self.origin
    }
}

/// A chat view wired to the per-pane content lane, over one message, with its
/// drag gestures recorded. `header` is the pane's own topbar overlay, if any.
fn laned_view_with_header(
    preference: Option<f32>,
    header: Option<Box<dyn Element>>,
) -> (
    Box<dyn Element>,
    Rc<std::cell::RefCell<Vec<(f32, crate::elements::LaneEdge, f32, f32)>>>,
) {
    let starts: Rc<std::cell::RefCell<Vec<(f32, crate::elements::LaneEdge, f32, f32)>>> =
        Rc::new(std::cell::RefCell::new(Vec::new()));
    let recorded = Rc::clone(&starts);
    let mut view = ChatView::new()
        .with_messages(vec![ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text("Hi")],
        )])
        .with_content_lane(
            preference,
            false,
            None,
            Rc::new(std::cell::RefCell::new(
                move |pointer_x: f32, edge, base_width: f32, column: f32| {
                    recorded
                        .borrow_mut()
                        .push((pointer_x, edge, base_width, column));
                },
            )),
            Rc::new(std::cell::RefCell::new(|_x: f32| {})),
            Rc::new(std::cell::RefCell::new(|| {})),
        );
    if let Some(header) = header {
        view = view.with_header(header);
    }
    (view.finish(), starts)
}

fn laned_view(
    preference: Option<f32>,
) -> (
    Box<dyn Element>,
    Rc<std::cell::RefCell<Vec<(f32, crate::elements::LaneEdge, f32, f32)>>>,
) {
    laned_view_with_header(preference, None)
}

/// The view's content column: the widest `Bg` fill the lane paints the content
/// in. (The view's other backgrounds are `Surface`/raised.)
fn view_content_column(commands: &[crate::render::RenderCommand], app: &AppContext) -> RectF {
    use crate::render::RenderCommand;
    let content = app.theme.color(ColorToken::ContentBg);
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. } if *color == content => Some(*rect),
            _ => None,
        })
        .max_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())))
        .expect("the lane paints the content column")
}

/// The lane meters the content against the width the view is given: the ratio
/// column on a wide view, full width on a narrow one.
#[test]
fn the_chat_content_is_centred_in_the_width_the_view_is_given() {
    use crate::test_util::render_element;

    let app = AppContext::default();
    let (mut wide, _starts) = laned_view(None);
    let commands = render_element(&mut wide, vec2f(1600.0, 900.0), &app);
    let column = view_content_column(&commands, &app);
    assert!(
        (column.width() - 920.0).abs() < 0.5,
        "64% of 1600 clamps to the 920 ceiling: {column:?}"
    );
    assert!(
        (column.min_x() - 340.0).abs() < 0.5,
        "the column is centred: {column:?}"
    );

    let (mut narrow, _starts) = laned_view(None);
    let commands = render_element(&mut narrow, vec2f(800.0, 900.0), &app);
    let column = view_content_column(&commands, &app);
    assert!(
        (column.width() - 800.0).abs() < 0.5 && (column.min_x() - 0.0).abs() < 0.5,
        "under 856 the lane is a full-width pass-through: {column:?}"
    );
}

/// The pane header is an overlay at the full pane width and does NOT resize
/// with the content lane: the content column is capped and centred under it,
/// and the lane's draggable edges start below the header band, so a press on
/// the header stays the header's own gesture.
#[test]
fn the_pane_header_spans_the_full_width_over_the_centred_content() {
    use crate::elements::LaneEdge;
    use crate::event::DispatchedEvent;
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let header = ProbeHeader {
        height: 36.0,
        color: app.theme.color(ColorToken::Surface),
        size: None,
        origin: None,
    }
    .finish();
    let (mut view, starts) = laned_view_with_header(None, Some(header));
    let commands = render_element(&mut view, vec2f(1600.0, 900.0), &app);

    // The header: a full-width, 36-tall Surface band at the top of the view.
    let surface = app.theme.color(ColorToken::Surface);
    let band = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == surface
                    && (rect.height() - 36.0).abs() < 0.5
                    && (rect.min_x() - 0.0).abs() < 0.5 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the header band is painted");
    assert!(
        (band.width() - 1600.0).abs() < 0.5,
        "the pane header spans the whole pane, not the lane column: {band:?}"
    );
    let column = view_content_column(&commands, &app);
    assert!(
        (column.width() - 920.0).abs() < 0.5 && (column.min_x() - 340.0).abs() < 0.5,
        "the content is still the centred column: {column:?}"
    );

    // The lane's right strip: 24 px outside the column's right edge.
    let strip_x = 340.0 + 920.0 + 24.0 + 5.0;
    let mut ctx = crate::elements::EventContext::default();
    let press = |y: f32| DispatchedEvent::MouseDown {
        position: vec2f(strip_x, y),
        button: 0,
    };
    assert!(
        !view.dispatch_event(&press(10.0), &mut ctx, &app),
        "a press on the pane header band is not a lane drag"
    );
    assert!(
        starts.borrow().is_empty(),
        "no drag starts over the header: {:?}",
        starts.borrow()
    );
    assert!(
        view.dispatch_event(&press(100.0), &mut ctx, &app),
        "under the header the strip grabs the press"
    );
    assert_eq!(
        *starts.borrow(),
        vec![(strip_x, LaneEdge::Right, 920.0, 1600.0)]
    );
}

/// A committed per-pane preference lays that view's content out at its width;
/// a preference cannot activate a narrow view.
#[test]
fn a_committed_lane_preference_lays_the_content_at_that_width() {
    use crate::test_util::render_element;

    let app = AppContext::default();
    let (mut wide, _starts) = laned_view(Some(1000.0));
    let commands = render_element(&mut wide, vec2f(1600.0, 900.0), &app);
    let column = view_content_column(&commands, &app);
    assert!(
        (column.width() - 1000.0).abs() < 0.5 && (column.min_x() - 300.0).abs() < 0.5,
        "the preference wins over the ratio: {column:?}"
    );

    let (mut narrow, _starts) = laned_view(Some(1000.0));
    let commands = render_element(&mut narrow, vec2f(800.0, 900.0), &app);
    let column = view_content_column(&commands, &app);
    assert!(
        (column.width() - 800.0).abs() < 0.5,
        "a preference cannot activate a narrow lane: {column:?}"
    );
}

/// The pane's chrome band spans the pane while the cards inside it are bounded
/// to the conversation column: the work dock's band is a full-width square
/// `Surface` band under the header, and its announcement cards start and end at
/// the lane the transcript under them is centred in.
#[test]
fn the_work_dock_band_spans_the_pane_while_its_cards_are_lane_bounded() {
    use crate::elements::chat_content::{WorkDock, WorkGroup, WorkRow, WorkSection};
    use crate::elements::{chat_typography, lane_column};
    use crate::geometry::RectF;
    use crate::render::RenderCommand;
    use crate::test_util::render_element;
    use std::cell::RefCell;
    use std::rc::Rc;

    let app = AppContext::default();
    let width = 1600.0;
    let groups = vec![WorkGroup::new(
        WorkSection::Subagents,
        vec![WorkRow::new("c1", "Subagent", "Audit the migration").spinning(true)],
        true,
    )];
    // The dock bounds its cards to the view's lane; the band itself stays the
    // full pane width.
    let dock = WorkDock::new(groups).with_content_lane(None).finish();
    let header = ProbeHeader {
        height: 36.0,
        color: app.theme.color(ColorToken::Surface),
        size: None,
        origin: None,
    }
    .finish();
    let mut view = ChatView::new()
        .with_messages(vec![ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text("Hi")],
        )])
        .with_header(header)
        .with_work_dock(Some(dock))
        .with_content_lane(
            None,
            false,
            None,
            Rc::new(RefCell::new(
                |pointer_x: f32, edge: crate::elements::LaneEdge, base: f32, column: f32| {
                    let _ = (pointer_x, edge, base, column);
                },
            )),
            Rc::new(RefCell::new(|_: f32| {})),
            Rc::new(RefCell::new(|| {})),
        )
        .finish();
    let commands = render_element(&mut view, vec2f(width, 900.0), &app);

    // The band: square, full pane width, directly under the header.
    let surface = app.theme.color(ColorToken::Surface);
    let band = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == surface
                && *corner_radius == 0.0
                && rect.height() > 40.0
                && rect.min_y() >= 35.0 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the dock paints its full-width band");
    assert_eq!(
        band.min_x(),
        0.0,
        "the band reaches the pane's edge: {band:?}"
    );
    assert_eq!(band.max_x(), width, "and its other edge: {band:?}");
    assert_eq!(band.width(), width);
    assert!(
        (band.min_y() - 36.0).abs() < 0.5,
        "the band starts where the header ends: {band:?}"
    );

    // The cards: the lane column, inset by the band's own padding.
    let radius = chat_typography::announcement_radius(&app);
    let cards: Vec<RectF> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::StrokeRect {
                rect,
                corner_radius,
                ..
            } if (*corner_radius - radius).abs() < 0.01 => Some(*rect),
            _ => None,
        })
        .collect();
    assert!(!cards.is_empty(), "the dock draws its announcement card");
    let (gutter, lane) = lane_column(width, None);
    let md = app.theme.spacing_px(crate::theme::SpacingToken::Md);
    for card in &cards {
        assert!(
            (card.min_x() - (gutter + md)).abs() < 0.5,
            "the card starts at the lane's inset edge: {card:?} vs gutter {gutter}"
        );
        assert!(
            (card.max_x() - (gutter + lane - md)).abs() < 0.5,
            "and ends at the lane's other edge: {card:?}"
        );
    }
    // The transcript's own column is the same lane: the chrome lines up with
    // the conversation under it.
    let column = view_content_column(&commands, &app);
    assert!(
        (column.min_x() - gutter).abs() < 0.5 && (column.width() - lane).abs() < 0.5,
        "the conversation column is the lane the cards use: {column:?} vs {gutter}/{lane}"
    );
    let band_centre = (band.min_x() + band.max_x()) / 2.0;
    let card_centre = (cards[0].min_x() + cards[0].max_x()) / 2.0;
    assert!(
        (band_centre - card_centre).abs() < 0.5,
        "the bounded cards are centred in the band: {card_centre} vs {band_centre}"
    );
}

/// The adjustable conversation column is the darker `Bg` token while the pane
/// around it keeps its `Surface`: the lane reads as a distinct darker column
/// (the pane card and gutters are the app's `Surface` behind the view).
#[test]
fn the_lane_column_paints_the_one_surface() {
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let (mut view, _starts) = laned_view(None);
    let commands = render_element(&mut view, vec2f(1600.0, 900.0), &app);

    let bg = app.theme.color(ColorToken::ContentBg);
    let column = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. } if *color == bg => Some(*rect),
            _ => None,
        })
        .max_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())))
        .expect("the lane paints its content column");
    assert_eq!(
        (column.width(), column.min_x()),
        (920.0, 340.0),
        "the content column is the centred lane: {column:?}"
    );
    assert_eq!(
        bg,
        app.theme.color(ColorToken::ContentBg),
        "the lane paints the content material"
    );
}

/// The closing cards follow the final answer: Worked for … (collapsed) →
/// final answer → files-changed card, in both interface layouts.
#[test]
fn the_changed_files_card_closes_the_turn_after_the_final_answer() {
    use crate::elements::chat_content::ToolCall;
    use crate::render::RenderCommand;
    use crate::test_util::render_element;
    use goble_core::harness::ToolCallStatus;

    let app = AppContext::default();
    let diff = "--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,2 +1,4 @@\n one\n-two\n+two\n+three\n+four\n";
    let work = ChatMessage::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![ToolCall {
            id: "p1".to_string(),
            name: "update_plan".to_string(),
            arguments: r#"{"explanation":"Ship the plan card","plan":[{"step":"Write it","status":"completed"}]}"#.to_string(),
            status: ToolCallStatus::Finished,
            result: None,
            diff: None,
            auto_approved_sensitive: false,
        }, ToolCall {
            id: "c1".to_string(),
            name: "edit_file".to_string(),
            arguments: r#"{"path":"src/a.rs"}"#.to_string(),
            status: ToolCallStatus::Finished,
            result: None,
            diff: Some(diff.to_string()),
            auto_approved_sensitive: false,
        }])
        .with_work_run(
            "Edited 1 file.",
            Some("2026-01-01T00:00:00Z".to_string()),
            Some("2026-01-01T00:00:05Z".to_string()),
        );
    let answer = ChatMessage::from_markdown(ChatRole::Assistant, "The release notes are updated.");
    for knowledge_work in [false, true] {
        let mut view = ChatView::new()
            .with_messages(vec![work.clone(), answer.clone()])
            .with_knowledge_work(knowledge_work)
            .with_on_review_changes(|| {})
            .finish();
        let commands = render_element(&mut view, vec2f(700.0, 800.0), &app);
        let y = |needle: &str| {
            commands.iter().find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == needle => Some(origin.y),
                _ => None,
            })
        };
        let parent = if knowledge_work {
            "Edited 1 file."
        } else {
            "Worked for 5s"
        };
        let worked = y(parent).expect("the collapsed run row");
        let answer_y = y("The release notes are updated.").expect("the final answer");
        let card = y("1 file changed").expect("the changed-files card");
        let plan = y("Ship the plan card").expect("the plan card");
        assert!(
            worked < answer_y && answer_y < plan && plan < card,
            "order is Worked for < answer < plan < files card: {worked} {answer_y} {plan} {card}"
        );
    }
}

/// The completed turn's changed-files card: real per-call diff counts, a
/// disclosure that reveals the file rows, a Review action that reaches the app,
/// and no card at all for a turn that changed nothing.
#[test]
fn a_completed_turn_shows_its_changed_files_and_review_action() {
    use crate::elements::chat_content::ToolCall;
    use crate::event::DispatchedEvent;
    use crate::render::RenderCommand;
    use crate::test_util::render_element;
    use goble_core::harness::ToolCallStatus;

    let app = AppContext::default();
    let diff = "--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,2 +1,4 @@\n one\n-two\n+two\n+three\n+four\n";
    let message = ChatMessage::new(ChatRole::Assistant, vec![ChatFragment::text("done")])
        .with_tool_calls(vec![ToolCall {
            id: "c1".to_string(),
            name: "edit_file".to_string(),
            arguments: r#"{"path":"src/a.rs"}"#.to_string(),
            status: ToolCallStatus::Finished,
            result: None,
            diff: Some(diff.to_string()),
            auto_approved_sensitive: false,
        }]);
    let summary = crate::elements::chat_content::changed_files_for_message(&message)
        .expect("the diff makes a summary");
    assert_eq!((summary.added(), summary.removed()), (3, 1), "{summary:?}");
    let open = Rc::new(RefCell::new(false));
    let reviewed = Rc::new(RefCell::new(0usize));
    let reviewed_cb = reviewed.clone();
    let opened = Rc::new(RefCell::new(String::new()));
    let opened_cb = opened.clone();
    let mut view = ChatView::new()
        .with_messages(vec![message])
        .with_changed_files_open(open.clone())
        .with_on_review_changes(move || *reviewed_cb.borrow_mut() += 1)
        .with_on_open_changed_file(move |path| *opened_cb.borrow_mut() = path)
        .finish();
    let commands = render_element(&mut view, vec2f(700.0, 800.0), &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    // S: the collapsed card is a count header, not a file tile.
    for needle in ["1 file changed", "+3", "-1", "Review"] {
        assert!(
            texts.iter().any(|text| *text == needle),
            "the card shows {needle:?}: {texts:?}"
        );
    }
    assert!(
        !texts.iter().any(|text| *text == "a.rs"),
        "the row stays folded until the header is clicked: {texts:?}"
    );
    assert!(
        !texts.iter().any(|text| *text == "src/a.rs"),
        "the rows stay folded until the disclosure is opened: {texts:?}"
    );

    let review = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. } if text == "Review" => Some(*origin),
            _ => None,
        })
        .expect("the Review action is drawn");
    let mut ctx = crate::elements::EventContext::default();
    for event in [
        DispatchedEvent::MouseDown {
            position: review + vec2f(6.0, 6.0),
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: review + vec2f(6.0, 6.0),
            button: 0,
        },
    ] {
        view.dispatch_event(&event, &mut ctx, &app);
    }
    assert_eq!(*reviewed.borrow(), 1, "Review opens the diff pane");

    *open.borrow_mut() = true;
    let commands = render_element(&mut view, vec2f(700.0, 800.0), &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        texts.iter().any(|text| *text == "a.rs") && texts.iter().any(|text| *text == "src"),
        "opening the card reveals the file row's name and directory: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| *text == "+3") && texts.iter().any(|text| *text == "-1"),
        "the row carries its own counts: {texts:?}"
    );
    let file = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. } if text == "a.rs" => Some(*origin),
            _ => None,
        })
        .expect("the file row");
    for event in [
        DispatchedEvent::MouseDown {
            position: file + vec2f(6.0, 4.0),
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: file + vec2f(6.0, 4.0),
            button: 0,
        },
    ] {
        view.dispatch_event(&event, &mut ctx, &app);
    }
    assert_eq!(
        *opened.borrow(),
        "src/a.rs",
        "the file row opens the file itself, not Review"
    );
    assert_eq!(*reviewed.borrow(), 1, "only Review opens the Review tab");

    // A turn with no recorded diff draws no card.
    let clean = ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text("nothing changed")],
    );
    let mut clean_view = ChatView::new()
        .with_messages(vec![clean])
        .with_on_review_changes(|| {})
        .finish();
    let commands = render_element(&mut clean_view, vec2f(700.0, 500.0), &app);
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. } if text.contains("file changed")
        )),
        "a clean turn has no changed-files card"
    );
}

/// DX: an artifact card closes the turn directly above "N files changed",
/// and the order is artifact (or newest-first stack) -> changed files -> the
/// footer. A turn that wrote no artifact draws only the changed-files card.
#[test]
fn the_artifact_card_sits_above_the_changed_files_card() {
    use crate::elements::chat_content::{ChatArtifact, ToolCall};
    use crate::event::DispatchedEvent;
    use crate::render::RenderCommand;
    use crate::test_util::render_element;
    use goble_core::harness::ToolCallStatus;

    fn artifact(path: &str, title: &str, preview: &str) -> ChatArtifact {
        ChatArtifact::new(path, title, preview)
    }

    fn written_turn(artifacts: Vec<ChatArtifact>) -> ChatMessage {
        let diff = "--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1 +1,2 @@\n old\n+new\n";
        ChatMessage::new(ChatRole::Assistant, vec![ChatFragment::text("done")])
            .with_tool_calls(vec![ToolCall {
                id: "c1".to_string(),
                name: "write_file".to_string(),
                arguments: r#"{"path":"src/a.rs"}"#.to_string(),
                status: ToolCallStatus::Finished,
                result: None,
                diff: Some(diff.to_string()),
                auto_approved_sensitive: false,
            }])
            .with_artifacts(artifacts)
    }

    fn origins(commands: &[RenderCommand]) -> Vec<(String, crate::geometry::Vector2F)> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } => Some((text.clone(), *origin)),
                _ => None,
            })
            .collect()
    }

    fn y_of(origins: &[(String, crate::geometry::Vector2F)], needle: &str) -> f32 {
        origins
            .iter()
            .find(|(text, _)| text == needle)
            .map(|(_, origin)| origin.y)
            .unwrap_or_else(|| panic!("{needle:?} is drawn: {origins:?}"))
    }

    let app = AppContext::default();
    let opened = Rc::new(RefCell::new(Vec::<String>::new()));
    let opener = opened.clone();
    let mut view = ChatView::new()
        .with_messages(vec![written_turn(vec![artifact(
            "/workspace/.goble/release-notes.md",
            "Release notes",
            "The release adds inline chips and a per-turn artifact card.",
        )])])
        .with_on_review_changes(|| {})
        .with_on_open_artifact(move |path| opener.borrow_mut().push(path))
        .finish();
    let commands = render_element(&mut view, vec2f(760.0, 900.0), &app);
    let drawn = origins(&commands);
    let title = y_of(&drawn, "Release notes");
    let preview = drawn
        .iter()
        .find(|(text, _)| text.contains("inline chips"))
        .map(|(_, origin)| origin.y)
        .expect("the markdown-stripped opening draws");
    let files = y_of(&drawn, "1 file changed");
    assert!(
        title < preview,
        "the title leads the card, then the opening text: {drawn:?}"
    );
    assert!(
        preview < files,
        "the artifact card is above the changed-files card: {drawn:?}"
    );
    assert!(
        !drawn
            .iter()
            .any(|(text, _)| text.contains("goble/release-notes.md")),
        "the card names the document, not its path"
    );

    // The whole card is the open target, through the same action the Artifacts
    // list uses.
    let mut ctx = crate::elements::EventContext::default();
    for event in [
        DispatchedEvent::MouseDown {
            position: vec2f(40.0, title + 8.0),
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: vec2f(40.0, title + 8.0),
            button: 0,
        },
    ] {
        view.dispatch_event(&event, &mut ctx, &app);
    }
    assert_eq!(
        opened.borrow().as_slice(),
        ["/workspace/.goble/release-notes.md"],
        "clicking the card opens its document"
    );

    // Several artifacts stack newest first, all above the changed-files card.
    let mut stacked = ChatView::new()
        .with_messages(vec![written_turn(vec![
            artifact(
                "/workspace/.goble/newer.md",
                "Newer note",
                "The newer document opens with this sentence.",
            ),
            artifact(
                "/workspace/.goble/older.md",
                "Older note",
                "The older document opens with this sentence.",
            ),
        ])])
        .with_on_review_changes(|| {})
        .with_on_open_artifact(|_| {})
        .finish();
    let commands = render_element(&mut stacked, vec2f(760.0, 1000.0), &app);
    let drawn = origins(&commands);
    let newer = y_of(&drawn, "Newer note");
    let older = y_of(&drawn, "Older note");
    let files = y_of(&drawn, "1 file changed");
    assert!(
        newer < older && older < files,
        "multiple cards stack newest first above files-changed: {drawn:?}"
    );

    // No artifact on the turn: no card, even though the changed-files card is
    // still there.
    let mut plain = ChatView::new()
        .with_messages(vec![written_turn(Vec::new())])
        .with_on_review_changes(|| {})
        .with_on_open_artifact(|_| {})
        .finish();
    let commands = render_element(&mut plain, vec2f(760.0, 700.0), &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        texts.iter().any(|text| *text == "1 file changed"),
        "the turn still closes with its changed files: {texts:?}"
    );
    assert!(
        !texts
            .iter()
            .any(|text| *text == "Release notes" || *text == "Newer note"),
        "a turn that wrote no .goble document draws no artifact card: {texts:?}"
    );
}

/// S: the changed-files card is one collapsible header; expanding it reveals
/// every row (no four-row fold, no 60 pt tile) with the path and counts.
#[test]
fn the_changed_files_card_expands_from_its_header() {
    use crate::elements::chat_content::{ChangedFile, ChangedFiles};
    use crate::event::DispatchedEvent;
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let files = (0..6)
        .map(|index| ChangedFile {
            path: format!("src/file_{index}.rs"),
            added: (index + 1) as u64,
            removed: index as u64,
            status: if index == 0 {
                'A'
            } else if index == 5 {
                'D'
            } else {
                'M'
            },
        })
        .collect();
    let summary = ChangedFiles { files };
    let open = Rc::new(RefCell::new(false));
    let mut card = super::changed_files_card::build_changed_files_card(
        &app,
        &summary,
        open.clone(),
        Rc::new(RefCell::new(|| {})),
        Rc::new(RefCell::new(|_: String| {})),
    );
    let commands = render_element(&mut card, vec2f(700.0, 800.0), &app);
    let texts: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    for needle in ["6 files changed", "+21", "-15", "Review"] {
        assert!(
            texts.iter().any(|text| text == needle),
            "the closed card shows {needle:?}: {texts:?}"
        );
    }
    assert!(
        !texts.iter().any(|text| text == "file_0.rs"),
        "the closed card hides every row: {texts:?}"
    );
    assert!(
        !texts.iter().any(|text| text == "Show all 6 files"),
        "S removed the four-row fold control"
    );
    assert_eq!(card.size().expect("laid out").x, 700.0);

    let toggle = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. } if text == "6 files changed" => {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the header is drawn");
    let mut ctx = crate::elements::EventContext::default();
    for event in [
        DispatchedEvent::MouseDown {
            position: toggle + vec2f(4.0, 4.0),
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: toggle + vec2f(4.0, 4.0),
            button: 0,
        },
    ] {
        card.dispatch_event(&event, &mut ctx, &app);
    }
    assert!(*open.borrow(), "clicking the header opens the list");

    let mut card = super::changed_files_card::build_changed_files_card(
        &app,
        &summary,
        open.clone(),
        Rc::new(RefCell::new(|| {})),
        Rc::new(RefCell::new(|_: String| {})),
    );
    let commands = render_element(&mut card, vec2f(700.0, 800.0), &app);
    let texts: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    for row in ["file_0.rs", "file_5.rs", "src"] {
        assert!(
            texts.iter().any(|text| text == row),
            "the open card shows {row:?}: {texts:?}"
        );
    }
    assert!(
        !texts.iter().any(|text| text == "Show fewer"),
        "there is no fold footer any more: {texts:?}"
    );
}

/// A one-file card uses the file's basename as its title and never prints the
/// empty side of the change's counts (`+0` / `-0`).
#[test]
fn a_single_file_card_shows_its_count_and_skips_zero_counts() {
    use crate::elements::chat_content::{ChangedFile, ChangedFiles};
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let summary = ChangedFiles {
        files: vec![ChangedFile {
            path: "src/deep/panes.rs".to_string(),
            added: 12,
            removed: 0,
            status: 'M',
        }],
    };
    let mut card = super::changed_files_card::build_changed_files_card(
        &app,
        &summary,
        Rc::new(RefCell::new(true)),
        Rc::new(RefCell::new(|| {})),
        Rc::new(RefCell::new(|_: String| {})),
    );
    let commands = render_element(&mut card, vec2f(700.0, 800.0), &app);
    let texts: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        texts.iter().any(|text| text == "1 file changed"),
        "the single-file card is titled by its count: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == "panes.rs"),
        "the open card shows the filename: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == "+12"),
        "the header shows the added count: {texts:?}"
    );
    assert!(
        !texts.iter().any(|text| text == "-0"),
        "the empty side is omitted: {texts:?}"
    );
}

/// 763: a reader who scrolled up keeps their place while the turn streams.
/// Follow-tail applies only while the transcript is pinned to the end.
#[test]
fn follow_tail_respects_reader_scroll_up() {
    let app = AppContext::default();
    let scroll = Rc::new(RefCell::new(ScrollState::following()));
    let mut messages: Vec<ChatMessage> = (0..30)
        .map(|index| {
            ChatMessage::new(
                ChatRole::Assistant,
                vec![ChatFragment::text(format!(
                    "row {index} with enough text to wrap across a line in the transcript"
                ))],
            )
            .with_identity(format!("m{index}"), index as u64 + 1)
        })
        .collect();
    let size = vec2f(600.0, 420.0);
    {
        let mut view = ChatView::new()
            .without_composer()
            .with_messages(messages.clone())
            .with_scroll_state(scroll.clone())
            .finish();
        let _ = view.layout(
            SizeConstraint::loose(size),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        view.paint(vec2f(0.0, 0.0), &mut ctx, &app);
    }
    let bottom = scroll.borrow().offset();
    assert!(bottom > 0.0, "the fixture is taller than the viewport");
    // The reader scrolls up: following is suspended and the offset is theirs.
    scroll.borrow_mut().scroll_by(-180.0);
    let reader_offset = scroll.borrow().offset();
    assert!(!scroll.borrow().is_pinned());
    // A streaming delta arrives and the tree is rebuilt.
    messages.push(
        ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text("streamed delta")],
        )
        .with_identity("stream", 99),
    );
    {
        let mut view = ChatView::new()
            .without_composer()
            .with_messages(messages.clone())
            .with_scroll_state(scroll.clone())
            .finish();
        let _ = view.layout(
            SizeConstraint::loose(size),
            &mut LayoutContext::default(),
            &app,
        );
    }
    assert_eq!(
        scroll.borrow().offset(),
        reader_offset,
        "the reader's scrollback position is held while the turn streams"
    );
    // Returning to the end resumes following: the next delta lands at the tail.
    scroll.borrow_mut().scroll_by(10_000.0);
    assert!(scroll.borrow().is_pinned());
    messages.push(
        ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text("another delta")],
        )
        .with_identity("stream-2", 100),
    );
    {
        let mut view = ChatView::new()
            .without_composer()
            .with_messages(messages)
            .with_scroll_state(scroll.clone())
            .finish();
        let _ = view.layout(
            SizeConstraint::loose(size),
            &mut LayoutContext::default(),
            &app,
        );
    }
    assert!(
        scroll.borrow().offset() >= scroll.borrow().max_offset() - 0.5,
        "a reader at the tail follows new content"
    );
}

/// 763: prepending an older page shifts the scroll range by exactly the height
/// that arrived above, so the row the reader was on does not move.
#[test]
fn prepending_older_messages_preserves_the_reader_anchor() {
    let app = AppContext::default();
    let scroll = Rc::new(RefCell::new(ScrollState::following()));
    let older: Vec<ChatMessage> = (0..30)
        .map(|index| {
            ChatMessage::new(
                ChatRole::Assistant,
                vec![ChatFragment::text(format!(
                    "older row {index} {}",
                    "x".repeat(180)
                ))],
            )
            .with_identity(format!("old{index}"), index as u64 + 1)
        })
        .collect();
    let latest: Vec<ChatMessage> = (0..30)
        .map(|index| {
            ChatMessage::new(
                ChatRole::Assistant,
                vec![ChatFragment::text(format!(
                    "latest row {index} {}",
                    "y".repeat(180)
                ))],
            )
            .with_identity(format!("new{index}"), index as u64 + 100)
        })
        .collect();
    let size = vec2f(600.0, 420.0);
    let layout = |messages: Vec<ChatMessage>, scroll: Rc<RefCell<ScrollState>>| {
        let mut view = ChatView::new()
            .without_composer()
            .with_messages(messages)
            .with_scroll_state(scroll.clone())
            .finish();
        let _ = view.layout(
            SizeConstraint::loose(size),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        view.paint(vec2f(0.0, 0.0), &mut ctx, &app);
    };
    layout(latest.clone(), scroll.clone());
    let old_max = scroll.borrow().max_offset();
    assert!(old_max > 200.0);
    scroll.borrow_mut().scroll_by(-(old_max - 160.0));
    let anchor = scroll.borrow().offset();
    assert!(anchor > 0.0 && anchor < old_max);
    // The app loads the older page and marks the scroll state before the
    // rebuild: the next layout adds the prepended height to the offset.
    scroll.borrow_mut().begin_prepend();
    let mut all = older.clone();
    all.extend(latest.clone());
    layout(all, scroll.clone());
    let new_max = scroll.borrow().max_offset();
    let grew = new_max - old_max;
    assert!(grew > 0.0, "the older page made the content taller");
    assert!(
        (scroll.borrow().offset() - (anchor + grew)).abs() < 0.5,
        "offset shifted by the prepended height: anchor {anchor}, grew {grew}, offset {}",
        scroll.borrow().offset()
    );
}

/// 763: the top-edge sentinel offers loading, shows the in-flight state and the
/// retry after an error, and a wheel at the top asks for the next page.
#[test]
fn top_edge_sentinel_loads_older_pages_and_reports_status() {
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let messages = vec![ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text("the loaded page")],
    )];
    let texts = |status: HistoryLoadStatus, has_more: bool| -> Vec<String> {
        let mut view = ChatView::new()
            .without_composer()
            .with_messages(messages.clone())
            .with_history(has_more, status, Rc::new(RefCell::new(|| {})))
            .finish();
        render_element(&mut view, vec2f(600.0, 420.0), &app)
            .into_iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text),
                _ => None,
            })
            .collect()
    };
    let idle = texts(HistoryLoadStatus::Idle, true);
    assert!(idle.iter().any(|text| text == "Load earlier messages"));
    let loading = texts(HistoryLoadStatus::Loading, true);
    assert!(loading
        .iter()
        .any(|text| text.contains("Loading earlier messages")));
    let error = texts(HistoryLoadStatus::Error, true);
    assert!(error
        .iter()
        .any(|text| text.contains("Couldn't load earlier messages")));
    assert!(error.iter().any(|text| text == "Retry"));
    let no_more = texts(HistoryLoadStatus::Idle, false);
    assert!(
        !no_more.iter().any(|text| text.contains("earlier messages")),
        "no affordance when there is no older page: {no_more:?}"
    );

    // A wheel to the top edge fires the app's load callback.
    let loads = Rc::new(RefCell::new(0usize));
    let counter = loads.clone();
    let scroll = Rc::new(RefCell::new(ScrollState::following()));
    let messages: Vec<ChatMessage> = (0..30)
        .map(|index| {
            ChatMessage::new(
                ChatRole::Assistant,
                vec![ChatFragment::text(format!(
                    "row {index} wraps across a couple of lines {}",
                    "z".repeat(30)
                ))],
            )
            .with_identity(format!("m{index}"), index as u64 + 1)
        })
        .collect();
    let mut view = ChatView::new()
        .without_composer()
        .with_messages(messages)
        .with_scroll_state(scroll.clone())
        .with_history(
            true,
            HistoryLoadStatus::Idle,
            Rc::new(RefCell::new(move || *counter.borrow_mut() += 1)),
        )
        .finish();
    let _ = view.layout(
        SizeConstraint::loose(vec2f(600.0, 420.0)),
        &mut LayoutContext::default(),
        &app,
    );
    let mut ctx = PaintContext::new(Renderer::new());
    view.paint(vec2f(0.0, 0.0), &mut ctx, &app);
    let mut event_ctx = crate::elements::EventContext;
    view.dispatch_event(
        &crate::event::DispatchedEvent::MouseMove {
            position: vec2f(300.0, 200.0),
        },
        &mut event_ctx,
        &app,
    );
    for _ in 0..8 {
        view.dispatch_event(
            &crate::event::DispatchedEvent::Scroll {
                delta: vec2f(0.0, 2_000.0),
                precise: false,
                position: None,
            },
            &mut event_ctx,
            &app,
        );
    }
    assert_eq!(
        *loads.borrow(),
        1,
        "the wheel at the top edge asks exactly once"
    );
}

/// 764: completed turns fold as one batch row; the fold map is app-owned, so
/// the same map opens the turn again on the next frame.
#[test]
fn completed_turns_fold_into_an_app_owned_batch() {
    use crate::render::RenderCommand;

    let app = AppContext::default();
    let messages = vec![
        ChatMessage::new(ChatRole::User, vec![ChatFragment::text("first turn")])
            .with_identity("u1", 1),
        ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text("first answer")],
        )
        .with_identity("a1", 2),
        ChatMessage::new(ChatRole::User, vec![ChatFragment::text("second turn")])
            .with_identity("u2", 3),
        ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text("second answer")],
        )
        .with_identity("a2", 4),
    ];
    let turn_fold = Rc::new(RefCell::new(HashMap::from([("u1".to_string(), true)])));
    let texts = |fold: Rc<RefCell<HashMap<String, bool>>>| -> Vec<String> {
        let mut view = ChatView::new()
            .without_composer()
            .with_messages(messages.clone())
            .with_turn_fold(fold)
            .finish();
        let _ = view.layout(
            SizeConstraint::loose(vec2f(600.0, 420.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        view.paint(vec2f(0.0, 0.0), &mut ctx, &app);
        ctx.renderer
            .take()
            .map(|r| {
                r.commands()
                    .iter()
                    .filter_map(|command| match command {
                        RenderCommand::DrawText { text, .. } => Some(text.clone()),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let folded = texts(turn_fold.clone());
    assert!(folded
        .iter()
        .any(|text| text.contains("messages in this completed turn")));
    assert!(!folded.iter().any(|text| text == "first turn"));
    assert!(folded.iter().any(|text| text == "second turn"));
    turn_fold.borrow_mut().insert("u1".to_string(), false);
    let open = texts(turn_fold);
    assert!(open.iter().any(|text| text == "first turn"));
    assert!(open.iter().any(|text| text == "first answer"));
}

/// 765: the row cache rebuilds only the row whose message revision or fold
/// state changed; unchanged rows are reused across frames.
#[test]
fn message_rows_are_memoised_by_id_and_fold_state() {
    let app = AppContext::default();
    let cache = Rc::new(RefCell::new(crate::elements::ChatRowCache::default()));
    let messages: Vec<ChatMessage> = (0..6)
        .map(|index| {
            ChatMessage::new(
                ChatRole::Assistant,
                vec![ChatFragment::text(format!("cached row {index}"))],
            )
            .with_identity(format!("m{index}"), 1)
        })
        .collect();
    let render = |messages: Vec<ChatMessage>, cache: Rc<RefCell<crate::elements::ChatRowCache>>| {
        let mut view = ChatView::new()
            .without_composer()
            .with_messages(messages)
            .with_row_cache(cache)
            .finish();
        let _ = view.layout(
            SizeConstraint::loose(vec2f(600.0, 420.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        view.paint(vec2f(0.0, 0.0), &mut ctx, &app);
    };
    render(messages.clone(), cache.clone());
    let built = cache.borrow().build_count();
    assert_eq!(built, messages.len() as u64, "each row is built once");
    render(messages.clone(), cache.clone());
    assert_eq!(
        cache.borrow().build_count(),
        built,
        "an unchanged frame reuses every row"
    );
    assert_eq!(cache.borrow().len(), messages.len());
    // One streaming delta: only that row's revision changes.
    let mut streaming = messages.clone();
    streaming[3] = streaming[3].clone().with_revision(2);
    render(streaming, cache.clone());
    assert_eq!(
        cache.borrow().build_count(),
        built + 1,
        "only the streaming row rebuilds"
    );
}

/// 765: the app can load a 5k-turn conversation through pages; the visible
/// page's layout + paint stays inside the ~8ms frame budget because only the
/// loaded page is drawn and its unchanged rows are memoised.
#[test]
fn five_thousand_turn_page_layout_and_paint_stay_within_budget() {
    use std::time::Instant;

    let app = AppContext::default();
    // The whole fixture is 5k turns; only the latest page is ever built. The
    // body is deliberately ordinary prose (what a real turn looks like) so the
    // measurement is not a best case of empty rows.
    let mut all: Vec<ChatMessage> = Vec::with_capacity(10_000);
    for turn in 0..5_000 {
        all.push(
            ChatMessage::new(
                ChatRole::User,
                vec![ChatFragment::text(format!(
                    "turn {turn}: please check the paging path and keep the anchor still"
                ))],
            )
            .with_identity(format!("u{turn}"), turn as u64 * 2),
        );
        all.push(
            ChatMessage::new(
                ChatRole::Assistant,
                vec![ChatFragment::text(format!(
                    "turn {turn}: the page is read through the (chat_id, seq) index and the \
                     reader's row is still under the pointer after the older page prepends."
                ))],
            )
            .with_identity(format!("a{turn}"), turn as u64 * 2 + 1),
        );
    }
    // The latest page: 16 turns = 32 rows, the unit the store returns.
    let page: Vec<ChatMessage> = all[all.len() - 32..].to_vec();
    assert_eq!(page.len(), 32);
    let cache = Rc::new(RefCell::new(crate::elements::ChatRowCache::default()));
    let scroll = Rc::new(RefCell::new(ScrollState::following()));
    let size = vec2f(920.0, 900.0);
    let mut samples = Vec::new();
    for frame in 0..6 {
        let mut view = ChatView::new()
            .without_composer()
            .with_messages(page.clone())
            .with_scroll_state(scroll.clone())
            .with_row_cache(cache.clone())
            .finish();
        let start = Instant::now();
        let _ = view.layout(
            SizeConstraint::loose(size),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        view.paint(vec2f(0.0, 0.0), &mut ctx, &app);
        let elapsed = start.elapsed();
        // The first frame builds the page; the following frames are what a
        // streaming turn costs. Both are inside the visible-page budget.
        let _ = frame;
        samples.push(elapsed);
    }
    samples.sort();
    let median = samples[samples.len() / 2];
    println!(
        "5k-turn visible page: median layout+paint {:.2}ms (samples {:?})",
        median.as_secs_f64() * 1_000.0,
        samples
            .iter()
            .map(|sample| (sample.as_secs_f64() * 1_000.0 * 100.0).round() / 100.0)
            .collect::<Vec<_>>()
    );
    assert!(
        median.as_secs_f64() * 1_000.0 < 8.0,
        "visible-page layout+paint budget is ~8ms; median was {:.2}ms",
        median.as_secs_f64() * 1_000.0
    );
    assert_eq!(
        cache.borrow().len(),
        32,
        "the cache holds only the loaded page, not the 5k-turn fixture"
    );
}

/// DC: a side-question user bubble opens with the muted origin line, the
/// branch mark and a Show action; Show fires the host's reveal callback.
#[test]
fn a_side_question_bubble_leads_with_its_origin_and_show() {
    use crate::render::RenderCommand;
    use crate::test_util::render_element;
    use std::cell::RefCell;
    use std::rc::Rc;

    let app = AppContext::default();
    let shown = Rc::new(RefCell::new(0usize));
    let shown_at = shown.clone();
    let mut view = ChatView::new()
        .with_messages(vec![ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text("cat dureaza ppo?")],
        )])
        .with_side_origin("poti sterge podul. Deci ai cum sa…", move || {
            *shown_at.borrow_mut() += 1;
        })
        .finish();
    let commands = render_element(&mut view, vec2f(620.0, 420.0), &app);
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
            .any(|text| text.starts_with("Started during “poti sterge podul")),
        "the bubble leads with the main turn it started from: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| *text == "Show"),
        "the origin row carries its Show action: {texts:?}"
    );
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if *name == "branch"
        )),
        "the origin row carries the branch mark"
    );
    let show = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "Show" => Some(*origin),
            _ => None,
        })
        .expect("the Show label");
    let mut ctx = crate::elements::EventContext;
    for event in [
        DispatchedEvent::MouseDown {
            position: show + vec2f(6.0, 6.0),
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: show + vec2f(6.0, 6.0),
            button: 0,
        },
    ] {
        let _ = view.dispatch_event(&event, &mut ctx, &app);
    }
    assert_eq!(*shown.borrow(), 1, "Show fires the reveal callback");
}

/// DC: the Side Question transcript's footer carries
/// `Insert into main conversation` beside the branch and usage rows.
#[test]
fn the_side_transcript_footer_inserts_into_the_main_conversation() {
    use crate::render::RenderCommand;
    use crate::test_util::render_element;
    use std::cell::RefCell;
    use std::rc::Rc;

    let app = AppContext::default();
    let inserted = Rc::new(RefCell::new(0usize));
    let inserted_at = inserted.clone();
    let mut view = ChatView::new()
        .with_messages(vec![
            ChatMessage::new(ChatRole::User, vec![ChatFragment::text("What changed?")]),
            ChatMessage::new(ChatRole::Assistant, vec![ChatFragment::text("The diff.")]),
        ])
        .with_composer_branch_label("main")
        .with_usage(TokenUsage {
            input: 100,
            cached: None,
            output: 20,
        })
        .with_on_fork(|| {})
        .with_on_insert_into_main(move || *inserted_at.borrow_mut() += 1)
        .finish();
    let commands = render_element(&mut view, vec2f(620.0, 480.0), &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if name == "branch"
        )),
        "the branch row keeps its icon, not its name: {texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|text| *text == "Insert into main conversation"),
        "the footer's side-question action: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| *text == "120 tok"),
        "the usage pill keeps its place beside the new action: {texts:?}"
    );
    let insert = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == "Insert into main conversation" =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the insert label");
    let mut ctx = crate::elements::EventContext;
    for event in [
        DispatchedEvent::MouseDown {
            position: insert + vec2f(8.0, 6.0),
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: insert + vec2f(8.0, 6.0),
            button: 0,
        },
    ] {
        let _ = view.dispatch_event(&event, &mut ctx, &app);
    }
    assert_eq!(*inserted.borrow(), 1, "the insert action fires");
}

/// DC: the MAIN composer draws the queued Side Question as a tinted blue chip
/// above the input: the side-question glyph, the blue title, the muted
/// continuation and its own dismiss. The footer around it is unchanged.
#[test]
fn the_main_composer_draws_the_blue_side_insert_chip() {
    use crate::render::RenderCommand;
    use crate::test_util::render_element;
    use std::cell::RefCell;
    use std::rc::Rc;

    let app = AppContext::default();
    let dismissed = Rc::new(RefCell::new(0usize));
    let dismissed_at = dismissed.clone();
    let mut view = ChatView::new()
        .with_messages(vec![
            ChatMessage::new(ChatRole::User, vec![ChatFragment::text("main draft")]),
            ChatMessage::new(ChatRole::Assistant, vec![ChatFragment::text("reply")]),
        ])
        .with_queued_insert(Some(crate::elements::chat_composer::QueuedInsertChip::new(
            "Durata PPO Și Generare Video",
            "Analyzed train_v4_pipelin…",
        )))
        .with_on_dismiss_queued_insert(move || *dismissed_at.borrow_mut() += 1)
        .finish();
    let commands = render_element(&mut view, vec2f(720.0, 560.0), &app);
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
            .any(|text| *text == "Durata PPO Și Generare Video"),
        "the chip's blue title: {texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|text| *text == "Analyzed train_v4_pipelin…"),
        "the chip's muted continuation: {texts:?}"
    );
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if *name == "side-question"
        )),
        "the chip carries the side-question glyph"
    );
    let accent = app.theme.color(ColorToken::Accent);
    let tint = app.theme.color(ColorToken::ContentBg).mix(&accent, 0.18);
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { color, corner_radius, .. }
                if *color == tint && *corner_radius > 0.0
        )),
        "the chip is a tinted blue rounded fill"
    );
    let close = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon {
                name, origin, size, ..
            } if *name == "x-close" => Some(*origin + vec2f(*size * 0.5, *size * 0.5)),
            _ => None,
        })
        .expect("the chip's dismiss");
    let mut ctx = crate::elements::EventContext;
    for event in [
        DispatchedEvent::MouseDown {
            position: close,
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: close,
            button: 0,
        },
    ] {
        let _ = view.dispatch_event(&event, &mut ctx, &app);
    }
    assert_eq!(*dismissed.borrow(), 1, "the chip's dismiss fires");
}

/// EG: the Pie-style context row (environment / folder / branch) belongs to an
/// empty conversation. With one message the same rich composer stays — editor,
/// draft, model seat and attach control all draw exactly as they did — but the
/// context row is gone, and a fresh transcript draws it again.
#[test]
fn the_context_row_is_only_drawn_while_the_conversation_is_empty() {
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let width = 600.0;
    let height = 520.0;
    let message = ChatMessage::new(ChatRole::User, vec![ChatFragment::text("first prompt")]);

    let build = |messages: Vec<ChatMessage>| {
        ChatView::new()
            .with_messages(messages)
            .with_composer_harness_label("This Computer")
            .with_composer_harness_icon("environment-computer")
            .with_composer_dir_label("fsd-carla")
            .with_composer_branch_label("main")
            .with_composer_model_label("DeepSeek Flash")
            .with_composer_value("keep this draft")
            .with_queued_messages(vec!["queued follow-up".to_string()])
            .with_composer_on_attach(|| {})
            .finish()
    };

    // The empty conversation: the three quiet chips lead the composer.
    let mut empty = build(Vec::new());
    let empty_commands = render_element(&mut empty, vec2f(width, height), &app);
    let empty_texts: Vec<&str> = empty_commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    for chip in ["This Computer", "fsd-carla", "main"] {
        assert!(
            empty_texts.iter().any(|text| *text == chip),
            "the empty conversation draws the {chip:?} context chip: {empty_texts:?}"
        );
    }

    // One message: only the context row retires; the rest of the rich composer
    // (draft, model seat, attach) is unchanged.
    let mut existing = build(vec![message]);
    let existing_commands = render_chat_with_layer(&mut existing, vec2f(width, height), &app);
    let existing_texts: Vec<&str> = existing_commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    for chip in ["This Computer", "fsd-carla", "main"] {
        assert!(
            !existing_texts.iter().any(|text| *text == chip),
            "the one-message conversation retires the {chip:?} context chip: {existing_texts:?}"
        );
    }
    for kept in ["keep this draft", "DeepSeek Flash"] {
        assert!(
            existing_texts.iter().any(|text| *text == kept),
            "the rest of the composer keeps {kept:?}: {existing_texts:?}"
        );
    }
    assert!(
        existing_texts
            .iter()
            .any(|text| text.contains("queued follow-up")),
        "the queued prompt survives the row's retirement: {existing_texts:?}"
    );
    let plus = |commands: &[RenderCommand]| {
        commands.iter().any(
            |command| matches!(command, RenderCommand::DrawIcon { name, .. } if *name == "plus"),
        )
    };
    assert!(
        plus(&empty_commands),
        "the empty conversation's composer carries its attach control"
    );
    assert!(
        plus(&existing_commands),
        "the existing conversation's composer keeps its attach control"
    );

    // A new/empty transcript shows the row again, with no duplicate anywhere.
    let mut fresh = build(Vec::new());
    let fresh_commands = render_element(&mut fresh, vec2f(width, height), &app);
    let fresh_texts: Vec<&str> = fresh_commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    for chip in ["This Computer", "fsd-carla", "main"] {
        assert_eq!(
            fresh_texts.iter().filter(|text| **text == chip).count(),
            1,
            "a new/empty conversation draws exactly one {chip:?} chip: {fresh_texts:?}"
        );
    }
}

/// 1386: neither a user message nor a finished answer brings the context row
/// back. Once the conversation has any message the composer is the compact
/// footer, and a side question suppresses the row through its own
/// `with_context_row(false)`.
#[test]
fn a_reply_never_brings_the_context_row_back() {
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let user = ChatMessage::new(ChatRole::User, vec![ChatFragment::text("first prompt")]);
    let answer = ChatMessage::new(ChatRole::Assistant, vec![ChatFragment::text("the reply")]);
    let mut view = ChatView::new()
        .with_messages(vec![user, answer])
        .with_composer_harness_label("This Computer")
        .with_composer_dir_label("Acme Storefront")
        .with_composer_branch_label("fix/checkout-totals")
        .finish();
    let commands = render_element(&mut view, vec2f(600.0, 520.0), &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    for chip in ["This Computer", "Acme Storefront", "fix/checkout-totals"] {
        assert!(
            !texts.iter().any(|text| *text == chip),
            "an answered conversation keeps the {chip:?} row retired: {texts:?}"
        );
    }

    // A side question passes `with_context_row(false)`: even an empty
    // transcript draws no environment/project/branch row.
    let mut aside = ChatView::new()
        .with_context_row(false)
        .with_composer_harness_label("This Computer")
        .with_composer_dir_label("Acme Storefront")
        .with_composer_branch_label("fix/checkout-totals")
        .finish();
    let commands = render_element(&mut aside, vec2f(600.0, 520.0), &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    for chip in ["This Computer", "Acme Storefront", "fix/checkout-totals"] {
        assert!(
            !texts.iter().any(|text| *text == chip),
            "a side question suppresses the {chip:?} row: {texts:?}"
        );
    }
}

/// 1409: while a turn runs its tool run is a single compact row whose header
/// follows the newest live action, with no unrolled tool rows. Completion keeps
/// the same one-row parent and switches the words to `Worked for …`.
#[test]
fn a_running_turn_stays_compact_and_compresses_on_completion() {
    use crate::elements::chat_content::ToolCall;
    use crate::elements::{TurnActivity, TurnStatus};
    use crate::render::RenderCommand;
    use crate::test_util::render_element;
    use goble_core::harness::ToolCallStatus;

    let app = AppContext::default();
    let call = |id: &str, name: &str, arguments: &str, status: ToolCallStatus| ToolCall {
        id: id.to_string(),
        name: name.to_string(),
        arguments: arguments.to_string(),
        status,
        result: None,
        diff: None,
        auto_approved_sensitive: false,
    };
    let started = chrono::Utc::now().to_rfc3339();
    let texts = |message: ChatMessage, status: TurnStatus| {
        let mut view = ChatView::new()
            .without_composer()
            .with_messages(vec![message])
            .with_turn_status(status)
            .finish();
        render_element(&mut view, vec2f(720.0, 700.0), &app)
            .into_iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text),
                _ => None,
            })
            .collect::<Vec<String>>()
    };

    let live = ChatMessage::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![
            call(
                "c1",
                "read_file",
                r#"{"path":"src/a.rs"}"#,
                ToolCallStatus::Finished,
            ),
            call(
                "c2",
                "run_command",
                r#"{"command":"cargo test"}"#,
                ToolCallStatus::Running,
            ),
        ])
        .with_work_run(
            "Read 1 file and ran 1 command.",
            Some(started.clone()),
            None,
        );
    let live_texts = texts(
        live.clone(),
        TurnStatus::busy(TurnActivity::Responding, None, 1),
    );
    assert!(
        live_texts
            .iter()
            .any(|text| text.starts_with("Running tests")),
        "the compact header follows the newest live action: {live_texts:?}"
    );
    assert!(
        !live_texts
            .iter()
            .any(|text| text == "a.rs" || text == "Working"),
        "a live run is collapsed: no child row and no Working tail: {live_texts:?}"
    );
    assert!(
        !live_texts.iter().any(|text| text.starts_with("Worked for")),
        "a running turn states Working: {live_texts:?}"
    );

    // The last call finished but the turn is still writing its answer: the
    // compact parent is still live, with the clock and no invented action.
    let between_calls = ChatMessage::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![call(
            "c1",
            "read_file",
            r#"{"path":"src/a.rs"}"#,
            ToolCallStatus::Finished,
        )])
        .with_work_run("Read 1 file.", Some(started.clone()), None);
    let between_texts = texts(
        between_calls,
        TurnStatus::busy(TurnActivity::Responding, None, 0),
    );
    assert!(
        between_texts
            .iter()
            .any(|text| text.starts_with("Responding")),
        "between calls the chain states the live phase: {between_texts:?}"
    );
    assert!(
        !between_texts.iter().any(|text| text == "a.rs"),
        "the compact parent keeps its child rows folded: {between_texts:?}"
    );

    // Completion: the same completed turn keeps the one-row parent.
    let completed = ChatMessage::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![
            call(
                "c1",
                "read_file",
                r#"{"path":"src/a.rs"}"#,
                ToolCallStatus::Finished,
            ),
            call(
                "c2",
                "run_command",
                r#"{"command":"cargo test"}"#,
                ToolCallStatus::Finished,
            ),
        ])
        .with_work_run(
            "Read 1 file and ran 1 command.",
            Some(started),
            Some(chrono::Utc::now().to_rfc3339()),
        );
    let completed_texts = texts(completed, TurnStatus::Idle);
    assert!(
        completed_texts
            .iter()
            .any(|text| text.starts_with("Worked for")),
        "completion draws the one compressed row: {completed_texts:?}"
    );
    assert!(
        !completed_texts
            .iter()
            .any(|text| text == "a.rs" || text == "Working"),
        "completion keeps the children and the tail hidden: {completed_texts:?}"
    );
}

/// The plan is the first content of the tool chain: its progress lives on the
/// chain header, its step list unfolds from that header, and the card carries
/// no title, description, status words or separators of its own.
#[test]
fn the_plan_progress_lives_on_the_chain_header_and_unfolds_only_its_steps() {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;

    use crate::elements::chat_content::{ToolCall, ToolDisplayMode};
    use crate::elements::{TurnActivity, TurnStatus};
    use crate::render::RenderCommand;
    use crate::test_util::render_element;
    use goble_core::harness::ToolCallStatus;

    let app = AppContext::default();
    let plan_call = ToolCall {
        id: "p1".to_string(),
        name: "update_plan".to_string(),
        arguments: r#"{"explanation":"Ship the plan card","summary":"The old description must not be drawn above the steps.","plan":[{"step":"Parse the call","status":"completed"},{"step":"Render the card","status":"in_progress"},{"step":"Add tests","status":"pending"}]}"#.to_string(),
        status: ToolCallStatus::Running,
        result: None,
        diff: None,
        auto_approved_sensitive: false,
    };
    let read_call = ToolCall {
        id: "r1".to_string(),
        name: "read_file".to_string(),
        arguments: r#"{"path":"src/plan.rs"}"#.to_string(),
        status: ToolCallStatus::Running,
        result: None,
        diff: None,
        auto_approved_sensitive: false,
    };
    let started = chrono::Utc::now().to_rfc3339();
    let message = ChatMessage::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![plan_call, read_call])
        .with_work_run("Read 1 file.", Some(started), None);

    let render = |open: bool, status: TurnStatus| -> Vec<RenderCommand> {
        let fold = if open {
            HashMap::from([("work-run:p1".to_string(), ToolDisplayMode::Expanded)])
        } else {
            HashMap::new()
        };
        let mut view = ChatView::new()
            .without_composer()
            .with_messages(vec![message.clone()])
            .with_tool_fold(Rc::new(RefCell::new(fold)))
            .with_turn_status(status)
            .finish();
        render_element(&mut view, vec2f(760.0, 700.0), &app)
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

    let running = render(false, TurnStatus::busy(TurnActivity::Responding, None, 1));
    let collapsed = texts(&running);
    assert!(
        collapsed
            .iter()
            .any(|text| text.starts_with("Reading files")),
        "the header still names the live action: {collapsed:?}"
    );
    assert!(
        collapsed.iter().any(|text| text == "1/3 steps"),
        "the chain header states the plan progress: {collapsed:?}"
    );
    for hidden in [
        "Parse the call",
        "Render the card",
        "Add tests",
        "Ship the plan card",
        "The old description must not be drawn above the steps.",
        "Done",
        "In progress",
        "Pending",
    ] {
        assert!(
            !collapsed.iter().any(|text| text == hidden),
            "the collapsed run hides the plan body and duplicated title: {hidden:?} in {collapsed:?}"
        );
    }
    assert!(
        running.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { rect, .. }
                if (rect.width() - 2.0).abs() < f32::EPSILON
                    && (rect.height() - 6.0).abs() < f32::EPSILON
        )),
        "the header carries the plan's two-bar progress mark: {running:?}"
    );
    assert!(
        !running.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if name == "status-running"
        )),
        "the plan's progress mark is not a spinner: {running:?}"
    );

    let expanded = render(true, TurnStatus::busy(TurnActivity::Responding, None, 1));
    let open = texts(&expanded);
    for step in ["Parse the call", "Render the card", "Add tests"] {
        assert!(
            open.iter().any(|text| text == step),
            "the opened chain draws {step:?}: {open:?}"
        );
    }
    for absent in [
        "Ship the plan card",
        "The old description must not be drawn above the steps.",
        "Done",
        "In progress",
        "Pending",
    ] {
        assert!(
            !open.iter().any(|text| text == absent),
            "the opened card has no duplicated title/description/status word: {absent:?} in {open:?}"
        );
    }
    assert_eq!(
        open.iter().filter(|text| *text == "1/3 steps").count(),
        1,
        "the progress stays on the chain header when open: {open:?}"
    );
}

/// Completion keeps the plan on the same chain header: the run compresses and
/// the progress (`2/2 steps`) stays readable, with the step list behind the
/// same disclosure.
#[test]
fn a_completed_plan_keeps_its_progress_on_the_collapsed_chain_header() {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;

    use crate::elements::chat_content::{ToolCall, ToolDisplayMode};
    use crate::render::RenderCommand;
    use crate::test_util::render_element;
    use goble_core::harness::ToolCallStatus;

    let app = AppContext::default();
    let plan = ToolCall {
        id: "p2".to_string(),
        name: "update_plan".to_string(),
        arguments: r#"{"explanation":"Ship the plan card","plan":[{"step":"Parse the call","status":"completed"},{"step":"Render the card","status":"completed"}]}"#.to_string(),
        status: ToolCallStatus::Finished,
        result: None,
        diff: None,
        auto_approved_sensitive: false,
    };
    let read = ToolCall {
        id: "r2".to_string(),
        name: "read_file".to_string(),
        arguments: r#"{"path":"src/plan.rs"}"#.to_string(),
        status: ToolCallStatus::Finished,
        result: None,
        diff: None,
        auto_approved_sensitive: false,
    };
    let message = ChatMessage::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![plan, read])
        .with_work_run(
            "Read 1 file.",
            Some("2026-01-01T00:00:00Z".to_string()),
            Some("2026-01-01T00:00:38Z".to_string()),
        );
    let render = |open: bool| -> Vec<RenderCommand> {
        let fold = if open {
            HashMap::from([("work-run:p2".to_string(), ToolDisplayMode::Expanded)])
        } else {
            HashMap::new()
        };
        let mut view = ChatView::new()
            .without_composer()
            .with_messages(vec![message.clone()])
            .with_tool_fold(Rc::new(RefCell::new(fold)))
            .finish();
        render_element(&mut view, vec2f(720.0, 700.0), &app)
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

    let collapsed = texts(&render(false));
    assert!(
        collapsed
            .iter()
            .any(|text| text.starts_with("Read files") || text.starts_with("Worked for")),
        "the settled run states its chain label and span: {collapsed:?}"
    );
    assert!(
        collapsed.iter().any(|text| text == "2/2 steps"),
        "the settled header keeps the plan progress: {collapsed:?}"
    );
    assert!(
        !collapsed.iter().any(|text| text == "Parse the call"),
        "the settled run stays collapsed: {collapsed:?}"
    );

    let open = texts(&render(true));
    assert!(
        open.iter().any(|text| text == "Parse the call")
            && open.iter().any(|text| text == "Render the card"),
        "the settled plan unfolds from the chain header: {open:?}"
    );
    assert_eq!(
        open.iter().filter(|text| *text == "2/2 steps").count(),
        1,
        "the progress stays on the chain header: {open:?}"
    );
    assert!(
        !open.iter().any(|text| text == "Ship the plan card"),
        "the duplicated plan title is gone: {open:?}"
    );
}

/// A turn whose only tool call is `update_plan` still owns the chain header: it
/// is not a detached card and it is not lost when the turn settles.
#[test]
fn a_plan_only_turn_still_draws_the_chain_header_progress() {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;

    use crate::elements::chat_content::{ToolCall, ToolDisplayMode};
    use crate::render::RenderCommand;
    use crate::test_util::render_element;
    use goble_core::harness::ToolCallStatus;

    let app = AppContext::default();
    let plan = ToolCall {
        id: "p3".to_string(),
        name: "update_plan".to_string(),
        arguments: r#"{"plan":[{"step":"The only step","status":"completed"}]}"#.to_string(),
        status: ToolCallStatus::Finished,
        result: None,
        diff: None,
        auto_approved_sensitive: false,
    };
    let message = ChatMessage::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![plan])
        .with_work_run(
            String::new(),
            Some("2026-01-01T00:00:00Z".to_string()),
            Some("2026-01-01T00:00:04Z".to_string()),
        );
    let render = |open: bool| -> Vec<RenderCommand> {
        let fold = if open {
            HashMap::from([("work-run:p3".to_string(), ToolDisplayMode::Expanded)])
        } else {
            HashMap::new()
        };
        let mut view = ChatView::new()
            .without_composer()
            .with_messages(vec![message.clone()])
            .with_tool_fold(Rc::new(RefCell::new(fold)))
            .finish();
        render_element(&mut view, vec2f(640.0, 500.0), &app)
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
    let collapsed = texts(&render(false));
    assert!(
        collapsed.iter().any(|text| text == "1/1 steps"),
        "the plan-only turn's header states progress: {collapsed:?}"
    );
    assert!(
        collapsed.iter().any(|text| text.starts_with("Worked")),
        "the chain label survives a plan-only turn: {collapsed:?}"
    );
    assert!(
        !collapsed.iter().any(|text| text == "The only step"),
        "the plan-only chain starts collapsed: {collapsed:?}"
    );
    let open = texts(&render(true));
    assert!(
        open.iter().any(|text| text == "The only step"),
        "the plan-only chain still unfolds its step: {open:?}"
    );
}

/// The card sizes to its content: wide it stops short of the chat lane, and
/// narrow it shrinks to the width the pane actually has.
#[test]
fn the_plan_card_fits_its_content_in_a_wide_and_a_narrow_chat() {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;

    use crate::elements::chat_content::{ToolCall, ToolDisplayMode};
    use crate::render::RenderCommand;
    use crate::test_util::render_element;
    use goble_core::harness::ToolCallStatus;

    let app = AppContext::default();
    let plan = ToolCall {
        id: "p4".to_string(),
        name: "update_plan".to_string(),
        arguments: r#"{"plan":[{"step":"A deliberately long plan step that cannot possibly fit on one line inside a narrow chat pane","status":"in_progress"}]}"#.to_string(),
        status: ToolCallStatus::Running,
        result: None,
        diff: None,
        auto_approved_sensitive: false,
    };
    let started = chrono::Utc::now().to_rfc3339();
    let message = ChatMessage::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![plan])
        .with_work_run(String::new(), Some(started), None);
    let card_width = |width: f32| -> f32 {
        let fold = HashMap::from([("work-run:p4".to_string(), ToolDisplayMode::Expanded)]);
        let mut view = ChatView::new()
            .without_composer()
            .with_messages(vec![message.clone()])
            .with_tool_fold(Rc::new(RefCell::new(fold)))
            .finish();
        let commands = render_element(&mut view, vec2f(width, 500.0), &app);
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::StrokeRect {
                    rect,
                    corner_radius,
                    ..
                } if (*corner_radius - 10.0).abs() < 0.1 => Some(rect.width()),
                _ => None,
            })
            .expect("the plan card casing")
    };
    let wide = card_width(760.0);
    let narrow = card_width(320.0);
    assert!(
        wide < 650.0,
        "the wide chat does not draw a full-width plan block: {wide}"
    );
    assert!(
        narrow < wide && narrow <= 320.0,
        "the narrow chat shrinks the card: wide {wide}, narrow {narrow}"
    );
}

/// 1594: a sent prompt is acknowledged at once by the tool chain's first row,
/// which states the live phase (`Thinking`) and the observed time in place.
/// The first tool updates that same row to its action, and the first answer
/// fragment replaces it with the reply. No separate thinking block or pinned
/// Working row is drawn.
#[test]
fn a_sent_prompt_starts_the_chain_with_thinking_until_the_first_tool_or_answer() {
    use std::time::Duration;

    use crate::elements::chat_content::ToolCall;
    use crate::elements::{TurnActivity, TurnStatus};
    use crate::render::RenderCommand;
    use crate::test_util::render_element;
    use goble_core::harness::ToolCallStatus;

    let app = AppContext::default();
    let user = ChatMessage::new(
        ChatRole::User,
        vec![ChatFragment::text("Run the suite and tell me what broke.")],
    );
    let texts = |messages: Vec<ChatMessage>, status: TurnStatus| {
        let mut view = ChatView::new()
            .without_composer()
            .with_messages(messages)
            .with_turn_status(status)
            .finish();
        render_element(&mut view, vec2f(720.0, 700.0), &app)
            .into_iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text),
                _ => None,
            })
            .collect::<Vec<String>>()
    };

    // The prompt is sent and the model has not streamed anything yet: no tool
    // call exists, so the chain's first row names the phase and the observed
    // elapsed time. There is no second thinking/Working surface.
    let waiting = texts(
        vec![user.clone()],
        TurnStatus::busy(
            TurnActivity::WaitingForResponse,
            Some(Duration::from_secs(5)),
            0,
        ),
    );
    assert!(
        waiting.iter().any(|text| text.starts_with("Thinking 5s")),
        "the sent prompt draws the chain's first row: {waiting:?}"
    );
    assert!(
        !waiting
            .iter()
            .any(|text| text == "Working…" || text == "Thinking…"),
        "there is no old thinking block or pinned Working row: {waiting:?}"
    );

    // The first tool call replaces the placeholder: the chain states its own
    // live parent and the running row is drawn by the call, not twice.
    let calls = vec![ToolCall {
        id: "call-1".to_string(),
        name: "run_command".to_string(),
        arguments: r#"{"command":"cargo test"}"#.to_string(),
        status: ToolCallStatus::Running,
        result: None,
        diff: None,
        auto_approved_sensitive: false,
    }];
    let tool = ChatMessage::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(calls)
        .with_work_run(
            "Ran 1 command.",
            Some(chrono::Utc::now().to_rfc3339()),
            None,
        );
    let chained = texts(
        vec![user.clone(), tool],
        TurnStatus::busy(
            TurnActivity::Tool {
                name: "run_command".to_string(),
                arguments: r#"{"command":"cargo test"}"#.to_string(),
            },
            Some(Duration::from_secs(6)),
            1,
        ),
    );
    assert!(
        !chained.iter().any(|text| text == "Working…"),
        "the first tool replaces the placeholder: {chained:?}"
    );
    assert!(
        chained.iter().any(|text| text.starts_with("Running tests")),
        "the chain's first row updates to the current tool: {chained:?}"
    );

    // The final answer starts streaming: the placeholder is gone and the
    // reply is what the transcript shows under the prompt.
    let answer = ChatMessage::from_markdown(ChatRole::Assistant, "The suite is green now.");
    let answered = texts(
        vec![user, answer],
        TurnStatus::busy(TurnActivity::Responding, Some(Duration::from_secs(7)), 0),
    );
    assert!(
        !answered
            .iter()
            .any(|text| text == "Working…" || text.starts_with("Thinking")),
        "the first answer fragment replaces the placeholder: {answered:?}"
    );
    assert!(
        answered
            .iter()
            .any(|text| text.contains("The suite is green now.")),
        "the answer itself is drawn: {answered:?}"
    );
}

/// The main pane under a full-width side panel rests its composer as the
/// floating mini: one compact capsule with the Ask anything placeholder, no
/// mic, no normal footer, and a bottom gutter under it. The pane's transcript
/// above is untouched.
#[test]
fn a_full_width_side_panel_rests_the_main_composer_as_a_floating_mini() {
    use crate::elements::chat_composer::{AGENT_COMPOSER_PLACEHOLDER, MINI_COMPOSER_CARD_RADIUS};
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let width = 380.0;
    let height = 520.0;
    let mut view = ChatView::new()
        .with_mini_composer(true)
        .with_composer_harness_label("This Computer")
        .with_composer_harness_icon("environment-computer")
        .with_composer_dir_label("goble")
        .with_composer_branch_label("feature/desktop-redesign")
        .with_composer_model_label("Claude Sonnet 4.5")
        .with_composer_on_attach(|| {})
        .with_composer_on_select_model(|| {})
        .with_on_send(|_| {})
        .finish();
    let commands = render_element(&mut view, vec2f(width, height), &app);

    let pill = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == app.theme.color(ColorToken::Surface)
                && (*corner_radius - MINI_COMPOSER_CARD_RADIUS).abs() < 0.01 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the mini capsule is painted");
    assert!(
        pill.height() < 60.0,
        "the resting mini is one compact pill, not the normal composer: {pill:?}"
    );
    assert!(
        pill.max_y() < height - 0.5,
        "the mini floats above the bottom edge: {pill:?}"
    );
    assert!(
        (pill.min_x() - (width - pill.max_x())).abs() < 0.5,
        "the mini is centred in the pane: {pill:?}"
    );

    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        texts.iter().any(|text| *text == AGENT_COMPOSER_PLACEHOLDER),
        "the mini keeps the Ask anything placeholder: {texts:?}"
    );
    assert!(
        !texts.iter().any(|text| *text == "Claude Sonnet 4.5"),
        "the resting pill hides the normal footer's model chip: {texts:?}"
    );
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if name == "mic"
        )),
        "the mini has no microphone: {commands:?}"
    );
}

/// A message sent while the mini is not focused leaves the small extended
/// composer: the compact capsule grows a strip with the context/tool chips,
/// stays shorter than the focused normal card, and still draws no mic.
#[test]
fn a_sent_turn_extends_the_mini_with_context_and_tools() {
    use crate::elements::chat_composer::MINI_COMPOSER_CARD_RADIUS;
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let width = 380.0;
    let height = 620.0;
    let messages = vec![
        ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text("Keep the receipt totals exact.")],
        ),
        ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text(
                "Fixed the cent rounding in checkout totals.",
            )],
        ),
    ];
    let base = || {
        ChatView::new()
            .with_mini_composer(true)
            .with_context_row(true)
            .with_messages(messages.clone())
            .with_composer_harness_label("This Computer")
            .with_composer_harness_icon("environment-computer")
            .with_composer_dir_label("goble")
            .with_composer_branch_label("feature/desktop-redesign")
            .with_composer_model_label("Claude Sonnet 4.5")
            .with_composer_on_attach(|| {})
            .with_composer_on_select_model(|| {})
            .with_on_send(|_| {})
    };
    let mut view = base().finish();
    let commands = render_element(&mut view, vec2f(width, height), &app);
    let extended = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                corner_radius,
                ..
            } if (*corner_radius - MINI_COMPOSER_CARD_RADIUS).abs() < 0.01 => Some(*rect),
            _ => None,
        })
        .expect("the extended mini capsule is painted");
    assert!(
        extended.height() > 50.0,
        "the extended strip is taller than the rest pill: {extended:?}"
    );
    assert!(
        extended.max_y() < height - 0.5,
        "the extended mini still floats: {extended:?}"
    );
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    for chip in ["goble", "feature/des", "Claude Sonnet 4.5"] {
        assert!(
            texts.iter().any(|text| text.starts_with(chip)),
            "the extended mini shows the {chip:?} chip: {texts:?}"
        );
    }
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if name == "mic"
        )),
        "the extended mini has no microphone: {commands:?}"
    );

    // Focus still expands the normal card, which is taller than the extended
    // mini and uses the normal radius.
    let mut focused = base().with_composer_focused(true).finish();
    let focused_commands = render_element(&mut focused, vec2f(width, height), &app);
    assert!(
        focused_commands.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { corner_radius, .. }
                if (*corner_radius - crate::elements::COMPOSER_CARD_RADIUS).abs() < 0.01
        )),
        "focus expands the normal card"
    );
    let normal = focused_commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                corner_radius,
                ..
            } if (*corner_radius - crate::elements::COMPOSER_CARD_RADIUS).abs() < 0.01 => {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the focused normal card is painted");
    assert!(
        normal.height() > extended.height(),
        "the normal card is taller than the extended mini: {normal:?} vs {extended:?}"
    );
}

/// The mini state is width-aware: the same pane renders the normal card at a
/// wide width and the mini at a narrow one, so opening/dragging the side panel
/// to full width is the transition, not a standalone narrow window. Both
/// themes paint the same states.
#[test]
fn the_mini_applies_only_while_the_main_pane_is_narrow() {
    use crate::elements::chat_composer::MINI_COMPOSER_CARD_RADIUS;
    use crate::render::RenderCommand;
    use crate::test_util::render_element;
    use crate::theme::Theme;

    for theme in [Theme::dark(), Theme::light()] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let messages = vec![ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text("Narrow the main pane.")],
        )];
        let scene = || {
            ChatView::new()
                .with_mini_composer(true)
                .with_messages(messages.clone())
                .with_composer_model_label("Claude Sonnet 4.5")
                .with_on_send(|_| {})
        };

        let mut narrow = scene().finish();
        let narrow_commands = render_element(&mut narrow, vec2f(380.0, 620.0), &app);
        assert!(
            narrow_commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { corner_radius, .. }
                    if (*corner_radius - MINI_COMPOSER_CARD_RADIUS).abs() < 0.01
            )),
            "the narrow main pane rests as the mini"
        );

        let mut wide = scene().finish();
        let wide_commands = render_element(&mut wide, vec2f(900.0, 620.0), &app);
        assert!(
            wide_commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { corner_radius, .. }
                    if (*corner_radius - crate::elements::COMPOSER_CARD_RADIUS).abs() < 0.01
            )),
            "a wide main pane keeps the normal composer"
        );
        assert!(
            !wide_commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { corner_radius, .. }
                    if (*corner_radius - MINI_COMPOSER_CARD_RADIUS).abs() < 0.01
            )),
            "the wide pane never paints the mini capsule"
        );
    }
}

/// 1594/1595: the live tool chain is the only in-flight surface. Its first row
/// is drawn immediately where the tools will appear (not pinned to the chat's
/// bottom), updates in place from `Thinking` to the executing tool's action,
/// and no separate thinking block or pinned `Working` row exists. The
/// completed turn keeps the same chain.
#[test]
fn the_live_chain_first_row_updates_in_place_and_settles_with_the_turn() {
    use std::time::Duration;

    use crate::elements::chat_content::{ChatFragment, ToolCall};
    use crate::elements::{TurnActivity, TurnStatus};
    use crate::render::RenderCommand;
    use crate::test_util::render_element;
    use goble_core::harness::ToolCallStatus;

    let app = AppContext::default();
    let size = vec2f(760.0, 700.0);
    let user = ChatMessage::new(
        ChatRole::User,
        vec![ChatFragment::text("Run the suite and tell me what broke.")],
    );
    let commands = |messages: Vec<ChatMessage>, status: TurnStatus| {
        let mut view = ChatView::new()
            .without_composer()
            .with_messages(messages)
            .with_turn_status(status)
            .with_animations(false)
            .finish();
        render_element(&mut view, size, &app)
    };
    let text_origin = |commands: &[RenderCommand], needle: &str| {
        commands.iter().find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text.starts_with(needle) => {
                Some(*origin)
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

    // The prompt is sent and the model has not produced a call: the chain's
    // first row says Thinking and carries the clock. No separate Working row
    // and no `Thinking…` block are drawn.
    let thinking = commands(
        vec![user.clone()],
        TurnStatus::busy(
            TurnActivity::WaitingForResponse,
            Some(Duration::from_secs(5)),
            0,
        ),
    );
    let thinking_at = text_origin(&thinking, "Thinking 5s").unwrap_or_else(|| {
        panic!(
            "the live chain starts with Thinking: {:?}",
            texts(&thinking)
        )
    });
    assert!(
        thinking_at.y > 0.0 && thinking_at.y < size.y,
        "the chain is laid out in the transcript flow: {thinking_at:?}"
    );
    let thinking_texts = texts(&thinking);
    assert!(
        !thinking_texts
            .iter()
            .any(|text| text == "Working…" || text == "Thinking…" || text == "Working"),
        "no old thinking block or pinned Working row: {thinking_texts:?}"
    );

    // A live reasoning fragment must not bring the old thinking block back: the
    // chain row is the only in-flight surface.
    let with_reasoning = ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::reasoning(
            "step-0",
            "Thinking",
            "the build fails on the parser",
            false,
        )],
    );
    let reasoning = commands(
        vec![user.clone(), with_reasoning],
        TurnStatus::busy(TurnActivity::Thinking, Some(Duration::from_secs(5)), 0),
    );
    let reasoning_texts = texts(&reasoning);
    assert!(
        reasoning_texts
            .iter()
            .any(|text| text.starts_with("Thinking 5s")),
        "the chain carries the live thinking phase: {reasoning_texts:?}"
    );
    assert!(
        !reasoning_texts.iter().any(|text| {
            text == "Thinking…"
                || text == "Thought"
                || text.contains("the build fails on the parser")
        }),
        "the old thinking block and its body are gone: {reasoning_texts:?}"
    );

    // Completing the reasoning step does not add a Thought summary later: the
    // chat still shows no reasoning text of any kind.
    let settled_reasoning = ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::reasoning(
            "step-0",
            "Thinking",
            "the build fails on the parser",
            true,
        )],
    );
    let settled_texts = texts(&commands(
        vec![user.clone(), settled_reasoning],
        TurnStatus::Idle,
    ));
    assert!(
        !settled_texts.iter().any(|text| {
            text == "Thought"
                || text == "Thinking…"
                || text.contains("the build fails on the parser")
        }),
        "a settled reasoning step draws no content: {settled_texts:?}"
    );

    // The first tool call updates the same first row to its action and clock.
    let tool = ChatMessage::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![ToolCall {
            id: "call-1".to_string(),
            name: "read_file".to_string(),
            arguments: r#"{"path":"src/parser.rs"}"#.to_string(),
            status: ToolCallStatus::Running,
            result: None,
            diff: None,
            auto_approved_sensitive: false,
        }])
        .with_work_run("Read 1 file.", None, None);
    let running = commands(
        vec![user.clone(), tool.clone()],
        TurnStatus::busy(
            TurnActivity::Tool {
                name: "read_file".to_string(),
                arguments: r#"{"path":"src/parser.rs"}"#.to_string(),
            },
            Some(Duration::from_secs(6)),
            1,
        ),
    );
    let running_at = text_origin(&running, "Reading files 6s").unwrap_or_else(|| {
        panic!(
            "the first call updates the chain row: {:?}",
            texts(&running)
        )
    });
    assert!(
        (running_at.y - thinking_at.y).abs() < 0.5,
        "starting the chain does not jump the layout: Thinking at {thinking_at:?}, tool at {running_at:?}"
    );
    assert!(
        !texts(&running)
            .iter()
            .any(|text| text == "Working…" || text == "Thinking 5s"),
        "the updated row replaces the phase instead of stacking: {:?}",
        texts(&running)
    );

    // Completion keeps the final chain (the same row, settled with its time).
    let mut settled = tool;
    if let Some(call) = settled.tool_calls.first_mut() {
        call.status = ToolCallStatus::Finished;
    }
    settled.work_finished_at = Some(chrono::Utc::now().to_rfc3339());
    let completed = commands(vec![user, settled], TurnStatus::Idle);
    let completed_texts = texts(&completed);
    assert!(
        completed_texts
            .iter()
            .any(|text| text.starts_with("Read file")),
        "the completed turn keeps the final chain: {completed_texts:?}"
    );
}

/// One assistant turn that called `request_credential`, plus a short reply so
/// the transcript has a normal row around the card.
fn credential_request_messages(kind: &str, variable: Option<&str>) -> Vec<ChatMessage> {
    let arguments = match variable {
        Some(variable) => format!(
            r#"{{"kind":"{kind}","title":"Modal Token ID","variable":"{variable}","scope":"global","description":"Modal needs this token to run the training job on a GPU. Add it once so the agent can continue."}}"#
        ),
        None => format!(
            r#"{{"kind":"{kind}","title":"GitHub","description":"Access and clone GitHub repositories in remote projects. Connect your account to continue."}}"#
        ),
    };
    let request = crate::elements::ToolCall {
        id: "req-1".to_string(),
        name: "request_credential".to_string(),
        arguments,
        status: goble_core::harness::ToolCallStatus::Finished,
        result: Some("A credential request card is now shown in the conversation.".to_string()),
        diff: None,
        auto_approved_sensitive: false,
    };
    vec![
        ChatMessage::new(ChatRole::User, vec![ChatFragment::text("Run the job.")]),
        ChatMessage::new(ChatRole::Assistant, Vec::new()).with_tool_calls(vec![request]),
    ]
}

fn card_border(commands: &[crate::render::RenderCommand]) -> crate::geometry::RectF {
    commands
        .iter()
        .filter_map(|command| match command {
            crate::render::RenderCommand::StrokeRect {
                rect,
                corner_radius,
                ..
            } if (*corner_radius - 12.0).abs() < 0.1 => Some(*rect),
            _ => None,
        })
        .max_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())))
        .expect("the credential card has a 12 pt border")
}

#[test]
fn a_credential_request_is_an_inline_left_aligned_card_not_the_chat_width() {
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let messages = credential_request_messages("environment_variable", Some("MODAL_TOKEN_ID"));
    let mut view = ChatView::new()
        .without_composer()
        .with_messages(messages)
        .finish();
    let commands = render_element(&mut view, vec2f(900.0, 620.0), &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    for expected in [
        "Modal Token ID",
        "Environment Variable · $MODAL_TOKEN_ID · Global",
        "Add env secret",
    ] {
        assert!(
            texts.iter().any(|text| *text == expected),
            "draws {expected:?}: {texts:?}"
        );
    }
    assert!(
        !texts
            .iter()
            .any(|text| text.starts_with("Request Credential")
                || text.contains("request_credential")),
        "the request tool call is the card's data, not a second tool row: {texts:?}"
    );
    let card = card_border(&commands);
    assert!(
        card.width() <= crate::elements::CREDENTIAL_CARD_MAX_WIDTH + 0.5,
        "the card is capped at the reference width: {card:?}"
    );
    assert!(
        card.width() < 900.0 * 0.8,
        "the card never stretches to the chat width: {card:?}"
    );
    assert!(
        card.min_x() < 40.0,
        "the card is left aligned in the transcript: {card:?}"
    );
}

#[test]
fn a_narrow_transcript_keeps_the_card_inside_its_lane() {
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let messages = credential_request_messages("environment_variable", Some("MODAL_TOKEN_ID"));
    let mut view = ChatView::new()
        .without_composer()
        .with_messages(messages)
        .finish();
    let commands = render_element(&mut view, vec2f(380.0, 620.0), &app);
    let card = card_border(&commands);
    assert!(
        card.width() <= 350.5,
        "a narrow chat keeps the card inside the lane: {card:?}"
    );
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        texts.iter().any(|text| *text == "Add env secret"),
        "the narrow card keeps its action: {texts:?}"
    );
}

#[test]
fn stored_credentials_switch_the_card_to_its_done_state() {
    use crate::elements::CredentialEnvironment;
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let env_messages = credential_request_messages("environment_variable", Some("MODAL_TOKEN_ID"));
    let mut env_view = ChatView::new()
        .without_composer()
        .with_messages(env_messages)
        .with_credential_environment(CredentialEnvironment::new(["MODAL_TOKEN_ID"], false))
        .finish();
    let env_commands = render_element(&mut env_view, vec2f(760.0, 620.0), &app);
    let env_texts: Vec<&str> = env_commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        env_texts.iter().any(|text| *text == "Added"),
        "the env card shows Added: {env_texts:?}"
    );
    assert!(
        !env_texts.iter().any(|text| *text == "Add env secret"),
        "the env card stops requesting: {env_texts:?}"
    );

    let github_messages = credential_request_messages("github", None);
    let mut github_view = ChatView::new()
        .without_composer()
        .with_messages(github_messages)
        .with_credential_environment(CredentialEnvironment::new(Vec::<String>::new(), true))
        .finish();
    let github_commands = render_element(&mut github_view, vec2f(760.0, 620.0), &app);
    let github_texts: Vec<&str> = github_commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        github_texts.iter().any(|text| *text == "Added"),
        "the GitHub card shows Added: {github_texts:?}"
    );
    assert!(
        github_texts.iter().any(|text| *text == "GitHub"),
        "the GitHub card keeps its title: {github_texts:?}"
    );
}

#[test]
fn tab_focuses_a_credential_card_and_enter_opens_its_flow() {
    use crate::elements::{CredentialAction, CredentialScope};
    use crate::event::ModifiersState;
    use std::cell::RefCell;
    use std::rc::Rc;

    let app = AppContext::default();
    let focus = Rc::new(RefCell::new(None));
    let seen: Rc<RefCell<Vec<CredentialAction>>> = Rc::new(RefCell::new(Vec::new()));
    let seen_clone = seen.clone();
    let mut view = ChatView::new()
        .without_composer()
        .with_messages(credential_request_messages(
            "environment_variable",
            Some("MODAL_TOKEN_ID"),
        ))
        .with_credential_focus(focus.clone())
        .with_on_credential_action(move |action| seen_clone.borrow_mut().push(action));
    let mut ctx = crate::elements::EventContext::default();
    let tab = DispatchedEvent::KeyDown {
        key: "Tab".to_string(),
        modifiers: ModifiersState::none(),
    };
    assert!(view.dispatch_event(&tab, &mut ctx, &app));
    assert_eq!(*focus.borrow(), Some("req-1".to_string()));
    let enter = DispatchedEvent::KeyDown {
        key: "Enter".to_string(),
        modifiers: ModifiersState::none(),
    };
    assert!(view.dispatch_event(&enter, &mut ctx, &app));
    assert_eq!(
        *seen.borrow(),
        vec![CredentialAction::AddEnvironmentSecret {
            variable: Some("MODAL_TOKEN_ID".to_string()),
            title: "Modal Token ID".to_string(),
            scope: CredentialScope::Global,
        }]
    );
}

/// IG: the real ChatView builder wires the closing summary to a click-opened
/// popover; clicking a row names the work and dismisses the popover, so the app
/// can open that task's or subagent's side-panel tab.
#[test]
fn clicking_the_running_summary_opens_the_popover_and_a_row_opens_its_work() {
    use crate::elements::chat_content::{RunningWorkItem, RunningWorkKind};
    use crate::elements::{EventContext, HoverChipLayer, Stack};
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    fn commands(root: &mut Box<dyn Element>, app: &AppContext) -> Vec<RenderCommand> {
        render_element(root, vec2f(640.0, 620.0), app)
    }

    let app = AppContext::default();
    app.set_window_size(vec2f(640.0, 620.0));
    let open = Rc::new(RefCell::new(false));
    let opened = Rc::new(RefCell::new(Vec::<(RunningWorkKind, String)>::new()));
    let sink = Rc::clone(&opened);
    let on_open: Rc<RefCell<dyn FnMut(RunningWorkKind, String)>> =
        Rc::new(RefCell::new(move |kind, id| {
            sink.borrow_mut().push((kind, id));
        }));
    let items =
        vec![
            RunningWorkItem::new("task-1", RunningWorkKind::Task, "Run cargo test", "running")
                .with_elapsed(std::time::Duration::from_secs(42)),
        ];

    let mut closed = Stack::new()
        .with_children(vec![
            ChatView::new()
                .without_composer()
                .with_messages(vec![ChatMessage::new(
                    ChatRole::Assistant,
                    vec![ChatFragment::text("The suite is still running.")],
                )])
                .with_running_work(items.clone())
                .with_running_work_open(Rc::clone(&open))
                .with_on_open_running_work(Rc::clone(&on_open))
                .finish(),
            HoverChipLayer::new().finish(),
        ])
        .finish();
    let painted = commands(&mut closed, &app);
    let trigger = painted
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. } if text.contains("1 task running") => {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the closed summary paints its count");
    let mut ctx = EventContext::default();
    for event in [
        DispatchedEvent::MouseDown {
            position: trigger + vec2f(2.0, 2.0),
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: trigger + vec2f(2.0, 2.0),
            button: 0,
        },
    ] {
        closed.dispatch_event(&event, &mut ctx, &app);
    }
    assert!(*open.borrow(), "a click on the summary opens the popover");

    let mut opened_panel = Stack::new()
        .with_children(vec![
            ChatView::new()
                .without_composer()
                .with_messages(vec![ChatMessage::new(
                    ChatRole::Assistant,
                    vec![ChatFragment::text("The suite is still running.")],
                )])
                .with_running_work(items)
                .with_running_work_open(Rc::clone(&open))
                .with_on_open_running_work(on_open)
                .finish(),
            HoverChipLayer::new().finish(),
        ])
        .finish();
    let painted = commands(&mut opened_panel, &app);
    let row = painted
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. } if text == "Run cargo test" => {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the popover paints its row");
    for event in [
        DispatchedEvent::MouseDown {
            position: row + vec2f(2.0, 2.0),
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: row + vec2f(2.0, 2.0),
            button: 0,
        },
    ] {
        opened_panel.dispatch_event(&event, &mut ctx, &app);
    }
    assert_eq!(
        *opened.borrow(),
        vec![(RunningWorkKind::Task, "task-1".to_string())],
        "the row names the work the app opens in the side panel"
    );
    assert!(!*open.borrow(), "opening the work dismisses the popover");
}

/// The chat column's two soft edges are the one shared `EdgeFade` treatment:
/// scrolled content dissolves under the top edge, and the row that runs into
/// the floating composer dissolves before it. Both are drawn only while the
/// transcript has content on that side, and they stay inside the chat column.
#[test]
fn a_scrolled_transcript_fades_its_top_edge_and_the_row_above_the_composer() {
    use crate::elements::{EdgeFade, ScrollState, CHAT_EDGE_FADE_HEIGHT};
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let messages: Vec<ChatMessage> = (0..40)
        .map(|i| {
            ChatMessage::new(
                ChatRole::Assistant,
                vec![ChatFragment::text(format!(
                    "streamed row {i}\nsecond line\nthird line\nfourth line\nfifth line"
                ))],
            )
        })
        .collect();
    let scroll = Rc::new(RefCell::new(ScrollState::following()));
    let mut view = ChatView::new()
        .with_messages(messages)
        .with_scroll_state(scroll.clone())
        .finish();
    let size = vec2f(600.0, 480.0);
    let _ = view.layout(
        SizeConstraint::loose(size),
        &mut LayoutContext::default(),
        &app,
    );
    let max = scroll.borrow().max_offset();
    assert!(max > 200.0, "the fixture transcript scrolls: max {max}");
    scroll.borrow_mut().scroll_by(-max / 2.0);

    let commands = render_element(&mut view, size, &app);
    let fades: Vec<(bool, crate::geometry::RectF)> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRectFadeTop { rect, .. } => Some((true, *rect)),
            RenderCommand::FillRectFadeBottom { rect, .. } => Some((false, *rect)),
            _ => None,
        })
        .collect();
    let top = fades
        .iter()
        .find(|(is_top, _)| *is_top)
        .map(|(_, rect)| *rect)
        .expect("scrolled content fades under the top edge");
    let bottom = fades
        .iter()
        .find(|(is_top, _)| !*is_top)
        .map(|(_, rect)| *rect)
        .expect("content fading above the composer draws a bottom edge");
    assert_eq!(top.height(), CHAT_EDGE_FADE_HEIGHT);
    assert_eq!(bottom.height(), CHAT_EDGE_FADE_HEIGHT);
    assert_eq!(top.min_x(), 0.0);
    assert_eq!(top.width(), size.x, "the top fade spans the chat column");
    assert_eq!(bottom.width(), size.x);
    assert!(
        (bottom.max_y() - top.height() - (size.y - bottom.height())).abs() > 1.0
            || bottom.min_y() > top.max_y(),
        "the top and bottom bands sit on their own edges: {top:?} {bottom:?}"
    );

    // The composer is painted after — and below — the bottom band, so the
    // card is never dissolved by its own fade.
    let bottom_index = commands
        .iter()
        .position(|command| matches!(command, RenderCommand::FillRectFadeBottom { .. }))
        .expect("bottom fade painted");
    let composer_index = commands.iter().enumerate().skip(bottom_index + 1).find_map(
        |(index, command)| match command {
            RenderCommand::FillRect {
                color,
                corner_radius,
                ..
            } if *color == app.theme.color(ColorToken::Surface)
                && (*corner_radius - crate::elements::COMPOSER_CARD_RADIUS).abs() < 0.01 =>
            {
                Some(index)
            }
            _ => None,
        },
    );
    if let Some(composer_index) = composer_index {
        let composer_top = commands[composer_index - 1..=composer_index]
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect { rect, .. } => Some(rect.min_y()),
                _ => None,
            })
            .unwrap_or(f32::INFINITY);
        assert!(
            bottom.max_y() <= composer_top + 0.5,
            "the bottom band ends above the composer card: {bottom:?} vs {composer_top}"
        );
    }

    // The overlay is the shared component, not an ad-hoc rectangle.
    let mut single = EdgeFade::bottom(app.theme.color(ColorToken::ContentBg)).finish();
    let single_commands = render_element(&mut single, size, &app);
    assert!(single_commands
        .iter()
        .any(|command| matches!(command, RenderCommand::FillRectFadeBottom { .. })));
}

#[test]
fn an_empty_or_short_chat_draws_no_edge_bands() {
    use crate::elements::ScrollState;
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let short = vec![ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text("A short answer with nothing to scroll.")],
    )];
    for messages in [Vec::new(), short] {
        let scroll = Rc::new(RefCell::new(ScrollState::following()));
        let mut view = ChatView::new()
            .with_messages(messages)
            .with_scroll_state(scroll)
            .finish();
        let commands = render_element(&mut view, vec2f(600.0, 480.0), &app);
        assert!(
            !commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRectFadeTop { .. } | RenderCommand::FillRectFadeBottom { .. }
            )),
            "an empty or short chat has no first/last row to fade"
        );
    }
}

/// The dissolve is paint only: a wheel over the top band still scrolls the
/// transcript underneath it.
#[test]
fn a_wheel_over_the_top_fade_reaches_the_transcript() {
    use crate::elements::{EventContext, ScrollState};
    use crate::render::Renderer;

    let app = AppContext::default();
    let messages: Vec<ChatMessage> = (0..40)
        .map(|i| {
            ChatMessage::new(
                ChatRole::Assistant,
                vec![ChatFragment::text(format!(
                    "row {i}\nsecond line\nthird line\nfourth line"
                ))],
            )
        })
        .collect();
    let scroll = Rc::new(RefCell::new(ScrollState::following()));
    let mut view = ChatView::new()
        .with_messages(messages)
        .with_scroll_state(scroll.clone())
        .finish();
    let size = vec2f(600.0, 480.0);
    let _ = view.layout(
        SizeConstraint::loose(size),
        &mut LayoutContext::default(),
        &app,
    );
    let before = scroll.borrow().offset();
    assert!(
        before > 100.0,
        "the fixture starts at the end of its stream"
    );

    let mut paint_ctx = PaintContext::new(Renderer::new());
    view.paint(vec2f(0.0, 0.0), &mut paint_ctx, &app);
    let mut event_ctx = EventContext::default();
    view.dispatch_event(
        &DispatchedEvent::MouseMove {
            position: vec2f(300.0, 12.0),
        },
        &mut event_ctx,
        &app,
    );
    view.dispatch_event(
        &DispatchedEvent::Scroll {
            delta: vec2f(0.0, 120.0),
            precise: false,
            position: None,
        },
        &mut event_ctx,
        &app,
    );
    assert!(
        scroll.borrow().offset() < before,
        "the wheel under the fade moved the transcript: {} -> {}",
        before,
        scroll.borrow().offset()
    );
}

/// In the app the chat column is narrower than the pane (the draggable content
/// lane). The edge bands follow that column, not the pane: they never paint
/// over the empty gutters, the sidebar or the side panel.
#[test]
fn the_edge_bands_stay_inside_the_narrow_content_lane() {
    use crate::elements::{LaneEdge, ScrollState};
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let messages: Vec<ChatMessage> = (0..40)
        .map(|i| {
            ChatMessage::new(
                ChatRole::Assistant,
                vec![ChatFragment::text(format!(
                    "row {i}\nsecond line\nthird line\nfourth line"
                ))],
            )
        })
        .collect();
    let scroll = Rc::new(RefCell::new(ScrollState::following()));
    let mut view = ChatView::new()
        .with_messages(messages)
        .with_scroll_state(scroll.clone())
        .with_content_lane(
            Some(340.0),
            false,
            None,
            Rc::new(RefCell::new(
                |_x: f32, _edge: LaneEdge, _base: f32, _column: f32| {},
            )),
            Rc::new(RefCell::new(|_x: f32| {})),
            Rc::new(RefCell::new(|| {})),
        )
        .finish();
    let size = vec2f(900.0, 480.0);
    let _ = view.layout(
        SizeConstraint::loose(size),
        &mut LayoutContext::default(),
        &app,
    );
    let max = scroll.borrow().max_offset();
    scroll.borrow_mut().scroll_by(-max / 2.0);
    let commands = render_element(&mut view, size, &app);

    let fades: Vec<crate::geometry::RectF> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRectFadeTop { rect, .. }
            | RenderCommand::FillRectFadeBottom { rect, .. } => Some(*rect),
            _ => None,
        })
        .collect();
    assert_eq!(fades.len(), 2, "both chat edges are painted: {fades:?}");
    let (expected_x, expected_width) = crate::elements::lane_column(size.x, Some(340.0));
    assert!(
        expected_width < size.x,
        "the fixture keeps the lane narrower than the pane"
    );
    for rect in fades {
        assert!(
            (rect.width() - expected_width).abs() < 1.0,
            "the band is the content lane's width, not the pane's: {rect:?} vs {expected_width}"
        );
        assert!(
            (rect.min_x() - expected_x).abs() < 1.0,
            "the band is centred in the lane, away from the gutters: {rect:?} vs {expected_x}"
        );
    }
}

/// LQ: a new turn's live tool/thinking row lands BELOW the newest user
/// prompt. The previous turn's assistant row above that prompt never hosts it,
/// and the running phase is not duplicated.
#[test]
fn a_new_turn_live_tool_row_lands_below_the_newest_user_message() {
    use std::time::Duration;

    use crate::elements::{TurnActivity, TurnStatus};
    use crate::render::RenderCommand;
    use crate::test_util::render_element;
    use crate::theme::Theme;

    let size = vec2f(760.0, 700.0);
    for theme in [Theme::dark(), Theme::light()] {
        let app = AppContext {
            theme: theme.clone(),
            ..AppContext::default()
        };
        let first_prompt = ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text("Run the suite and tell me what broke.")],
        );
        let previous_assistant = ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text("The earlier turn finished.")],
        );
        let later_prompt = ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text("One more thing: check the docs.")],
        );
        let status = TurnStatus::busy(
            TurnActivity::Tool {
                name: "read_file".to_string(),
                arguments: r#"{"path":"src/parser.rs"}"#.to_string(),
            },
            Some(Duration::from_secs(5)),
            1,
        );
        let mut view = ChatView::new()
            .without_composer()
            .with_messages(vec![first_prompt, previous_assistant, later_prompt])
            .with_turn_status(status)
            .with_animations(false)
            .finish();
        let commands = render_element(&mut view, size, &app);
        let origin = |needle: &str| {
            commands.iter().find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text.starts_with(needle) => {
                    Some(*origin)
                }
                _ => None,
            })
        };
        let earlier = origin("The earlier turn").expect("the earlier assistant reply paints");
        let later = origin("One more thing").expect("the newest message paints");
        let live = origin("Reading files 5s").expect("the new turn's live row paints");
        assert!(
            earlier.y < later.y && later.y < live.y,
            "the new turn's live row lands below the newest prompt in {}: \
             earlier {earlier:?}, newest {later:?}, live {live:?}",
            theme.name
        );
        let live_rows = commands
            .iter()
            .filter(|command| {
                matches!(
                    command,
                    RenderCommand::DrawText { text, .. } if text.starts_with("Reading files 5s")
                )
            })
            .count();
        assert_eq!(
            live_rows, 1,
            "the running phase is drawn once, below the newest message ({})",
            theme.name
        );
    }
}

/// LQ: a new turn's live thinking row lands BELOW the newest user prompt,
/// never above it on the previous turn's row. Dark and light both paint it.
#[test]
fn new_turn_live_thinking_lands_below_the_newest_user_message() {
    use std::time::Duration;

    use crate::elements::{TurnActivity, TurnStatus};
    use crate::render::RenderCommand;
    use crate::test_util::render_element;
    use crate::theme::Theme;

    let first = ChatMessage::new(
        ChatRole::User,
        vec![ChatFragment::text("Run the suite and tell me what broke.")],
    );
    let earlier = ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text("The earlier turn finished.")],
    );
    let later = ChatMessage::new(
        ChatRole::User,
        vec![ChatFragment::text("One more thing: check the docs too.")],
    );
    let status = TurnStatus::busy(
        TurnActivity::WaitingForResponse,
        Some(Duration::from_secs(5)),
        0,
    );
    for theme in [Theme::dark(), Theme::light()] {
        let app = AppContext {
            theme: theme.clone(),
            ..AppContext::default()
        };
        let mut view = ChatView::new()
            .without_composer()
            .with_messages(vec![first.clone(), earlier.clone(), later.clone()])
            .with_turn_status(status.clone())
            .with_animations(false)
            .finish();
        let commands = render_element(&mut view, vec2f(760.0, 700.0), &app);
        let y = |needle: &str| {
            commands.iter().find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text.starts_with(needle) => {
                    Some(origin.y)
                }
                _ => None,
            })
        };
        let first_y = y("Run the suite").expect("the first prompt is drawn");
        let earlier_y = y("The earlier turn").expect("the earlier reply is drawn");
        let later_y = y("One more thing").expect("the newest user message is drawn");
        let live = y("Thinking 5s").expect("the live thinking status is drawn");
        assert!(
            first_y < earlier_y && earlier_y < later_y && later_y < live,
            "the new turn's thinking lands below the newest prompt in {}: \
             first {first_y}, earlier {earlier_y}, newest {later_y}, live {live}",
            theme.name
        );
        assert_eq!(
            commands
                .iter()
                .filter(|command| matches!(command, RenderCommand::DrawText { text, .. } if text.starts_with("Thinking 5s")))
                .count(),
            1,
            "the live status is drawn once, below the newest message ({})",
            theme.name
        );
    }
}

/// IU: the closing running-work summary is the newest item only while the
/// pane is idle. A running turn hides it; a later unanswered prompt hides it;
/// the same live tasks bring it back once that prompt is answered and the pane
/// is idle again.
#[test]
fn the_running_summary_shows_only_when_idle_and_newest() {
    use std::time::Duration;

    use crate::elements::chat_content::{RunningWorkItem, RunningWorkKind};
    use crate::elements::{TurnActivity, TurnStatus};
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    let app = AppContext::default();
    let items = vec![RunningWorkItem::new(
        "task-1",
        RunningWorkKind::Task,
        "Run cargo test -p goble-ui",
        "running",
    )
    .with_elapsed(Duration::from_secs(42))];
    let user = ChatMessage::new(ChatRole::User, vec![ChatFragment::text("Run the suite.")]);
    let assistant = ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text("The suite is still running.")],
    );
    let labels = |messages: Vec<ChatMessage>, status: TurnStatus| -> Vec<String> {
        let mut view = ChatView::new()
            .without_composer()
            .with_messages(messages)
            .with_running_work(items.clone())
            .with_turn_status(status)
            .with_animations(false)
            .finish();
        render_element(&mut view, vec2f(640.0, 620.0), &app)
            .into_iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text),
                _ => None,
            })
            .collect()
    };
    let has_summary = |labels: &[String]| labels.iter().any(|text| text == "1 task running");
    let idle = TurnStatus::Idle;
    let busy = TurnStatus::busy(TurnActivity::Thinking, None, 1);

    assert!(
        has_summary(&labels(vec![user.clone(), assistant.clone()], idle.clone())),
        "idle with the reply newest draws the summary"
    );
    assert!(
        !has_summary(&labels(vec![user.clone(), assistant.clone()], busy.clone())),
        "a running main turn hides the summary"
    );
    assert!(
        !has_summary(&labels(
            vec![user.clone(), assistant.clone(), user.clone()],
            idle.clone()
        )),
        "a later unanswered prompt hides the summary"
    );
    assert!(
        !has_summary(&labels(
            vec![user.clone(), assistant.clone(), user.clone()],
            busy.clone()
        )),
        "a running turn with a later prompt hides it too"
    );
    // The later prompt is answered and the turn is idle again: the same live
    // work brings the summary back at the new end of the conversation.
    assert!(
        has_summary(&labels(
            vec![user, assistant.clone(), assistant.clone()],
            idle.clone()
        )),
        "idle again with live work draws the summary at the new end"
    );
}

/// KG (TODO 2149-2151): Settings → Appearance → Chat Layout's context
/// indicator controls a ring-only composer control immediately after the
/// access mode. Its arc follows the latest call's input against the model's
/// declared context window; off removes it and the footer closes up. Dark and
/// light both draw it in their own theme inks and never add text/percentage.
#[test]
fn chat_layout_context_indicator_ring_follows_real_usage_after_access_mode() {
    use crate::color::ColorU;
    use crate::elements::{
        ApprovalMode, Element, LayoutContext, PaintContext, SizeConstraint, CONTEXT_RING_SIZE,
        CONTEXT_RING_STROKE,
    };
    use crate::geometry::vec2f;
    use crate::render::{RenderCommand, Renderer};
    use crate::theme::Theme;
    use goble_core::llm::TokenUsage;

    fn render(
        theme: Theme,
        enabled: bool,
        input: Option<u64>,
        window: Option<u64>,
    ) -> (Vec<RenderCommand>, AppContext) {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let last_call = input.map(|input| TokenUsage {
            input,
            cached: None,
            output: 40,
        });
        let mut view = ChatView::new()
            .with_messages(vec![ChatMessage::new(
                ChatRole::Assistant,
                vec![ChatFragment::text("Done.")],
            )])
            .with_composer_focused(true)
            .with_composer_model_label("DeepSeek V4 Flash")
            .with_composer_approval_mode(ApprovalMode::AlwaysApprove)
            .with_on_select_approval_mode(|_| {})
            .with_on_send(|_| {})
            .with_usage(last_call.unwrap_or_default())
            .with_usage_detail(last_call, input.map(|_| 1).unwrap_or(0), window)
            .with_context_indicator(enabled)
            .finish();
        let _ = view.layout(
            SizeConstraint::loose(vec2f(720.0, 640.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        view.paint(vec2f(0.0, 0.0), &mut ctx, &app);
        let commands = ctx
            .renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default();
        (commands, app)
    }

    let ring_track = |commands: &[RenderCommand]| -> Option<(crate::geometry::RectF, ColorU)> {
        commands.iter().find_map(|command| match command {
            RenderCommand::StrokeRect {
                rect,
                color,
                width,
                corner_radius,
            } if (*width - CONTEXT_RING_STROKE).abs() < 0.001
                && (*corner_radius - CONTEXT_RING_SIZE / 2.0).abs() < 0.001
                && (rect.width() - CONTEXT_RING_SIZE).abs() < 0.001
                && (rect.height() - CONTEXT_RING_SIZE).abs() < 0.001 =>
            {
                Some((*rect, *color))
            }
            _ => None,
        })
    };
    let ring_arc = |commands: &[RenderCommand]| -> usize {
        commands
            .iter()
            .filter(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    corner_radius,
                    ..
                } => {
                    (rect.width() - CONTEXT_RING_STROKE).abs() < 0.01
                        && (rect.height() - CONTEXT_RING_STROKE).abs() < 0.01
                        && (*corner_radius - CONTEXT_RING_STROKE / 2.0).abs() < 0.001
                }
                _ => false,
            })
            .count()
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

    let window = 128_000;
    for theme in [Theme::dark(), Theme::light()] {
        let (off, _) = render(theme.clone(), false, Some(96_000), Some(window));
        assert!(
            ring_track(&off).is_none() && ring_arc(&off) == 0,
            "setting off draws no indicator: {:?}",
            theme.name
        );

        let (empty, _) = render(theme.clone(), true, Some(0), Some(window));
        let (quarter, _) = render(theme.clone(), true, Some(32_000), Some(window));
        let (most, _) = render(theme.clone(), true, Some(112_000), Some(window));
        let (full, _) = render(theme.clone(), true, Some(window), Some(window));
        let (unknown, _) = render(theme.clone(), true, Some(64_000), None);
        assert_eq!(
            ring_arc(&empty),
            0,
            "zero usage is the empty ring only ({})",
            theme.name
        );
        assert_eq!(
            ring_arc(&unknown),
            0,
            "an unknown context window stays an honest empty ring ({})",
            theme.name
        );
        assert!(
            ring_arc(&quarter) > 0 && ring_arc(&most) > ring_arc(&quarter),
            "real usage fills the arc progressively ({}): quarter {}, most {}",
            theme.name,
            ring_arc(&quarter),
            ring_arc(&most)
        );
        // Full clamps to the whole ring stroke, not overflowing.
        let full_tracks = full
            .iter()
            .filter(|command| {
                matches!(command, RenderCommand::StrokeRect { width, corner_radius, .. }
                if (*width - CONTEXT_RING_STROKE).abs() < 0.001
                    && (*corner_radius - CONTEXT_RING_SIZE / 2.0).abs() < 0.001)
            })
            .count();
        assert_eq!(
            full_tracks, 2,
            "a full ring draws track + full stroke ({})",
            theme.name
        );

        let (track, track_color) = ring_track(&most).expect("the enabled ring is drawn");
        let (_, app) = render(theme.clone(), true, Some(112_000), Some(window));
        let arc_color = most
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    color,
                    corner_radius,
                } if (rect.width() - CONTEXT_RING_STROKE).abs() < 0.01
                    && (rect.height() - CONTEXT_RING_STROKE).abs() < 0.01
                    && (*corner_radius - CONTEXT_RING_STROKE / 2.0).abs() < 0.001 =>
                {
                    Some(*color)
                }
                _ => None,
            })
            .expect("the arc paints progress segments");
        assert_ne!(track_color, arc_color);
        assert_eq!(
            arc_color,
            app.theme.live_accent(),
            "progress uses the live accent ink in {}",
            theme.name
        );
        // Immediately after the access mode: to the right of its label and at
        // the same vertical centre as its icon.
        let label_origin = most
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "Full access" => {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the access-mode label is drawn");
        let icon = most
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon {
                    name, origin, size, ..
                } if name == "shield-alert" => Some((*origin, *size)),
                _ => None,
            })
            .expect("the access-mode icon is drawn");
        assert!(
            track.min_x() > label_origin.x && track.min_x() > icon.0.x,
            "the ring follows the access-mode control ({})",
            theme.name
        );
        assert!(
            ((track.min_y() + track.height() / 2.0) - (icon.0.y + icon.1 / 2.0)).abs() < 1.0,
            "the ring shares the access-mode control's vertical centre ({})",
            theme.name
        );
        // Ring only: no percentage or context label is added anywhere.
        let drawn = texts(&most);
        assert!(
            !drawn.iter().any(|text| text.contains('%')),
            "no percentage text is drawn ({})",
            theme.name
        );
        assert_eq!(track.width(), CONTEXT_RING_SIZE);
    }
}

/// LQ: an empty/new conversation draws no context ring at all, even with the
/// indicator enabled and real usage already seeded. Once the conversation has a
/// message the ring appears. Covers both themes and the side-panel-style view.
#[test]
fn empty_conversation_draws_no_context_ring_until_it_has_messages() {
    use crate::elements::{
        ApprovalMode, ContextUsage, Element, LayoutContext, PaintContext, SizeConstraint,
        CONTEXT_RING_SIZE, CONTEXT_RING_STROKE,
    };
    use crate::geometry::vec2f;
    use crate::render::{RenderCommand, Renderer};
    use crate::theme::Theme;
    use goble_core::llm::{ContextBreakdown, TokenUsage};

    fn render(theme: Theme, messages: Vec<ChatMessage>, side_panel: bool) -> Vec<RenderCommand> {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let usage = ContextUsage::new(
            718_000,
            Some(1_048_576),
            Some(ContextBreakdown {
                system_tokens: 6_100,
                tools_tokens: 9_300,
                message_tokens: 515_000,
            }),
        );
        let mut view = ChatView::new()
            .with_messages(messages)
            .with_composer_focused(true)
            .with_composer_model_label("DeepSeek V4 Flash")
            .with_composer_approval_mode(ApprovalMode::AlwaysApprove)
            .with_on_select_approval_mode(|_| {})
            .with_on_send(|_| {})
            .with_usage(TokenUsage {
                input: 718_000,
                cached: None,
                output: 40,
            })
            .with_usage_detail(Some(TokenUsage {
                input: 718_000,
                cached: None,
                output: 40,
            }), 1, Some(1_048_576))
            .with_context_usage(usage)
            .with_context_indicator(true);
        if side_panel {
            view = view.with_context_row(false);
        }
        let mut view = view.finish();
        let _ = view.layout(
            SizeConstraint::loose(vec2f(720.0, 640.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        view.paint(vec2f(0.0, 0.0), &mut ctx, &app);
        ctx.renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default()
    }
    let ring_track = |commands: &[RenderCommand]| -> bool {
        commands.iter().any(|command| {
            matches!(
                command,
                RenderCommand::StrokeRect {
                    rect,
                    width,
                    corner_radius,
                    ..
                } if (*width - CONTEXT_RING_STROKE).abs() < 0.001
                    && (*corner_radius - CONTEXT_RING_SIZE / 2.0).abs() < 0.001
                    && (rect.width() - CONTEXT_RING_SIZE).abs() < 0.001
                    && (rect.height() - CONTEXT_RING_SIZE).abs() < 0.001
            )
        })
    };
    let has_context_text = |commands: &[RenderCommand]| -> bool {
        commands.iter().any(|command| {
            matches!(
                command,
                RenderCommand::DrawText { text, .. } if text.contains("of context used")
            )
        })
    };

    for theme in [Theme::dark(), Theme::light()] {
        for side_panel in [false, true] {
            let empty = render(theme.clone(), Vec::new(), side_panel);
            assert!(
                !ring_track(&empty) && !has_context_text(&empty),
                "an empty conversation draws no ring or popover ({}, side={side_panel})",
                theme.name
            );

            let with_content = render(
                theme.clone(),
                vec![ChatMessage::new(
                    ChatRole::User,
                    vec![ChatFragment::text("Summarize what changed.")],
                )],
                side_panel,
            );
            assert!(
                ring_track(&with_content),
                "once the conversation has content the ring appears ({}, side={side_panel})",
                theme.name
            );
        }
    }
}
