//! 1461: the live running command in the compact tool chain carries the
//! glyph-only shimmer, and reduced motion draws it once with no highlight.

use super::*;

use std::time::{Duration, Instant};

use goble_core::harness::ToolCallStatus;
use goble_ui::elements::chat_typography;
use goble_ui::elements::{LayoutContext, PaintContext, SizeConstraint};
use goble_ui::render::{RenderCommand, Renderer};
use goble_ui::{vec2f, ChatFragment, ChatMessage, ChatRole, ToolCall};

fn running_command() -> ToolCall {
    ToolCall {
        id: "call-test".to_string(),
        name: "run_command".to_string(),
        arguments: r#"{"command":"pnpm vitest run src/checkout src/webhooks"}"#.to_string(),
        status: ToolCallStatus::Running,
        result: None,
        diff: None,
        auto_approved_sensitive: false,
    }
}

fn render(root: &mut RootView, app: &AppContext, size: Vector2F) -> Vec<RenderCommand> {
    let _ = root.layout(
        SizeConstraint::loose(size),
        &mut LayoutContext::default(),
        app,
    );
    let mut ctx = PaintContext::new(Renderer::new());
    root.paint(Vector2F::zero(), &mut ctx, app);
    ctx.renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default()
}

fn seed_running_command(root: &RootView) {
    let state = root.state_rc();
    let mut s = state.borrow_mut();
    s.show_workspace_choice = false;
    s.show_llm_key_banner = false;
    s.show_onboarding_tip = false;
    s.right_sidebar_open = false;
    s.crons_open = false;
    s.reduce_motion = false;

    let pane = s.active_pane_id;
    let started = (chrono::Utc::now() - chrono::Duration::seconds(12)).to_rfc3339();
    let message = ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text(
            "Running the checkout and webhook suites now.",
        )],
    )
    .with_tool_calls(vec![running_command()])
    .with_work_run("Ran the checkout suite.", Some(started), None);
    s.chat_messages = vec![message.clone()].into();
    let runtime = s.pane_runtime.entry(pane).or_default();
    runtime.messages = vec![message].into();
    runtime.busy = true;
    runtime
        .in_flight_tools
        .insert("call-test".to_string(), running_command());
    // A phase that puts the sweep over the middle of the header's letters.
    let started_at = Instant::now() - Duration::from_millis(180);
    runtime.work_started_at = Some(started_at);
    runtime.turn_started_at = Some(started_at);
}

fn header_draws(commands: &[RenderCommand]) -> Vec<(String, goble_ui::ColorU)> {
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, color, .. } if text.starts_with("Running tests") => {
                Some((text.clone(), *color))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn the_live_running_command_shimmers_and_reduced_motion_is_static() {
    let (mut root, _bus, _dir) = root_with_bus();
    seed_running_command(&root);

    let app = AppContext::default();
    let commands = render(&mut root, &app, vec2f(1200.0, 800.0));
    let quiet = chat_typography::chat_ink_quiet(&app);
    let lit = header_draws(&commands);
    assert!(
        lit.len() >= 2,
        "the live header's glyphs are re-drawn by the sweep: {lit:?}"
    );
    assert!(
        lit.iter().any(|(_, color)| *color != quiet),
        "the sweep paints a brighter copy of the glyphs: {lit:?}"
    );
    assert!(
        lit.iter()
            .any(|(text, _)| text.starts_with("Running tests")),
        "the chain header follows the live command: {lit:?}"
    );
    // The shimmer is a clipped glyph re-draw, not a translucent band/rectangle
    // over the row. Scope the probe to the header's own box: the stop control
    // elsewhere in the composer legitimately carries alpha.
    let header = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText {
                origin,
                text,
                font_size,
                line_height,
                ..
            } if text.starts_with("Running tests") => {
                Some((origin.x, origin.y, font_size * line_height))
            }
            _ => None,
        })
        .expect("the header is drawn");
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { rect, color, .. }
                if color.a < 255
                    && rect.max_x() > header.0
                    && rect.min_x() < header.0 + 160.0
                    && rect.max_y() > header.1
                    && rect.min_y() < header.1 + header.2
        )),
        "the highlight must not paint a rectangle over the header: {commands:?}"
    );

    {
        let mut state = root.state_rc();
        let mut s = state.borrow_mut();
        s.reduce_motion = true;
        // The row cache keys message content, not the motion setting: clear it
        // the way a settings change rebuilds the row so this frame is built
        // with reduced motion rather than reusing the animated row.
        s.chat_row_cache = Rc::new(RefCell::new(goble_ui::elements::ChatRowCache::default()));
    }
    assert!(root.state_rc().borrow().reduce_motion);
    let still = render(&mut root, &app, vec2f(1200.0, 800.0));
    assert!(root.state_rc().borrow().reduce_motion);
    let still_headers = header_draws(&still);
    assert_eq!(
        still_headers
            .iter()
            .filter(|(text, _)| text.starts_with("Running tests"))
            .count(),
        1,
        "reduced motion draws the live header once, with no highlight copy: {still_headers:?}"
    );
}
