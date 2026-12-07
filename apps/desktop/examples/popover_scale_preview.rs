//! Side-by-side previews of the Overview popover and every popover that follows
//! its scale.
//!
//! Usage: cargo run -p goble-app --example popover_scale_preview
//! Output: docs/design/previews/popover-scale-<scenario>-<dark|light>.png
//!
//! Each image puts the Overview popover (left) beside one target popover
//! (right), both cropped from the same window render at the same device scale.
//! That is what makes the shared width, row rhythm, padding and radius visible
//! instead of asserted only in a test.

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::{SideTabKind, UiState};
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{AppContext, Element, LayoutContext, PaintContext, SizeConstraint};
use goble_ui::geometry::{vec2f, RectF, Vector2F};
use goble_ui::render::{RenderCommand, Renderer};
use goble_ui::theme::Theme;
use goble_ui::ConversationEntry;
use image::{Rgba, RgbaImage};

const WINDOW: Vector2F = Vector2F::new(1600.0, 1000.0);
const SCALE: f32 = 2.0;

fn seed(state: &mut UiState, desktop: &DesktopState) {
    state.show_workspace_choice = false;
    state.show_llm_key_banner = false;
    state.show_onboarding_tip = false;
    state.right_sidebar_open = false;
    state.crons_open = false;
    state.sidebar_visible = true;
    state.add_workspace("/tmp/goble-work/alpha", Some(desktop));
    state.conversations = vec![
        ConversationEntry::new(
            "preview-1",
            "Logic Pro MCP Control",
            "Wire the transport.",
            "2d",
        )
        .with_folder("Music"),
        ConversationEntry::new(
            "preview-2",
            "Grammar Check For GitHub",
            "Tighter text.",
            "5d",
        )
        .with_folder("Writing"),
    ];
    state.refresh_settings_all(desktop);
}

fn model_groups() -> Vec<goble_desktop_service::ModelGroup> {
    use goble_desktop_service::ModelGroup;
    use goble_harness_types::HarnessModel;
    vec![
        ModelGroup {
            harness: "anthropic".to_string(),
            label: "Anthropic".to_string(),
            models: vec![
                HarnessModel::new("claude-opus-4", "Claude Opus 4").with_thinking(vec![
                    "low".into(),
                    "medium".into(),
                    "high".into(),
                ]),
                HarnessModel::new("claude-sonnet-4", "Claude Sonnet 4").with_thinking(vec![
                    "low".into(),
                    "medium".into(),
                    "high".into(),
                ]),
            ],
        },
        ModelGroup {
            harness: "openai".to_string(),
            label: "OpenAI".to_string(),
            models: vec![HarnessModel::new("gpt-5", "GPT-5").with_thinking(vec![
                "minimal".into(),
                "low".into(),
                "high".into(),
            ])],
        },
        ModelGroup {
            harness: "deepseek".to_string(),
            label: "DeepSeek".to_string(),
            models: vec![HarnessModel::new("deepseek-v4-flash", "DeepSeek-V4-Flash")
                .with_thinking(vec!["low".into(), "high".into()])],
        },
        ModelGroup {
            harness: "acme".to_string(),
            label: "Acme (custom)".to_string(),
            models: vec![HarnessModel::new("acme-1", "Acme-1")],
        },
    ]
}

fn setup_review(state: &mut UiState, repo_path: &Path) {
    state.right_sidebar_open = true;
    state.side_split_ratio = 0.52;
    state.side_tabs = vec![SideTabKind::Review];
    state.active_side_tab = 0;
    let pane = state.active_pane_id;
    let root = repo_path.to_string_lossy().to_string();
    state.pane_sessions.entry(pane).or_default().path = root.clone();
    state.side_review = Some((pane, root));
    state.select_diff_file(pane, None);
}

fn setup_model_tray(state: &mut UiState, model: &str, level: &str, pane_kind: &str) {
    use goble_ui::elements::ModelTrayPane;

    state.model_groups = model_groups();
    let pane = state.active_pane_id;
    state.selected_model = model.to_string();
    let controls = state.pane_controls_mut(pane);
    controls.model = model.to_string();
    controls.thinking = level.to_string();
    {
        let mut tray = controls.model_tray_state.borrow_mut();
        tray.seeded = true;
        tray.pane = match pane_kind {
            "effort" => ModelTrayPane::Effort,
            "model" => ModelTrayPane::Model,
            _ => ModelTrayPane::Root,
        };
    }
    *controls.model_menu_open.borrow_mut() = true;
    *controls.model_tray_open.borrow_mut() = true;
}

fn apply_scenario(name: &str, state: &mut UiState, repo_path: &Path) {
    match name {
        "overview" => {
            state.right_sidebar_open = true;
            state.side_tabs = vec![SideTabKind::Overview];
            state.active_side_tab = 0;
            *state.chrome_overview_open.borrow_mut() = true;
        }
        "model-open" => {
            // The first stage: Model, Reasoning level, and the Teamwork switch.
            setup_model_tray(state, "claude-sonnet-4", "high", "root");
        }
        "model-hover" => {
            // The Model destination: the provider-grouped model list.
            setup_model_tray(state, "claude-sonnet-4", "high", "model");
        }
        "model-levels" => {
            // The Reasoning level destination: the model's own levels with the
            // level in force checked.
            setup_model_tray(state, "claude-sonnet-4", "high", "effort");
        }
        "model-teamwork-off" | "model-teamwork-on" | "model-teamwork-toggle" => {
            // Teamwork is a control on the first stage, not a stage of its own.
            setup_model_tray(state, "claude-sonnet-4", "high", "root");
            let on = name != "model-teamwork-off";
            state.agent_teamwork = on;
            let pane = state.active_pane_id;
            state
                .pane_controls_mut(pane)
                .model_tray_state
                .borrow_mut()
                .teamwork = on;
        }
        "permissions" | "permissions-hover" => {
            let pane = state.active_pane_id;
            *state
                .pane_controls_mut(pane)
                .approval_menu_open
                .borrow_mut() = true;
        }
        "more" => {
            // The More control sits in the chat topbar, which an empty pane
            // does not draw: give the pane a message so the control exists.
            let pane = state.active_pane_id;
            state.pane_runtime.entry(pane).or_default().messages.push(
                goble_ui::elements::chat_content::ChatMessage::new(
                    goble_ui::elements::chat_content::ChatRole::Assistant,
                    vec![goble_ui::elements::chat_content::ChatFragment::text(
                        "Ready when you are.",
                    )],
                ),
            );
            *state.chrome_more_open.borrow_mut() = true;
        }
        "review-uncommitted" => {
            setup_review(state, repo_path);
            *state.review_uncommitted_open.borrow_mut() = true;
        }
        "commit-menu" => {
            setup_review(state, repo_path);
            *state.review_commit_open.borrow_mut() = true;
        }
        "view-options" | "view-options-hover" => {
            *state.sidebar_menu_open.borrow_mut() = true;
        }
        "add-workspace" => {
            *state.sidebar_add_menu_open.borrow_mut() = true;
        }
        "session-tray" => {
            let id = state
                .conversations
                .first()
                .map(|entry| entry.id.clone())
                .unwrap_or_default();
            *state.sidebar_hover_row.borrow_mut() = Some(format!("session:{id}"));
            state
                .agent_cards
                .entry(id)
                .or_default()
                .borrow_mut()
                .menu_open = true;
        }
        "slash-menu" => {
            let pane = state.active_pane_id;
            state.composer_draft = "/".to_string();
            state.composer_focused = true;
            state.pane_sessions.entry(pane).or_default().draft = "/".to_string();
            *state.pane_controls_mut(pane).slash_dismissed.borrow_mut() = false;
        }
        other => panic!("unknown popover scenario {other}"),
    }
}

/// The topmost popover casing: the last 12pt-radius card whose width is inside
/// the shared range. Every popover uses that casing, so this finds the one the
/// scenario opened rather than a panel or input behind it.
fn popover_card(commands: &[RenderCommand]) -> Option<RectF> {
    commands.iter().rev().find_map(|command| match command {
        RenderCommand::StrokeRect {
            rect,
            corner_radius,
            ..
        } if (*corner_radius - goble_ui::elements::popover::RADIUS).abs() < 0.01
            && rect.width() >= 120.0
            && rect.width() <= goble_ui::elements::popover::WIDTH + 0.5
            && rect.height() >= 40.0 =>
        {
            Some(*rect)
        }
        _ => None,
    })
}

/// The row a hover preview parks the pointer on, when a scenario asks for one.
fn hover_label(scenario: &str) -> Option<&'static str> {
    match scenario {
        "view-options-hover" => Some("Flat list"),
        "permissions-hover" => Some("Auto"),
        "model-hover" => Some("Claude Opus 4"),
        "model-teamwork-toggle" => Some("Teamwork"),
        _ => None,
    }
}

/// Paint the whole app once with the pointer at `at`, so the row under it takes
/// its live hover band. The first pass (without a pointer) already measured the
/// menu and registered its surface; this pass is the next frame's paint.
fn render_with_cursor(
    root: &mut Box<dyn Element>,
    app: &AppContext,
    at: Vector2F,
) -> Vec<RenderCommand> {
    // Two cursor passes: the first records the row under the pointer, the
    // second paints that row's live hover band.
    let mut commands = Vec::new();
    for _ in 0..2 {
        let _ = root.layout(
            SizeConstraint::loose(WINDOW),
            &mut LayoutContext::default(),
            app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        ctx.cursor_position = at;
        ctx.cursor_inside = true;
        root.paint(vec2f(0.0, 0.0), &mut ctx, app);
        commands = ctx
            .renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default();
    }
    commands
}

fn crop_scaled(
    source: &RgbaImage,
    rect: RectF,
    margin: f32,
    scale: f32,
    canvas: Vector2F,
) -> RgbaImage {
    let left = ((rect.min_x() - margin).max(0.0) * scale).round() as u32;
    let top = ((rect.min_y() - margin).max(0.0) * scale).round() as u32;
    let right = ((rect.max_x() + margin).min(canvas.x) * scale).round() as u32;
    let bottom = ((rect.max_y() + margin).min(canvas.y) * scale).round() as u32;
    let width = right.saturating_sub(left).max(1);
    let height = bottom.saturating_sub(top).max(1);
    image::imageops::crop_imm(source, left, top, width, height).to_image()
}

fn side_by_side(left: &RgbaImage, right: &RgbaImage, gap: u32, background: Rgba<u8>) -> RgbaImage {
    let width = left.width() + gap + right.width();
    let height = left.height().max(right.height());
    let mut out = RgbaImage::from_pixel(width, height, background);
    image::imageops::overlay(&mut out, left, 0, 0);
    image::imageops::overlay(&mut out, right, (left.width() + gap) as i64, 0);
    out
}

fn main() -> anyhow::Result<()> {
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
    std::fs::create_dir_all(&out_dir)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    let work = tempfile::tempdir()?;
    // `--only=view-options,permissions` renders just those sheets, for a quick
    // pass while polishing one popover.
    let only: Option<Vec<String>> = std::env::args()
        .skip(1)
        .find_map(|arg| arg.strip_prefix("--only=").map(str::to_string))
        .map(|list| list.split(',').map(str::trim).map(str::to_string).collect());

    // A deterministic git tree for the review/commit popovers.
    let repo = tempfile::tempdir()?;
    let repo_path = repo.path().to_path_buf();
    std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(&repo_path)
        .status()?;
    std::process::Command::new("git")
        .args(["config", "user.email", "preview@goble.local"])
        .current_dir(&repo_path)
        .status()?;
    std::process::Command::new("git")
        .args(["config", "user.name", "Goble Preview"])
        .current_dir(&repo_path)
        .status()?;
    std::fs::create_dir_all(repo_path.join("src"))?;
    std::fs::write(
        repo_path.join("src/lib.rs"),
        "pub fn build() -> usize {\n    1\n}\n",
    )?;
    std::process::Command::new("git")
        .args(["add", "."])
        .current_dir(&repo_path)
        .status()?;
    std::process::Command::new("git")
        .args(["commit", "-qm", "seed"])
        .current_dir(&repo_path)
        .status()?;
    std::fs::write(
        repo_path.join("src/lib.rs"),
        "pub fn build() -> usize {\n    let panes = 2;\n    panes + 1\n}\n",
    )?;
    std::fs::write(repo_path.join("README.md"), "# Preview repo\n")?;

    let scenarios = [
        "model-open",
        "model-hover",
        "model-levels",
        "model-teamwork-off",
        "model-teamwork-on",
        "model-teamwork-toggle",
        "permissions",
        "permissions-hover",
        "more",
        "review-uncommitted",
        "commit-menu",
        "view-options",
        "view-options-hover",
        "add-workspace",
        "session-tray",
        "slash-menu",
    ];

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme: theme.clone(),
            ..AppContext::default()
        };
        let background = {
            let c = app.theme.color(goble_ui::theme::ColorToken::Bg);
            Rgba([c.r, c.g, c.b, 255])
        };
        let render = |scenario: &str, app: &AppContext| -> anyhow::Result<(RgbaImage, RectF)> {
            // Every scenario gets its own window state: the open-menu registry
            // and the window size belong to one app, and a menu left open by
            // the previous preview must not shadow the next one.
            let scene_app = AppContext {
                theme: app.theme.clone(),
                ..AppContext::default()
            };
            let desktop = Arc::new(DesktopState::new(
                Store::open_in_memory()?,
                ThreadStore::new(work.path())?,
            ));
            let view = RootView::new(&scene_app, &desktop, None);
            let state = view.state_rc();
            {
                let mut s = state.borrow_mut();
                seed(&mut s, &desktop);
                apply_scenario(scenario, &mut s, &repo_path);
            }
            let mut root: Box<dyn Element> = Box::new(view);
            // Two frames: the first publishes the window size into the app
            // state, so a menu whose cap reads `state.window_size` is measured
            // against the real window instead of the initial zero.
            let _ = raster::render_commands(&mut root, WINDOW, &scene_app);
            let mut commands = raster::render_commands(&mut root, WINDOW, &scene_app);
            if let Some(row) = hover_label(scenario) {
                if let Some(at) = commands.iter().find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if text == row => {
                        Some(*origin + vec2f(16.0, 8.0))
                    }
                    _ => None,
                }) {
                    commands = render_with_cursor(&mut root, &scene_app, at);
                } else {
                    panic!("{scenario} ({row}) draws no row to hover");
                }
            }
            let card = popover_card(&commands)
                .unwrap_or_else(|| panic!("{scenario} ({label}) draws no popover"));
            let full_path = work.path().join(format!("{scenario}-{label}.png"));
            raster::rasterize_to_png(
                &assets, &scene_app, &commands, WINDOW, SCALE, None, &full_path,
            )?;
            let full = image::open(&full_path)?.to_rgba8();
            Ok((crop_scaled(&full, card, 16.0, SCALE, WINDOW), card))
        };

        let (overview, overview_card) = render("overview", &app)?;
        eprintln!(
            "{label} Overview panel: {:.1}x{:.1}",
            overview_card.width(),
            overview_card.height()
        );
        for scenario in scenarios {
            if let Some(only) = only.as_ref() {
                if !only.iter().any(|name| name == scenario) {
                    continue;
                }
            }
            let (target, card) = render(scenario, &app)?;
            let image = side_by_side(&overview, &target, 24, background);
            let path = out_dir.join(format!("popover-scale-{scenario}-{label}.png"));
            image.save(&path)?;
            println!(
                "wrote {} (target {:.1}x{:.1}, page {}x{})",
                path.display(),
                card.width(),
                card.height(),
                image.width(),
                image.height()
            );
        }
    }
    Ok(())
}
