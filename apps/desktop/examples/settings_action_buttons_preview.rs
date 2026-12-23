//! Close-up previews of the Settings → Models and Settings → Environment
//! header action buttons: the pill radius, icon/label spacing and the live
//! Appearance accent in dark and light, with the default accent and with a
//! custom light accent (amber) that proves the ink flips to black.
//!
//! Usage: cargo run -p goble-app --example settings_action_buttons_preview
//! Output: docs/design/previews/{models,environment}-header-actions-*.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use goble_app::actions::settings_actions::make_settings_actions;
use goble_app::media::MediaState;
use goble_app::state::UiState;
use goble_app::ui::settings::pages;
use goble_app::ui::settings::state::{SettingsActions, SettingsUiState};
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::color::ColorU;
use goble_ui::elements::{
    AppContext, ConstrainedBox, Container, CrossAxisAlignment, EdgeInsets, Element, Flex,
    LayoutContext, SizeConstraint,
};
use goble_ui::geometry::vec2f;
use goble_ui::render::RenderCommand;
use goble_ui::theme::Theme;

const CONFIG: &str = r#"[app]
friendly_name = "Ada"

[models]
default = "deepseek"

[model.deepseek]
model = "deepseek-flash"
name = "DeepSeek V4 Flash"
base_url = "https://api.deepseek.com"
api_key = "sk-preview"
provider = "deepseek"
order = 0

[model.deepseek-pro]
model = "deepseek-pro"
name = "DeepSeek V4 Pro"
base_url = "https://api.deepseek.com"
api_key = "sk-preview"
provider = "deepseek"
order = 1
"#;

fn build_models_closeup(
    app: &AppContext,
    settings: &SettingsUiState,
    actions: &SettingsActions,
) -> Box<dyn Element> {
    let body = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(24.0)
        .with_child(pages::render_models_section(app, settings, actions))
        .with_child(pages::render_agent_clis_section(
            app,
            settings,
            actions,
            "Agent CLIs",
        ))
        .finish();
    ConstrainedBox::new(
        Container::new(body)
            .with_padding(EdgeInsets::uniform(24.0))
            .finish(),
    )
    .with_width(820.0)
    .finish()
}

fn build_environment_closeup(
    app: &AppContext,
    settings: &SettingsUiState,
    actions: &SettingsActions,
) -> Box<dyn Element> {
    let body = pages::environment::render_body(app, settings, actions);
    ConstrainedBox::new(
        Container::new(body)
            .with_padding(EdgeInsets::uniform(24.0))
            .finish(),
    )
    .with_width(820.0)
    .finish()
}

struct ButtonCheck {
    label: String,
    radius: f32,
    height: f32,
    fill: ColorU,
    ink: ColorU,
    contrast: f32,
}

fn inspect_buttons(commands: &[RenderCommand], labels: &[&str]) -> Vec<ButtonCheck> {
    labels
        .iter()
        .map(|label| {
            let (origin, ink) = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText {
                        text,
                        origin,
                        color,
                        ..
                    } if text == *label => Some((*origin, *color)),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("the {label:?} label is not drawn"));
            let (rect, fill, radius) = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::FillRect {
                        rect,
                        color,
                        corner_radius,
                    } if (rect.height() - 30.0).abs() < 0.01
                        && origin.x >= rect.min_x()
                        && origin.x <= rect.max_x()
                        && origin.y >= rect.min_y()
                        && origin.y <= rect.max_y() =>
                    {
                        Some((*rect, *color, *corner_radius))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("the {label:?} pill fill is not drawn"));
            ButtonCheck {
                label: (*label).to_string(),
                radius,
                height: rect.height(),
                fill,
                ink,
                contrast: ink.contrast_ratio(&fill),
            }
        })
        .collect()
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
    let state = Rc::new(RefCell::new(UiState::mock()));
    state.borrow_mut().refresh_settings_all(&desktop);
    let settings = state.borrow().settings.clone();
    let actions = make_settings_actions(
        Rc::clone(&state),
        Some(Arc::clone(&desktop)),
        Rc::new(RefCell::new(MediaState::mock())),
    );

    let amber = ColorU::hex(0xf5c542);
    let scenes = [
        ("dark", Theme::dark(), None),
        ("light", Theme::light(), None),
        ("custom-dark", Theme::dark(), Some(amber)),
        ("custom-light", Theme::light(), Some(amber)),
    ];

    for (scene, base, custom) in scenes {
        let theme = match custom {
            Some(accent) => base.with_overrides(None, None, Some(accent), None, None),
            None => base,
        };
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let accent = app.theme.live_accent();

        for (kind, labels) in [
            ("models", vec!["+ Add model", "Scan PATH"]),
            ("environment", vec!["+ Add secret", "+ Add variable"]),
        ] {
            let mut root = match kind {
                "models" => build_models_closeup(&app, &settings, &actions),
                _ => build_environment_closeup(&app, &settings, &actions),
            };
            let size = root.layout(
                SizeConstraint::loose(vec2f(820.0, 2000.0)),
                &mut LayoutContext::default(),
                &app,
            );
            let full_canvas = vec2f(820.0, size.y.max(1.0));
            let commands = raster::render_commands(&mut root, full_canvas, &app);
            let checks = inspect_buttons(&commands, &labels);
            for check in &checks {
                assert_eq!(
                    check.fill, accent,
                    "{kind}/{scene}: {} fill follows the live accent",
                    check.label
                );
                assert!(
                    (check.radius - check.height / 2.0).abs() < 0.01,
                    "{kind}/{scene}: {} radius {} is half of height {}",
                    check.label,
                    check.radius,
                    check.height
                );
                assert!(
                    check.contrast >= 4.5,
                    "{kind}/{scene}: {} ink contrast {:.2} is not AA",
                    check.label,
                    check.contrast
                );
            }
            // Close-ups show both header rows with their action buttons; the
            // Models page's Agent CLIs list can be long, so stop just under its
            // header instead of rendering every catalog row.
            let canvas = if kind == "models" {
                vec2f(820.0, 360.0)
            } else {
                full_canvas
            };
            let out = preview_dir.join(format!("{kind}-header-actions-{scene}.png"));
            raster::rasterize_to_png(&assets, &app, &commands, canvas, 2.0, None, &out)?;
            let summary: Vec<String> = checks
                .iter()
                .map(|check| {
                    format!(
                        "{} r={:.1}/{:.1} fill=#{:06x} ink=#{:06x} contrast={:.2}",
                        check.label,
                        check.radius,
                        check.height / 2.0,
                        (u32::from(check.fill.r) << 16)
                            | (u32::from(check.fill.g) << 8)
                            | u32::from(check.fill.b),
                        (u32::from(check.ink.r) << 16)
                            | (u32::from(check.ink.g) << 8)
                            | u32::from(check.ink.b),
                        check.contrast
                    )
                })
                .collect();
            println!(
                "{kind}/{scene}: {} · {}",
                out.display(),
                summary.join(" · ")
            );
        }
    }
    println!("done · {}", preview_dir.display());
    Ok(())
}
