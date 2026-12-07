//! Headless preview of the chat's fenced code card: the framed header with the
//! language label, the mention (`@`) and copy controls, the 1 px seam and the
//! unwrapped, horizontally scrolling highlighted body.
//!
//! The scene is the real transcript bubble (`ChatMessageBubble`) with Rust,
//! bash, a bare `text` fence and one over-wide Rust line, in both themes.
//!
//! Usage: cargo run -p goble-ui --example chat_codecard_preview
//! Output: docs/design/previews/syntax-chat-code-{dark,light}.png

#[path = "composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};

use goble_ui::elements::{AppContext, Element};
use goble_ui::theme::Theme;
use goble_ui::{ChatMessage, ChatMessageBubble, ChatRole};

fn chat_scene() -> Box<dyn Element> {
    let markdown = "Fenced blocks in a chat answer, one card each:\n\n\
        ```rust\npub fn build_panes(state: &State) -> Vec<Pane> {\n    layout_panes(&state.panes)\n}\n```\n\n\
        ```bash\ncargo test -p goble-ui -- --nocapture\n```\n\n\
        ```\nplain text stays plain; a bare fence is labelled text.\n```\n\n\
        ```rust\npub fn build_panes(state: &State) -> Vec<Pane> { let panes = collect_panes(state); mark_visible(&panes); layout_panes(&panes) }\n```";
    let message = ChatMessage::from_markdown(ChatRole::Assistant, markdown);
    ChatMessageBubble::new(ChatRole::Assistant, message.fragments).finish()
}

fn main() -> anyhow::Result<()> {
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
    std::fs::create_dir_all(&out_dir)?;
    let out_dir = out_dir.canonicalize()?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let mut chat = chat_scene();
        let out = out_dir.join(format!("syntax-chat-code-{label}.png"));
        raster::render_element_to_png(&assets, &app, &mut chat, 900.0, 610.0, 2.0, None, &out)?;
        println!("wrote {}", out.display());
    }
    Ok(())
}
