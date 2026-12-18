//! Headless dark/light previews for Settings → Appearance → Chat Layout's
//! context indicator (TODO 2149-2151).
//!
//! Every scene is the real app tree (`RootView` + a real temp `config.toml`):
//! `context-indicator-off-*` has the Chat Layout option off and the composer
//! has no ring; `context-indicator-on-empty|quarter|half|high-*` enable the
//! option and seed real `context_window` plus last-call input usage, so the
//! ring after the access-mode control shows the empty circle and progressively
//! fuller arcs. `context-indicator-settings-off|on-*` renders the Appearance
//! page with the Chat Layout toggle off/on.
//!
//! Usage: cargo run -p goble-app --example context_indicator_preview [-- --out DIR]
//! Default output: docs/design/previews/context-indicator-*.png (2x pixels).

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::UiState;
use goble_app::ui::settings::SettingsRegion;
use goble_app::ui::SettingsCategory;
use goble_core::llm::TokenUsage;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{
    AppContext, ApprovalMode, Element, LayoutContext, PaintContext, SizeConstraint,
};
use goble_ui::geometry::vec2f;
use goble_ui::render::Renderer;
use goble_ui::theme::Theme;
use goble_ui::{ChatFragment, ChatMessage, ChatRole};

const WINDOW_W: f32 = 1280.0;
const WINDOW_H: f32 = 800.0;
const SETTINGS_H: f32 = 1500.0;
const SCALE: f32 = 2.0;
const MODEL: &str = "deepseek-flash";
const CHAT_ID: &str = "context-ring-preview";
const WINDOW_TOKENS: u64 = 128_000;

fn config(theme: &str, indicator: bool) -> String {
    format!(
        "[app]\nfriendly_name = \"Ada\"\ntelemetry = false\ncontext_quota_indicator = {indicator}\n\n[theme]\ndark = {dark}\n\n[models]\ndefault = \"deepseek\"\n\n[model.deepseek]\nmodel = \"{MODEL}\"\nname = \"DeepSeek V4 Flash\"\nbase_url = \"https://api.deepseek.com\"\napi_key = \"sk-preview\"\ncontext_window = {WINDOW_TOKENS}\n",
        dark = theme == "dark",
    )
}

fn fresh_root(
    workspace: &Path,
    theme: &str,
    indicator: bool,
) -> anyhow::Result<(
    Rc<RefCell<AppContext>>,
    Box<dyn Element>,
    Rc<RefCell<UiState>>,
    Arc<DesktopState>,
    tempfile::TempDir,
)> {
    let temp = tempfile::tempdir()?;
    let config_path = temp.path().join("config.toml");
    std::fs::write(&config_path, config(theme, indicator))?;
    let desktop = DesktopState::new(
        Store::open_in_memory()?,
        ThreadStore::new(temp.path())?,
    );
    desktop.set_config_path(config_path);
    let app_context = Rc::new(RefCell::new(AppContext {
        theme: if theme == "dark" {
            Theme::dark()
        } else {
            Theme::light()
        },
        ..AppContext::default()
    }));
    let view = RootView::new(&app_context.borrow(), &desktop, None)
        .with_app_context(Rc::clone(&app_context));
    let state = view.state_rc();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.show_onboarding_tip = false;
        s.right_sidebar_open = false;
        s.sidebar_visible = true;
        s.sidebar_width = 250.0;
        s.crons_open = false;
        s.refresh_settings_all(&desktop);
        let pane = s.active_pane_id;
        s.pane_sessions.entry(pane).or_default().conversation_id = CHAT_ID.to_string();
        s.pane_sessions.entry(pane).or_default().path = workspace.to_string_lossy().into_owned();
        s.pane_runtime.entry(pane).or_default().messages = vec![
            ChatMessage::new(
                ChatRole::User,
                vec![ChatFragment::text("Summarize what changed in the composer.")],
            ),
            ChatMessage::from_markdown(
                ChatRole::Assistant,
                "The composer now keeps its controls in one footer row. The context indicator is a small ring after the access-mode control, with no label or percentage.",
            ),
        ];
        s.selected_model = MODEL.to_string();
        s.pane_controls_mut(pane).model = MODEL.to_string();
        s.pane_controls_mut(pane).approval_mode = ApprovalMode::AlwaysApprove;
        s.composer_focused = true;
    }
    Ok((app_context, Box::new(view), state, desktop, temp))
}

fn settle(
    root: &mut Box<dyn Element>,
    app_context: &Rc<RefCell<AppContext>>,
    size: goble_ui::geometry::Vector2F,
) -> AppContext {
    let snapshot = app_context.borrow().clone();
    let _ = root.layout(
        SizeConstraint::loose(size),
        &mut LayoutContext::default(),
        &snapshot,
    );
    let mut ctx = PaintContext::new(Renderer::new());
    root.paint(vec2f(0.0, 0.0), &mut ctx, &snapshot);
    app_context.borrow().clone()
}

fn seed_usage(state: &Rc<RefCell<UiState>>, input: Option<u64>) {
    let mut s = state.borrow_mut();
    match input {
        Some(input) => {
            let usage = TokenUsage {
                input,
                cached: None,
                output: 40,
            };
            s.conversation_usage.insert(CHAT_ID.to_string(), usage);
            s.conversation_last_usage.insert(CHAT_ID.to_string(), usage);
            s.conversation_usage_calls.insert(CHAT_ID.to_string(), 1);
        }
        None => {
            s.conversation_usage.remove(CHAT_ID);
            s.conversation_last_usage.remove(CHAT_ID);
            s.conversation_usage_calls.remove(CHAT_ID);
        }
    }
}

fn main() -> anyhow::Result<()> {
    let mut out = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/design/previews")
        .canonicalize()?;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--out" {
            if let Some(value) = args.next() {
                out = PathBuf::from(value);
                std::fs::create_dir_all(&out)?;
            }
        }
    }
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/goble-ui");
    let window = vec2f(WINDOW_W, WINDOW_H);

    // Composer scenes: off, empty ring, quarter, half, high.
    let scenes: &[(&str, bool, Option<u64>)] = &[
        ("off", false, Some(64_000)),
        ("on-empty", true, None),
        ("on-quarter", true, Some(32_000)),
        ("on-half", true, Some(70_400)),
        ("on-high", true, Some(115_200)),
    ];
    for (label, theme) in [("dark", "dark"), ("light", "light")] {
        for (scene, indicator, input) in scenes {
            let (app_context, mut root, state, _desktop, _temp) =
                fresh_root(&workspace, theme, *indicator)?;
            seed_usage(&state, *input);
            let app = settle(&mut root, &app_context, window);
            let path = out.join(format!("context-indicator-{scene}-{label}.png"));
            raster::render_element_to_png(
                &assets, &app, &mut root, WINDOW_W, WINDOW_H, SCALE, None, &path,
            )?;
            println!("wrote {}", path.display());
        }
    }

    // Settings → Appearance, Chat Layout option off/on.
    let settings_size = vec2f(WINDOW_W, SETTINGS_H);
    for (label, theme) in [("dark", "dark"), ("light", "light")] {
        for (scene, indicator) in [("settings-off", false), ("settings-on", true)] {
            let (app_context, mut root, state, desktop, _temp) =
                fresh_root(&workspace, theme, indicator)?;
            {
                let mut s = state.borrow_mut();
                s.open_settings_tab(Some(&desktop));
                s.settings_set_page(SettingsCategory::Appearance);
                s.settings.region = SettingsRegion::Rail;
                s.refresh_settings_all(&desktop);
            }
            let app = settle(&mut root, &app_context, settings_size);
            let path = out.join(format!("context-indicator-{scene}-{label}.png"));
            raster::render_element_to_png(
                &assets, &app, &mut root, WINDOW_W, SETTINGS_H, SCALE, None, &path,
            )?;
            println!("wrote {}", path.display());
        }
    }
    Ok(())
}
