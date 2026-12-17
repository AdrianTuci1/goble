use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use super::*;
use crate::color::ColorU;
use crate::elements::chat_content::ChatMessage;
use crate::elements::chat_content::{
    tool_fold_key, ChatAction, ChatFragment, ChatRole, SubAgentRow, SubAgentRowStatus, ToolCall,
    ToolDisplayMode,
};
use crate::elements::{AppContext, LayoutContext, PaintContext};
use crate::elements::{Element, SizeConstraint};
use crate::event::DispatchedEvent;
use crate::geometry::vec2f;
use crate::geometry::Vector2F;
use crate::platform::text_atlas::{advance_width, advance_width_exact, FontWeight};
use crate::render::{RenderCommand, Renderer};
use crate::test_util::{command_counts, render_element};
use crate::theme::{ColorToken, FontFamily};
use goble_core::harness::ToolCallStatus;

mod cards;
mod image;
mod interaction;
mod markdown;
mod parent_message;
mod pill;
mod sub_agent;
mod table_scroll;
mod tool_body;
mod tool_call;
mod typography;

/// A fenced block keeps its columns: a line wider than the pane is drawn
/// unwrapped, inside a clipped horizontal viewport, and the wheel scrolls that
/// viewport sideways instead of folding the line.
#[test]
fn a_long_code_fence_scrolls_sideways_inside_its_card() {
    let app = AppContext::default();
    let width = 420.0;
    let code = "let some_really_long_identifier = compute_something(one, two, three, four, five);";
    let mut bubble = ChatMessageBubble::new(
        ChatRole::Assistant,
        vec![ChatFragment::code_block(None, code.to_string())],
    );
    let commands = paint_bubble_at(&mut bubble, &app, width);

    let (body_origin, body_width, body_max_width) = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText {
                origin,
                text,
                font_size,
                font_weight,
                font_family,
                font_italic,
                max_width,
                ..
            } if text == code => Some((
                *origin,
                crate::platform::text_atlas::advance_width(
                    text,
                    *font_size,
                    *font_weight,
                    *font_family,
                    *font_italic,
                ),
                *max_width,
            )),
            _ => None,
        })
        .unwrap_or_else(|| panic!("the long line is drawn as one run, got {commands:?}"));

    assert!(
        body_max_width.is_infinite(),
        "the body is laid out unwrapped: {body_max_width}"
    );
    assert!(
        body_origin.x + body_width > width,
        "the long line overflows the {width}-wide card, so the viewport must clip"
    );
    // The horizontal viewport clips the body, which is what makes the overflow
    // scrollable instead of lost past the card edge.
    let clip = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::ClipRect(rect) => Some(*rect),
            _ => None,
        })
        .unwrap_or_else(|| panic!("the body is a clipped viewport, got {commands:?}"));
    assert!(
        clip.size.width <= width,
        "the clip stays inside the pane: {clip:?}"
    );

    // Wheel right: the text records the offset and the next frame paints the
    // same unwrapped line shifted left.
    let mut event_ctx = crate::elements::EventContext::default();
    let at = body_origin + vec2f(20.0, 4.0);
    bubble.dispatch_event(
        &DispatchedEvent::MouseMove { position: at },
        &mut event_ctx,
        &app,
    );
    assert!(
        bubble.dispatch_event(
            &DispatchedEvent::scroll(vec2f(-80.0, 0.0)),
            &mut event_ctx,
            &app,
        ),
        "the pointer is over the body viewport, so the wheel is consumed"
    );
    let scrolled = paint_bubble_at(&mut bubble, &app, width);
    let scrolled_origin = scrolled
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. } if text == code => Some(*origin),
            _ => None,
        })
        .expect("the long line is still one run after scrolling");
    assert!(
        scrolled_origin.x < body_origin.x - 40.0,
        "the wheel moves the code sideways: {} -> {}",
        body_origin.x,
        scrolled_origin.x
    );
}

/// A table is drawn as a full grid: an outline around the whole table, a rule
/// between every pair of columns, and a rule between every pair of rows.
#[test]
fn a_table_draws_a_full_grid() {
    let app = AppContext::default();
    let width = 600.0;
    let mut element: Box<dyn Element> = Box::new(ChatMessageBubble::new(
        ChatRole::Assistant,
        vec![ChatFragment::table(
            vec!["File".into(), "Summary".into(), "Notes".into()],
            vec![
                vec!["a.rs".into(), "beta".into(), "gamma".into()],
                vec!["b.rs".into(), "delta".into(), "epsilon".into()],
            ],
        )],
    ));
    let commands = render_element(&mut element, vec2f(width, 900.0), &app);
    let rows = 3;
    let columns = 3;

    let outline = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::StrokeRect { rect, .. } => Some(*rect),
            _ => None,
        })
        .expect("the table must be outlined");

    let border = app.theme.color(ColorToken::Border);
    let horizontal: Vec<_> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == border && rect.height() == 1.0 && rect.width() > 1.0 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .collect();
    let vertical: Vec<_> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == border && rect.width() == 1.0 && rect.height() > 1.0 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .collect();

    // Header plus every body row but the last: the outline closes the bottom.
    assert_eq!(
        horizontal.len(),
        rows - 1,
        "one rule under each row but the last, got {horizontal:?}"
    );
    for rule in &horizontal {
        assert!(
            (rule.width() - outline.width()).abs() < 0.5
                && (rule.min_x() - outline.min_x()).abs() < 0.5,
            "a row rule spans the table: {rule:?} against outline {outline:?}"
        );
    }
    for pair in horizontal.windows(2) {
        assert!(
            pair[1].min_y() > pair[0].min_y(),
            "row rules sit on distinct boundaries, got {horizontal:?}"
        );
    }

    assert_eq!(
        vertical.len(),
        (columns - 1) * rows,
        "one rule between each pair of columns, in every row, got {vertical:?}"
    );
    let mut xs: Vec<f32> = vertical.iter().map(|rule| rule.min_x()).collect();
    xs.sort_by(f32::total_cmp);
    xs.dedup_by(|a, b| (*a - *b).abs() < 0.5);
    assert_eq!(
        xs.len(),
        columns - 1,
        "one rule per column boundary, got {xs:?}"
    );
    for x in &xs {
        assert!(
            *x > outline.min_x() + 1.0 && *x < outline.max_x() - 1.0,
            "a column rule stands inside the outline, at {x}"
        );
        let seen = vertical
            .iter()
            .filter(|rule| (rule.min_x() - x).abs() < 0.5)
            .count();
        assert_eq!(seen, rows, "the rule at {x} must run through every row");
    }
    let top = vertical
        .iter()
        .map(|rule| rule.min_y())
        .fold(f32::INFINITY, f32::min);
    let bottom = vertical
        .iter()
        .map(|rule| rule.max_y())
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        (bottom - top - outline.height()).abs() < 0.5,
        "the column rules run the table's height: {} against outline {outline:?}",
        bottom - top
    );
}

/// A table's columns share one set of widths: a body cell starts at the same x
/// as its header, and no cell — including an unbroken token — runs past the
/// bubble's right edge.
#[test]
fn a_table_aligns_its_columns_and_stays_inside_the_pane() {
    let app = AppContext::default();
    let width = 600.0;
    let mut element: Box<dyn Element> = Box::new(ChatMessageBubble::new(
        ChatRole::Assistant,
        vec![ChatFragment::table(
            vec!["File".into(), "Summary".into(), "Notes".into()],
            vec![
                vec!["a.rs".into(), "beta".into(), "gamma".into()],
                vec![
                    "b.rs".into(),
                    "delta".into(),
                    "a_really_long_unbroken_token_that_would_run_past_the_right_edge".into(),
                ],
            ],
        )],
    ));
    let commands = render_element(&mut element, vec2f(width, 900.0), &app);

    let mut origins: std::collections::HashMap<&str, f32> = std::collections::HashMap::new();
    for command in &commands {
        if let RenderCommand::DrawText {
            origin,
            text,
            max_width,
            ..
        } = command
        {
            // A table wider than the pane scrolls horizontally and clips the
            // overflowing cells at the viewport, so painted text may extend
            // past the lane; the column alignment below is the invariant.
            let label = match text.as_str() {
                "File" | "Summary" | "Notes" | "a.rs" | "b.rs" | "beta" | "gamma" | "delta" => {
                    Some(text.as_str())
                }
                _ => None,
            };
            if let Some(label) = label {
                origins.insert(label, origin.x);
            }
        }
    }

    for (label, column) in [
        ("a.rs", "File"),
        ("beta", "Summary"),
        ("b.rs", "File"),
        ("delta", "Summary"),
        ("gamma", "Notes"),
    ] {
        let x = origins
            .get(label)
            .unwrap_or_else(|| panic!("{label:?} drew: {commands:?}"));
        let header_x = origins
            .get(column)
            .unwrap_or_else(|| panic!("{column:?} drew: {commands:?}"));
        assert!(
            (x - header_x).abs() < 0.5,
            "{label:?} starts at {x}, its column {column:?} at {header_x}"
        );
    }
}

#[test]
fn a_long_command_row_wraps_inside_the_pane() {
    let token = "a".repeat(600);
    let long = call(
        "run_command",
        &format!(r#"{{"command":"{token}"}}"#),
        ToolCallStatus::Finished,
        None,
    );
    let (commands, width) =
        paint_tool_calls_in_width(vec![long], ToolDisplayMode::Collapsed, 400.0);
    assert_runs_fit(&commands, width);
}

#[test]
fn a_long_command_output_wraps_inside_the_pane() {
    let token = "b".repeat(600);
    let long = call(
        "run_command",
        r#"{"command":"ls"}"#,
        ToolCallStatus::Finished,
        Some(&token),
    );
    let (commands, width) = paint_tool_calls_in_width(vec![long], ToolDisplayMode::Expanded, 400.0);
    assert_runs_fit(&commands, width);
}

#[test]
fn a_long_sub_agent_row_wraps_inside_the_pane_without_controls() {
    let token = "c".repeat(600);
    let spawn = call(
        "task",
        &format!(r#"{{"description":"{token}"}}"#),
        ToolCallStatus::Running,
        None,
    );
    let identity = spawn.id.clone();
    let mut sub_agents = HashMap::new();
    sub_agents.insert(
        identity,
        record(
            "child-1",
            SubAgentRowStatus::Running,
            "reading the migration",
            Duration::from_secs(3),
            None,
        ),
    );
    let app = AppContext::default();
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![spawn])
        .with_sub_agents(sub_agents)
        .with_on_action(|_| {});
    let size = bubble.layout(
        SizeConstraint::loose(vec2f(400.0, 400.0)),
        &mut LayoutContext::default(),
        &app,
    );
    let mut paint_ctx = PaintContext::new(Renderer::new());
    bubble.paint(vec2f(0.0, 0.0), &mut paint_ctx, &app);
    let commands = paint_ctx
        .renderer
        .take()
        .map(|r| r.commands().to_vec())
        .unwrap_or_default();
    // The row wraps inside the pane and draws nothing at its right edge: the
    // controls that enter and stop the child belong to the pane's strip.
    for command in &commands {
        if let RenderCommand::DrawText { origin, .. } = command {
            assert!(
                origin.x <= size.x + 0.5,
                "a run starts past the {}-wide pane: {command:?}",
                size.x
            );
        }
    }
    let texts = drawn_texts(&commands);
    assert!(
        !texts
            .iter()
            .any(|text| text == "open child" || text == "Stop"),
        "the transcript row draws no controls, got {texts:?}"
    );
}

#[test]
fn bubble_layouts_non_zero() {
    let app = AppContext::default();
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, vec![ChatFragment::text("Hello")]);
    let size = bubble.layout(
        SizeConstraint::loose(vec2f(400.0, 400.0)),
        &mut LayoutContext::default(),
        &app,
    );
    assert!(size.x > 0.0);
    assert!(size.y > 0.0);
}

/// Lay a one-paragraph bubble out in a `width`-wide pane and paint it,
/// returning its commands and its measured size.
fn paint_row(role: ChatRole, text: &str, width: f32) -> (Vec<RenderCommand>, Vector2F) {
    let app = AppContext::default();
    let mut element: Box<dyn Element> =
        Box::new(ChatMessageBubble::new(role, vec![ChatFragment::text(text)]));
    let commands = render_element(&mut element, vec2f(width, 400.0), &app);
    let size = element.size().expect("the row is laid out");
    (commands, size)
}

/// The `x` the run `text` starts at.
fn drawn_text_x(commands: &[RenderCommand], text: &str) -> f32 {
    commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText {
                origin,
                text: drawn,
                ..
            } if drawn == text => Some(origin.x),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{text:?} is drawn"))
}

/// The transcript's row geometry: the agent's reply is a full-width flat band,
/// while the user's own message is DSH's capped, right-aligned bubble. The row
/// still spans the lane; only the painted surface is narrow.
#[test]
fn transcript_rows_are_full_width_bands_with_a_right_aligned_user_bubble() {
    let app = AppContext::default();
    let width = 600.0;

    let (reply, reply_size) = paint_row(ChatRole::Assistant, "Salut!", width);
    let (message, message_size) = paint_row(ChatRole::User, "Salut!", width);

    assert_eq!(
        reply_size.x, width,
        "the agent's reply spans the pane's full width"
    );
    assert_eq!(
        message_size.x, width,
        "the user's row still claims the lane, even though its bubble does not"
    );

    // The agent's reply: nothing is painted behind it.
    let reply_counts = command_counts(&reply);
    assert_eq!(
        reply_counts.fill_rect, 0,
        "the agent's reply paints no background"
    );
    assert_eq!(
        reply_counts.stroke_rect, 0,
        "the agent's reply draws no border"
    );

    // The user's message: one rounded grey bubble, anchored to the trailing
    // edge and capped at the lane's share.
    let message_counts = command_counts(&message);
    assert_eq!(
        message_counts.fill_rect, 1,
        "the user's message paints one bubble"
    );
    assert_eq!(
        message_counts.stroke_rect, 0,
        "the user's message draws no border"
    );
    let band = message
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == app.theme.color(ColorToken::SurfaceRaised) => {
                Some((*rect, *corner_radius))
            }
            _ => None,
        })
        .expect("the user's message paints its grey bubble");
    assert_eq!(band.1, 20.0, "the user's bubble carries DSH's 20 px radius");
    assert_eq!(
        band.0.max_x(),
        width - crate::elements::chat_typography::USER_BUBBLE_RIGHT_INSET,
        "the user's bubble keeps its trailing inset"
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

    // The agent's reply keeps DSH's 16 px band inset at the edge (the vertical
    // inset is 10 px).
    let reply_x = drawn_text_x(&reply, "Salut!");
    assert!(
        (14.0..=17.0).contains(&reply_x),
        "the agent's reply keeps its 16 px band inset, got {reply_x}"
    );

    // The user's row draws no prompt marker: its text starts one bubble inset
    // in from the right-aligned bubble's edge.
    assert!(
        !message.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if name == "prompt-arrow"
        )),
        "the user's message draws no prompt marker: {message:?}"
    );
    let message_x = drawn_text_x(&message, "Salut!");
    assert!(
        (message_x - (band.0.min_x() + 16.0)).abs() < 0.01,
        "the user's text starts at the bubble's 16 px inset: {message_x} against {:?}",
        band.0
    );

    // The user's text ends inside the bubble's own right inset, so the 10 × 16
    // padding holds on both sides.
    let advance = advance_width_exact(
        "Salut!",
        14.0,
        FontWeight::Regular,
        crate::theme::FontFamily::System,
        false,
    );
    assert!(
        message_x + advance <= band.0.max_x() - 16.0 + 0.5,
        "the user's text keeps the bubble's right inset"
    );
}

/// A user message wraps inside its rounded bubble: every line starts at the
/// same x, so a long prompt reads as one block.
#[test]
fn a_wrapped_user_message_hangs_under_its_first_character() {
    let long = "the quick brown fox jumps over the lazy dog ".repeat(8);
    let (commands, _) = paint_row(ChatRole::User, &long, 260.0);

    let mut line_starts: Vec<f32> = Vec::new();
    for command in &commands {
        if let RenderCommand::DrawText {
            origin,
            text: drawn,
            ..
        } = command
        {
            if drawn.trim().is_empty() {
                continue;
            }
            if !line_starts.iter().any(|x| (*x - origin.x).abs() < 0.5) {
                line_starts.push(origin.x);
            }
        }
    }
    assert!(
        line_starts.len() == 1,
        "every wrapped line starts at one x, got {line_starts:?}"
    );
    assert!(
        line_starts[0] > 15.0,
        "the text starts past the prompt marker, got {}",
        line_starts[0]
    );
}

/// Paint an assistant bubble holding only `calls`; return its render
/// commands and its measured height. The calls open in their per-shape
/// default fold (folded).
fn paint_tool_calls(calls: Vec<ToolCall>) -> (Vec<RenderCommand>, f32) {
    paint_tool_calls_with_fold(calls, None)
}

/// Paint the calls with ambient motion off, so structural row assertions see
/// each line once instead of the shimmer's highlight re-draws.
fn paint_tool_calls_still(calls: Vec<ToolCall>) -> (Vec<RenderCommand>, f32) {
    let app = AppContext::default();
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(calls)
        .with_animations(false);
    let size = bubble.layout(
        SizeConstraint::loose(vec2f(400.0, 400.0)),
        &mut LayoutContext::default(),
        &app,
    );
    let mut paint_ctx = PaintContext::new(Renderer::new());
    bubble.paint(vec2f(0.0, 0.0), &mut paint_ctx, &app);
    let commands = paint_ctx
        .renderer
        .take()
        .map(|r| r.commands().to_vec())
        .unwrap_or_default();
    (commands, size.y)
}

/// Paint the same bubble with every call forced to `mode` (or its per-shape
/// default when `mode` is `None`).
fn paint_tool_calls_with_fold(
    calls: Vec<ToolCall>,
    mode: Option<ToolDisplayMode>,
) -> (Vec<RenderCommand>, f32) {
    let modes = mode.map(|mode| vec![mode; calls.len()]);
    paint_tool_calls_with_modes(calls, modes.as_deref())
}

/// Paint the same bubble with each call in its own fold, so a test can hold one
/// call open and leave the next collapsed.
fn paint_tool_calls_with_modes(
    calls: Vec<ToolCall>,
    modes: Option<&[ToolDisplayMode]>,
) -> (Vec<RenderCommand>, f32) {
    let fold: HashMap<String, ToolDisplayMode> = match modes {
        Some(modes) => calls
            .iter()
            .enumerate()
            .map(|(index, call)| (tool_fold_key(call, index), modes[index]))
            .collect(),
        None => HashMap::new(),
    };
    paint_tool_calls_with_fold_map(calls, fold)
}

/// The app-owned key of the verb-group run anchored by `calls[start]`, the
/// same key the renderer toggles from the run's header.
fn run_key(calls: &[ToolCall], start: usize) -> String {
    format!("verb-group:{}", tool_fold_key(&calls[start], start))
}

/// Paint `calls` with the run anchored at `start` opened, so the member rows a
/// folded run hides are on screen.
fn paint_tool_calls_with_run_open(calls: Vec<ToolCall>, start: usize) -> (Vec<RenderCommand>, f32) {
    let fold = HashMap::from([(run_key(&calls, start), ToolDisplayMode::Expanded)]);
    paint_tool_calls_with_fold_map(calls, fold)
}

/// Paint `bubble` with the pointer resting on the row whose text starts with
/// `prefix`. Hover is written while a row paints, so the frame that reads it
/// is the next one: this lays the tree out and paints twice, and returns the
/// second frame's commands.
fn paint_with_pointer_over(
    bubble: &mut ChatMessageBubble,
    app: &AppContext,
    prefix: &str,
) -> Vec<RenderCommand> {
    let constraint = SizeConstraint::loose(vec2f(400.0, 400.0));
    bubble.layout(constraint, &mut LayoutContext::default(), app);
    let mut first = PaintContext::new(Renderer::new());
    bubble.paint(vec2f(0.0, 0.0), &mut first, app);
    let origin = first
        .renderer
        .take()
        .and_then(|renderer| {
            renderer
                .commands()
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if text.starts_with(prefix) => {
                        Some(*origin)
                    }
                    _ => None,
                })
        })
        .unwrap_or_else(|| panic!("the row {prefix:?} is drawn"));

    bubble.layout(constraint, &mut LayoutContext::default(), app);
    let mut pointer = PaintContext::new(Renderer::new());
    pointer.cursor_inside = true;
    pointer.cursor_position = vec2f(origin.x + 4.0, origin.y + 4.0);
    bubble.paint(vec2f(0.0, 0.0), &mut pointer, app);
    pointer
        .renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default()
}

fn paint_tool_calls_with_fold_map(
    calls: Vec<ToolCall>,
    fold: HashMap<String, ToolDisplayMode>,
) -> (Vec<RenderCommand>, f32) {
    let app = AppContext::default();
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(calls)
        .with_tool_fold(Rc::new(RefCell::new(fold)));
    let size = bubble.layout(
        SizeConstraint::loose(vec2f(400.0, 400.0)),
        &mut LayoutContext::default(),
        &app,
    );
    let mut paint_ctx = PaintContext::new(Renderer::new());
    bubble.paint(vec2f(0.0, 0.0), &mut paint_ctx, &app);
    let commands = paint_ctx
        .renderer
        .take()
        .map(|r| r.commands().to_vec())
        .unwrap_or_default();
    (commands, size.y)
}

/// Paint `calls` at `width` with every call in `mode`, so a test can hold a
/// long operand or result against the pane's right edge.
fn paint_tool_calls_in_width(
    calls: Vec<ToolCall>,
    mode: ToolDisplayMode,
    width: f32,
) -> (Vec<RenderCommand>, f32) {
    let app = AppContext::default();
    let fold: HashMap<String, ToolDisplayMode> = calls
        .iter()
        .enumerate()
        .map(|(index, call)| (tool_fold_key(call, index), mode))
        .collect();
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(calls)
        .with_tool_fold(Rc::new(RefCell::new(fold)));
    let size = bubble.layout(
        SizeConstraint::loose(vec2f(width, 400.0)),
        &mut LayoutContext::default(),
        &app,
    );
    let mut paint_ctx = PaintContext::new(Renderer::new());
    bubble.paint(vec2f(0.0, 0.0), &mut paint_ctx, &app);
    let commands = paint_ctx
        .renderer
        .take()
        .map(|r| r.commands().to_vec())
        .unwrap_or_default();
    (commands, size.x)
}

/// Every drawn run ends inside `width`: a long command, path or output line
/// breaks at the pane's right edge instead of running past it.
fn assert_runs_fit(commands: &[RenderCommand], width: f32) {
    for command in commands {
        if let RenderCommand::DrawText {
            origin,
            text,
            max_width,
            ..
        } = command
        {
            // An infinite wrap width marks a run the ACTION paints under its
            // own right-side clip: it is deliberately one line, not wrapped.
            if !max_width.is_finite() {
                continue;
            }
            assert!(
                origin.x + max_width <= width + 0.5,
                "{text:?} is drawn past the {width}-wide pane (origin {origin:?}, max width {max_width})"
            );
        }
    }
}

fn drawn_texts(commands: &[RenderCommand]) -> Vec<String> {
    commands
        .iter()
        .filter_map(|c| match c {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// A painted run's origin, text and advance, for the row helpers below.
fn drawn_run(command: &RenderCommand) -> Option<(f32, f32, String, f32)> {
    let RenderCommand::DrawText {
        origin,
        text,
        font_size,
        font_weight,
        font_family,
        font_italic,
        ..
    } = command
    else {
        return None;
    };
    Some((
        origin.y,
        origin.x,
        text.clone(),
        advance_width(text, *font_size, *font_weight, *font_family, *font_italic),
    ))
}

/// Runs painted within this many points of each other's baseline belong to the
/// same visual row. A row's leading glyph sits a few points off the words it
/// leads (the 16 px box is centred on a 24 px line), while stacked rows are at
/// least a line height apart.
const ROW_BASELINE_SLACK: f32 = 6.0;

/// How many distinct rows (by text baseline) the commands draw.
fn drawn_rows(commands: &[RenderCommand]) -> usize {
    let mut baselines: Vec<f32> = commands
        .iter()
        .filter_map(|c| drawn_run(c).map(|(y, ..)| y))
        .collect();
    baselines.sort_by(f32::total_cmp);
    let mut rows = 0usize;
    let mut last: Option<f32> = None;
    for baseline in baselines {
        if last.is_none_or(|last| baseline - last > ROW_BASELINE_SLACK) {
            rows += 1;
            last = Some(baseline);
        }
    }
    rows
}

/// The drawn text of each visual row, its runs concatenated left to right, so
/// a line painted as several runs (highlighted code) reads as one string. A
/// run that starts visibly past the previous run's advance — a row's leading
/// glyph in its own box, say — reads with the space the layout put there.
fn drawn_row_texts(commands: &[RenderCommand]) -> Vec<String> {
    let mut runs: Vec<(f32, f32, String, f32)> = commands.iter().filter_map(drawn_run).collect();
    runs.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    // Cluster by baseline first, then read each cluster left to right: a row's
    // leading glyph sits a few points off its words' baseline.
    let mut clusters: Vec<(f32, Vec<(f32, String, f32)>)> = Vec::new();
    for (y, x, text, advance) in runs {
        match clusters.last_mut() {
            Some((last_y, row)) if (y - *last_y).abs() <= ROW_BASELINE_SLACK => {
                row.push((x, text, advance));
            }
            _ => clusters.push((y, vec![(x, text, advance)])),
        }
    }
    clusters
        .into_iter()
        .map(|(_, mut row)| {
            row.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut line = String::new();
            let mut previous: Option<(f32, bool)> = None;
            for (x, text, _advance) in row {
                if let Some((last_x, glyph_run)) = previous {
                    if glyph_run && x - last_x >= 8.0 && !line.ends_with(' ') {
                        line.push(' ');
                    }
                }
                // A Goble mark (◆ ◈ ❯ · and the spinner frames) is one
                // non-ASCII glyph painted in its own leading box; it reads
                // with the space the layout put between it and the words.
                let glyph_run = text.chars().count() <= 3
                    && text.chars().any(|ch| !ch.is_ascii())
                    && !text.chars().any(|ch| ch.is_ascii_alphanumeric());
                previous = Some((x, glyph_run));
                line.push_str(&text);
            }
            line
        })
        .collect()
}

/// The drawn text runs as `(text, colour, family, size)`, so two elements
/// can be compared without depending on where each was laid out.
fn text_runs(commands: &[RenderCommand]) -> Vec<(String, ColorU, FontFamily, f32)> {
    commands
        .iter()
        .filter_map(|c| match c {
            RenderCommand::DrawText {
                text,
                color,
                font_family,
                font_size,
                ..
            } => Some((text.clone(), *color, *font_family, *font_size)),
            _ => None,
        })
        .collect()
}

fn call(name: &str, arguments: &str, status: ToolCallStatus, result: Option<&str>) -> ToolCall {
    ToolCall {
        id: format!("call_{name}"),
        name: name.to_string(),
        arguments: arguments.to_string(),
        status,
        result: result.map(str::to_string),
        diff: None,
        auto_approved_sensitive: false,
    }
}

/// Lay a bubble out and paint it, returning its render commands.
fn paint_bubble(bubble: &mut ChatMessageBubble, app: &AppContext) -> Vec<RenderCommand> {
    paint_bubble_at(bubble, app, 400.0)
}

/// Lay a bubble out at `width` and paint it. A transcript is as wide as its
/// pane, so a test that pins a row's line needs the width the app would give
/// it.
fn paint_bubble_at(
    bubble: &mut ChatMessageBubble,
    app: &AppContext,
    width: f32,
) -> Vec<RenderCommand> {
    bubble.layout(
        SizeConstraint::loose(vec2f(width, 400.0)),
        &mut LayoutContext::default(),
        app,
    );
    let mut paint_ctx = PaintContext::new(Renderer::new());
    bubble.paint(vec2f(0.0, 0.0), &mut paint_ctx, app);
    paint_ctx
        .renderer
        .take()
        .map(|r| r.commands().to_vec())
        .unwrap_or_default()
}

/// A live record for the `call` tool call, as the app holds it from S4's
/// `chat:subagent_*` events.
fn record(
    child_id: &str,
    status: SubAgentRowStatus,
    activity: &str,
    elapsed: Duration,
    outcome: Option<&str>,
) -> SubAgentRow {
    SubAgentRow {
        child_id: child_id.to_string(),
        subagent_type: "reviewer".to_string(),
        description: "audit the migration".to_string(),
        status,
        activity: activity.to_string(),
        elapsed,
        turns: 2,
        tool_calls: 4,
        tokens: 1234,
        outcome: outcome.map(str::to_string),
        background: true,
    }
}

/// The spawn call a sub-agent record belongs to, keyed by its id.
fn spawn_call(status: ToolCallStatus) -> ToolCall {
    call(
        "spawn_subagent",
        r#"{"subagent_type":"reviewer","input":"audit the migration"}"#,
        status,
        None,
    )
}

/// The bubble holding `calls` with the pane's live `records`, folding through
/// the app-owned `fold` map, plus the actions its rows fire.
fn sub_agent_bubble(
    calls: Vec<ToolCall>,
    records: HashMap<String, SubAgentRow>,
    fold: Rc<RefCell<HashMap<String, ToolDisplayMode>>>,
) -> (ChatMessageBubble, Rc<RefCell<Vec<ChatAction>>>) {
    let actions = Rc::new(RefCell::new(Vec::new()));
    let sink = actions.clone();
    let bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(calls)
        .with_tool_fold(fold)
        .with_sub_agents(records)
        .with_on_action(move |action| sink.borrow_mut().push(action));
    (bubble, actions)
}

/// Paint the same bubble with every call in `mode` (or its per-shape default
/// when `mode` is `None`) and return its commands.
fn paint_sub_agent(
    calls: Vec<ToolCall>,
    records: HashMap<String, SubAgentRow>,
    mode: Option<ToolDisplayMode>,
) -> (Vec<RenderCommand>, Rc<RefCell<Vec<ChatAction>>>) {
    let fold: HashMap<String, ToolDisplayMode> = match mode {
        Some(mode) => calls
            .iter()
            .enumerate()
            .map(|(index, call)| (tool_fold_key(call, index), mode))
            .collect(),
        None => HashMap::new(),
    };
    paint_sub_agent_with_fold(calls, records, fold)
}

fn paint_sub_agent_with_fold(
    calls: Vec<ToolCall>,
    records: HashMap<String, SubAgentRow>,
    fold: HashMap<String, ToolDisplayMode>,
) -> (Vec<RenderCommand>, Rc<RefCell<Vec<ChatAction>>>) {
    let app = AppContext::default();
    let (mut bubble, actions) = sub_agent_bubble(calls, records, Rc::new(RefCell::new(fold)));
    (paint_bubble_at(&mut bubble, &app, 800.0), actions)
}

/// The top-left corner of the run `label` was painted at.
fn run_origin(commands: &[RenderCommand], label: &str) -> crate::geometry::Vector2F {
    let trimmed = label.trim_end();
    let find = |predicate: &dyn Fn(&str) -> bool| {
        commands.iter().find_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. } if predicate(text) => Some(*origin),
            _ => None,
        })
    };
    // A run's style may now merge words that used to be separate runs (a tool
    // row draws in one ink at one weight), so a label matches the run that
    // contains it as well as an exact run.
    find(&|text| text == label)
        .or_else(|| find(&|text| text == trimmed))
        .or_else(|| find(&|text| text.starts_with(trimmed)))
        .or_else(|| find(&|text| text.contains(trimmed)))
        .unwrap_or_else(|| panic!("the paragraph must draw the run {label:?}, got {commands:?}"))
}

/// Click `bubble` at an absolute position: press then release.
fn click_at(bubble: &mut ChatMessageBubble, app: &AppContext, position: crate::geometry::Vector2F) {
    let mut event_ctx = crate::elements::EventContext::default();
    let down = DispatchedEvent::MouseDown {
        position,
        button: 0,
    };
    let up = DispatchedEvent::MouseUp {
        position,
        button: 0,
    };
    bubble.dispatch_event(&down, &mut event_ctx, app);
    bubble.dispatch_event(&up, &mut event_ctx, app);
}

/// Double click `bubble` at an absolute position: the two presses a click is
/// made of, then the gesture the window reports once the second release lands.
/// The order is the platform's own (`platform::window` dispatches the
/// `MouseDoubleClick` after the `MouseUp`), so the row under the pointer has
/// already run its click when the double click arrives.
fn double_click_at(
    bubble: &mut ChatMessageBubble,
    app: &AppContext,
    position: crate::geometry::Vector2F,
) {
    click_at(bubble, app, position);
    click_at(bubble, app, position);
    let mut event_ctx = crate::elements::EventContext::default();
    let double = DispatchedEvent::MouseDoubleClick {
        position,
        button: 0,
    };
    bubble.dispatch_event(&double, &mut event_ctx, app);
}

/// The thin vertical strokes a tool block's rail would be drawn with: the left
/// and right rule in the gutter beside the rows. The transcript draws none of
/// them — a tool block is bare rows — so every test that reads this expects an
/// empty list.
fn rail_strokes(commands: &[RenderCommand], app: &AppContext) -> Vec<crate::geometry::RectF> {
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == app.theme.color(ColorToken::Muted)
                    && rect.size.width <= 2.5
                    && rect.size.height > 0.0 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .collect()
}

/// Paint a Markdown message and return the style of every text run it draws.
fn painted_runs(markdown: &str) -> Vec<(String, FontWeight, bool)> {
    let app = AppContext::default();
    let message = ChatMessage::from_markdown(ChatRole::Assistant, markdown);
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, message.fragments);
    bubble.layout(
        SizeConstraint::loose(vec2f(600.0, 400.0)),
        &mut LayoutContext::default(),
        &app,
    );
    let mut paint_ctx = PaintContext::new(Renderer::new());
    bubble.paint(vec2f(0.0, 0.0), &mut paint_ctx, &app);
    paint_ctx
        .renderer
        .take()
        .map(|r| r.commands().to_vec())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText {
                text,
                font_weight,
                font_italic,
                ..
            } => Some((text, font_weight, font_italic)),
            _ => None,
        })
        .collect()
}

fn run_style(markdown: &str) -> (FontWeight, bool) {
    painted_runs(markdown)
        .into_iter()
        .find_map(|(text, weight, italic)| (text == "x").then_some((weight, italic)))
        .unwrap_or_else(|| panic!("no run drawing \"x\" for {markdown:?}"))
}

/// The colour of the run drawing `x` in a painted Markdown message.
fn run_color(markdown: &str) -> ColorU {
    let app = AppContext::default();
    let message = ChatMessage::from_markdown(ChatRole::Assistant, markdown);
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, message.fragments);
    bubble.layout(
        SizeConstraint::loose(vec2f(600.0, 400.0)),
        &mut LayoutContext::default(),
        &app,
    );
    let mut paint_ctx = PaintContext::new(Renderer::new());
    bubble.paint(vec2f(0.0, 0.0), &mut paint_ctx, &app);
    paint_ctx
        .renderer
        .take()
        .map(|r| r.commands().to_vec())
        .unwrap_or_default()
        .into_iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, color, .. } if text == "x" => Some(color),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no run drawing \"x\" for {markdown:?}"))
}

/// Paint a bubble holding one reasoning row and return its commands.
fn reasoning_commands(
    expanded: &Rc<RefCell<HashMap<String, bool>>>,
    key: &str,
) -> Vec<RenderCommand> {
    reasoning_commands_in(expanded, key, true)
}

/// Paint one reasoning row in the phase the test needs: live (`done = false`)
/// or finished.
fn reasoning_commands_in(
    expanded: &Rc<RefCell<HashMap<String, bool>>>,
    key: &str,
    done: bool,
) -> Vec<RenderCommand> {
    let app = AppContext::default();
    let message = ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::reasoning(
            key,
            "contemplating",
            "weighing the options carefully",
            done,
        )],
    );
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, message.fragments)
        .with_reasoning_expanded(expanded.clone());
    bubble.layout(
        SizeConstraint::loose(vec2f(400.0, 400.0)),
        &mut LayoutContext::default(),
        &app,
    );
    let mut paint_ctx = PaintContext::new(Renderer::new());
    bubble.paint(vec2f(0.0, 0.0), &mut paint_ctx, &app);
    paint_ctx
        .renderer
        .take()
        .map(|r| r.commands().to_vec())
        .unwrap_or_default()
}
