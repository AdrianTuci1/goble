//! GN previews: wrapped code in the diff and standalone file views, the
//! reduced four-icon standalone-file topbar (and its ellipsis menu), plus a
//! narrow-width pass and a close-up crop of the topbar.
//!
//! The shots are the real `RootView` over a real workspace and git repository,
//! not mocks: the file view is the shipped side-panel surface, the diff is the
//! shipped review pane, and every wrap toggle/menu state is set through the
//! product state the toolbar writes.
//!
//! Usage: cargo run -p goble-app --example code_wrap_preview
//! Output (docs/design/previews):
//!   code-wrap-file-{dark,light}.png
//!   code-wrap-file-narrow-{dark,light}.png
//!   code-wrap-file-topbar-{dark,light}.png
//!   code-wrap-file-menu-{dark,light}.png
//!   code-wrap-diff-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::{PaneKind, SideTabKind, UiState};
use goble_app::ui::{Pane, Space};
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{AppContext, Element, EventContext};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::{rectf, vec2f};
use goble_ui::render::RenderCommand;
use goble_ui::theme::Theme;
use goble_ui::{ChatFragment, ChatMessage, ChatRole, ConversationEntry};

const WIDTH: f32 = 1280.0;
const HEIGHT: f32 = 820.0;
const NARROW_WIDTH: f32 = 980.0;
const TOPBAR_WIDTH: f32 = 900.0;
const TOPBAR_HEIGHT: f32 = 700.0;
const SCALE: f32 = 2.0;
const CLOSEUP_SCALE: f32 = 3.0;

const SOURCE: &str = r#"//! Code wrap preview fixture.
//!
//! Long lines below fold inside the viewer, keeping the gutter and syntax
//! colours aligned across every visual row.

pub fn build_receipt_lines(items: &[(String, u64, u32)], tax_rate_basis_points: u16) -> Vec<String> {
    let subtotal_cents: u64 = items.iter().map(|(name, unit_cents, quantity)| unit_cents.saturating_mul(u64::from(*quantity))).sum::<u64>();
    let tax_cents = subtotal_cents.saturating_mul(u64::from(tax_rate_basis_points)) / 10_000;
    let mut lines = Vec::with_capacity(items.len() + 2);
    for (name, unit_cents, quantity) in items {
        let line_total = unit_cents.saturating_mul(u64::from(*quantity));
        lines.push(format!("{:>3} × {:<28} {:>10.2}", quantity, name, line_total as f64 / 100.0));
    }
    lines.push(format!("subtotal {:>10.2}   tax {:>7.2}   total {:>10.2}", subtotal_cents as f64 / 100.0, tax_cents as f64 / 100.0, (subtotal_cents + tax_cents) as f64 / 100.0));
    lines
}
"#;

fn git(dir: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn workspace() -> anyhow::Result<PathBuf> {
    let base = PathBuf::from("/tmp/goble-work/code-wrap-preview");
    if base.exists() {
        std::fs::remove_dir_all(&base)?;
    }
    let root = base.join("goble");
    std::fs::create_dir_all(root.join("src"))?;
    let file = root
        .join("src")
        .join("receipt_line_rendering_with_a_long_descriptive_name.rs");
    std::fs::write(&file, SOURCE)?;
    std::fs::write(root.join("README.md"), "# Code wrap preview\n")?;

    // A real repository for the review scene: the long lines are added in the
    // working tree so both sides of the unified diff are real.
    git(&root, &["init", "-q"]);
    git(&root, &["config", "user.email", "preview@example.com"]);
    git(&root, &["config", "user.name", "Preview"]);
    std::fs::write(
        root.join("src").join("diff_target.rs"),
        "pub fn compute_total(items: &[u64]) -> u64 {\n    items.iter().sum()\n}\n",
    )?;
    git(&root, &["add", "."]);
    git(&root, &["commit", "-q", "-m", "initial"]);
    std::fs::write(
        root.join("src").join("diff_target.rs"),
        "pub fn compute_total(items: &[u64]) -> u64 {\n    let subtotal_cents: u64 = items.iter().map(|unit_cents| unit_cents.saturating_mul(100)).sum::<u64>();\n    let tax_cents = subtotal_cents.saturating_mul(825) / 10_000;\n    let shipping_cents = if subtotal_cents >= 5_000 { 0 } else { 499 };\n    subtotal_cents + tax_cents + shipping_cents\n}\n",
    )?;
    Ok(root)
}

fn seed_chat(state: &mut UiState, workspace: &Path) {
    state.show_workspace_choice = false;
    state.show_llm_key_banner = false;
    state.show_onboarding_tip = false;
    state.crons_open = false;
    state.sidebar_visible = true;
    state.sidebar_width = 248.0;
    state.side_panel_maximized = false;
    state.side_panel_anim = None;
    state.right_sidebar_open = true;
    state.side_split_ratio = 0.56;
    state.set_active_pane_path(workspace.to_string_lossy().to_string());
    state.ensure_pane_controls();
    state.conversations = vec![
        ConversationEntry::new("code-wrap", "Code wrap", "GN 2468–2471.", "now")
            .with_folder("goble"),
    ];
    state.selected_id = Some("code-wrap".to_string());
    let messages = vec![
        ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text("Wrap the long lines in the file and diff views.")],
        ),
        ChatMessage::from_markdown(
            ChatRole::Assistant,
            "Long code now wraps inside the viewer, keeps its gutter and syntax colours aligned, and the standalone File topbar keeps four icon controls: ⋯, wrap, refresh and sidebar.",
        ),
    ];
    state.chat_messages = messages.clone().into();
    let pane = state.active_pane_id;
    state.pane_runtime.entry(pane).or_default().messages = messages.into();
}

fn seed_file(state: &mut UiState, workspace: &Path, narrow: bool) {
    seed_chat(state, workspace);
    if narrow {
        state.sidebar_visible = false;
        state.side_split_ratio = 0.34;
        state.side_panel_maximized = false;
    }
    let path = workspace
        .join("src")
        .join("receipt_line_rendering_with_a_long_descriptive_name.rs");
    state.open_file_tab(path.to_string_lossy().to_string());
    state.side_file_tree_open = false;
    state.active_side_tab = state
        .side_tabs
        .iter()
        .position(|tab| *tab == SideTabKind::FileTab)
        .unwrap_or(0);
}

fn click(root: &mut Box<dyn Element>, app: &AppContext, at: goble_ui::Vector2F) {
    let mut ctx = EventContext::default();
    for event in [
        DispatchedEvent::MouseDown {
            position: at,
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: at,
            button: 0,
        },
    ] {
        root.dispatch_event(&event, &mut ctx, app);
    }
}

fn icon_origin(commands: &[RenderCommand], name: &str, min_y: f32) -> Option<goble_ui::Vector2F> {
    commands.iter().find_map(|command| match command {
        RenderCommand::DrawIcon {
            name: drawn,
            origin,
            ..
        } if drawn == name && origin.y >= min_y => Some(*origin),
        _ => None,
    })
}

fn render_full(
    assets: &raster::PreviewAssets,
    app: &AppContext,
    root: &mut Box<dyn Element>,
    width: f32,
    height: f32,
    out: &Path,
) -> anyhow::Result<()> {
    raster::render_element_to_png(assets, app, root, width, height, SCALE, None, out)?;
    println!("wrote {}", out.display());
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
    std::fs::create_dir_all(&out)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    let store_dir = tempfile::tempdir()?;
    let workspace = workspace()?;

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        // File view, normal panel width: wrapped code, aligned gutter.
        {
            let app = AppContext {
                theme: theme.clone(),
                ..AppContext::default()
            };
            app.set_window_size(vec2f(WIDTH, HEIGHT));
            let desktop = Arc::new(DesktopState::new(
                Store::open_in_memory()?,
                ThreadStore::new(store_dir.path())?,
            ));
            let view = RootView::new(&app, &desktop, None);
            seed_file(&mut view.state_rc().borrow_mut(), &workspace, false);
            let mut root: Box<dyn Element> = Box::new(view);
            let _ = raster::render_commands(&mut root, vec2f(WIDTH, HEIGHT), &app);
            let path = out.join(format!("code-wrap-file-{label}.png"));
            render_full(&assets, &app, &mut root, WIDTH, HEIGHT, &path)?;
        }

        // Narrow file view: the four-icon topbar and wrap both fit.
        {
            let app = AppContext {
                theme: theme.clone(),
                ..AppContext::default()
            };
            app.set_window_size(vec2f(NARROW_WIDTH, TOPBAR_HEIGHT));
            let desktop = Arc::new(DesktopState::new(
                Store::open_in_memory()?,
                ThreadStore::new(store_dir.path())?,
            ));
            let view = RootView::new(&app, &desktop, None);
            seed_file(&mut view.state_rc().borrow_mut(), &workspace, true);
            let mut root: Box<dyn Element> = Box::new(view);
            let _ = raster::render_commands(&mut root, vec2f(NARROW_WIDTH, TOPBAR_HEIGHT), &app);
            let path = out.join(format!("code-wrap-file-narrow-{label}.png"));
            render_full(&assets, &app, &mut root, NARROW_WIDTH, TOPBAR_HEIGHT, &path)?;
        }

        // Close-up: the standalone-file topbar row with long filename + four
        // icons, cropped from the real full-width panel.
        {
            let app = AppContext {
                theme: theme.clone(),
                ..AppContext::default()
            };
            app.set_window_size(vec2f(TOPBAR_WIDTH, TOPBAR_HEIGHT));
            let desktop = Arc::new(DesktopState::new(
                Store::open_in_memory()?,
                ThreadStore::new(store_dir.path())?,
            ));
            let view = RootView::new(&app, &desktop, None);
            {
                let state = view.state_rc();
                let mut s = state.borrow_mut();
                seed_file(&mut s, &workspace, false);
                s.sidebar_visible = false;
                s.side_panel_maximized = true;
            }
            let mut root: Box<dyn Element> = Box::new(view);
            let _ = raster::render_commands(&mut root, vec2f(TOPBAR_WIDTH, TOPBAR_HEIGHT), &app);
            let path = out.join(format!("code-wrap-file-topbar-{label}.png"));
            let crop = rectf(300.0, 44.0, 592.0, 44.0);
            raster::render_element_region_to_png(
                &assets,
                &app,
                &mut root,
                TOPBAR_WIDTH,
                TOPBAR_HEIGHT,
                CLOSEUP_SCALE,
                None,
                crop,
                None,
                &path,
            )?;
            println!("wrote {}", path.display());
        }

        // Close-up: the same topbar with the ellipsis menu open.
        {
            let app = AppContext {
                theme: theme.clone(),
                ..AppContext::default()
            };
            app.set_window_size(vec2f(TOPBAR_WIDTH, TOPBAR_HEIGHT));
            let desktop = Arc::new(DesktopState::new(
                Store::open_in_memory()?,
                ThreadStore::new(store_dir.path())?,
            ));
            let view = RootView::new(&app, &desktop, None);
            {
                let state = view.state_rc();
                let mut s = state.borrow_mut();
                seed_file(&mut s, &workspace, false);
                s.sidebar_visible = false;
                s.side_panel_maximized = true;
            }
            let mut root: Box<dyn Element> = Box::new(view);
            let commands = raster::render_commands(&mut root, vec2f(TOPBAR_WIDTH, TOPBAR_HEIGHT), &app);
            let menu = icon_origin(&commands, "dots-vertical", 44.0)
                .expect("the file topbar draws its menu control");
            click(&mut root, &app, menu + vec2f(7.0, 7.0));
            let _ = raster::render_commands(&mut root, vec2f(TOPBAR_WIDTH, TOPBAR_HEIGHT), &app);
            let path = out.join(format!("code-wrap-file-menu-{label}.png"));
            let crop = rectf(300.0, 44.0, 592.0, 268.0);
            raster::render_element_region_to_png(
                &assets,
                &app,
                &mut root,
                TOPBAR_WIDTH,
                TOPBAR_HEIGHT,
                CLOSEUP_SCALE,
                None,
                crop,
                None,
                &path,
            )?;
            println!("wrote {}", path.display());
        }

        // Wrapped diff code: the real Review pane over the fixture repo.
        {
            let app = AppContext {
                theme: theme.clone(),
                ..AppContext::default()
            };
            app.set_window_size(vec2f(WIDTH, HEIGHT));
            let desktop = Arc::new(DesktopState::new(
                Store::open_in_memory()?,
                ThreadStore::new(store_dir.path())?,
            ));
            let view = RootView::new(&app, &desktop, None);
            {
                let state = view.state_rc();
                let mut s = state.borrow_mut();
                seed_chat(&mut s, &workspace);
                s.sidebar_visible = false;
                s.right_sidebar_open = false;
                s.side_panel_maximized = false;
                s.spaces = vec![Space::unnamed(Pane::Leaf {
                    id: 7,
                    kind: PaneKind::Diff {
                        cwd: workspace.to_string_lossy().to_string(),
                    },
                })];
                s.active_space = 0;
                s.active_pane_id = 7;
                s.next_pane_id = 8;
                s.select_diff_file(7, Some("src/diff_target.rs".to_string()));
            }
            let mut root: Box<dyn Element> = Box::new(view);
            // Let the worker's diff read and syntax colouring land before the
            // captured frame: the final shot must show wrapped coloured code.
            let highlighted = goble_ui::syntax::highlight(
                "pub fn compute_total(items: &[u64]) -> u64 {",
                "diff_target.rs",
            )
            .expect("Rust resolves through the internal highlighter");
            let keyword = highlighted[0]
                .iter()
                .find(|span| span.text == "fn")
                .map(|span| span.color)
                .expect("the highlighter styles the keyword");
            let start = std::time::Instant::now();
            loop {
                let commands =
                    raster::render_commands(&mut root, vec2f(WIDTH, HEIGHT), &app);
                let reading = commands.iter().any(|command| {
                    matches!(command, RenderCommand::DrawText { text, .. } if text == "Reading the changes…")
                });
                let coloured = commands.iter().any(|command| {
                    matches!(command, RenderCommand::DrawText { text, color, .. }
                        if text == "fn" && *color == keyword)
                });
                if !reading && coloured {
                    break;
                }
                assert!(
                    start.elapsed() < std::time::Duration::from_secs(10),
                    "the diff read and highlight settle"
                );
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let path = out.join(format!("code-wrap-diff-{label}.png"));
            render_full(&assets, &app, &mut root, WIDTH, HEIGHT, &path)?;
        }
    }

    drop(store_dir);
    Ok(())
}
