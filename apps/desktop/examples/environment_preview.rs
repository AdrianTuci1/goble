//! Headless previews of Settings -> Environment: the empty page, both Add
//! overlays and the saved-row list, in dark and light.
//!
//! Usage: cargo run -p goble-app --example environment_preview
//! Output: docs/design/previews/environment-*-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::UiState;
use goble_app::ui::settings::state::{
    EnvironmentField, EnvironmentModal, EnvironmentVariableEntry, EnvironmentVariableForm,
    NetworkSecretEntry, NetworkSecretForm,
};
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
telemetry = true

[theme]
dark = true
preset = "goble-night"

[models]
default = "deepseek"

[model.deepseek]
model = "deepseek-flash"
name = "DeepSeek V4 Flash"
api_key = "sk-preview"
"#;

/// The masked rows used behind the saved list and the delete confirmation.
fn seed_saved_rows(s: &mut UiState) {
    s.settings.network_secrets = vec![
        NetworkSecretEntry {
            name: "Service API Key".to_string(),
            value: "sk-live".to_string(),
            allowed_hosts: "api.example.com, *.example.com".to_string(),
            auth_format: 0,
            placeholder_env: "SERVICE_API_KEY".to_string(),
        },
        NetworkSecretEntry {
            name: "Build Token".to_string(),
            value: "build".to_string(),
            allowed_hosts: "builds.example.com".to_string(),
            auth_format: 2,
            placeholder_env: "BUILD_TOKEN".to_string(),
        },
    ];
    s.settings.environment_variables = vec![EnvironmentVariableEntry {
        name: "App Environment".to_string(),
        key: "APP_ENV".to_string(),
        value: "production".to_string(),
    }];
}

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
        s.settings_set_page(SettingsCategory::Secrets);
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
    let out = preview_dir.join(format!("environment-{scene}-{theme}.png"));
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
    let narrow = vec2f(760.0, 640.0);

    for dark in [true, false] {
        render_scene(&assets, &desktop, &preview_dir, size, "empty", dark, |_| {})?;
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            size,
            "add-secret",
            dark,
            |s| {
                s.settings.environment_modal =
                    Some(EnvironmentModal::Secret(NetworkSecretForm::default()));
                s.settings.focused_field = Some(EnvironmentField::SecretName.id().to_string());
            },
        )?;
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            size,
            "add-variable",
            dark,
            |s| {
                s.settings.environment_modal = Some(EnvironmentModal::Variable(
                    EnvironmentVariableForm::default(),
                ));
                s.settings.focused_field = Some(EnvironmentField::VariableName.id().to_string());
            },
        )?;
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            narrow,
            "add-secret-narrow",
            dark,
            |s| {
                s.settings.environment_modal =
                    Some(EnvironmentModal::Secret(NetworkSecretForm::default()));
                s.settings.focused_field = Some(EnvironmentField::SecretName.id().to_string());
            },
        )?;
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            narrow,
            "add-variable-narrow",
            dark,
            |s| {
                s.settings.environment_modal = Some(EnvironmentModal::Variable(
                    EnvironmentVariableForm::default(),
                ));
                s.settings.focused_field = Some(EnvironmentField::VariableName.id().to_string());
            },
        )?;
        render_scene(&assets, &desktop, &preview_dir, size, "saved", dark, |s| {
            seed_saved_rows(s);
        })?;
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            size,
            "delete-secret",
            dark,
            |s| {
                seed_saved_rows(s);
                s.settings.network_secrets = vec![NetworkSecretEntry {
                    name: "test".to_string(),
                    value: "sk-test".to_string(),
                    allowed_hosts: "api.example.com".to_string(),
                    auth_format: 0,
                    placeholder_env: "TEST_KEY".to_string(),
                }];
                s.settings.environment_modal =
                    Some(EnvironmentModal::DeleteSecret("test".to_string()));
            },
        )?;
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            size,
            "delete-variable",
            dark,
            |s| {
                seed_saved_rows(s);
                s.settings.environment_modal = Some(EnvironmentModal::DeleteVariable {
                    key: "APP_ENV".to_string(),
                    name: "App Environment".to_string(),
                });
            },
        )?;
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            narrow,
            "delete-secret-narrow",
            dark,
            |s| {
                seed_saved_rows(s);
                s.settings.network_secrets = vec![NetworkSecretEntry {
                    name: "test".to_string(),
                    value: "sk-test".to_string(),
                    allowed_hosts: "api.example.com".to_string(),
                    auth_format: 0,
                    placeholder_env: "TEST_KEY".to_string(),
                }];
                s.settings.environment_modal =
                    Some(EnvironmentModal::DeleteSecret("test".to_string()));
            },
        )?;
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            narrow,
            "delete-variable-narrow",
            dark,
            |s| {
                seed_saved_rows(s);
                s.settings.environment_modal = Some(EnvironmentModal::DeleteVariable {
                    key: "APP_ENV".to_string(),
                    name: "App Environment".to_string(),
                });
            },
        )?;
    }

    // Keep the tempdir alive until every frame has been painted.
    drop(dir);
    println!("done · {}", preview_dir.display());
    Ok(())
}
