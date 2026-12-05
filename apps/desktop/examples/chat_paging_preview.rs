//! Headless previews of the transcript's older-history affordance: the
//! top-edge sentinel in its idle, loading and error states, over a short loaded
//! page. This is the visible proof that paging has a real affordance rather
//! than a silent wheel-only trigger.
//!
//! Usage: cargo run -p goble-app --example chat_paging_preview --no-default-features
//! Output: /tmp/goble-work/out/chat-paging-{idle,loading,error}-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use goble_ui::elements::{AppContext, Element, HistoryLoadStatus};
use goble_ui::theme::Theme;
use goble_ui::{ChatFragment, ChatMessage, ChatRole, ChatView, ScrollState};

fn messages() -> Vec<ChatMessage> {
    let mut rows = Vec::new();
    for index in 0..5 {
        let id = format!("u{index}");
        rows.push(
            ChatMessage::new(
                ChatRole::User,
                vec![ChatFragment::text(format!(
                    "turn {index}: keep my anchor while earlier messages load"
                ))],
            )
            .with_identity(id, index as u64 * 2),
        );
        rows.push(
            ChatMessage::new(
                ChatRole::Assistant,
                vec![ChatFragment::text(format!(
                    "The transcript keeps only its loaded pages. Scroll to the top and the \
                     sentinel reads one older page through the (chat_id, seq) index."
                ))],
            )
            .with_identity(format!("a{index}"), index as u64 * 2 + 1),
        );
    }
    rows
}

fn main() -> anyhow::Result<()> {
    let dir = PathBuf::from("/tmp/goble-work/out");
    std::fs::create_dir_all(&dir)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        for (name, status) in [
            ("idle", HistoryLoadStatus::Idle),
            ("loading", HistoryLoadStatus::Loading),
            ("error", HistoryLoadStatus::Error),
        ] {
            let scroll = Rc::new(RefCell::new(ScrollState::following()));
            // Read from the top of the loaded page, where the sentinel lives.
            scroll.borrow_mut().restore_position(0.0, false);
            let mut view = ChatView::new()
                .without_composer()
                .with_messages(messages())
                .with_scroll_state(scroll)
                .with_history(true, status, Rc::new(RefCell::new(|| {})))
                .finish();
            let path = dir.join(format!("chat-paging-{name}-{label}.png"));
            raster::render_element_to_png(
                &assets, &app, &mut view, 920.0, 900.0, 2.0, None, &path,
            )?;
            println!("wrote {}", path.display());
        }
    }
    Ok(())
}
