//! Horizontal table behaviour: a table that fits fills the lane without
//! scrolling; a wider one gets one horizontal viewport with a track, a thumb
//! and edge fades, while the transcript itself never scrolls sideways.

use super::super::ChatMessageBubble;
use super::*;
use crate::elements::chat_content::{ChatFragment, ChatRole};
use crate::elements::AppContext;
use crate::event::DispatchedEvent;
use crate::geometry::vec2f;
use crate::render::RenderCommand;
use crate::theme::ColorToken;

const BAND: f32 = 32.0;

fn table_bubble(header: &[&str], rows: &[&[&str]]) -> ChatMessageBubble {
    ChatMessageBubble::new(
        ChatRole::Assistant,
        vec![ChatFragment::table(
            header.iter().map(|cell| cell.to_string()).collect(),
            rows.iter()
                .map(|row| row.iter().map(|cell| cell.to_string()).collect())
                .collect(),
        )],
    )
}

fn table_outline(commands: &[RenderCommand]) -> crate::geometry::RectF {
    table_outline_and_radius(commands).0
}

/// The table card's border and the radius it is stroked with.
fn table_outline_and_radius(commands: &[RenderCommand]) -> (crate::geometry::RectF, f32) {
    commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::StrokeRect {
                rect,
                corner_radius,
                ..
            } => Some((*rect, *corner_radius)),
            _ => None,
        })
        .expect("the table is outlined")
}

fn header_fill_commands(
    commands: &[RenderCommand],
    app: &AppContext,
) -> Vec<(crate::geometry::RectF, f32)> {
    let surface = app.theme.color(ColorToken::SurfaceRaised);
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == surface => Some((*rect, *corner_radius)),
            _ => None,
        })
        .collect()
}

fn background_fill_commands(
    commands: &[RenderCommand],
    app: &AppContext,
) -> Vec<(crate::geometry::RectF, f32)> {
    let bg = app.theme.color(ColorToken::Bg);
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == bg => Some((*rect, *corner_radius)),
            _ => None,
        })
        .collect()
}

fn has_right_fade(commands: &[RenderCommand]) -> bool {
    commands
        .iter()
        .any(|command| matches!(command, RenderCommand::FillRectFadeRight { .. }))
}

fn has_left_fade(commands: &[RenderCommand]) -> bool {
    commands
        .iter()
        .any(|command| matches!(command, RenderCommand::FillRectFadeLeft { .. }))
}

/// The rounded 3 px bar the viewport draws for its track/thumb.
fn scrollbar_bars(commands: &[RenderCommand]) -> Vec<crate::geometry::RectF> {
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, .. }
                if (rect.height() - 3.0).abs() < f32::EPSILON && rect.width() > 12.0 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .collect()
}

#[test]
fn three_columns_fill_the_lane_without_any_scroll() {
    let app = AppContext::default();
    let width = 900.0;
    let mut bubble = table_bubble(
        &["File", "Summary", "Notes"],
        &[&["a.rs", "beta", "gamma"], &["b.rs", "delta", "epsilon"]],
    );
    let commands = paint_bubble_at(&mut bubble, &app, width);
    let outline = table_outline(&commands);
    assert!(
        (outline.width() - (width - BAND)).abs() < 1.0,
        "a fitting 3-column table uses the chat's full content width: {} vs {}",
        outline.width(),
        width - BAND
    );
    assert!(
        !has_right_fade(&commands) && !has_left_fade(&commands),
        "a fitting table draws no edge fades"
    );
    assert!(
        scrollbar_bars(&commands).is_empty(),
        "a fitting table draws no scrollbar"
    );
    let size = bubble.size().expect("the bubble is laid out");
    assert_eq!(size.x, width, "the row still claims the lane");
}

#[test]
fn four_columns_overflow_with_a_track_and_a_right_fade() {
    let app = AppContext::default();
    let width = 700.0;
    let lane = width - BAND;
    let mut bubble = table_bubble(
        &[
            "Deployment target environment",
            "Runtime container image",
            "Model artifact checkpoint",
            "Evaluation job name",
        ],
        &[
            &[
                "modal-l4-l40s-eu-west",
                "carlasim/carla:0.9.15-vulkan-headless",
                "policy_best_checkpoint_0042.pt",
                "closed-loop-baseline-video-eval",
            ],
            &[
                "modal-a100-us-east",
                "carlasim/carla:0.9.15-vulkan-server",
                "policy_next_checkpoint_0043.pt",
                "dagger-plus-ppo-final-eval",
            ],
        ],
    );
    let commands = paint_bubble_at(&mut bubble, &app, width);
    let (outline, radius) = table_outline_and_radius(&commands);
    assert!(
        (outline.width() - lane).abs() < 1.0,
        "the card holds the {lane}-wide lane while its columns scroll, got {}",
        outline.width()
    );
    assert!(
        (radius - crate::elements::chat_typography::card_radius(&app)).abs() < 0.01,
        "the card keeps the standard radius while wide, got {radius}"
    );
    assert!(
        bubble.size().expect("laid out").x == width,
        "the transcript row never grows to the table's width"
    );
    assert!(
        has_right_fade(&commands),
        "the right edge fades while more content remains"
    );
    assert!(
        !has_left_fade(&commands),
        "nothing fades at the left edge before the table scrolls"
    );
    let bars = scrollbar_bars(&commands);
    assert_eq!(
        bars.len(),
        2,
        "the viewport draws a track and a thumb, got {bars:?}"
    );
    assert!(
        bars[1].width() < bars[0].width(),
        "the thumb is shorter than the track: {bars:?}"
    );
    assert!(
        (bars[0].min_y() - bars[1].min_y()).abs() < 0.01,
        "the thumb travels on the track"
    );

    // The header is inside the same viewport as the rows: the first body cell
    // starts at its header's x, and every rule sits one row apart.
    let first_body = run_origin(&commands, "modal-l4-l40s-eu-west").x;
    let header = run_origin(&commands, "Deployment target environment").x;
    assert!(
        (first_body - header).abs() < 0.5,
        "the header and body share the first column"
    );
    let mut rules: Vec<f32> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, .. }
                if (rect.height() - 1.0).abs() < f32::EPSILON && rect.width() > 40.0 =>
            {
                Some(rect.min_y())
            }
            _ => None,
        })
        .collect();
    rules.sort_by(f32::total_cmp);
    rules.dedup_by(|a, b| (*a - *b).abs() < 0.5);
    assert!(rules.len() >= 2, "the table has row rules, got {rules:?}");
    let gaps: Vec<f32> = rules.windows(2).map(|pair| pair[1] - pair[0]).collect();
    for gap in &gaps {
        assert!(
            (*gap - gaps[0]).abs() < 0.5,
            "uniform one-line rows keep equal heights: {gaps:?}"
        );
    }
}

#[test]
fn a_narrow_three_column_table_scrolls_and_fades_both_edges() {
    let app = AppContext::default();
    let width = 380.0;
    let lane = width - BAND;
    let mut bubble = table_bubble(
        &[
            "Deployment target environment",
            "Runtime container image",
            "Model artifact checkpoint",
        ],
        &[
            &[
                "modal-l4-l40s-eu-west",
                "carlasim/carla:0.9.15-vulkan-headless",
                "policy_best_checkpoint_0042.pt",
            ],
            &[
                "modal-a100-us-east",
                "carlasim/carla:0.9.15-vulkan-server",
                "policy_next_checkpoint_0043.pt",
            ],
        ],
    );
    let commands = paint_bubble_at(&mut bubble, &app, width);
    let outline = table_outline(&commands);
    assert!(
        (outline.width() - lane).abs() < 1.0,
        "the card holds the narrow {lane}-wide lane while its columns scroll: {}",
        outline.width()
    );
    assert!(
        has_right_fade(&commands),
        "more content remains to the right"
    );
    assert!(
        !has_left_fade(&commands),
        "nothing is hidden on the left yet"
    );

    let before_header = run_origin(&commands, "Deployment target environment").x;
    let before_body = run_origin(&commands, "modal-l4-l40s-eu-west").x;
    let viewport_y = outline.min_y() + outline.height() / 2.0;
    let mut ctx = crate::elements::EventContext::default();
    bubble.dispatch_event(
        &DispatchedEvent::MouseMove {
            position: vec2f(lane / 2.0, viewport_y),
        },
        &mut ctx,
        &app,
    );
    bubble.dispatch_event(
        &DispatchedEvent::Scroll {
            delta: vec2f(-120.0, 0.0),
            precise: true,
            position: None,
        },
        &mut ctx,
        &app,
    );
    let commands = paint_bubble_at(&mut bubble, &app, width);
    assert!(
        has_left_fade(&commands),
        "scrolling right reveals the left edge fade"
    );
    assert!(
        has_right_fade(&commands),
        "more content still remains on the right"
    );
    let after_header = run_origin(&commands, "Deployment target environment").x;
    let after_body = run_origin(&commands, "modal-l4-l40s-eu-west").x;
    assert!(
        after_header < before_header - 100.0,
        "the header scrolls with the body: {before_header} -> {after_header}"
    );
    assert!(
        (before_header - after_header - (before_body - after_body)).abs() < 0.5,
        "header and body move by the same distance"
    );
}

/// The chat CSV card is one rounded card: the border, the header fill, the
/// body and the scroll viewport all share the standard card radius, and no
/// square header fill peeks out at the top corners.
#[test]
fn the_csv_card_rounds_its_header_and_every_corner() {
    let app = AppContext::default();
    let radius = crate::elements::chat_typography::card_radius(&app);
    let mut bubble = table_bubble(
        &["Name", "Value", "Status"],
        &[&["alpha", "1", "ready"], &["beta", "2", "running"]],
    );
    let commands = paint_bubble_at(&mut bubble, &app, 900.0);
    let (outline, border_radius) = table_outline_and_radius(&commands);
    assert!(
        (border_radius - radius).abs() < 0.01,
        "the table border uses the standard card radius: {border_radius} vs {radius}"
    );

    let header = header_fill_commands(&commands, &app);
    let top = header
        .iter()
        .find(|(rect, corner_radius)| {
            (rect.min_y() - outline.min_y()).abs() < 0.01
                && (rect.width() - outline.width()).abs() < 0.5
                && (*corner_radius - radius).abs() < 0.01
        })
        .unwrap_or_else(|| panic!("the header fill starts rounded at the card top: {header:?}"));
    assert!(top.0.height() > 0.0);
    assert!(
        !header.iter().any(|(rect, corner_radius)| {
            *corner_radius == 0.0
                && (rect.min_y() - outline.min_y()).abs() < 0.01
                && rect.width() > 2.0
        }),
        "a square header fill at the top would show square corners: {header:?}"
    );

    let background = background_fill_commands(&commands, &app);
    for (x, y, label) in [
        (outline.min_x(), outline.min_y(), "top-left"),
        (outline.max_x(), outline.min_y(), "top-right"),
        (outline.min_x(), outline.max_y(), "bottom-left"),
        (outline.max_x(), outline.max_y(), "bottom-right"),
    ] {
        assert!(
            background.iter().any(|(rect, corner_radius)| {
                let near_x = if x == outline.min_x() {
                    (rect.min_x() - x).abs() < 0.01
                } else {
                    (rect.max_x() - x).abs() < 0.01
                };
                let near_y = if y == outline.min_y() {
                    (rect.min_y() - y).abs() < 1.0
                } else {
                    (rect.max_y() - y).abs() < 1.0
                };
                near_x
                    && near_y
                    && *corner_radius == 0.0
                    && rect.width() < radius
                    && rect.height() < radius
            }),
            "the {label} corner is clipped back to the card background: {background:?}"
        );
    }
}

/// The Markdown preview renders its GFM table through the same card, so the
/// preview table gets the same rounded header and border as the chat CSV.
#[test]
fn the_markdown_preview_table_uses_the_rounded_card() {
    let app = AppContext::default();
    let message = crate::elements::chat_content::ChatMessage::from_markdown(
        ChatRole::Assistant,
        "| File | Summary |\n| --- | --- |\n| a.rs | entry point |\n",
    );
    let mut bubble = ChatMessageBubble::new(message.role, message.fragments);
    let commands = paint_bubble_at(&mut bubble, &app, 700.0);
    let (_outline, radius) = table_outline_and_radius(&commands);
    assert!(
        (radius - crate::elements::chat_typography::card_radius(&app)).abs() < 0.01,
        "the preview table is a standard rounded card: {radius}"
    );
    let header = header_fill_commands(&commands, &app);
    assert!(
        header
            .iter()
            .any(|(_, corner_radius)| (*corner_radius - radius).abs() < 0.01),
        "the preview header fill is rounded with the card: {header:?}"
    );
}

/// A tall table keeps the card radius at all four corners too (the corner
/// clip is computed from the final card height, not from a one-row guess).
#[test]
fn a_tall_table_keeps_its_rounded_corners() {
    let app = AppContext::default();
    let rows: Vec<[&str; 2]> = (0..24)
        .map(|index| {
            [
                Box::leak(format!("file_{index:02}.rs").into_boxed_str()) as &str,
                Box::leak(format!("summary {index}").into_boxed_str()) as &str,
            ]
        })
        .collect();
    let row_refs: Vec<&[&str]> = rows.iter().map(|row| &row[..]).collect();
    let mut bubble = table_bubble(&["File", "Summary"], &row_refs);
    let commands = paint_bubble_at(&mut bubble, &app, 900.0);
    let (outline, radius) = table_outline_and_radius(&commands);
    let expected = crate::elements::chat_typography::card_radius(&app);
    assert!((radius - expected).abs() < 0.01);
    assert!(
        outline.height() > 300.0,
        "the tall table keeps its real height: {outline:?}"
    );
    let background = background_fill_commands(&commands, &app);
    assert!(
        background.iter().any(|(rect, corner_radius)| {
            *corner_radius == 0.0
                && (rect.min_x() - outline.min_x()).abs() < 0.01
                && (rect.max_y() - outline.max_y()).abs() < 1.0
        }) && background.iter().any(|(rect, corner_radius)| {
            *corner_radius == 0.0
                && (rect.max_x() - outline.max_x()).abs() < 0.01
                && (rect.max_y() - outline.max_y()).abs() < 1.0
        }),
        "the tall table's bottom corners are clipped: {background:?}"
    );
}

#[test]
fn the_table_scrollbar_is_one_visible_track_not_a_transcript_overflow() {
    let app = AppContext::default();
    let width = 700.0;
    let mut bubble = table_bubble(
        &[
            "Deployment target environment",
            "Runtime container image",
            "Model artifact checkpoint",
            "Evaluation job name",
        ],
        &[&[
            "modal-l4-l40s-eu-west",
            "carlasim/carla:0.9.15-vulkan-headless",
            "policy_best_checkpoint_0042.pt",
            "closed-loop-baseline-video-eval",
        ]],
    );
    let commands = paint_bubble_at(&mut bubble, &app, width);
    // Exactly one horizontal viewport clips the table, and the transcript's
    // own width is unchanged: the scrolling is inside the table, nowhere else.
    let clips: Vec<_> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::ClipRect(rect) => Some(*rect),
            _ => None,
        })
        .collect();
    assert_eq!(
        clips.len(),
        1,
        "one clip: the table viewport, got {clips:?}"
    );
    assert!(
        (clips[0].width() - (width - BAND)).abs() < 1.0,
        "the clip is the chat lane, not the table's full width: {clips:?}"
    );
    assert_eq!(
        bubble.size().expect("laid out").x,
        width,
        "the transcript itself does not scroll horizontally"
    );
}
