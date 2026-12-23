//! Headless raster previews of the settings tab: every page of the DSH IA,
//! rendered from a real temp `config.toml` through the real app tree.
//!
//! The live native window cannot be captured in this environment, so this
//! example builds the real `RootView` over an in-memory store whose config path
//! is pinned to a temp directory holding a seeded `config.toml`,
//! `environment.toml` and `hosts.toml`, opens the settings tab, points it at
//! each page and rasterizes the window. It is the visual verification tool for
//! the settings rework; the PNGs are inspected against the T3/DSH parity target.
//!
//! Usage: cargo run -p goble-app --example settings_preview
//! Output: /tmp/goble-work/out/settings-<page>.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::UiState;
use goble_app::ui::settings::state::{HostForm, ModelForm, SettingsForm};
use goble_app::ui::settings::SettingsRegion;
use goble_app::ui::SettingsCategory;
use goble_core::config::{ConfigFile, ConfigOp, ConfigValue};
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{AppContext, Element, LayoutContext, PaintContext, SizeConstraint};
use goble_ui::geometry::{rectf, Vector2F};
use goble_ui::render::{RenderCommand, Renderer};
use goble_ui::vec2f;

const OUT_DIR: &str = "/tmp/goble-work/out";
const SCALE: f32 = 2.0;

const CONFIG: &str = r#"# goble configuration, in grok's own layout: one [model.<slug>] table per model,
# the model new sessions start on under [models] default, and MCP servers under
# [mcp_servers.<name>].

[app]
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
base_url = "https://api.deepseek.com"
api_key = "sk-preview"

[model.local]
model = "qwen3"
name = "Local Qwen"
base_url = "http://localhost:8080/v1"

[mcp_servers.penpot]
url = "http://localhost:4400/mcp"
enabled = true

[remote]
mode = "gateway"
gateway_url = "https://gateway.example.com"
"#;

const ENVIRONMENT: &str = r#"# goble environment groups.

[groups.production]
LOG_LEVEL = "info"
API_BASE = "https://api.example.com"
"#;

const HOSTS: &str = r#"# saved hosts.

[[hosts]]
name = "staging"
host = "staging.example.com"
user = "deploy"
port = 22
"#;

fn seed(dir: &Path) -> anyhow::Result<PathBuf> {
    let config = dir.join("config.toml");
    std::fs::write(&config, CONFIG)?;
    std::fs::write(dir.join("environment.toml"), ENVIRONMENT)?;
    std::fs::write(dir.join("hosts.toml"), HOSTS)?;
    Ok(config)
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

/// Run one pass so the root writes its live theme into `app_context`, then
/// return a snapshot of the context that pass produced. The root applies the
/// theme while it lays out, so a context cloned before that pass would paint
/// the previous theme.
fn prepare(
    root: &mut Box<dyn Element>,
    app_context: &Rc<RefCell<AppContext>>,
    size: Vector2F,
) -> AppContext {
    // Take the snapshot out of the RefCell first: a guard held across the
    // frame would collide with the root's own borrow while it applies the
    // theme.
    let snapshot = app_context.borrow().clone();
    let _ = paint_frame(&snapshot, root, size);
    app_context.borrow().clone()
}

fn main() -> anyhow::Result<()> {
    std::fs::create_dir_all(OUT_DIR)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    let dir = tempfile::tempdir()?;
    let config = seed(dir.path())?;
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory()?,
        ThreadStore::new(dir.path())?,
    ));
    desktop.set_config_path(config);
    let size = vec2f(1440.0, 900.0);

    // Focus the run on one scene family (e.g. `notifications`) when iterating;
    // unset renders the full settings preview suite.
    if let Some(only) = std::env::var_os("GOBLE_PREVIEW_SCENES") {
        let only = only.to_string_lossy().to_lowercase();
        if only.split(',').any(|scene| scene.trim() == "notifications") {
            render_notifications_previews(&assets, &desktop, size)?;
            return Ok(());
        }
    }

    for page in SettingsCategory::ALL {
        // A fresh AppContext per page: the root writes the live theme into it
        // each frame, so the light pass actually reaches the elements.
        let app_context = Rc::new(RefCell::new(AppContext::default()));
        let view = RootView::new(&app_context.borrow(), &desktop, None)
            .with_app_context(Rc::clone(&app_context));
        let state: Rc<RefCell<UiState>> = view.state_rc();
        {
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.show_onboarding_tip = false;
            s.sidebar_visible = false;
            s.crons_open = false;
            s.open_settings_tab(Some(&desktop));
            s.settings_set_page(*page);
            s.settings.region = goble_app::ui::settings::SettingsRegion::Rail;
            s.refresh_settings_all(&desktop);
        }
        let mut root: Box<dyn Element> = Box::new(view);
        // One frame settles the pane sizes, the snapshot and the live theme;
        // the second paints.
        let app = prepare(&mut root, &app_context, size);
        let commands = paint_frame(&app, &mut root, size);
        let texts = commands
            .iter()
            .filter(|command| matches!(command, RenderCommand::DrawText { .. }))
            .count();
        let strokes = commands
            .iter()
            .filter(|command| matches!(command, RenderCommand::StrokeRect { .. }))
            .count();
        let out = Path::new(OUT_DIR).join(format!("settings-{:?}.png", page).to_lowercase());
        raster::render_element_to_png(&assets, &app, &mut root, size.x, size.y, SCALE, None, &out)?;
        println!(
            "{} · {} text runs · {} strokes · {}",
            page.label(),
            texts,
            strokes,
            out.display()
        );
    }
    // One light-theme pass over three pages: the elements resolve every colour
    // through the theme, so the light scheme is the proof the tokens are real
    // and not baked into a palette.
    for page in [
        SettingsCategory::General,
        SettingsCategory::Appearance,
        SettingsCategory::Providers,
    ] {
        // A fresh AppContext per page: the root writes the live theme into it
        // each frame, so the light pass actually reaches the elements.
        let app_context = Rc::new(RefCell::new(AppContext::default()));
        let view = RootView::new(&app_context.borrow(), &desktop, None)
            .with_app_context(Rc::clone(&app_context));
        let state: Rc<RefCell<UiState>> = view.state_rc();
        {
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.show_onboarding_tip = false;
            s.sidebar_visible = false;
            s.open_settings_tab(Some(&desktop));
            s.settings_set_page(page);
            s.settings.region = goble_app::ui::settings::SettingsRegion::Rail;
            s.refresh_settings_all(&desktop);
            // After the refresh, so the light choice is the one rendered: the
            // refresh re-reads the dark base from the seeded config.
            s.settings_dark_mode = false;
            s.theme_preset = Some("goble-day".to_string());
            if page == SettingsCategory::Appearance {
                // The page's Theme segment reads the config projection; a
                // light screenshot must select Light, not keep the file's
                // seeded dark base.
                if let Some(view) = s.settings.config.as_mut() {
                    view.sections.theme.dark = Some(false);
                    view.sections.theme.mode = Some("light".to_string());
                    view.sections.theme.preset = None;
                }
            }
        }
        let mut root: Box<dyn Element> = Box::new(view);
        let app = prepare(&mut root, &app_context, size);
        let _ = paint_frame(&app, &mut root, size);
        let out = Path::new(OUT_DIR).join(format!("settings-light-{:?}.png", page).to_lowercase());
        raster::render_element_to_png(&assets, &app, &mut root, size.x, size.y, SCALE, None, &out)?;
        println!("light {} · {}", page.label(), out.display());
    }
    // The owner's follow-up scenes: the Providers page with its accounts and
    // the CLI folds collapsed/expanded, the Appearance page's colour picker and
    // open theme select, and the Add/Edit side sheets.
    render_scene_scrolled(
        &assets,
        &desktop,
        size,
        "providers-collapsed",
        1650.0,
        |_s| {},
    )?;
    render_scene_scrolled(&assets, &desktop, size, "providers-expanded", 1650.0, |s| {
        let ids: Vec<String> = s
            .settings
            .harnesses
            .iter()
            .take(2)
            .map(|harness| format!("harness.{}", harness.id))
            .collect();
        for id in ids {
            s.settings.folds.insert(id);
        }
    })?;
    render_scene(&assets, &desktop, size, "appearance-select", |s| {
        s.settings_set_page(SettingsCategory::Appearance);
        s.settings.theme_select_open = true;
    })?;
    render_scene(&assets, &desktop, size, "appearance-picker", |s| {
        s.settings_set_page(SettingsCategory::Appearance);
        s.settings.theme_select_open = false;
        s.settings.region = SettingsRegion::Page;
        s.settings.row_index = 0;
    })?;
    render_scene(&assets, &desktop, size, "hosts-sheet", |s| {
        s.settings_set_page(SettingsCategory::Hosts);
        s.settings.form = Some(SettingsForm::Host(Box::new(HostForm {
            editing: None,
            name: "staging-2".to_string(),
            host: "staging2.example.com".to_string(),
            user: "deploy".to_string(),
            port: "2222".to_string(),
            identity: "~/.ssh/id_ed25519".to_string(),
            ..HostForm::default()
        })));
        s.settings.region = SettingsRegion::Sheet;
    })?;
    render_scene(&assets, &desktop, size, "providers-sheet", |s| {
        s.settings_set_page(SettingsCategory::Providers);
        if let Some(model) = s.settings.models().first().cloned() {
            let route = model.provider.clone().unwrap_or_else(|| model.slug.clone());
            let group: Vec<_> = s
                .settings
                .models()
                .iter()
                .filter(|candidate| {
                    candidate
                        .provider
                        .clone()
                        .unwrap_or_else(|| candidate.slug.clone())
                        == route
                })
                .cloned()
                .collect();
            s.settings.form = Some(SettingsForm::Model(Box::new(ModelForm::edit(
                &route, &group,
            ))));
        }
        s.settings.region = SettingsRegion::Sheet;
    })?;
    render_appearance_previews(&assets, &desktop, size)?;
    render_theme_icon_previews(&assets, &desktop)?;
    render_notifications_previews(&assets, &desktop, size)?;
    Ok(())
}

/// Settings → Notifications (TODO 2474-2480): the full reference page in dark
/// and light, plus the same page with a custom Appearance accent, and tight
/// close-ups of the Sound card with the slider, knob and `100%` readout. The
/// close-up is cropped from the real painted root commands around the Sound
/// card's border and heading.
fn render_notifications_previews(
    assets: &raster::PreviewAssets,
    desktop: &Arc<DesktopState>,
    size: Vector2F,
) -> anyhow::Result<()> {
    apply_notification_prefs_preview(desktop, true, false, 100)?;
    for (case, dark, accent) in [
        ("dark", true, None),
        ("light", false, None),
        ("custom-accent-dark", true, Some("#e0552f")),
        ("custom-accent-light", false, Some("#e0552f")),
    ] {
        apply_theme_mode_preview(desktop, dark, accent)?;
        render_notifications_case(assets, desktop, size, case)?;
    }
    // TODO 2487-2489: the wired backend state — sounds ON with a non-default
    // 42% volume — in dark and light, proving the toggle/slider/readout draw
    // their persisted values.
    apply_notification_prefs_preview(desktop, true, true, 42)?;
    for (case, dark) in [("configured-dark", true), ("configured-light", false)] {
        apply_theme_mode_preview(desktop, dark, None)?;
        render_notifications_case(assets, desktop, size, case)?;
    }
    apply_notification_prefs_preview(desktop, true, false, 100)?;
    Ok(())
}

fn apply_notification_prefs_preview(
    desktop: &Arc<DesktopState>,
    notifications: bool,
    sounds: bool,
    volume: i64,
) -> anyhow::Result<()> {
    let ops = vec![
        ConfigOp::set(
            &["app", "agent_notifications"],
            ConfigValue::Bool(notifications),
        ),
        ConfigOp::set(&["app", "agent_sounds"], ConfigValue::Bool(sounds)),
        ConfigOp::set(&["app", "agent_sound_volume"], ConfigValue::Int(volume)),
    ];
    apply_appearance_ops(desktop, &ops)
}

fn render_notifications_case(
    assets: &raster::PreviewAssets,
    desktop: &Arc<DesktopState>,
    window: Vector2F,
    case: &str,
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
        s.settings_set_page(SettingsCategory::Updates);
        s.settings_overlay_wide = window.x >= 900.0;
        s.settings.region = SettingsRegion::Rail;
        s.refresh_settings_all(desktop);
    }
    let mut root: Box<dyn Element> = Box::new(view);
    let app = prepare(&mut root, &app_context, window);
    let _ = paint_frame(&app, &mut root, window);
    let commands = paint_frame(&app, &mut root, window);

    let full = Path::new(OUT_DIR).join(format!("settings-notifications-{case}.png"));
    raster::render_element_to_png(
        assets,
        &app,
        &mut root,
        window.x,
        window.y,
        SCALE,
        None,
        &full,
    )?;
    println!("notifications {case} · {}", full.display());

    // The Sound card is the second of the three section cards (General, Sound,
    // Notifications). Find it by its 12pt rounded border below the Sound
    // heading, then include the heading and a small margin in the close-up.
    let sound_heading = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. } if text == "Sound" => Some(*origin),
            _ => None,
        })
        .expect("the Sound heading is painted");
    let mut cards: Vec<_> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::StrokeRect {
                rect,
                corner_radius,
                ..
            } if (*corner_radius - 12.0).abs() < 0.01
                && rect.width() > 500.0
                && rect.width() < 1100.0 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .collect();
    cards.sort_by(|a, b| a.min_y().partial_cmp(&b.min_y()).unwrap());
    assert!(
        cards.len() >= 3,
        "the three Notifications section cards are painted: {cards:?}"
    );
    let sound_card = cards[1];
    let crop = rectf(
        (sound_card.min_x() - 12.0).max(0.0),
        (sound_heading.y - 12.0).max(0.0),
        sound_card.width() + 24.0,
        (sound_card.max_y() + 12.0 - (sound_heading.y - 12.0)).max(60.0),
    );
    let closeup = Path::new(OUT_DIR).join(format!("settings-notifications-sound-{case}.png"));
    raster::render_element_region_to_png(
        assets,
        &app,
        &mut root,
        window.x,
        window.y,
        SCALE * 1.5,
        None,
        crop,
        None,
        &closeup,
    )?;
    println!("notifications sound {case} · {}", closeup.display());
    Ok(())
}

/// NC (TODOs 2461-2462): the Appearance theme triple's Lucide monitor/sun/moon
/// glyphs in dark and light, with the default and a custom appearance accent,
/// at the normal wide sheet and the narrow sheet, plus tight high-scale
/// close-ups (including a hovered unselected disc). Every close-up is cropped
/// from the real painted root commands around the three icons.
fn render_theme_icon_previews(
    assets: &raster::PreviewAssets,
    desktop: &Arc<DesktopState>,
) -> anyhow::Result<()> {
    let wide = vec2f(1440.0, 900.0);
    let narrow = vec2f(760.0, 640.0);
    for (case, dark, accent, window, hover_index) in [
        ("dark", true, None, wide, None),
        ("light", false, None, wide, None),
        ("custom-accent-dark", true, Some("#e0552f"), wide, None),
        ("custom-accent-light", false, Some("#e0552f"), wide, None),
        ("narrow-dark", true, None, narrow, None),
        ("narrow-light", false, None, narrow, None),
        ("hover-dark", true, None, wide, Some(0)),
        ("hover-light", false, None, wide, Some(0)),
    ] {
        apply_theme_mode_preview(desktop, dark, accent)?;
        let full = (!case.starts_with("hover-"))
            .then(|| format!("settings-theme-icons-{case}"));
        render_theme_icon_case(
            assets,
            desktop,
            window,
            full.as_deref(),
            &format!("settings-theme-icons-closeup-{case}"),
            hover_index,
        )?;
    }
    Ok(())
}

fn apply_theme_mode_preview(
    desktop: &Arc<DesktopState>,
    dark: bool,
    accent: Option<&str>,
) -> anyhow::Result<()> {
    let mut ops = vec![
        ConfigOp::unset(&["theme", "preset"]),
        ConfigOp::unset(&["theme", "accent"]),
        ConfigOp::unset(&["theme", "primary"]),
        ConfigOp::unset(&["theme", "secondary"]),
        ConfigOp::unset(&["theme", "bg"]),
        ConfigOp::unset(&["theme", "surface"]),
        ConfigOp::set(
            &["theme", "mode"],
            ConfigValue::Str(if dark { "dark" } else { "light" }.to_string()),
        ),
        ConfigOp::set(&["theme", "dark"], ConfigValue::Bool(dark)),
        ConfigOp::set(
            &["theme", "contrast"],
            ConfigValue::Str("default".to_string()),
        ),
    ];
    if let Some(accent) = accent {
        ops.push(ConfigOp::set(
            &["theme", "accent"],
            ConfigValue::Str(accent.to_string()),
        ));
    }
    apply_appearance_ops(desktop, &ops)
}

fn render_theme_icon_case(
    assets: &raster::PreviewAssets,
    desktop: &Arc<DesktopState>,
    window: Vector2F,
    full_name: Option<&str>,
    closeup_name: &str,
    hover_index: Option<usize>,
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
        s.settings_set_page(SettingsCategory::Appearance);
        s.settings_overlay_wide = window.x >= 900.0;
        s.refresh_settings_all(desktop);
    }
    let mut root: Box<dyn Element> = Box::new(view);
    let app = prepare(&mut root, &app_context, window);
    let _ = paint_frame(&app, &mut root, window);
    let commands = paint_frame(&app, &mut root, window);

    let icons: Vec<Vector2F> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawIcon { name, origin, .. }
                if matches!(name.as_str(), "monitor" | "sun" | "moon") =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        icons.len(),
        3,
        "the Appearance theme triple paints monitor, sun and moon: {icons:?}"
    );
    // The 36pt pill starts 10pt left/above the first 16pt icon and is 104pt
    // wide; crop 4pt outside it for a tight close-up.
    let crop = rectf(
        icons[0].x - 14.0,
        icons[0].y - 14.0,
        (icons[2].x + 30.0) - (icons[0].x - 14.0),
        44.0,
    );

    if let Some(name) = full_name {
        let out = Path::new(OUT_DIR).join(format!("{name}.png"));
        raster::render_element_to_png(
            assets,
            &app,
            &mut root,
            window.x,
            window.y,
            SCALE,
            None,
            &out,
        )?;
        println!("theme icons {name} · {}", out.display());
    }
    let cursor = hover_index.map(|index| {
        let icon = icons[index];
        vec2f(icon.x + 8.0, icon.y + 8.0)
    });
    let closeup = Path::new(OUT_DIR).join(format!("{closeup_name}.png"));
    raster::render_element_region_to_png(
        assets,
        &app,
        &mut root,
        window.x,
        window.y,
        8.0,
        cursor,
        crop,
        None,
        &closeup,
    )?;
    println!("theme icons {closeup_name} · {}", closeup.display());
    Ok(())
}

/// The Appearance reference scenes: full dark and light pages with the
/// default palette, then the accent colour popover open and after its close
/// applied a new colour.
fn render_appearance_previews(
    assets: &raster::PreviewAssets,
    desktop: &Arc<DesktopState>,
    size: Vector2F,
) -> anyhow::Result<()> {
    let full = vec2f(size.x, 1500.0);
    // Default Dark: no preset and no channel overrides, mode dark.
    apply_appearance_ops(
        desktop,
        &[
            ConfigOp::unset(&["theme", "preset"]),
            ConfigOp::unset(&["theme", "accent"]),
            ConfigOp::unset(&["theme", "primary"]),
            ConfigOp::unset(&["theme", "secondary"]),
            ConfigOp::unset(&["theme", "bg"]),
            ConfigOp::unset(&["theme", "surface"]),
            ConfigOp::set(&["theme", "mode"], ConfigValue::Str("dark".to_string())),
            ConfigOp::set(&["theme", "dark"], ConfigValue::Bool(true)),
            ConfigOp::set(
                &["theme", "contrast"],
                ConfigValue::Str("default".to_string()),
            ),
        ],
    )?;
    render_scene_on(
        assets,
        desktop,
        full,
        "appearance-full-dark",
        SettingsCategory::Appearance,
        0.0,
        |_| {},
    )?;
    // System mode: the heading names the selected mode even though the live
    // base follows the system (dark here).
    apply_appearance_ops(
        desktop,
        &[
            ConfigOp::set(&["theme", "mode"], ConfigValue::Str("system".to_string())),
            ConfigOp::set(&["theme", "dark"], ConfigValue::Bool(true)),
        ],
    )?;
    render_scene_on(
        assets,
        desktop,
        full,
        "appearance-full-system",
        SettingsCategory::Appearance,
        0.0,
        |_| {},
    )?;
    // Full light page: the segment selects Light and the live theme follows.
    apply_appearance_ops(
        desktop,
        &[
            ConfigOp::set(&["theme", "mode"], ConfigValue::Str("light".to_string())),
            ConfigOp::set(&["theme", "dark"], ConfigValue::Bool(false)),
        ],
    )?;
    render_scene_on(
        assets,
        desktop,
        full,
        "appearance-full-light",
        SettingsCategory::Appearance,
        0.0,
        |_| {},
    )?;
    // The continuation: Code Preview open under the palette card, followed by
    // the Advanced Settings fold, Chat Layout and Accessibility. Dark and light
    // prove the syntax panel and the continuation cards read in both modes.
    let continuation = vec2f(size.x, 1600.0);
    render_scene_on(
        assets,
        desktop,
        continuation,
        "appearance-continuation-light",
        SettingsCategory::Appearance,
        0.0,
        |s| s.settings.code_preview_open = true,
    )?;
    apply_appearance_ops(
        desktop,
        &[
            ConfigOp::set(&["theme", "mode"], ConfigValue::Str("dark".to_string())),
            ConfigOp::set(&["theme", "dark"], ConfigValue::Bool(true)),
        ],
    )?;
    render_scene_on(
        assets,
        desktop,
        continuation,
        "appearance-continuation-dark",
        SettingsCategory::Appearance,
        0.0,
        |s| s.settings.code_preview_open = true,
    )?;
    apply_appearance_ops(
        desktop,
        &[
            ConfigOp::set(&["theme", "mode"], ConfigValue::Str("dark".to_string())),
            ConfigOp::set(&["theme", "dark"], ConfigValue::Bool(true)),
        ],
    )?;
    render_scene_on(
        assets,
        desktop,
        full,
        "appearance-popover-open",
        SettingsCategory::Appearance,
        0.0,
        |s| {
            *s.settings.color_palette_menu.borrow_mut() = Some(0);
            *s.settings.color_preview.borrow_mut() =
                Some((0, goble_ui::color::ColorU::hex(0xe0552f)));
        },
    )?;
    // Commit the preview through the real service, exactly as the popover's
    // close does, then render the settled page with the new swatch and hex.
    apply_appearance_ops(
        desktop,
        &[ConfigOp::set(
            &["theme", "accent"],
            ConfigValue::Str("#e0552f".to_string()),
        )],
    )?;
    render_scene_on(
        assets,
        desktop,
        full,
        "appearance-popover-closed",
        SettingsCategory::Appearance,
        0.0,
        |_| {},
    )?;
    Ok(())
}

fn apply_appearance_ops(desktop: &Arc<DesktopState>, ops: &[ConfigOp]) -> anyhow::Result<()> {
    let view = desktop.settings_document();
    desktop
        .apply_setting_ops(ConfigFile::Config, ops, Some(&view.revision))
        .map_err(anyhow::Error::from)?;
    Ok(())
}

/// Render one settings state over the real app tree, after a closure mutates
/// the tab's state (the scene's page, folds, open sheet, form).
fn render_scene(
    assets: &raster::PreviewAssets,
    desktop: &Arc<DesktopState>,
    size: Vector2F,
    name: &str,
    mutate: impl FnOnce(&mut UiState),
) -> anyhow::Result<()> {
    render_scene_on(
        assets,
        desktop,
        size,
        name,
        SettingsCategory::Providers,
        0.0,
        mutate,
    )
}

/// Render a scene scrolled down the page (the CLI fold list sits below the
/// provider accounts on the Providers page).
fn render_scene_scrolled(
    assets: &raster::PreviewAssets,
    desktop: &Arc<DesktopState>,
    size: Vector2F,
    name: &str,
    scroll: f32,
    mutate: impl FnOnce(&mut UiState),
) -> anyhow::Result<()> {
    render_scene_on(
        assets,
        desktop,
        size,
        name,
        SettingsCategory::Providers,
        scroll,
        mutate,
    )
}

#[allow(clippy::too_many_arguments)]
fn render_scene_on(
    assets: &raster::PreviewAssets,
    desktop: &Arc<DesktopState>,
    size: Vector2F,
    name: &str,
    page: SettingsCategory,
    scroll: f32,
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
        s.settings_set_page(page);
        s.settings.region = SettingsRegion::Rail;
        s.refresh_settings_all(desktop);
        mutate(&mut s);
    }
    let mut root: Box<dyn Element> = Box::new(view);
    let app = prepare(&mut root, &app_context, size);
    if scroll > 0.0 {
        state
            .borrow_mut()
            .settings
            .scroll
            .borrow_mut()
            .scroll_by(scroll);
    }
    let commands = paint_frame(&app, &mut root, size);
    let texts = commands
        .iter()
        .filter(|command| matches!(command, RenderCommand::DrawText { .. }))
        .count();
    let icons = commands
        .iter()
        .filter(|command| matches!(command, RenderCommand::DrawIcon { .. }))
        .count();
    let out = Path::new(OUT_DIR).join(format!("settings-scene-{name}.png"));
    raster::render_element_to_png(assets, &app, &mut root, size.x, size.y, SCALE, None, &out)?;
    println!(
        "scene {name} · {page:?} · {texts} text runs · {icons} icons · {}",
        out.display()
    );
    Ok(())
}
