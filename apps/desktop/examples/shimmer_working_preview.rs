//! Headless previews of the live "Working…" row and the running-glyph shimmer.
//!
//! The first frame is a prompt that has been sent with no tool yet; the next
//! two are the same turn after its first tool call, animated and with reduced
//! motion. The shimmer is painted as a moving clip over the glyphs, so there is
//! no rectangle or band anywhere in these frames.
//!
//! Usage: cargo run -p goble-app --example shimmer_working_preview --no-default-features
//! Output: docs/design/previews/working-before-tool-{dark,light}.png etc.

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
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
        vec![ChatFragment::text(
            "Run the suite and tell me what broke.",
        )],
    )
}

fn tool_turn() -> ChatMessage {
    ChatMessage::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![ToolCall {
            id: "call-1".to_string(),
            name: "list_entities".to_string(),
            arguments: r#"{"query":"open issues"}"#.to_string(),
            status: ToolCallStatus::Running,
            result: None,
            diff: None,
            auto_approved_sensitive: false,
        }])
}

fn view(messages: Vec<ChatMessage>, status: TurnStatus, animations: bool) -> Box<dyn Element> {
    ChatView::new()
        .without_composer()
        .with_messages(messages)
        .with_turn_status(status)
        .with_animations(animations)
        .with_spinner_phase(0.35)
        .finish()
}

fn main() -> anyhow::Result<()> {
    let out = std::env::args()
        .skip(1)
        .collect::<Vec<_>>()
        .windows(2)
        .find(|pair| pair[0] == "--out")
        .map(|pair| PathBuf::from(&pair[1]))
        .unwrap_or_else(|| PathBuf::from("docs/design/previews"));
    std::fs::create_dir_all(&out)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;

    let waiting = TurnStatus::busy(
        TurnActivity::WaitingForResponse,
        Some(Duration::from_secs(5)),
        0,
    );
    let running = TurnStatus::busy(
        TurnActivity::Tool {
            name: "list_entities".to_string(),
            arguments: r#"{"query":"open issues"}"#.to_string(),
        },
        Some(Duration::from_secs(8)),
        1,
    );

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        for (name, messages, status, animations) in [
            (
                "working-before-tool",
                vec![prompt()],
                waiting.clone(),
                true,
            ),
            (
                "shimmer-running",
                vec![prompt(), tool_turn()],
                running.clone(),
                true,
            ),
            (
                "shimmer-reduced-motion",
                vec![prompt(), tool_turn()],
                running.clone(),
                false,
            ),
        ] {
            let mut element = view(messages, status, animations);
            let path = out.join(format!("{name}-{label}.png"));
            raster::render_element_to_png(
                &assets, &app, &mut element, 920.0, 360.0, 2.0, None, &path,
            )?;
            println!("wrote {}", path.display());
        }
    }
    Ok(())
}
