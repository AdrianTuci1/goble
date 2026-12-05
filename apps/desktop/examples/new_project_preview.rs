//! Headless previews of the Create Project dialog and the composer's context
//! chip fit, in dark and light.
//!
//! Usage: cargo run -p goble-app --example new_project_preview
//! Output: docs/design/previews/create-project-*.png and
//!         docs/design/previews/composer-chips-*.png
//!
//! Scenes: the local tab, the remote tab, the Remote Add Resource popover and
//! the same popover with a row hovered; the composer with no project; the three
//! chips wrapped/ellipsized at the minimum panel width; the branch menu with
//! Work in a New Worktree, plain and hovered.

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::UiState;
use goble_app::ui::{NewProjectTab, NewProjectTarget};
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

/// A deterministic repository, optionally with a long project name and a long
/// branch, so the narrow preview has names that must wrap and ellipsize.
fn seed_repo(dir: &Path, name: &str, branch: &str) -> String {
    let repo = dir.join(name);
    std::fs::create_dir_all(repo.join("src")).expect("src dir");
    let git = |args: &[&str]| -> bool {
        std::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(args)
            .output()
            .map(|out| out.status.success())
            .unwrap_or(false)
    };
    if git(&["init", "--initial-branch=main"])
        && git(&[
            "-c",
            "user.email=preview@example.com",
            "-c",
            "user.name=Preview",
            "commit",
            "--allow-empty",
            "-m",
            "init",
        ])
    {
        if branch != "main" {
            let _ = git(&["checkout", "-b", branch]);
        }
    }
    repo.to_string_lossy().to_string()
}

#[allow(clippy::too_many_arguments)]
fn render_scene(
    assets: &raster::PreviewAssets,
    desktop: &Arc<DesktopState>,
    preview_dir: &Path,
    size: Vector2F,
    scene: &str,
    dark: bool,
    cursor_text: Option<&str>,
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
        s.right_sidebar_open = false;
        s.crons_open = false;
        s.sidebar_visible = false;
        s.settings_dark_mode = dark;
        s.theme_preset = Some(if dark { "goble-night" } else { "goble-day" }.to_string());
        mutate(&mut s);
    }
    let mut root: Box<dyn Element> = Box::new(view);
    let app = prepare(&mut root, &app_context, size);
    let theme = if dark { "dark" } else { "light" };
    let out = preview_dir.join(format!("{scene}-{theme}.png"));
    match cursor_text {
        Some(needle) => {
            let commands = paint_frame(&app, &mut root, size);
            let at = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if text == needle => {
                        Some(*origin + vec2f(72.0, 18.0))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{needle:?} was not painted for the hover scene"));
            raster::render_element_to_png_at(
                assets, &app, &mut root, size.x, size.y, SCALE, at, None, &out,
            )?;
        }
        None => {
            raster::render_element_to_png(
                assets, &app, &mut root, size.x, size.y, SCALE, None, &out,
            )?;
        }
    }
    println!("{scene} · {theme} · {}", out.display());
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

    let wide = vec2f(1440.0, 900.0);
    let narrow = vec2f(420.0, 900.0);
    let repo = seed_repo(dir.path(), "fsd-carla", "feature/x");
    let long_repo = seed_repo(
        dir.path(),
        "a-very-long-project-folder-name-that-will-not-fit-the-row",
        "feature/a-very-long-branch-name-that-will-not-fit-either",
    );

    for dark in [true, false] {
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            wide,
            "create-project-local",
            dark,
            None,
            |s| {
                s.open_new_project_dialog(NewProjectTarget::Composer);
            },
        )?;
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            wide,
            "create-project-remote",
            dark,
            None,
            |s| {
                s.open_new_project_dialog(NewProjectTarget::Composer);
                s.new_project.select_tab(NewProjectTab::Remote);
            },
        )?;
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            wide,
            "create-project-resources",
            dark,
            None,
            |s| {
                s.open_new_project_dialog(NewProjectTarget::Composer);
                s.new_project.select_tab(NewProjectTab::Remote);
                *s.new_project.resources_open.borrow_mut() = true;
            },
        )?;
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            wide,
            "create-project-resources-hover",
            dark,
            Some("Google Drive"),
            |s| {
                s.open_new_project_dialog(NewProjectTarget::Composer);
                s.new_project.select_tab(NewProjectTab::Remote);
                *s.new_project.resources_open.borrow_mut() = true;
            },
        )?;
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            wide,
            "composer-no-project",
            dark,
            None,
            |s| {
                s.set_active_pane_path(String::new());
            },
        )?;
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            narrow,
            "composer-chips-tight",
            dark,
            None,
            |s| {
                s.set_active_pane_path(long_repo.clone());
            },
        )?;
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            wide,
            "composer-branch-worktree",
            dark,
            None,
            |s| {
                s.set_active_pane_path(repo.clone());
                let pane = s.active_pane_id;
                let flag = s.pane_controls_mut(pane).branch_menu_open.clone();
                *flag.borrow_mut() = true;
            },
        )?;
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            wide,
            "composer-branch-worktree-hover",
            dark,
            Some("Work in a New Worktree"),
            |s| {
                s.set_active_pane_path(repo.clone());
                let pane = s.active_pane_id;
                let flag = s.pane_controls_mut(pane).branch_menu_open.clone();
                *flag.borrow_mut() = true;
            },
        )?;
    }

    drop(dir);
    println!("done · {}", preview_dir.display());
    Ok(())
}
