//! Headless dark/light previews for Settings → Appearance → Chat Layout's
//! context indicator and its click-open usage popover (TODO 2149-2151,
//! 2288-2290).
//!
//! Every scene is the real app tree (`RootView` + a real temp `config.toml`):
//! `context-indicator-off-*` has the Chat Layout option off and the composer
//! has no ring; `context-indicator-on-empty|quarter|half|high-*` enable the
//! option and seed real `context_window` plus last-call input usage, so the
//! ring after the access-mode control shows the empty circle and progressively
//! fuller arcs. `context-popover-low|mid|high-*` open the ring's popover with
//! real request-accounting breakdowns; `context-popover-panel-*` shows the
//! same popover in the fullscreen panel composer.
//! `context-indicator-settings-off|on-*` renders the Appearance page with the
//! Chat Layout toggle off/on.
//! `context-indicator-empty-main|panel-*` show an empty/new conversation with
//! the toggle on: no context ring is drawn until the conversation has content.
//! `context-popover-press-main|panel-*` open the popover by a primary PRESS
//! (MouseDown alone) on the ring, so it survives the per-frame rebuild.
//!
//! Usage: cargo run -p goble-app --example context_indicator_preview [-- --out DIR]
//! Default output: docs/design/previews/context-*.png (2x pixels).

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::{SideTabKind, UiState, SIDE_AGENT_PANE_ID};
use goble_app::ui::settings::SettingsRegion;
use goble_app::ui::SettingsCategory;
use goble_core::llm::{ContextBreakdown, TokenUsage};
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{
    AppContext, ApprovalMode, Element, EventContext, LayoutContext, PaintContext, SizeConstraint,
    CONTEXT_RING_SIZE, CONTEXT_RING_STROKE,
};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::{vec2f, RectF, Vector2F};
use goble_ui::render::{RenderCommand, Renderer};
use goble_ui::theme::Theme;
use goble_ui::{ChatFragment, ChatMessage, ChatRole};

const WINDOW_W: f32 = 1280.0;
const WINDOW_H: f32 = 800.0;
const SETTINGS_H: f32 = 1500.0;
const SCALE: f32 = 2.0;
const MODEL: &str = "deepseek-flash";
const CHAT_ID: &str = "context-ring-preview";
const SIDE_CHAT_ID: &str = "context-ring-panel-preview";
const WINDOW_TOKENS: u64 = 128_000;

fn config(theme: &str, indicator: bool, window_tokens: u64) -> String {
    format!(
        "[app]\nfriendly_name = \"Ada\"\ntelemetry = false\ncontext_quota_indicator = {indicator}\n\n[theme]\ndark = {dark}\n\n[models]\ndefault = \"deepseek\"\n\n[model.deepseek]\nmodel = \"{MODEL}\"\nname = \"DeepSeek V4 Flash\"\nbase_url = \"https://api.deepseek.com\"\napi_key = \"sk-preview\"\ncontext_window = {window_tokens}\n",
        dark = theme == "dark",
    )
}

fn fresh_root(
    workspace: &Path,
    theme: &str,
    indicator: bool,
    window_tokens: u64,
) -> anyhow::Result<(
    Rc<RefCell<AppContext>>,
    Box<dyn Element>,
    Rc<RefCell<UiState>>,
    Arc<DesktopState>,
    tempfile::TempDir,
)> {
    let temp = tempfile::tempdir()?;
    let config_path = temp.path().join("config.toml");
    std::fs::write(&config_path, config(theme, indicator, window_tokens))?;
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
        let store = desktop.store_clone();
        store
            .insert_chat(CHAT_ID, "Context usage", None, None, "2026-01-01T00:00:00Z", "2026-01-01T00:00:00Z")
            .expect("seed chat");
        store
            .insert_chat_message(
                "context-user",
                CHAT_ID,
                "user",
                "Summarize what changed in the composer.",
                None,
                "2026-01-01T00:00:00Z",
            )
            .expect("seed user");
        store
            .insert_chat_message(
                "context-assistant",
                CHAT_ID,
                "assistant",
                "The composer now keeps its controls in one footer row. The context indicator is a small ring after the access-mode control, with no label or percentage.",
                None,
                "2026-01-01T00:00:01Z",
            )
            .expect("seed assistant");
        s.refresh_messages(&desktop);
        s.selected_model = MODEL.to_string();
        s.pane_controls_mut(pane).model = MODEL.to_string();
        s.pane_controls_mut(pane).approval_mode = ApprovalMode::AlwaysApprove;
        s.composer_focused = true;
    }
    Ok((app_context, Box::new(view), state, desktop, temp))
}

fn settle_commands(
    root: &mut Box<dyn Element>,
    app_context: &Rc<RefCell<AppContext>>,
    size: Vector2F,
) -> (AppContext, Vec<RenderCommand>) {
    let snapshot = app_context.borrow().clone();
    let _ = root.layout(
        SizeConstraint::loose(size),
        &mut LayoutContext::default(),
        &snapshot,
    );
    let mut ctx = PaintContext::new(Renderer::new());
    root.paint(vec2f(0.0, 0.0), &mut ctx, &snapshot);
    let commands = ctx
        .renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default();
    (app_context.borrow().clone(), commands)
}

fn settle(
    root: &mut Box<dyn Element>,
    app_context: &Rc<RefCell<AppContext>>,
    size: Vector2F,
) -> AppContext {
    settle_commands(root, app_context, size).0
}

/// The painted 14 pt context ring, if this frame drew one.
fn ring_rect(commands: &[RenderCommand]) -> Option<RectF> {
    commands.iter().find_map(|command| match command {
        RenderCommand::StrokeRect {
            rect,
            width,
            corner_radius,
            ..
        } if (*width - CONTEXT_RING_STROKE).abs() < 0.001
            && (*corner_radius - CONTEXT_RING_SIZE / 2.0).abs() < 0.001
            && (rect.width() - CONTEXT_RING_SIZE).abs() < 0.01
            && (rect.height() - CONTEXT_RING_SIZE).abs() < 0.01 =>
        {
            Some(*rect)
        }
        _ => None,
    })
}

fn press_at(root: &mut Box<dyn Element>, app: &AppContext, at: Vector2F) {
    let mut ctx = EventContext;
    let _ = root.dispatch_event(
        &DispatchedEvent::MouseDown {
            position: at,
            button: 0,
        },
        &mut ctx,
        app,
    );
}

fn seed_usage(state: &Rc<RefCell<UiState>>, input: Option<u64>, breakdown: Option<ContextBreakdown>) {
    seed_chat_usage(state, CHAT_ID, input, breakdown);
}

fn seed_chat_usage(
    state: &Rc<RefCell<UiState>>,
    chat_id: &str,
    input: Option<u64>,
    breakdown: Option<ContextBreakdown>,
) {
    let mut s = state.borrow_mut();
    match input {
        Some(input) => {
            let usage = TokenUsage {
                input,
                cached: None,
                output: 40,
            };
            s.conversation_usage.insert(chat_id.to_string(), usage);
            s.conversation_last_usage.insert(chat_id.to_string(), usage);
            s.conversation_usage_calls.insert(chat_id.to_string(), 1);
            s.conversation_context_input.insert(chat_id.to_string(), input);
            if let Some(breakdown) = breakdown {
                s.conversation_context_breakdown
                    .insert(chat_id.to_string(), breakdown);
            }
        }
        None => {
            s.conversation_usage.remove(chat_id);
            s.conversation_last_usage.remove(chat_id);
            s.conversation_usage_calls.remove(chat_id);
            s.conversation_context_input.remove(chat_id);
            s.conversation_context_breakdown.remove(chat_id);
        }
    }
}

fn open_main_context_popover(state: &Rc<RefCell<UiState>>) {
    let mut s = state.borrow_mut();
    let pane = s.active_pane_id;
    s.pane_context_open
        .insert(pane, Rc::new(RefCell::new(true)));
}

fn seed_panel_popover(
    state: &Rc<RefCell<UiState>>,
    desktop: &DesktopState,
    workspace: &Path,
    input: u64,
    breakdown: ContextBreakdown,
) {
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_panel_maximized = true;
        s.side_panel_anim = None;
        s.side_tabs = vec![SideTabKind::Files];
        s.active_side_tab = 0;
        s.side_file_tree_open = true;
        s.side_composer_focused = true;
        s.composer_focused = false;
        let active = s.active_pane_id;
        let side = s.pane_sessions.entry(SIDE_AGENT_PANE_ID).or_default();
        side.conversation_id = SIDE_CHAT_ID.to_string();
        side.path = workspace.to_string_lossy().into_owned();
        let store = desktop.store_clone();
        store
            .insert_chat(SIDE_CHAT_ID, "Side context usage", None, None, "2026-01-01T00:00:00Z", "2026-01-01T00:00:00Z")
            .expect("seed side chat");
        store
            .insert_chat_message(
                "side-context-user",
                SIDE_CHAT_ID,
                "user",
                "Summarize the composer context usage.",
                None,
                "2026-01-01T00:00:00Z",
            )
            .expect("seed side user");
        store
            .insert_chat_message(
                "side-context-assistant",
                SIDE_CHAT_ID,
                "assistant",
                "The context ring reflects the latest provider-reported prompt against the model's window, and clicking it lists the request composition.",
                None,
                "2026-01-01T00:00:01Z",
            )
            .expect("seed side assistant");
        s.refresh_messages(desktop);
        s.selected_model = MODEL.to_string();
        s.pane_controls_mut(active).model = MODEL.to_string();
        s.pane_controls_mut(active).approval_mode = ApprovalMode::AlwaysApprove;
        s.pane_controls_mut(SIDE_AGENT_PANE_ID).model = MODEL.to_string();
        s.pane_controls_mut(SIDE_AGENT_PANE_ID).approval_mode = ApprovalMode::AlwaysApprove;
        let file = workspace.join("Cargo.toml");
        s.open_file_side(file.to_string_lossy().into_owned());
        s.side_panel_maximized = true;
        s.right_sidebar_open = true;
        s.pane_context_open
            .insert(SIDE_AGENT_PANE_ID, Rc::new(RefCell::new(true)));
    }
    seed_chat_usage(state, SIDE_CHAT_ID, Some(input), Some(breakdown));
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

    let sample_breakdown = ContextBreakdown {
        system_tokens: 6_100,
        tools_tokens: 9_300,
        message_tokens: 515_000,
    };
    // Composer ring scenes: off, empty (0), low, half, high.
    let scenes: &[(&str, bool, Option<u64>, Option<ContextBreakdown>)] = &[
        ("off", false, Some(64_000), Some(sample_breakdown)),
        ("on-empty", true, None, None),
        (
            "on-quarter",
            true,
            Some(32_000),
            Some(ContextBreakdown {
                system_tokens: 6_100,
                tools_tokens: 9_300,
                message_tokens: 16_000,
            }),
        ),
        ("on-half", true, Some(70_400), Some(sample_breakdown)),
        ("on-high", true, Some(115_200), Some(sample_breakdown)),
    ];
    for (label, theme) in [("dark", "dark"), ("light", "light")] {
        for (scene, indicator, input, breakdown) in scenes {
            let (app_context, mut root, state, _desktop, _temp) =
                fresh_root(&workspace, theme, *indicator, WINDOW_TOKENS)?;
            seed_usage(&state, *input, *breakdown);
            let app = settle(&mut root, &app_context, window);
            let path = out.join(format!("context-indicator-{scene}-{label}.png"));
            raster::render_element_to_png(
                &assets, &app, &mut root, WINDOW_W, WINDOW_H, SCALE, None, &path,
            )?;
            println!("wrote {}", path.display());
        }
    }

    // Context popover at low, reference 68% (718K / 1M) and high usage.
    let popover_scenes: &[(&str, u64, u64, ContextBreakdown)] = &[
        (
            "low",
            32_000,
            128_000,
            ContextBreakdown {
                system_tokens: 6_100,
                tools_tokens: 9_300,
                message_tokens: 16_000,
            },
        ),
        ("mid", 718_000, 1_048_576, sample_breakdown),
        (
            "high",
            118_000,
            128_000,
            ContextBreakdown {
                system_tokens: 6_100,
                tools_tokens: 9_300,
                message_tokens: 102_000,
            },
        ),
    ];
    for (label, theme) in [("dark", "dark"), ("light", "light")] {
        for (scene, input, window_tokens, breakdown) in popover_scenes {
            let (app_context, mut root, state, _desktop, _temp) =
                fresh_root(&workspace, theme, true, *window_tokens)?;
            seed_usage(&state, Some(*input), Some(*breakdown));
            open_main_context_popover(&state);
            let app = settle(&mut root, &app_context, window);
            let path = out.join(format!("context-popover-{scene}-{label}.png"));
            raster::render_element_to_png(
                &assets, &app, &mut root, WINDOW_W, WINDOW_H, SCALE, None, &path,
            )?;
            println!("wrote {}", path.display());
        }
    }

    // The same popover in the fullscreen panel's floating composer.
    for (label, theme) in [("dark", "dark"), ("light", "light")] {
        let (app_context, mut root, state, desktop, _temp) =
            fresh_root(&workspace, theme, true, 1_048_576)?;
        seed_panel_popover(&state, &desktop, &workspace, 718_000, sample_breakdown);
        let app = settle(&mut root, &app_context, window);
        let path = out.join(format!("context-popover-panel-{label}.png"));
        raster::render_element_to_png(
            &assets, &app, &mut root, WINDOW_W, WINDOW_H, SCALE, None, &path,
        )?;
        println!("wrote {}", path.display());
    }

    // Settings → Appearance, Chat Layout option off/on.
    let settings_size = vec2f(WINDOW_W, SETTINGS_H);
    for (label, theme) in [("dark", "dark"), ("light", "light")] {
        for (scene, indicator) in [("settings-off", false), ("settings-on", true)] {
            let (app_context, mut root, state, desktop, _temp) =
                fresh_root(&workspace, theme, indicator, WINDOW_TOKENS)?;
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

    // Empty/new conversation: the ring is hidden in both the main and the
    // fullscreen panel composer even with the indicator enabled and usage
    // seeded. No ring paints on an empty transcript.
    for (label, theme) in [("dark", "dark"), ("light", "light")] {
        let (app_context, mut root, state, _desktop, _temp) =
            fresh_root(&workspace, theme, true, WINDOW_TOKENS)?;
        seed_usage(&state, Some(64_000), Some(sample_breakdown));
        {
            let mut s = state.borrow_mut();
            let pane = s.active_pane_id;
            s.pane_runtime.entry(pane).or_default().messages.clear();
            s.pane_context_open
                .insert(pane, Rc::new(RefCell::new(false)));
        }
        let app = settle(&mut root, &app_context, window);
        let path = out.join(format!("context-indicator-empty-main-{label}.png"));
        raster::render_element_to_png(
            &assets, &app, &mut root, WINDOW_W, WINDOW_H, SCALE, None, &path,
        )?;
        println!("wrote {}", path.display());

        let (app_context, mut root, state, desktop, _temp) =
            fresh_root(&workspace, theme, true, 1_048_576)?;
        seed_panel_popover(&state, &desktop, &workspace, 718_000, sample_breakdown);
        {
            let mut s = state.borrow_mut();
            s.pane_runtime
                .entry(SIDE_AGENT_PANE_ID)
                .or_default()
                .messages
                .clear();
            s.pane_context_open
                .insert(SIDE_AGENT_PANE_ID, Rc::new(RefCell::new(false)));
        }
        let app = settle(&mut root, &app_context, window);
        let path = out.join(format!("context-indicator-empty-panel-{label}.png"));
        raster::render_element_to_png(
            &assets, &app, &mut root, WINDOW_W, WINDOW_H, SCALE, None, &path,
        )?;
        println!("wrote {}", path.display());
    }

    // Ring + popover opened by a primary PRESS (MouseDown alone, no release)
    // in the main and fullscreen panel composers, so the open state survives
    // the per-frame rebuild and the panel paints on the top layer.
    for (label, theme) in [("dark", "dark"), ("light", "light")] {
        let (app_context, mut root, state, _desktop, _temp) =
            fresh_root(&workspace, theme, true, 1_048_576)?;
        seed_usage(&state, Some(718_000), Some(sample_breakdown));
        {
            let mut s = state.borrow_mut();
            let pane = s.active_pane_id;
            s.pane_context_open
                .insert(pane, Rc::new(RefCell::new(false)));
        }
        let (app, commands) = settle_commands(&mut root, &app_context, window);
        let ring = ring_rect(&commands).expect("main context ring is painted");
        let at = vec2f(
            ring.min_x() + ring.width() / 2.0,
            ring.min_y() + ring.height() / 2.0,
        );
        press_at(&mut root, &app, at);
        let app = settle(&mut root, &app_context, window);
        let path = out.join(format!("context-popover-press-main-{label}.png"));
        raster::render_element_to_png(
            &assets, &app, &mut root, WINDOW_W, WINDOW_H, SCALE, None, &path,
        )?;
        println!("wrote {}", path.display());

        let (app_context, mut root, state, desktop, _temp) =
            fresh_root(&workspace, theme, true, 1_048_576)?;
        seed_panel_popover(&state, &desktop, &workspace, 718_000, sample_breakdown);
        {
            let mut s = state.borrow_mut();
            s.pane_context_open
                .insert(SIDE_AGENT_PANE_ID, Rc::new(RefCell::new(false)));
        }
        let (app, commands) = settle_commands(&mut root, &app_context, window);
        let ring = ring_rect(&commands).expect("panel context ring is painted");
        let at = vec2f(
            ring.min_x() + ring.width() / 2.0,
            ring.min_y() + ring.height() / 2.0,
        );
        press_at(&mut root, &app, at);
        let app = settle(&mut root, &app_context, window);
        let path = out.join(format!("context-popover-press-panel-{label}.png"));
        raster::render_element_to_png(
            &assets, &app, &mut root, WINDOW_W, WINDOW_H, SCALE, None, &path,
        )?;
        println!("wrote {}", path.display());
    }
    Ok(())
}
