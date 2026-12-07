//! Headless PNG previews of the full-width side panel's floating mini
//! composer, in both themes:
//!
//! - `mini-composer-rest` — the narrow main pane with no messages yet: one
//!   centred "Ask anything" capsule floating above the bottom gutter.
//! - `mini-composer-extended` — after a sent turn: the same capsule plus the
//!   compact context/tool strip (environment, project, branch, attach, model).
//! - `mini-composer-focused` — focusing the mini expands the normal card with
//!   the editor and its full footer.
//! - `mini-composer-wide` — the same scene on a wide main pane (the side panel
//!   back at its equal split): the normal card again, proving the mini is a
//!   width/side-panel state rather than a narrower window.
//!
//! ```text
//! cargo run -p goble-ui --example mini_composer_preview -- \
//!     --out docs/design/previews
//! ```
//!
//! The scenes are the real `ChatView` tree laid out and CPU-rasterized by the
//! shared preview harness; no display or native window is needed.

use std::path::{Path, PathBuf};

use goble_ui::elements::{AppContext, Element};
use goble_ui::geometry::vec2f;
use goble_ui::theme::Theme;
use goble_ui::{ChatFragment, ChatMessage, ChatRole, ChatView};

#[path = "composer_preview/raster.rs"]
mod raster;

use raster::PreviewAssets;

/// The narrow main pane under a full-width side panel.
const NARROW: f32 = 380.0;
/// The same pane once the side panel is back at its equal split.
const WIDE: f32 = 900.0;
const HEIGHT: f32 = 620.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scene {
    Rest,
    Extended,
    Focused,
    Wide,
}

impl Scene {
    fn file(self, theme: &str) -> String {
        let stem = match self {
            Self::Rest => "mini-composer-rest",
            Self::Extended => "mini-composer-extended",
            Self::Focused => "mini-composer-focused",
            Self::Wide => "mini-composer-wide",
        };
        format!("{stem}-{theme}.png")
    }
}

fn messages() -> Vec<ChatMessage> {
    vec![
        ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text(
                "Keep the checkout receipt totals exact while rounding the line items.",
            )],
        ),
        ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text(
                "Fixed the cent rounding in checkout totals. The receipt total now matches \
                 the line items, and the suite passes.",
            )],
        ),
    ]
}

fn scene(scene: Scene) -> Box<dyn Element> {
    let width = match scene {
        Scene::Wide => WIDE,
        _ => NARROW,
    };
    let has_messages = !matches!(scene, Scene::Rest);
    ChatView::new()
        .with_mini_composer(true)
        .with_empty_available(vec2f(width, HEIGHT))
        .with_messages(if has_messages { messages() } else { Vec::new() })
        .with_composer_focused(matches!(scene, Scene::Focused))
        // The extended strip is the same host context/tool row the app wires:
        // where the turn runs, its project and branch, plus attach and model.
        .with_context_row(true)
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
    let assets = PreviewAssets::load(&assets_dir)?;
    let scenes = [Scene::Rest, Scene::Extended, Scene::Focused, Scene::Wide];

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        for scene_kind in scenes {
            let width = match scene_kind {
                Scene::Wide => WIDE,
                _ => NARROW,
            };
            let app = AppContext {
                theme: theme.clone(),
                ..AppContext::default()
            };
            app.set_window_size(vec2f(width, HEIGHT));
            let mut element = scene(scene_kind);
            raster::render_element_to_png(
                &assets,
                &app,
                &mut element,
                width,
                HEIGHT,
                2.0,
                None,
                &out.join(scene_kind.file(label)),
            )?;
        }
    }

    println!("wrote mini composer previews to {}", out.display());
    Ok(())
}
