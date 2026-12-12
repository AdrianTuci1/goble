//! Headless previews of the queued-messages card above the composer.
//!
//! Outputs, dark + light:
//! * `queued-messages-one-{dark,light}.png` — one queued prompt, expanded.
//! * `queued-messages-several-{dark,light}.png` — four rows, the long ones
//!   elided on one line.
//! * `queued-messages-collapsed-{dark,light}.png` — the folded card keeps the
//!   header and count and hides its rows.
//! * `queued-messages-row-actions-{dark,light}.png` — the second row focused, so
//!   the send-now / edit / delete controls are visible.
//! * `queued-messages-compact-{dark,light}.png` — the main composer's compact
//!   resting pill with the card above it.
//! * `queued-messages-panel-{dark,light}.png` — the side panel's mini composer
//!   with the card above it.
//!
//! Usage: `cargo run -p goble-ui --example queued_messages_preview -- --out <dir>`
//! The committed shots live under `docs/design/previews/`.

#[path = "composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use goble_ui::elements::chat_content::{ChatFragment, ChatMessage, ChatRole};
use goble_ui::elements::{AppContext, Element, HoverChipLayer, Stack, TurnActivity, TurnStatus};
use goble_ui::theme::Theme;
use goble_ui::ChatView;

const ONE: &str = "Then run the linter and fix the warnings it reports.";

const SEVERAL: &[&str] = &[
    "Then run the linter and fix the warnings it reports.",
    "Also check the docs build on the release profile.",
    "And re-run the desktop preview suite once the composer card lands, including the panel width.",
    "Finally, update the changelog.",
];

fn messages() -> Vec<ChatMessage> {
    vec![
        ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text("Start the release checklist.")],
        ),
        ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text(
                "The checklist is open; the version and changelog are current.",
            )],
        ),
        ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text("Run the full test suite.")],
        ),
        ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text(
                "Running the suite now; I will report what broke.",
            )],
        ),
    ]
}

fn queue(texts: &[&str]) -> Vec<String> {
    texts.iter().map(|text| (*text).to_string()).collect()
}

fn scene(
    app: &AppContext,
    texts: &[&str],
    collapsed: bool,
    focus_row: Option<usize>,
    compact: bool,
    panel: bool,
) -> Box<dyn Element> {
    let hover = Rc::new(RefCell::new(None));
    let focus = Rc::new(RefCell::new(focus_row));
    let mut view = ChatView::new()
        .with_messages(messages())
        .with_queued_messages(queue(texts))
        .with_queued_messages_collapsed(collapsed)
        .with_queued_messages_interaction(Rc::clone(&hover), Rc::clone(&focus))
        .with_composer_focused(!compact && !panel)
        .with_composer_compact_rest(compact)
        .with_mini_composer(panel)
        .with_composer_model_label("DeepSeek V4 Flash")
        .with_composer_dir_label("goble")
        .with_composer_branch_label("feat/desktop-redesign")
        .with_composer_on_attach(|| {})
        .with_on_send(|_| {})
        .with_turn_status(TurnStatus::busy(
            TurnActivity::Thinking,
            Some(Duration::from_secs(12)),
            0,
        ));
    // The queued card is an overlay now: the real app paints it on the frame's
    // last layer, so the preview wraps the view with that same layer.
    let _ = app;
    Stack::new()
        .with_children(vec![view.finish(), HoverChipLayer::new().finish()])
        .finish()
}

fn render(
    assets: &raster::PreviewAssets,
    app: &AppContext,
    out: &Path,
    name: &str,
    width: f32,
    height: f32,
    texts: &[&str],
    collapsed: bool,
    focus_row: Option<usize>,
    compact: bool,
    panel: bool,
) -> anyhow::Result<()> {
    let mut element = scene(app, texts, collapsed, focus_row, compact, panel);
    let path = out.join(name);
    raster::render_element_to_png(assets, app, &mut element, width, height, 2.0, None, &path)?;
    println!("{name} · {}", path.display());
    Ok(())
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
        render(
            &assets,
            &app,
            &out,
            &format!("queued-messages-one-{label}.png"),
            920.0,
            620.0,
            &[ONE],
            false,
            None,
            false,
            false,
        )?;
        render(
            &assets,
            &app,
            &out,
            &format!("queued-messages-several-{label}.png"),
            920.0,
            680.0,
            SEVERAL,
            false,
            None,
            false,
            false,
        )?;
        render(
            &assets,
            &app,
            &out,
            &format!("queued-messages-collapsed-{label}.png"),
            920.0,
            620.0,
            SEVERAL,
            true,
            None,
            false,
            false,
        )?;
        render(
            &assets,
            &app,
            &out,
            &format!("queued-messages-row-actions-{label}.png"),
            920.0,
            680.0,
            SEVERAL,
            false,
            Some(1),
            false,
            false,
        )?;
        render(
            &assets,
            &app,
            &out,
            &format!("queued-messages-compact-{label}.png"),
            520.0,
            680.0,
            &[ONE],
            false,
            None,
            true,
            false,
        )?;
        render(
            &assets,
            &app,
            &out,
            &format!("queued-messages-panel-{label}.png"),
            380.0,
            680.0,
            &[ONE],
            false,
            None,
            false,
            true,
        )?;
    }
    Ok(())
}
