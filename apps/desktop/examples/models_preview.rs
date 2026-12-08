//! Headless previews of Settings -> Models: the Environment-parity list, the
//! Add model centred overlay open, its inline validation, and the closed list,
//! in dark and light.
//!
//! Usage: cargo run -p goble-app --example models_preview
//! Output: docs/design/previews/models-*-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::UiState;
use goble_app::ui::settings::state::{ModelForm, SettingsForm, StatusKind};
use goble_app::ui::SettingsCategory;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{AppContext, Element, LayoutContext, PaintContext, SizeConstraint};
use goble_ui::geometry::Vector2F;
use goble_ui::render::{RenderCommand, Renderer};
use goble_ui::vec2f;

const SCALE: f32 = 2.0;

const CONFIG: &str = r#"[app]
friendly_name = "Ada"

[theme]
dark = true
preset = "goble-night"

[models]
default = "deepseek"

[model.deepseek]
model = "deepseek-flash"
name = "DeepSeek V4 Flash"
base_url = "https://api.deepseek.com"
api_key = "sk-preview"

[model.local]
model = "qwen3"
name = "Local Qwen"
base_url = "http://localhost:8080/v1"
"#;

fn paint_frame(
    app: &AppContext,
    root: &mut Box<dyn Element>,
    size: Vector2F,
) -> Vec<RenderCommand> {
    let _ = root.layout(
        SizeConstraint::loose(size),
        &mut LayoutContext::default(),
        app,
    );
    let mut ctx = PaintContext::new(Renderer::new());
    root.paint(vec2f(0.0, 0.0), &mut ctx, app);
    ctx.renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default()
}

fn prepare(
    root: &mut Box<dyn Element>,
    app_context: &Rc<RefCell<AppContext>>,
    size: Vector2F,
) -> AppContext {
    let snapshot = app_context.borrow().clone();
    let _ = paint_frame(&snapshot, root, size);
    app_context.borrow().clone()
}

fn render_scene(
    assets: &raster::PreviewAssets,
    desktop: &Arc<DesktopState>,
    preview_dir: &Path,
    size: Vector2F,
    scene: &str,
    dark: bool,
    mutate: impl FnOnce(&mut UiState),
) -> anyhow::Result<()> {
    let app_context = Rc::new(RefCell::new(AppContext::default()));
    let view = RootView::new(&app_context.borrow(), desktop, None)
        .with_app_context(Rc::clone(&app_context));
    let state: Rc<RefCell<UiState>> = view.state_rc();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.show_onboarding_tip = false;
        s.sidebar_visible = false;
        s.crons_open = false;
        s.open_settings_tab(Some(desktop));
        s.settings_set_page(SettingsCategory::Providers);
        s.settings.region = goble_app::ui::settings::SettingsRegion::Rail;
        s.refresh_settings_all(desktop);
        s.settings_dark_mode = dark;
        s.theme_preset = Some(if dark { "goble-night" } else { "goble-day" }.to_string());
        mutate(&mut s);
    }
    let mut root: Box<dyn Element> = Box::new(view);
    let app = prepare(&mut root, &app_context, size);
    let commands = paint_frame(&app, &mut root, size);
    let texts = commands
        .iter()
        .filter(|command| matches!(command, RenderCommand::DrawText { .. }))
        .count();
    let theme = if dark { "dark" } else { "light" };
    let out = preview_dir.join(format!("models-{scene}-{theme}.png"));
    raster::render_element_to_png(&assets, &app, &mut root, size.x, size.y, SCALE, None, &out)?;
    println!("{scene} · {theme} · {texts} text runs · {}", out.display());
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let preview_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/design/previews")
        .canonicalize()?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    let dir = tempfile::tempdir()?;
    let config = dir.path().join("config.toml");
    std::fs::write(&config, CONFIG)?;
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory()?,
        ThreadStore::new(dir.path())?,
    ));
    desktop.set_config_path(config);
    let size = vec2f(1440.0, 900.0);

    for dark in [true, false] {
        render_scene(&assets, &desktop, &preview_dir, size, "list", dark, |_| {})?;
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            size,
            "add-open",
            dark,
            |s| {
                s.settings.form = Some(SettingsForm::Model(Box::new(ModelForm::add())));
                s.settings.region = goble_app::ui::settings::SettingsRegion::Sheet;
            },
        )?;
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            size,
            "add-validation",
            dark,
            |s| {
                s.settings.form = Some(SettingsForm::Model(Box::new(ModelForm::add())));
                s.settings.region = goble_app::ui::settings::SettingsRegion::Sheet;
                s.settings.status = Some((
                    StatusKind::Error,
                    "A model needs a slug (its table name).".to_string(),
                ));
            },
        )?;
        // Closed after Cancel: the same list, with no overlay and no right sheet.
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            size,
            "add-closed",
            dark,
            |_| {},
        )?;
    }

    drop(dir);
    println!("done · {}", preview_dir.display());
    Ok(())
}
