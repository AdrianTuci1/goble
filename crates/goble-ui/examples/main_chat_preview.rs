//! Headless previews of the main chat composer's unfocused resting state and
//! the live tool chain's first row.
//!
//! Outputs, dark + light:
//! * `main-composer-compact-{dark,light}.png` — the MAIN chat input unfocused
//!   and empty: one compact pill with the placeholder only, no footer/model/
//!   send/context controls.
//! * `main-composer-focused-{dark,light}.png` — the same input focused: the
//!   normal card with its context band and footer controls.
//! * `live-chain-first-thinking-{dark,light}.png` — a sent prompt before the
//!   first tool: the chain's first row says `Thinking` with the timer. There is
//!   no separate thinking block and no pinned `Working` row.
//! * `live-chain-first-reading-{dark,light}.png` — the same row updates to
//!   `Reading files` when the first tool starts, in the same place.
//! * `live-chain-first-running-{dark,light}.png` — it updates again to
//!   `Running tests`; the completed turn keeps the final chain.
//!
//! Usage: `cargo run -p goble-ui --example main_chat_preview -- --out <dir>`
//! The committed shots live under `docs/design/previews/`.

#[path = "composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};
use std::time::Duration;

use goble_core::harness::ToolCallStatus;
use goble_ui::elements::chat_content::{ChatFragment, ChatMessage, ChatRole, ToolCall};
use goble_ui::elements::{AppContext, Element, TurnActivity, TurnStatus};
use goble_ui::theme::Theme;
use goble_ui::ChatView;

fn prompt() -> ChatMessage {
    ChatMessage::new(
        ChatRole::User,
        vec![ChatFragment::text("Run the suite and tell me what broke.")],
    )
}

fn call(id: &str, name: &str, arguments: &str) -> ToolCall {
    ToolCall {
        id: id.to_string(),
        name: name.to_string(),
        arguments: arguments.to_string(),
        status: ToolCallStatus::Running,
        result: None,
        diff: None,
        auto_approved_sensitive: false,
    }
}

fn main() -> anyhow::Result<()> {
    let mut out = PathBuf::from("docs/design/previews");
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--out" {
            if let Some(value) = args.next() {
                out = PathBuf::from(value);
            }
        }
    }
    std::fs::create_dir_all(&out)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };

        // The main input's true not-focused state: a compact pill with only
        // the placeholder. The context/footer values are wired but must not
        // draw until focus expands the normal card.
        let composer = || {
            ChatView::new()
                .with_composer_compact_rest(true)
                .with_composer_harness_label("This Computer")
                .with_composer_harness_icon("environment-computer")
                .with_composer_dir_label("goble")
                .with_composer_branch_label("feature/desktop-redesign")
                .with_composer_model_label("Claude Sonnet 4.5")
                .with_composer_on_attach(|| {})
                .with_composer_on_select_model(|| {})
                .with_on_send(|_| {})
        };
        let mut compact = composer().finish();
        raster::render_element_to_png(
            &assets,
            &app,
            &mut compact,
            920.0,
            560.0,
            2.0,
            None,
            &out.join(format!("main-composer-compact-{label}.png")),
        )?;

        let mut focused = composer().with_composer_focused(true).finish();
        raster::render_element_to_png(
            &assets,
            &app,
            &mut focused,
            920.0,
            560.0,
            2.0,
            None,
            &out.join(format!("main-composer-focused-{label}.png")),
        )?;

        // The live chain's first row, in the transcript flow. The caller has
        // no stored start, so the host's observed elapsed time is the clock.
        let chain = |messages: Vec<ChatMessage>, status: TurnStatus| {
            ChatView::new()
                .without_composer()
                .with_messages(messages)
                .with_turn_status(status)
                .with_animations(false)
                .finish()
        };
        let thinking = ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::reasoning(
                "step-0",
                "Thinking",
                "the parser rejects the new token",
                false,
            )],
        );
        let mut thinking_scene = chain(
            vec![prompt(), thinking],
            TurnStatus::busy(TurnActivity::Thinking, Some(Duration::from_secs(5)), 0),
        );
        raster::render_element_to_png(
            &assets,
            &app,
            &mut thinking_scene,
            920.0,
            420.0,
            2.0,
            None,
            &out.join(format!("live-chain-first-thinking-{label}.png")),
        )?;

        let read = ChatMessage::new(ChatRole::Assistant, Vec::new())
            .with_tool_calls(vec![call(
                "read-1",
                "read_file",
                r#"{"path":"src/parser.rs"}"#,
            )])
            .with_work_run("Read 1 file.", None, None);
        let mut reading_scene = chain(
            vec![prompt(), read.clone()],
            TurnStatus::busy(
                TurnActivity::Tool {
                    name: "read_file".to_string(),
                    arguments: r#"{"path":"src/parser.rs"}"#.to_string(),
                },
                Some(Duration::from_secs(6)),
                1,
            ),
        );
        raster::render_element_to_png(
            &assets,
            &app,
            &mut reading_scene,
            920.0,
            420.0,
            2.0,
            None,
            &out.join(format!("live-chain-first-reading-{label}.png")),
        )?;

        let mut run_tests = ChatMessage::new(ChatRole::Assistant, Vec::new())
            .with_tool_calls(vec![call(
                "run-1",
                "run_command",
                r#"{"command":"cargo test --quiet"}"#,
            )])
            .with_work_run("Ran 1 command.", None, None);
        let running = run_tests.clone();
        let mut running_scene = chain(
            vec![prompt(), running],
            TurnStatus::busy(
                TurnActivity::Tool {
                    name: "run_command".to_string(),
                    arguments: r#"{"command":"cargo test --quiet"}"#.to_string(),
                },
                Some(Duration::from_secs(7)),
                1,
            ),
        );
        raster::render_element_to_png(
            &assets,
            &app,
            &mut running_scene,
            920.0,
            420.0,
            2.0,
            None,
            &out.join(format!("live-chain-first-running-{label}.png")),
        )?;

        // Completion keeps the same final chain, now stating its span.
        run_tests.tool_calls[0].status = ToolCallStatus::Finished;
        run_tests.work_started_at = Some("2026-01-01T00:00:00Z".to_string());
        run_tests.work_finished_at = Some("2026-01-01T00:00:07Z".to_string());
        let mut settled_scene = chain(vec![prompt(), run_tests], TurnStatus::Idle);
        raster::render_element_to_png(
            &assets,
            &app,
            &mut settled_scene,
            920.0,
            420.0,
            2.0,
            None,
            &out.join(format!("live-chain-first-settled-{label}.png")),
        )?;
    }
    Ok(())
}
