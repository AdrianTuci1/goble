//! Headless PNG previews of the conversation footer: the left-aligned Copy,
//! Branch and finish-time row inside the assistant text column, in the main
//! pane (with a changed-files turn), the narrow pane, and the side panel (with
//! the Insert-into-main action), in the dark and light themes. One hover shot
//! shows the compact 28 pt hover band around the Copy glyph.
//!
//! ```text
//! cargo run -p goble-ui --example chat_footer_preview -- --out /tmp/goble-work/out
//! ```
//!
//! The committed shots live under `docs/design/previews/` as
//! `chat-footer-*`, `chat-footer-narrow-*`, `chat-footer-panel-*` and
//! `chat-footer-hover-*`.

use std::path::{Path, PathBuf};

use chrono::TimeZone;
use goble_core::harness::ToolCallStatus;
use goble_ui::elements::chat_content::ToolCall;
use goble_ui::elements::{
    AppContext, Element, LayoutContext, PaintContext, SizeConstraint,
};
use goble_ui::geometry::{vec2f, Vector2F};
use goble_ui::render::{RenderCommand, Renderer};
use goble_ui::theme::Theme;
use goble_ui::{ChatFragment, ChatMessage, ChatRole, ChatView};

#[path = "composer_preview/raster.rs"]
mod raster;

use raster::PreviewAssets;

const WIDE: f32 = 920.0;
const NARROW: f32 = 420.0;
const PANEL: f32 = 460.0;

/// `14:32` on the machine's own clock, written as an RFC3339 row timestamp so
/// the footer's local-hour formatter paints exactly the hour the owner asked
/// for in the previews.
fn finished_at() -> String {
    chrono::Local
        .with_ymd_and_hms(2026, 1, 1, 14, 32, 0)
        .single()
        .expect("a valid local 14:32")
        .to_rfc3339()
}

fn edit_call(id: &str, path: &str, diff: &str) -> ToolCall {
    ToolCall {
        id: id.to_string(),
        name: "edit_file".to_string(),
        arguments: format!(r#"{{"path":"{path}"}}"#),
        status: ToolCallStatus::Finished,
        result: Some("edited".to_string()),
        diff: Some(diff.to_string()),
        auto_approved_sensitive: false,
    }
}

/// The main-pane turn: a reply that changed two files, so the changed-files
/// card sits above the footer and the Copy action has both a reply and files
/// to summarise.
fn main_messages(finished_at: &str) -> Vec<ChatMessage> {
    let checkout = "--- a/src/checkout.rs\n+++ b/src/checkout.rs\n@@ -1,2 +1,4 @@\n one\n-two\n+two\n+three\n+four\n";
    let receipt = "--- a/src/receipt.rs\n+++ b/src/receipt.rs\n@@ -1,2 +1,3 @@\n one\n+two\n";
    vec![
        ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text(
                "Trim the checkout totals rounding and keep the receipt totals exact.",
            )],
        ),
        ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text(
                "Fixed the cent rounding in checkout totals. The receipt total now \
                 matches the line items, and the suite passes.",
            )],
        )
        .with_timestamp(finished_at)
        .with_tool_calls(vec![
            edit_call("edit-1", "src/checkout.rs", checkout),
            edit_call("edit-2", "src/receipt.rs", receipt),
        ]),
    ]
}

/// A plain main-pane turn without changed files or a branch: Copy and the
/// timestamp only.
fn plain_messages(finished_at: &str) -> Vec<ChatMessage> {
    vec![
        ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text("Summarise what changed.")],
        ),
        ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text(
                "The wrapped runs now come from source prefixes, so the highlighted \
                 rows concatenate back to the source exactly.",
            )],
        )
        .with_timestamp(finished_at),
    ]
}

/// The side-panel turn: a finished side question whose footer carries Copy,
/// Branch, Insert into main conversation, and the finish time.
fn panel_messages(finished_at: &str) -> Vec<ChatMessage> {
    vec![
        ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text("What changed in the diff panel?")],
        ),
        ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text(
                "The wrapped runs now come from source prefixes, so the highlighted \
                 rows concatenate back to the source exactly.",
            )],
        )
        .with_timestamp(finished_at),
    ]
}

/// The real ChatView tree for the main changed-files turn.
fn main_scene(finished_at: &str) -> Box<dyn Element> {
    ChatView::new()
        .without_composer()
        .with_messages(main_messages(finished_at))
        .with_composer_branch_label("feat/desktop-redesign")
        .with_composer_model_label("Claude Sonnet 4.5")
        .with_on_review_changes(|| {})
        .with_on_open_changed_file(|_| {})
        .with_on_fork(|| {})
        .with_on_action(|_| {})
        .finish()
}

/// The real ChatView tree for the side panel.
fn panel_scene(finished_at: &str) -> Box<dyn Element> {
    ChatView::new()
        .without_composer()
        .with_messages(panel_messages(finished_at))
        .with_composer_branch_label("feat/desktop-redesign")
        .with_composer_model_label("Claude Sonnet 4.5")
        .with_on_fork(|| {})
        .with_on_insert_into_main(|| {})
        .with_on_action(|_| {})
        .finish()
}

/// A plain turn without changed files or a branch.
fn plain_scene(finished_at: &str) -> Box<dyn Element> {
    ChatView::new()
        .without_composer()
        .with_messages(plain_messages(finished_at))
        .with_on_action(|_| {})
        .finish()
}

/// Paint one frame and return every command.
fn paint_all(
    element: &mut Box<dyn Element>,
    app: &AppContext,
    size: Vector2F,
) -> Vec<RenderCommand> {
    let _ = element.layout(
        SizeConstraint::loose(size),
        &mut LayoutContext::default(),
        app,
    );
    let mut ctx = PaintContext::new(Renderer::new());
    element.paint(vec2f(0.0, 0.0), &mut ctx, app);
    ctx.renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default()
}

fn footer_icon_origin(app: &AppContext, size: Vector2F, finished_at: &str, icon: &str) -> Vector2F {
    let mut scene = main_scene(finished_at);
    paint_all(&mut scene, app, size)
        .into_iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon { name, origin, .. } if name == icon => Some(origin),
            _ => None,
        })
        .unwrap_or_else(|| panic!("the footer draws the {icon:?} glyph"))
}

fn main() -> anyhow::Result<()> {
    let mut out = PathBuf::from("/tmp/goble-work/out");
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
    let assets = PreviewAssets::load(&assets_dir)?;
    let finished_at = finished_at();

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };

        // Main pane, wide: reply + changed-files card + left-aligned footer.
        let mut main = main_scene(&finished_at);
        raster::render_element_to_png(
            &assets,
            &app,
            &mut main,
            WIDE,
            460.0,
            2.0,
            None,
            &out.join(format!("chat-footer-{label}.png")),
        )?;

        // The Copy hover: the compact 28 pt band around the glyph only.
        let main_size = vec2f(WIDE, 460.0);
        let copy = footer_icon_origin(&app, main_size, &finished_at, "copy");
        let mut hovered = main_scene(&finished_at);
        raster::render_element_to_png_at(
            &assets,
            &app,
            &mut hovered,
            WIDE,
            460.0,
            2.0,
            copy + vec2f(5.0, 8.0),
            None,
            &out.join(format!("chat-footer-hover-{label}.png")),
        )?;

        // A plain turn: Copy + timestamp only.
        let mut plain = plain_scene(&finished_at);
        raster::render_element_to_png(
            &assets,
            &app,
            &mut plain,
            560.0,
            300.0,
            2.0,
            None,
            &out.join(format!("chat-footer-plain-{label}.png")),
        )?;

        // Narrow main pane: the row still fits left-aligned.
        let mut narrow = plain_scene(&finished_at);
        raster::render_element_to_png(
            &assets,
            &app,
            &mut narrow,
            NARROW,
            300.0,
            2.0,
            None,
            &out.join(format!("chat-footer-narrow-{label}.png")),
        )?;

        // Side panel: Copy, Branch, Insert into main, finish time.
        let mut panel = panel_scene(&finished_at);
        raster::render_element_to_png(
            &assets,
            &app,
            &mut panel,
            PANEL,
            340.0,
            2.0,
            None,
            &out.join(format!("chat-footer-panel-{label}.png")),
        )?;
    }

    println!("wrote chat-footer previews to {}", out.display());
    Ok(())
}
