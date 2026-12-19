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
use goble_app::ui::settings::state::{
    ModelAddMode, ModelCandidate, ModelFetchState, ModelForm, ModelProtocol, ModelRowDraft,
    SettingsForm, StatusKind,
};
use goble_app::ui::SettingsCategory;
use goble_core::harness::HarnessStatus;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{AppContext, Element, LayoutContext, PaintContext, SizeConstraint};
use goble_ui::geometry::Vector2F;
use goble_ui::render::{RenderCommand, Renderer};
use goble_ui::vec2f;
use std::collections::BTreeSet;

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
provider = "deepseek"
order = 0

[model.deepseek-pro]
model = "deepseek-pro"
name = "DeepSeek V4 Pro"
base_url = "https://api.deepseek.com"
api_key = "sk-preview"
provider = "deepseek"
order = 1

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

fn seed_agent_clis(state: &mut UiState) {
    state.settings.harnesses = vec![
        HarnessStatus {
            id: "codex".to_string(),
            name: "Codex".to_string(),
            installed: true,
            path: Some("/usr/local/bin/codex".to_string()),
            version: Some("codex-cli 0.42.0".to_string()),
            command: "codex".to_string(),
            args: vec!["--acp".to_string()],
            enabled: true,
            configured: true,
            error: None,
        },
        HarnessStatus {
            id: "claude".to_string(),
            name: "Claude Code".to_string(),
            installed: true,
            path: Some("/usr/local/bin/claude".to_string()),
            version: Some("2.1.0".to_string()),
            command: "claude".to_string(),
            args: Vec::new(),
            enabled: true,
            configured: false,
            error: None,
        },
        HarnessStatus {
            id: "aider".to_string(),
            name: "Aider".to_string(),
            installed: false,
            path: None,
            version: None,
            command: "aider".to_string(),
            args: Vec::new(),
            enabled: true,
            configured: false,
            error: None,
        },
        // A CLI with no catalog icon: its row keeps the empty icon slot and
        // aligns with the iconed rows above it.
        HarnessStatus {
            id: "acme-cli".to_string(),
            name: "Acme CLI".to_string(),
            installed: false,
            path: None,
            version: None,
            command: "acme".to_string(),
            args: Vec::new(),
            enabled: true,
            configured: false,
            error: None,
        },
    ];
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
    let size = vec2f(1440.0, 1080.0);
    let narrow = vec2f(760.0, 640.0);

    fn open_form(state: &mut UiState, edit: impl FnOnce(&mut ModelForm)) {
        state.settings.form = Some(SettingsForm::Model(Box::new(ModelForm::add())));
        if let Some(SettingsForm::Model(form)) = state.settings.form.as_mut() {
            edit(form);
        }
        state.settings.region = goble_app::ui::settings::SettingsRegion::Sheet;
    }

    fn open_config_overlay(state: &mut UiState, slug: &str) {
        let models = state.settings.models().to_vec();
        let Some(selected) = models.iter().find(|model| model.slug == slug).cloned() else {
            return;
        };
        let route = selected
            .provider
            .clone()
            .unwrap_or_else(|| selected.slug.clone());
        let group: Vec<_> = models
            .iter()
            .filter(|model| model.provider.clone().unwrap_or_else(|| model.slug.clone()) == route)
            .cloned()
            .collect();
        state.settings.form = Some(SettingsForm::Model(Box::new(ModelForm::edit(
            &route, &group,
        ))));
        state.settings.region = goble_app::ui::settings::SettingsRegion::Sheet;
    }

    fn row(id: &str, name: &str, context: &str, max: &str, image: bool) -> ModelRowDraft {
        let mut row = ModelRowDraft::new(id);
        row.name = name.to_string();
        row.context_window = context.to_string();
        row.max_output_tokens = max.to_string();
        if image {
            row.input_types.push("image".to_string());
        }
        row
    }

    for dark in [true, false] {
        render_scene(&assets, &desktop, &preview_dir, size, "list", dark, |_| {})?;
        // KE: clicking a model row opens the provider configuration overlay
        // (provider/model settings with Cancel/Save) over the same list.
        render_scene(&assets, &desktop, &preview_dir, size, "config-overlay", dark, |s| {
            s.settings_set_page(SettingsCategory::Providers);
            open_config_overlay(s, "deepseek");
        })?;
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            narrow,
            "config-overlay-narrow",
            dark,
            |s| {
                s.settings_set_page(SettingsCategory::Providers);
                open_config_overlay(s, "deepseek");
            },
        )?;
        // KE: closing the configuration overlay returns to the same Models page
        // and list, with the overlay gone.
        render_scene(&assets, &desktop, &preview_dir, size, "config-return", dark, |s| {
            s.settings_set_page(SettingsCategory::Providers);
            open_config_overlay(s, "deepseek");
            s.settings.form = None;
            s.settings.region = goble_app::ui::settings::SettingsRegion::Page;
        })?;
        // The default add card: the mode switch, the third-party catalog and a
        // provider with two models.
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            size,
            "mode-catalog",
            dark,
            |s| {
                open_form(s, |form| {
                    form.select_catalog_provider("anthropic", false);
                    form.api_key = "sk-ant-preview".to_string();
                    form.models = vec![
                        row(
                            "claude-sonnet-4-20250514",
                            "Claude Sonnet 4",
                            "200000",
                            "8192",
                            true,
                        ),
                        row(
                            "claude-3-5-haiku-latest",
                            "Claude 3.5 Haiku",
                            "200000",
                            "4096",
                            false,
                        ),
                    ];
                });
            },
        )?;
        // Third-party provider with ONE API key shared by four model rows.
        // The card is capped below the Settings sheet and the form overflows,
        // so the edge scrollbar is visible at the casing's right edge.
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            narrow,
            "mode-catalog-narrow",
            dark,
            |s| {
                open_form(s, |form| {
                    form.select_catalog_provider("anthropic", false);
                    form.api_key = "sk-ant-preview".to_string();
                    form.models = vec![
                        row(
                            "claude-sonnet-4-20250514",
                            "Claude Sonnet 4",
                            "200000",
                            "8192",
                            true,
                        ),
                        row(
                            "claude-3-5-haiku-latest",
                            "Claude 3.5 Haiku",
                            "200000",
                            "4096",
                            false,
                        ),
                    ];
                });
            },
        )?;
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            size,
            "third-party-multi",
            dark,
            |s| {
                open_form(s, |form| {
                    form.select_catalog_provider("anthropic", false);
                    form.api_key = "sk-ant-one-key".to_string();
                    form.models = vec![
                        row(
                            "claude-sonnet-4-20250514",
                            "Claude Sonnet 4",
                            "200000",
                            "8192",
                            true,
                        ),
                        row(
                            "claude-3-5-haiku-latest",
                            "Claude 3.5 Haiku",
                            "200000",
                            "4096",
                            false,
                        ),
                        row(
                            "claude-opus-4-20250514",
                            "Claude Opus 4",
                            "200000",
                            "16384",
                            false,
                        ),
                        row(
                            "claude-3-opus-latest",
                            "Claude 3 Opus",
                            "200000",
                            "4096",
                            false,
                        ),
                    ];
                });
            },
        )?;
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            narrow,
            "third-party-multi-narrow",
            dark,
            |s| {
                open_form(s, |form| {
                    form.select_catalog_provider("anthropic", false);
                    form.api_key = "sk-ant-one-key".to_string();
                    form.models = vec![
                        row(
                            "claude-sonnet-4-20250514",
                            "Claude Sonnet 4",
                            "200000",
                            "8192",
                            true,
                        ),
                        row(
                            "claude-3-5-haiku-latest",
                            "Claude 3.5 Haiku",
                            "200000",
                            "4096",
                            false,
                        ),
                        row(
                            "claude-opus-4-20250514",
                            "Claude Opus 4",
                            "200000",
                            "16384",
                            false,
                        ),
                        row(
                            "claude-3-opus-latest",
                            "Claude 3 Opus",
                            "200000",
                            "4096",
                            false,
                        ),
                    ];
                });
            },
        )?;
        // Custom OpenAI Chat Completions.
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            size,
            "custom-openai",
            dark,
            |s| {
                open_form(s, |form| {
                    form.mode = ModelAddMode::Custom;
                    form.api_key_env.clear();
                    form.provider_id = "acme-gateway".to_string();
                    form.display_name = "Acme Gateway".to_string();
                    form.protocol = ModelProtocol::OpenAiCompletions.id().to_string();
                    form.base_url = "https://gateway.acme.test/v1".to_string();
                    form.api_key = "sk-acme-preview".to_string();
                    form.models = vec![
                        row("acme-chat", "Acme Chat", "128000", "16384", true),
                        row("acme-fast", "Acme Fast", "64000", "8192", false),
                    ];
                });
            },
        )?;
        // Custom Anthropic Messages.
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            size,
            "custom-anthropic",
            dark,
            |s| {
                open_form(s, |form| {
                    form.mode = ModelAddMode::Custom;
                    form.api_key_env.clear();
                    form.provider_id = "claude-relay".to_string();
                    form.display_name = "Claude Relay".to_string();
                    form.protocol = ModelProtocol::AnthropicMessages.id().to_string();
                    form.base_url = "https://relay.acme.test".to_string();
                    form.api_key = "sk-ant-preview".to_string();
                    form.models = vec![row(
                        "claude-sonnet-4-20250514",
                        "Claude Sonnet 4",
                        "200000",
                        "8192",
                        true,
                    )];
                });
            },
        )?;
        // Custom Gemini: no key yet, so the required-key error is under the
        // field and Save/Discovery explain why they are blocked.
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            size,
            "custom-gemini",
            dark,
            |s| {
                open_form(s, |form| {
                    form.mode = ModelAddMode::Custom;
                    form.api_key_env.clear();
                    form.provider_id = "gemini-relay".to_string();
                    form.display_name = "Gemini Relay".to_string();
                    form.protocol = ModelProtocol::Gemini.id().to_string();
                    form.base_url = "https://gemini.acme.test/v1beta".to_string();
                    form.api_key.clear();
                    form.models = vec![row(
                        "gemini-2.5-pro",
                        "Gemini 2.5 Pro",
                        "1048576",
                        "65536",
                        true,
                    )];
                    form.errors.insert(
                        "api_key".to_string(),
                        "Gemini API requires an API key.".to_string(),
                    );
                    form.status = Some((
                        StatusKind::Error,
                        "Gemini API requires an API key before discovery.".to_string(),
                    ));
                });
            },
        )?;
        // The fetch picker: searchable candidates, original ids in mono and a
        // visible selection.
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            size,
            "fetch-picker",
            dark,
            |s| {
                open_form(s, |form| {
                    form.mode = ModelAddMode::Custom;
                    form.api_key_env.clear();
                    form.provider_id = "acme-gateway".to_string();
                    form.display_name = "Acme Gateway".to_string();
                    form.base_url = "https://gateway.acme.test/v1".to_string();
                    form.api_key = "sk-acme-preview".to_string();
                    form.models = vec![row("acme-chat", "Acme Chat", "128000", "16384", true)];
                    let candidates = vec![
                        ModelCandidate {
                            id: "acme-chat".to_string(),
                            name: Some("Acme Chat".to_string()),
                            context_window: Some(128000),
                            max_output_tokens: Some(16384),
                            input_types: vec!["text".to_string(), "image".to_string()],
                        },
                        ModelCandidate {
                            id: "acme-chat-mini".to_string(),
                            name: Some("Acme Chat Mini".to_string()),
                            context_window: Some(64000),
                            max_output_tokens: Some(8192),
                            input_types: vec!["text".to_string()],
                        },
                        ModelCandidate {
                            id: "acme-reasoner".to_string(),
                            name: Some("Acme Reasoner".to_string()),
                            context_window: Some(256000),
                            max_output_tokens: Some(32768),
                            input_types: vec!["text".to_string()],
                        },
                        ModelCandidate {
                            id: "acme-vision".to_string(),
                            name: Some("Acme Vision".to_string()),
                            context_window: Some(128000),
                            max_output_tokens: Some(16384),
                            input_types: vec!["text".to_string(), "image".to_string()],
                        },
                    ];
                    let picked = candidates
                        .iter()
                        .filter(|candidate| {
                            candidate.id == "acme-chat" || candidate.id == "acme-reasoner"
                        })
                        .map(|candidate| candidate.id.clone())
                        .collect::<BTreeSet<_>>();
                    form.fetch = Some(ModelFetchState {
                        candidates,
                        picked,
                        search: String::new(),
                        picker_open: true,
                    });
                });
            },
        )?;
        // Duplicate / empty model-id errors in the editable rows.
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            size,
            "row-errors",
            dark,
            |s| {
                open_form(s, |form| {
                    form.mode = ModelAddMode::Custom;
                    form.api_key_env.clear();
                    form.provider_id = "acme-gateway".to_string();
                    form.display_name = "Acme Gateway".to_string();
                    form.base_url = "https://gateway.acme.test/v1".to_string();
                    form.api_key = "sk-acme-preview".to_string();
                    form.models = vec![
                        row("acme-chat", "Acme Chat", "128000", "16384", false),
                        row("acme-chat", "Acme Chat duplicate", "128000", "16384", false),
                        ModelRowDraft::default(),
                    ];
                    form.errors.insert(
                        "model.1.id".to_string(),
                        "Model ID must be unique.".to_string(),
                    );
                    form.errors.insert(
                        "models".to_string(),
                        "A provider needs at least one model ID.".to_string(),
                    );
                    form.status = Some((
                        StatusKind::Error,
                        "Check the highlighted fields before saving.".to_string(),
                    ));
                });
                // Bring the errored rows into the frame.
                s.settings
                    .sheet_scroll
                    .borrow_mut()
                    .restore_position(520.0, false);
            },
        )?;
        // A syntax error in the endpoint blocks discovery and creation.
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            size,
            "url-error",
            dark,
            |s| {
                open_form(s, |form| {
                    form.mode = ModelAddMode::Custom;
                    form.api_key_env.clear();
                    form.provider_id = "acme-gateway".to_string();
                    form.display_name = "Acme Gateway".to_string();
                    form.base_url = "http://".to_string();
                    form.api_key = "sk-acme-preview".to_string();
                    form.models = vec![row("acme-chat", "Acme Chat", "128000", "16384", false)];
                    form.errors.insert(
                        "base_url".to_string(),
                        "Enter a valid HTTP or HTTPS URL.".to_string(),
                    );
                    form.status = Some((
                        StatusKind::Error,
                        "Enter a valid HTTP or HTTPS URL.".to_string(),
                    ));
                });
            },
        )?;
        // A dirty overlay dismissed from the scrim or Escape: the app asks
        // before throwing the draft away. The card is the real confirmation,
        // over the same Settings sheet as the model overlay.
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            size,
            "discard-confirm",
            dark,
            |s| {
                open_form(s, |form| {
                    form.select_catalog_provider("anthropic", false);
                    form.api_key = "sk-ant-draft".to_string();
                    form.dirty = true;
                    form.confirm_discard = true;
                });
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
        // Agent CLIs: the same clickable card list as Models, with icons and
        // running/configured state, scrolled into view.
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            size,
            "agent-clis-list",
            dark,
            |s| {
                seed_agent_clis(s);
                s.settings
                    .scroll
                    .borrow_mut()
                    .restore_position(430.0, false);
            },
        )?;
        // Clicking an agent CLI row opens its configuration overlay over the
        // same list (scrim, centred sheet, pill fields, Cancel/Save).
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            size,
            "agent-cli-overlay",
            dark,
            |s| {
                seed_agent_clis(s);
                s.settings
                    .scroll
                    .borrow_mut()
                    .restore_position(430.0, false);
                s.settings.form = Some(SettingsForm::Harness(Box::new(
                    goble_app::ui::settings::state::HarnessForm {
                        editing: Some("codex".to_string()),
                        name: "Codex".to_string(),
                        command: "codex".to_string(),
                        args: "--acp".to_string(),
                        enabled: true,
                        ..Default::default()
                    },
                )));
                s.settings.region = goble_app::ui::settings::SettingsRegion::Sheet;
                s.settings.focused_field = Some("harness-form.command".to_string());
            },
        )?;
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            narrow,
            "agent-cli-overlay-narrow",
            dark,
            |s| {
                seed_agent_clis(s);
                s.settings
                    .scroll
                    .borrow_mut()
                    .restore_position(430.0, false);
                s.settings.form = Some(SettingsForm::Harness(Box::new(
                    goble_app::ui::settings::state::HarnessForm {
                        editing: Some("codex".to_string()),
                        name: "Codex".to_string(),
                        command: "codex".to_string(),
                        args: "--acp".to_string(),
                        enabled: true,
                        ..Default::default()
                    },
                )));
                s.settings.region = goble_app::ui::settings::SettingsRegion::Sheet;
                s.settings.focused_field = Some("harness-form.command".to_string());
            },
        )?;
        // Cancel/Save returns to the same Agent CLIs list, overlay closed.
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            size,
            "agent-cli-return",
            dark,
            |s| {
                seed_agent_clis(s);
                s.settings
                    .scroll
                    .borrow_mut()
                    .restore_position(430.0, false);
                s.settings.form = None;
                s.settings.region = goble_app::ui::settings::SettingsRegion::Page;
            },
        )?;
    }

    drop(dir);
    println!("done · {}", preview_dir.display());
    Ok(())
}
