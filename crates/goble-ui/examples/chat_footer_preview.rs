//! Headless PNG previews of the conversation footer: the icon-only branch row
//! (the glyph alone, no GitHub branch name), the icon-only usage value
//! (`35.4K tok`), the muted local finish time, the open usage popover with a
//! hovered row, and the narrow-window layout, in the dark and light themes.
//!
//! ```text
//! cargo run -p goble-ui --example chat_footer_preview -- --out /tmp/goble-work/out
//! ```
//!
//! The committed shots live under `docs/design/previews/` as
//! `chat-footer-*`, `chat-footer-usage-open-*`, `chat-footer-narrow-*` and
//! `chat-footer-narrow-open-*`.

use std::path::{Path, PathBuf};

use chrono::TimeZone;
use goble_core::llm::TokenUsage;
use goble_ui::elements::{
    AppContext, Element, HoverChipLayer, LayoutContext, PaintContext, SizeConstraint, Stack,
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

fn messages(finished_at: &str) -> Vec<ChatMessage> {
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
        .with_timestamp(finished_at),
    ]
}

/// The real ChatView tree: a completed turn, the branch context, `35.4K tok`
/// of provider-reported spend, and the app-owned popover flag.
fn scene(open: bool, finished_at: &str) -> Box<dyn Element> {
    ChatView::new()
        .without_composer()
        .with_messages(messages(finished_at))
        .with_composer_branch_label("feat/desktop-redesign")
        .with_composer_model_label("Claude Sonnet 4.5")
        .with_usage(TokenUsage {
            input: 30_000,
            cached: Some(5_000),
            output: 10_400,
        })
        .with_usage_detail(
            Some(TokenUsage {
                input: 12_000,
                cached: Some(5_000),
                output: 4_400,
            }),
            5,
            Some(256_000),
        )
        .with_usage_open(std::rc::Rc::new(std::cell::RefCell::new(open)))
        .with_on_fork(|| {})
        .finish()
}

/// The popover is queued on the frame's last layer, exactly as the app root
/// paints it.
fn scene_with_layer(open: bool, finished_at: &str) -> Box<dyn Element> {
    Stack::new()
        .with_children(vec![
            scene(open, finished_at),
            HoverChipLayer::new().finish(),
        ])
        .finish()
}

/// Paint one frame and return every command, including the last layer.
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

/// The origin of a label inside the open popover, so the preview can place the
/// pointer over that row and show the standard hover band.
fn panel_row_origin(app: &AppContext, size: Vector2F, finished_at: &str, label: &str) -> Vector2F {
    let mut scene = scene_with_layer(true, finished_at);
    let commands = paint_all(&mut scene, app, size);
    commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == label => Some(*origin),
            _ => None,
        })
        .unwrap_or_else(|| panic!("the popover draws the {label:?} row"))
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

        // The closed footer: branch glyph alone, usage glyph + value, and the
        // muted finish time trailing the row, on one baseline.
        let mut closed = scene(false, &finished_at);
        raster::render_element_to_png(
            &assets,
            &app,
            &mut closed,
            WIDE,
            380.0,
            2.0,
            None,
            &out.join(format!("chat-footer-{label}.png")),
        )?;

        // The popover open, with the pointer over a row so its standard hover
        // band is visible; the panel hangs above the footer inside the window.
        let wide_size = vec2f(WIDE, 640.0);
        let hover = panel_row_origin(&app, wide_size, &finished_at, "Model");
        app.set_window_size(wide_size);
        let mut open = scene_with_layer(true, &finished_at);
        raster::render_element_to_png_at(
            &assets,
            &app,
            &mut open,
            WIDE,
            640.0,
            2.0,
            hover + vec2f(8.0, 2.0),
            None,
            &out.join(format!("chat-footer-usage-open-{label}.png")),
        )?;

        // The same footer in a narrow window: the row stays on one line and the
        // popover clamps inside the window instead of spilling past it.
        let narrow_size = vec2f(NARROW, 620.0);
        app.set_window_size(narrow_size);
        let mut narrow = scene(false, &finished_at);
        raster::render_element_to_png(
            &assets,
            &app,
            &mut narrow,
            NARROW,
            620.0,
            2.0,
            None,
            &out.join(format!("chat-footer-narrow-{label}.png")),
        )?;

        let hover = panel_row_origin(&app, narrow_size, &finished_at, "Model");
        let mut narrow_open = scene_with_layer(true, &finished_at);
        raster::render_element_to_png_at(
            &assets,
            &app,
            &mut narrow_open,
            NARROW,
            620.0,
            2.0,
            hover + vec2f(8.0, 2.0),
            None,
            &out.join(format!("chat-footer-narrow-open-{label}.png")),
        )?;
    }

    println!("wrote chat-footer previews to {}", out.display());
    Ok(())
}
