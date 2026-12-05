//! Headless previews of the new-conversation composer's Pie-style context row:
//! environment, folder and branch as three quiet chips over the editor, in
//! dark and light, plus the branch dropdown open.
//!
//! EG adds the existing-conversation counterpart: the first message retires
//! the context row while the same rich composer stays, so the two scenes show
//! what changes and what does not.
//!
//! Usage: cargo run -p goble-app --example composer_context_preview
//! Output: docs/design/previews/composer-context-{new,existing,branch-menu}-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::UiState;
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

/// A deterministic repository for the branch chip: `main` plus `feature/x`,
/// with a few folders the folder tray can list.
fn seed_repo(dir: &Path) -> String {
    let repo = dir.join("fsd-carla");
    std::fs::create_dir_all(repo.join("src")).expect("src dir");
    std::fs::create_dir_all(repo.join("tests")).expect("tests dir");
    std::fs::create_dir_all(repo.join("docs")).expect("docs dir");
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
        let _ = git(&["checkout", "-b", "feature/x"]);
        let _ = git(&["checkout", "main"]);
    }
    repo.to_string_lossy().to_string()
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
        s.right_sidebar_open = false;
        s.crons_open = false;
        s.settings_dark_mode = dark;
        s.theme_preset = Some(if dark { "goble-night" } else { "goble-day" }.to_string());
        mutate(&mut s);
    }
    let mut root: Box<dyn Element> = Box::new(view);
    // The existing-conversation scene is one real message in the pane's own
    // conversation: the same surface and the same rich composer, with only the
    // context row retired (EG). It is added through the store and re-read the
    // way the app's `chat:updated` refresh does, so the preview is the state the
    // frame after a first send actually draws.
    if scene == "existing" {
        let chat = state
            .borrow()
            .pane_conversation_id(state.borrow().active_pane_id)
            .expect("the preview pane is bound to a conversation");
        desktop
            .add_chat_message(
                &chat,
                "user",
                "Summarize the failing tests in this repository.",
            )
            .expect("seed the first message");
        state.borrow_mut().refresh_messages(desktop);
    }
    let app = prepare(&mut root, &app_context, size);
    let commands = paint_frame(&app, &mut root, size);
    let texts = commands
        .iter()
        .filter(|command| matches!(command, RenderCommand::DrawText { .. }))
        .count();
    let theme = if dark { "dark" } else { "light" };
    let out = preview_dir.join(format!("composer-context-{scene}-{theme}.png"));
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
    let repo = seed_repo(dir.path());
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory()?,
        ThreadStore::new(dir.path())?,
    ));
    desktop.set_config_path(config);
    let size = vec2f(1440.0, 900.0);

    // The empty scenes first, on the untouched store: the new conversation and
    // its branch dropdown both need the context row the empty transcript draws.
    for dark in [true, false] {
        render_scene(&assets, &desktop, &preview_dir, size, "new", dark, |s| {
            s.set_active_pane_path(repo.clone());
        })?;
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            size,
            "branch-menu",
            dark,
            |s| {
                s.set_active_pane_path(repo.clone());
                let pane = s.active_pane_id;
                let flag = s.pane_controls_mut(pane).branch_menu_open.clone();
                *flag.borrow_mut() = true;
            },
        )?;
    }
    // EG: the same conversation with its first message — the context row is
    // gone, the rich composer (editor, attach, model, footer) is not. Each run
    // starts from a fresh conversation so the scene is exactly one message,
    // never a longer transcript left by the previous theme.
    for dark in [true, false] {
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            size,
            "existing",
            dark,
            |s| {
                s.set_active_pane_path(repo.clone());
                let pane = s.active_pane_id;
                s.bind_pane_new_conversation(pane, Some(&desktop));
                s.refresh_messages(&desktop);
            },
        )?;
    }

    // Keep the tempdir alive until every frame has been painted.
    drop(dir);
    println!("done · {}", preview_dir.display());
    Ok(())
}
