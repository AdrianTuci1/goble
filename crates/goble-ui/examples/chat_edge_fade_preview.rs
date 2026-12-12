//! Headless previews of the chat surfaces' shared edge treatment: the top of
//! the transcript dissolving under the titlebar and the row above the floating
//! composer card dissolving before it.
//!
//! Outputs, under `docs/design/previews/`:
//! * `chat-edge-fade-scrolled-{wide,narrow}-{dark,light}.png` — a transcript
//!   scrolled away from both ends, so the Gaussian-like top fade and the fade
//!   immediately above the composer card are both visible, with the composer
//!   painted after (above) the bottom band.
//! * `chat-edge-fade-empty-{dark,light}.png` — the empty chat: the same layout
//!   and composer, with no first/last row and therefore no edge band.
//!
//! Usage: `cargo run -p goble-ui --example chat_edge_fade_preview -- --out <dir>`
//! The committed shots live under `docs/design/previews/`.

#[path = "composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use goble_ui::elements::{
    AppContext, ChatFragment, ChatMessage, ChatRole, Element, LayoutContext, ScrollState,
    SizeConstraint,
};
use goble_ui::geometry::vec2f;
use goble_ui::theme::Theme;
use goble_ui::ChatView;

fn assistant_markdown(body: &str) -> ChatMessage {
    ChatMessage::from_markdown(ChatRole::Assistant, body)
}

/// A conversation long enough to overflow both preview sizes. The body is a
/// continuous list, so whichever reading position the scene picks has real
/// text under both the top and the composer edge (never a blank gap that would
/// hide the bottom dissolve). The CSV table in the middle also exercises the
/// table card's own side treatment.
fn conversation() -> Vec<ChatMessage> {
    let mut messages = vec![ChatMessage::new(
        ChatRole::User,
        vec![ChatFragment::text(
            "Pass 3: tighten the transcript edge treatment, then rerun the narrow and wide previews.",
        )],
    )];
    let mut body = String::from(
        "### Pass 3\n\nThe transcript now publishes a scroll range, so the top band appears exactly when a row has scrolled under the titlebar. The composer band is the same shared fade, mirrored so it is opaque at the card and clear towards the content.\n\n",
    );
    for item in 0..28 {
        body.push_str(&format!(
            "- Row {item}: the overlay spans the chat column only, never claims a pointer press or a wheel delta, and stays under the composer and its trays.\n"
        ));
    }
    body.push_str("\n```rust\nlet top = EdgeFade::top(theme.content_bg());\nlet bottom = EdgeFade::bottom(theme.content_bg());\n```\n\n");
    for item in 28..54 {
        body.push_str(&format!(
            "- Row {item}: the same Gaussian-like stop set as the CSV table side fades, so every edge in the app dissolves the same way.\n"
        ));
    }
    messages.push(ChatMessage::from_markdown(ChatRole::Assistant, &body));
    messages.push(ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::table(
            vec![
                "Surface".to_string(),
                "Fade edge".to_string(),
                "Height".to_string(),
                "Tint".to_string(),
            ],
            vec![
                vec![
                    "Transcript".to_string(),
                    "top".to_string(),
                    "44 pt".to_string(),
                    "ContentBg".to_string(),
                ],
                vec![
                    "Transcript".to_string(),
                    "bottom".to_string(),
                    "44 pt".to_string(),
                    "ContentBg".to_string(),
                ],
                vec![
                    "CSV table".to_string(),
                    "left / right".to_string(),
                    "24 pt".to_string(),
                    "Bg".to_string(),
                ],
            ],
        )],
    ));
    let mut tail = String::from("### Remaining rows\n\n");
    for item in 54..80 {
        tail.push_str(&format!(
            "- Row {item}: keep the first and last rows crisp when the conversation has no scroll range, and draw no hard line at the band's edge.\n"
        ));
    }
    messages.push(ChatMessage::from_markdown(ChatRole::Assistant, &tail));
    messages
}

/// The chat view every scrolled scene uses. `scroll` is returned so the scene
/// can lay the view out once, leave both ends, and only then paint.
fn chat(scroll: Rc<RefCell<ScrollState>>) -> Box<dyn Element> {
    ChatView::new()
        .with_messages(conversation())
        .with_scroll_state(scroll)
        .with_composer_harness_label("This Computer")
        .with_composer_harness_icon("environment-computer")
        .with_composer_dir_label("goble")
        .with_composer_branch_label("feature/desktop-redesign")
        .with_composer_model_label("Claude Sonnet 4.5")
        .with_composer_on_attach(|| {})
        .with_composer_on_select_model(|| {})
        .with_on_send(|_| {})
        .finish()
}

fn empty_chat() -> Box<dyn Element> {
    ChatView::new()
        .with_empty_state(
            "What are we building?",
            "Ask for a change, a review, or a run — the conversation lands here.",
        )
        .with_composer_harness_label("This Computer")
        .with_composer_harness_icon("environment-computer")
        .with_composer_dir_label("goble")
        .with_composer_branch_label("feature/desktop-redesign")
        .with_composer_model_label("Claude Sonnet 4.5")
        .with_composer_on_attach(|| {})
        .with_composer_on_select_model(|| {})
        .with_on_send(|_| {})
        .finish()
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

        for (size_label, width, height) in [("wide", 980.0f32, 620.0f32), ("narrow", 520.0, 560.0)]
        {
            let scroll = Rc::new(RefCell::new(ScrollState::following()));
            let mut view = chat(scroll.clone());
            // Measure the transcript, then choose a reading position with
            // content above and below it. `scroll_by` is the same wheel path
            // the app uses, so the bands show under the real visibility rule.
            let _ = view.layout(
                SizeConstraint::loose(vec2f(width, height)),
                &mut LayoutContext::default(),
                &app,
            );
            let max = scroll.borrow().max_offset();
            scroll.borrow_mut().scroll_by(-(max * 0.55));
            raster::render_element_to_png(
                &assets,
                &app,
                &mut view,
                width,
                height,
                2.0,
                None,
                &out.join(format!("chat-edge-fade-scrolled-{size_label}-{label}.png")),
            )?;
        }

        let mut empty = empty_chat();
        raster::render_element_to_png(
            &assets,
            &app,
            &mut empty,
            980.0,
            620.0,
            2.0,
            None,
            &out.join(format!("chat-edge-fade-empty-{label}.png")),
        )?;
    }

    Ok(())
}
