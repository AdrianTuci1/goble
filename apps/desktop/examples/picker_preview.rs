//! Headless previews of the native picker flows, rendered from the real
//! `RootView` over an in-memory store with a fake picker injected at the
//! platform seam:
//!
//! - `picker-composer-image` — main composer after Add image picked a real PNG
//!   (the selected photo is attached as a composer thumbnail).
//! - `picker-sidepanel-image` — the side-panel Agent composer after Add image
//!   picked its own photo (side pane only; main pane untouched).
//! - `picker-folder-workspace` — Add workspace / Bind project picked a real
//!   folder: the sidebar workspace row and the composer folder chip show it.
//! - `picker-browser-dir` — Settings → Browser after Change… picked a new
//!   download directory.
//!
//! Usage: GOBLE_PREVIEW_OUT=docs/design/previews \
//!        cargo run -p goble-app --example picker_preview
//! Output: picker-{composer-image,sidepanel-image,folder-workspace,browser-dir}-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use goble_app::actions::{make_actions, settings_actions::make_settings_actions};
use goble_app::root_view::RootView;
use goble_app::state::{SideTabKind, UiState, SIDE_AGENT_PANE_ID};
use goble_app::ui::settings::state::SettingsAction;
use goble_app::ui::SettingsCategory;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{AppContext, Element};
use goble_ui::geometry::{vec2f, Vector2F};
use goble_ui::platform::current::{set_test_picker, PickOutcome, PickRequest};
use goble_ui::platform::WindowControl;
use goble_ui::theme::Theme;
use goble_ui::{ChatFragment, ChatMessage, ChatRole, ConversationEntry};

const SCALE: f32 = 2.0;

const CONFIG: &str = r#"[app]
friendly_name = "Ada"
telemetry = false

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scene {
    ComposerImage,
    SidePanelImage,
    FolderWorkspace,
    BrowserDir,
}

impl Scene {
    fn name(self) -> &'static str {
        match self {
            Self::ComposerImage => "picker-composer-image",
            Self::SidePanelImage => "picker-sidepanel-image",
            Self::FolderWorkspace => "picker-folder-workspace",
            Self::BrowserDir => "picker-browser-dir",
        }
    }

    fn size(self) -> Vector2F {
        match self {
            Self::BrowserDir => vec2f(1440.0, 900.0),
            Self::FolderWorkspace => vec2f(1360.0, 820.0),
            _ => vec2f(1280.0, 820.0),
        }
    }
}

struct Fixture {
    project: PathBuf,
    image: PathBuf,
    second_image: PathBuf,
}

fn write_fixture() -> anyhow::Result<(tempfile::TempDir, Fixture)> {
    let dir = tempfile::tempdir()?;
    let project = dir.path().join("picker-project");
    std::fs::create_dir_all(project.join("src"))?;
    std::fs::create_dir_all(project.join("docs"))?;
    std::fs::write(
        project.join("README.md"),
        "# Picker project\n\nA real workspace chosen through the folder picker.\n",
    )?;
    std::fs::write(
        project.join("src").join("main.rs"),
        "fn main() {\n    println!(\"picked folder\");\n}\n",
    )?;
    std::fs::write(project.join("docs").join("notes.md"), "# Notes\n")?;

    let image = dir.path().join("picked-photo.png");
    let mut pixels = ::image::RgbaImage::new(560, 420);
    for (x, y, pixel) in pixels.enumerate_pixels_mut() {
        let cx = x as f32 / 559.0;
        let cy = y as f32 / 419.0;
        let ring = ((cx * cx + cy * cy).sqrt() * 12.0).sin().abs();
        *pixel = ::image::Rgba([
            (60.0 + cx * 150.0 + ring * 40.0).min(255.0) as u8,
            (90.0 + cy * 110.0).min(255.0) as u8,
            (170.0 - cx * 60.0 + ring * 55.0).clamp(0.0, 255.0) as u8,
            255,
        ]);
    }
    pixels.save(&image)?;

    let second_image = dir.path().join("second-shot.jpg");
    let mut second = ::image::RgbaImage::new(400, 300);
    for (x, y, pixel) in second.enumerate_pixels_mut() {
        let cx = x as f32 / 399.0;
        let cy = y as f32 / 299.0;
        *pixel = ::image::Rgba([
            (30.0 + cy * 170.0) as u8,
            (70.0 + cx * 100.0) as u8,
            (130.0 + (1.0 - cx) * 60.0) as u8,
            255,
        ]);
    }
    ::image::DynamicImage::ImageRgba8(second)
        .to_rgb8()
        .save(&second_image)?;

    Ok((
        dir,
        Fixture {
            project,
            image,
            second_image,
        },
    ))
}

fn paint_frame(
    app: &AppContext,
    root: &mut Box<dyn Element>,
    size: Vector2F,
) -> Vec<goble_ui::render::RenderCommand> {
    let _ = root.layout(
        goble_ui::elements::SizeConstraint::loose(size),
        &mut goble_ui::elements::LayoutContext::default(),
        app,
    );
    let mut ctx = goble_ui::elements::PaintContext::new(goble_ui::render::Renderer::new());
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
    let _ = app_context
        .borrow()
        .wait_for_image_decodes(Duration::from_secs(15));
    app_context.borrow().clone()
}

fn seed_root(state: &mut UiState, desktop: &DesktopState, fixture: &Fixture) {
    let project = fixture.project.to_string_lossy().into_owned();
    state.show_workspace_choice = false;
    state.show_llm_key_banner = false;
    state.show_onboarding_tip = false;
    state.crons_open = false;
    state.sidebar_visible = true;
    state.sidebar_width = 260.0;
    state.right_sidebar_open = false;
    state.conversations_expanded = true;
    state.set_active_pane_path(project.clone());
    state.ensure_pane_controls();
    let messages = vec![
        ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text(
                "Use the picked image as the visual reference for this task.",
            )],
        ),
        ChatMessage::from_markdown(
            ChatRole::Assistant,
            "I can see the picked photo in the composer. Attach more images or files with the `+` menu.",
        ),
    ];
    state.chat_messages = messages.clone().into();
    let pane = state.active_pane_id;
    state.pane_runtime.entry(pane).or_default().messages = messages.into();
    state.conversations = vec![ConversationEntry::new(
        "picker-preview",
        "Picked folder and photo review",
        "Add workspace, Bind project and Add image through the native picker.",
        "now",
    )
    .with_folder("picker-project")
    .with_directory(project)];
    state.selected_id = Some("picker-preview".to_string());
    let _ = desktop;
}

fn render_scene(
    assets: &raster::PreviewAssets,
    preview_dir: &Path,
    fixture: &Fixture,
    scene: Scene,
    dark: bool,
) -> anyhow::Result<()> {
    let store_dir = tempfile::tempdir()?;
    let home = store_dir.path();
    std::fs::create_dir_all(home.join(".goble"))?;
    let config = home.join("config.toml");
    std::fs::write(&config, CONFIG)?;
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory()?,
        ThreadStore::new(home)?,
    ));
    desktop.set_config_path(config);

    let app_context = Rc::new(RefCell::new(AppContext {
        theme: if dark { Theme::dark() } else { Theme::light() },
        ..AppContext::default()
    }));
    let view = RootView::new(&app_context.borrow(), &desktop, None)
        .with_app_context(Rc::clone(&app_context));
    let state = view.state_rc();
    let media = view.media_state_rc();
    let project = fixture.project.to_string_lossy().into_owned();
    let image = fixture.image.to_string_lossy().into_owned();
    let second_image = fixture.second_image.to_string_lossy().into_owned();

    {
        let mut s = state.borrow_mut();
        s.settings_dark_mode = dark;
        s.theme_preset = Some(if dark { "goble-night" } else { "goble-day" }.to_string());
        seed_root(&mut s, &desktop, fixture);
    }

    match scene {
        Scene::ComposerImage => {
            {
                let mut s = state.borrow_mut();
                s.composer_focused = true;
                s.composer_draft =
                    "Match the layout and colours of these picked photos.".to_string();
            }
            let _guard = set_test_picker(move |request| match request {
                PickRequest::Images { multiple: true } => PickOutcome::Picked(vec![image.clone()]),
                other => panic!("unexpected picker request in composer preview: {other:?}"),
            });
            let actions = make_actions(
                Rc::clone(&state),
                Some(Arc::clone(&desktop)),
                Rc::clone(&media),
                WindowControl::default(),
                Rc::new(RefCell::new(1.0)),
            );
            (actions.on_image.borrow_mut())();
        }
        Scene::SidePanelImage => {
            let side_chat = desktop.create_chat("Side question", None, None)?;
            let now = chrono::Utc::now().to_rfc3339();
            let store = desktop.store_clone();
            store.insert_chat_message(
                "side-user",
                &side_chat,
                "user",
                "Which picked photo should I use for the side question?",
                None,
                &now,
            )?;
            store.insert_chat_message(
                "side-assistant",
                &side_chat,
                "assistant",
                "The side composer's own picked image sits above its question, independent from the main composer.",
                None,
                &now,
            )?;
            {
                let mut s = state.borrow_mut();
                let session = s.pane_sessions.entry(SIDE_AGENT_PANE_ID).or_default();
                session.conversation_id = side_chat.clone();
                session.path = project.clone();
                s.right_sidebar_open = true;
                s.side_panel_maximized = false;
                s.side_split_ratio = 0.42;
                s.side_tabs = vec![SideTabKind::Agent];
                s.active_side_tab = 0;
                s.side_composer_focused = true;
                s.composer_focused = false;
            }
            let _guard = set_test_picker(move |request| match request {
                PickRequest::Images { multiple: true } => {
                    PickOutcome::Picked(vec![second_image.clone()])
                }
                other => panic!("unexpected picker request in side-panel preview: {other:?}"),
            });
            let actions = make_actions(
                Rc::clone(&state),
                Some(Arc::clone(&desktop)),
                Rc::clone(&media),
                WindowControl::default(),
                Rc::new(RefCell::new(1.0)),
            );
            (actions.on_side_chat.borrow_mut())(goble_app::ui::SideChatAction::Image);
        }
        Scene::FolderWorkspace => {
            let _guard = set_test_picker(move |request| match request {
                PickRequest::Directory => PickOutcome::Picked(vec![project.clone()]),
                other => panic!("unexpected picker request in folder preview: {other:?}"),
            });
            let actions = make_actions(
                Rc::clone(&state),
                Some(Arc::clone(&desktop)),
                Rc::clone(&media),
                WindowControl::default(),
                Rc::new(RefCell::new(1.0)),
            );
            (actions.on_add_workspace.borrow_mut())();
            (actions.on_bind_project.borrow_mut())();
            let mut s = state.borrow_mut();
            s.composer_focused = true;
            s.right_sidebar_open = false;
        }
        Scene::BrowserDir => {
            let _guard = set_test_picker(move |request| match request {
                PickRequest::Directory => {
                    PickOutcome::Picked(vec!["/home/ada/Downloads/goble-picked".to_string()])
                }
                other => panic!("unexpected picker request in browser preview: {other:?}"),
            });
            {
                let mut s = state.borrow_mut();
                s.sidebar_visible = false;
                s.right_sidebar_open = false;
                s.open_settings_tab(Some(&desktop));
                s.settings_set_page(SettingsCategory::Connectors);
                s.settings.region = goble_app::ui::settings::SettingsRegion::Rail;
                s.refresh_settings_all(&desktop);
            }
            let settings_actions = make_settings_actions(
                Rc::clone(&state),
                Some(Arc::clone(&desktop)),
                Rc::clone(&media),
            );
            (settings_actions.dispatch.borrow_mut())(SettingsAction::BrowserChangeDownloadDir);
        }
    }

    let size = scene.size();
    app_context.borrow().set_window_size(size);
    let mut root: Box<dyn Element> = Box::new(view);
    let app = prepare(&mut root, &app_context, size);
    let _ = paint_frame(&app, &mut root, size);
    let theme = if dark { "dark" } else { "light" };
    let out = preview_dir.join(format!("{}-{theme}.png", scene.name()));
    raster::render_element_to_png(assets, &app, &mut root, size.x, size.y, SCALE, None, &out)?;
    println!("{} · {theme} · {}", scene.name(), out.display());
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let out_dir = PathBuf::from(
        std::env::var_os("GOBLE_PREVIEW_OUT").unwrap_or_else(|| "/tmp/goble-work/out".into()),
    );
    std::fs::create_dir_all(&out_dir)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    let (_dir, fixture) = write_fixture()?;
    let only: Vec<String> = std::env::args().skip(1).collect();
    for dark in [true, false] {
        for scene in [
            Scene::ComposerImage,
            Scene::SidePanelImage,
            Scene::FolderWorkspace,
            Scene::BrowserDir,
        ] {
            if !only.is_empty() && !only.iter().any(|name| name == scene.name()) {
                continue;
            }
            render_scene(&assets, &out_dir, &fixture, scene, dark)?;
        }
    }
    println!("done · {}", out_dir.display());
    Ok(())
}
