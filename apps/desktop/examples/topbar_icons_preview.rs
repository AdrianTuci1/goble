//! Headless dark+light previews of the general topbar's More and Overview
//! controls at normal and narrow widths (TODOs 2132-2136).
//!
//! The real `RootView` is mounted over an in-memory store with an active
//! conversation and the side panel closed, so the general topbar carries the
//! More vertical ellipsis, the Overview glyph, and the side-panel toggle
//! (`panel-right-outline`) side by side for a direct weight/shape comparison.
//!
//! Usage: cargo run -p goble-app --example topbar_icons_preview
//! Output: docs/design/previews/topbar-more-overview-{normal,narrow}-{dark,light}.png
//!         plus a 4x `-zoom` crop of the trailing controls.

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::UiState;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{AppContext, Element};
use goble_ui::geometry::vec2f;
use goble_ui::render::RenderCommand;
use goble_ui::theme::{ColorToken, Theme};
use goble_ui::{ChatFragment, ChatMessage, ChatRole};

const NORMAL_WIDTH: f32 = 1280.0;
const NARROW_WIDTH: f32 = 760.0;
const HEIGHT: f32 = 180.0;
const SCALE: f32 = 2.0;
const CHROME_HEIGHT: f32 = 44.0;

fn build_scene(
    app: &AppContext,
    _width: f32,
) -> anyhow::Result<(
    Box<dyn Element>,
    std::rc::Rc<std::cell::RefCell<UiState>>,
    tempfile::TempDir,
)> {
    let dir = tempfile::tempdir()?;
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory()?,
        ThreadStore::new(dir.path())?,
    ));
    let view = RootView::new(app, &desktop, None);
    let state = view.state_rc();
    let root: Box<dyn Element> = Box::new(view);
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.show_onboarding_tip = false;
        s.right_sidebar_open = false;
        s.crons_open = false;
        s.sidebar_visible = true;
        s.sidebar_width = 250.0;
        let pane = s.active_pane_id;
        s.pane_sessions.entry(pane).or_default();
        let messages = vec![
            ChatMessage::new(
                ChatRole::User,
                vec![ChatFragment::text("Check the topbar icons.")],
            ),
            ChatMessage::new(
                ChatRole::Assistant,
                vec![ChatFragment::text(
                    "The More dots and Overview frame are ready.",
                )],
            ),
        ];
        s.chat_messages = messages.clone().into();
        s.pane_runtime.entry(pane).or_default().messages = messages.into();
    }
    Ok((root, state, dir))
}

/// Crop a logical rectangle out of a rendered frame, scale it up `zoom` times
/// on top of `SCALE`, and write it out.
fn write_zoom(
    full: &Path,
    out: &Path,
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    zoom: u32,
) -> anyhow::Result<()> {
    let frame = image::open(full)?.to_rgba8();
    let cropped = image::imageops::crop_imm(
        &frame,
        (left * SCALE) as u32,
        (top * SCALE) as u32,
        (width * SCALE) as u32,
        (height * SCALE) as u32,
    )
    .to_image();
    let zoomed = image::imageops::resize(
        &cropped,
        cropped.width() * zoom,
        cropped.height() * zoom,
        image::imageops::FilterType::Lanczos3,
    );
    zoomed.save(out)?;
    println!(
        "wrote {} ({}x{})",
        out.display(),
        zoomed.width(),
        zoomed.height()
    );
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/goble-ui/assets");
    let assets = raster::PreviewAssets::load(&assets)?;
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
    std::fs::create_dir_all(&out_dir)?;

    for (layout, width) in [("normal", NORMAL_WIDTH), ("narrow", NARROW_WIDTH)] {
        for (theme_name, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
            let app = AppContext {
                theme,
                ..AppContext::default()
            };
            let (mut root, _state, _dir) = build_scene(&app, width)?;
            let size = vec2f(width, HEIGHT);
            let commands = raster::render_commands(&mut root, size, &app);
            let full = out_dir.join(format!("topbar-more-overview-{layout}-{theme_name}.png"));
            raster::rasterize_to_png(&assets, &app, &commands, size, SCALE, None, &full)?;

            let icons: Vec<(&str, f32, f32, f32, goble_ui::ColorU)> = commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawIcon {
                        name,
                        origin,
                        size,
                        color,
                    } if origin.y < CHROME_HEIGHT => {
                        Some((name.as_str(), origin.x, origin.y, *size, *color))
                    }
                    _ => None,
                })
                .collect();
            let by_name = |name: &str| {
                icons
                    .iter()
                    .find(|(candidate, ..)| *candidate == name)
                    .copied()
                    .unwrap_or_else(|| panic!("the topbar draws {name} ({layout}, {theme_name})"))
            };
            let more = by_name("ellipsis-vertical");
            let overview = by_name("overview");
            let panel = by_name("panel-right-outline");
            println!(
                "[{layout}/{theme_name}] More x={:.1} y={:.1} size={:.1} muted={} | Overview x={:.1} y={:.1} size={:.1} primary={} | side-panel x={:.1} y={:.1} size={:.1} primary={}",
                more.1,
                more.2,
                more.3,
                more.4 == app.theme.color(ColorToken::Muted),
                overview.1,
                overview.2,
                overview.3,
                overview.4 == app.theme.color(ColorToken::Text),
                panel.1,
                panel.2,
                panel.3,
                panel.4 == app.theme.color(ColorToken::Text),
            );

            let left = (more.1 - 22.0).max(0.0);
            let right = (panel.1 + panel.3 + 22.0).min(width);
            let zoom = out_dir.join(format!(
                "topbar-more-overview-{layout}-{theme_name}-zoom.png"
            ));
            write_zoom(
                &full,
                &zoom,
                left,
                0.0,
                right - left,
                CHROME_HEIGHT + 10.0,
                4,
            )?;
        }
    }
    Ok(())
}
