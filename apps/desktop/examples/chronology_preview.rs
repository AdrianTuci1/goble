//! Headless dark/light previews for the transcript chronology work (IU/LQ):
//! a new turn's live tool/thinking rows land below the newest user prompt,
//! never on the previous turn's assistant row above it; queued prompts
//! delivered one after another append in their run order; and the end-of-chat
//! running-work summary is drawn only when the main thread is idle with the
//! summary newest, hidden while a turn runs or a later prompt is unanswered,
//! and back once that prompt is answered and the pane is idle.
//!
//! Usage: cargo run -p goble-app --example chronology_preview --no-default-features
//! Output: /tmp/goble-work/out/{transcript,running-summary}-*.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};
use std::time::Duration;

use goble_core::harness::ToolCallStatus;
use goble_ui::elements::chat_content::{RunningWorkItem, RunningWorkKind, ToolCall};
use goble_ui::elements::{AppContext, Element, TurnActivity, TurnStatus};
use goble_ui::geometry::vec2f;
use goble_ui::theme::Theme;
use goble_ui::{ChatFragment, ChatMessage, ChatRole, ChatView};

fn user(text: &str) -> ChatMessage {
    ChatMessage::new(ChatRole::User, vec![ChatFragment::text(text)])
}

fn assistant(text: &str) -> ChatMessage {
    ChatMessage::new(ChatRole::Assistant, vec![ChatFragment::text(text)])
}

fn running_tool() -> ChatMessage {
    ChatMessage::new(ChatRole::Assistant, Vec::new()).with_tool_calls(vec![ToolCall {
        id: "call-1".to_string(),
        name: "read_file".to_string(),
        arguments: r#"{"path":"src/parser.rs"}"#.to_string(),
        status: ToolCallStatus::Running,
        result: None,
        diff: None,
        auto_approved_sensitive: false,
    }])
}

fn items() -> Vec<RunningWorkItem> {
    vec![
        RunningWorkItem::new(
            "task-1",
            RunningWorkKind::Task,
            "Run cargo test -p goble-ui",
            "running",
        )
        .with_elapsed(Duration::from_secs(42)),
        RunningWorkItem::new(
            "child-1",
            RunningWorkKind::SubAgent,
            "audit the migration",
            "reading the schema",
        )
        .with_elapsed(Duration::from_secs(12)),
    ]
}

fn view(
    messages: Vec<ChatMessage>,
    status: TurnStatus,
    work: Vec<RunningWorkItem>,
) -> Box<dyn Element> {
    ChatView::new()
        .without_composer()
        .with_messages(messages)
        .with_turn_status(status)
        .with_running_work(work)
        .with_animations(false)
        .finish()
}

fn main() -> anyhow::Result<()> {
    let dir = PathBuf::from("/tmp/goble-work/out");
    std::fs::create_dir_all(&dir)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    let size = vec2f(920.0, 620.0);

    // A new turn after the earlier chain: its live phase lands below the
    // newest user message, never on the previous turn's assistant row.
    let during_chain = || {
        view(
            vec![
                user("Run the suite and tell me what broke."),
                running_tool(),
                user("While that runs, audit the schema too."),
            ],
            TurnStatus::busy(
                TurnActivity::Tool {
                    name: "read_file".to_string(),
                    arguments: r#"{"path":"src/parser.rs"}"#.to_string(),
                },
                Some(Duration::from_secs(5)),
                1,
            ),
            Vec::new(),
        )
    };

    // Queued prompts append after the run they waited on, in send order: each
    // answer sits between the prompts, never above the chain that produced it.
    let queued_order = || {
        view(
            vec![
                user("Run the suite."),
                assistant("The suite is green. Two checks are still running."),
                user("Also audit the schema."),
                assistant("The schema audit came back clean."),
            ],
            TurnStatus::Idle,
            Vec::new(),
        )
    };

    // The same live work, shown three ways: hidden while the main turn runs,
    // hidden while a later prompt waits for its reply, and back at the end when
    // the pane is idle again and the summary is the newest item.
    let summary_hidden_working = || {
        view(
            vec![
                user("Run the suite and audit the migration."),
                assistant("The suite is running and the audit is still working."),
            ],
            TurnStatus::busy(TurnActivity::Thinking, Some(Duration::from_secs(3)), 2),
            items(),
        )
    };
    let summary_hidden_later = || {
        view(
            vec![
                user("Run the suite and audit the migration."),
                assistant("The suite is green. Two checks are still running."),
                user("What about the schema?"),
            ],
            TurnStatus::Idle,
            items(),
        )
    };
    let summary_visible_idle = || {
        view(
            vec![
                user("Run the suite and audit the migration."),
                assistant(
                    "The suite is green. Two checks are still running; the summary counts them.",
                ),
            ],
            TurnStatus::Idle,
            items(),
        )
    };

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        for (name, build) in [
            (
                "transcript-message-during-chain",
                during_chain as fn() -> Box<dyn Element>,
            ),
            ("transcript-queued-autosend-order", queued_order),
            ("running-summary-hidden-working", summary_hidden_working),
            ("running-summary-hidden-later-message", summary_hidden_later),
            ("running-summary-visible-idle", summary_visible_idle),
        ] {
            let mut element = build();
            let path = dir.join(format!("{name}-{label}.png"));
            raster::render_element_to_png(
                &assets,
                &app,
                &mut element,
                size.x,
                size.y,
                2.0,
                None,
                &path,
            )?;
            println!("wrote {}", path.display());
        }
    }
    Ok(())
}
