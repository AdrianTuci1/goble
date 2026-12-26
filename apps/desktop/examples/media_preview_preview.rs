//! Headless dark/light previews for the native photo/video preview tabs.
//!
//! The scenes are the real `RootView`: the real tab strip, breadcrumb topbar,
//! kebab and context menu ids, the real `ImagePreview` / `VideoCanvas`
//! elements, and the real MJPEG-AVI decoder. Nothing is mocked.
//!
//! Usage: cargo run -p goble-app --example media_preview_preview
//! Output: docs/design/previews/preview-*-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use goble_app::root_view::RootView;
use goble_app::state::{MediaPreviewAction, SideTabKind, UiState};
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{AppContext, Element};
use goble_ui::geometry::vec2f;
use goble_ui::theme::Theme;
use goble_ui::{ChatFragment, ChatMessage, ChatRole, ConversationEntry};

const WIDTH: f32 = 1380.0;
const HEIGHT: f32 = 920.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scene {
    ImageFit,
    ImageZoom,
    ImageTransparent,
    VideoPaused,
    VideoPlaying,
    VideoSeek,
    VideoFullscreen,
    MultipleTabs,
    NonMedia,
}

impl Scene {
    fn name(self) -> &'static str {
        match self {
            Self::ImageFit => "image-fit",
            Self::ImageZoom => "image-zoom",
            Self::ImageTransparent => "image-transparent",
            Self::VideoPaused => "video-paused",
            Self::VideoPlaying => "video-playing",
            Self::VideoSeek => "video-seek",
            Self::VideoFullscreen => "video-fullscreen",
            Self::MultipleTabs => "multiple-tabs",
            Self::NonMedia => "non-media",
        }
    }

    fn file_name(self) -> &'static str {
        match self {
            Self::ImageFit => "photo.png",
            Self::ImageZoom => "photo.png",
            Self::ImageTransparent => "transparent.png",
            Self::VideoPaused
            | Self::VideoPlaying
            | Self::VideoSeek
            | Self::VideoFullscreen
            | Self::MultipleTabs => "clip.avi",
            Self::NonMedia => "main.rs",
        }
    }
}

fn write_workspace() -> anyhow::Result<(tempfile::TempDir, PathBuf)> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().to_path_buf();
    std::fs::create_dir_all(root.join("assets"))?;
    std::fs::create_dir_all(root.join("src"))?;

    // A wide, opaque gradient photo.
    let mut photo = image::RgbaImage::new(960, 540);
    for (x, y, pixel) in photo.enumerate_pixels_mut() {
        let r = (20 + x * 120 / 959) as u8;
        let g = (60 + y * 120 / 539) as u8;
        let b = (200 - x * 90 / 959) as u8;
        *pixel = image::Rgba([r, g, b, 255]);
    }
    photo.save(root.join("assets").join("photo.png"))?;

    // A transparent PNG: the checkerboard must be visible through it.
    let mut transparent = image::RgbaImage::new(420, 300);
    for (x, y, pixel) in transparent.enumerate_pixels_mut() {
        let alpha = if (x / 28 + y / 28) % 2 == 0 { 0 } else { 90 };
        *pixel = image::Rgba([235, 90, 40, alpha]);
    }
    transparent.save(root.join("assets").join("transparent.png"))?;

    // A real MJPEG AVI the in-process decoder opens as a video.
    let mut frames = Vec::new();
    for index in 0..12u32 {
        let mut frame = image::RgbImage::new(640, 360);
        for (x, y, pixel) in frame.enumerate_pixels_mut() {
            let r = ((x * 255 / 639) as u32 + index * 18) as u8;
            let g = ((y * 255 / 359) as u32 + index * 9) as u8;
            let b = (80 + index * 14) as u8;
            *pixel = image::Rgb([r, g, b]);
        }
        let mut buffer = std::io::Cursor::new(Vec::new());
        frame.write_to(&mut buffer, image::ImageFormat::Jpeg)?;
        frames.push(buffer.into_inner());
    }
    std::fs::write(
        root.join("assets").join("clip.avi"),
        goble_app::preview::video::build_mjpeg_avi(640, 360, 12, &frames),
    )?;

    std::fs::write(
        root.join("src").join("main.rs"),
        "fn main() {\n    println!(\"non-media file tab unchanged\");\n}\n",
    )?;
    std::fs::write(root.join("README.md"), "# Media previews\n")?;
    Ok((dir, root))
}

fn seed(state: &mut UiState, scene: Scene, workspace: &Path) {
    state.show_workspace_choice = false;
    state.show_llm_key_banner = false;
    state.show_onboarding_tip = false;
    state.crons_open = false;
    state.sidebar_visible = true;
    state.sidebar_width = 250.0;
    state.side_panel_maximized = false;
    state.right_sidebar_open = true;
    state.set_active_pane_path(workspace.to_string_lossy().to_string());
    state.side_panel_anim = None;
    state.side_split_ratio = 0.57;
    state.conversations = vec![
        ConversationEntry::new("media-preview", "Native media previews", "1541–1545.", "now")
            .with_folder("Goble"),
    ];
    state.selected_id = Some("media-preview".to_string());
    let messages = vec![
        ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text("Preview the screenshot and the screen recording here.")],
        ),
        ChatMessage::from_markdown(
            ChatRole::Assistant,
            "Both open as native tabs in the side panel: the photo is decoded by `image`, the MJPEG AVI by the in-process video worker. No webview, no external player.",
        ),
    ];
    state.chat_messages = messages.clone().into();
    let pane = state.active_pane_id;
    state.pane_runtime.entry(pane).or_default().messages = messages.into();
    state.ensure_pane_controls();

    let image = workspace.join("assets").join("photo.png");
    let transparent = workspace.join("assets").join("transparent.png");
    let video = workspace.join("assets").join("clip.avi");
    match scene {
        Scene::ImageFit => {
            state.open_media_preview(image.to_string_lossy().to_string());
        }
        Scene::ImageZoom => {
            state.open_media_preview(image.to_string_lossy().to_string());
        }
        Scene::ImageTransparent => {
            state.open_media_preview(transparent.to_string_lossy().to_string());
        }
        Scene::VideoPaused | Scene::VideoPlaying | Scene::VideoSeek | Scene::VideoFullscreen => {
            state.open_media_preview(video.to_string_lossy().to_string());
        }
        Scene::MultipleTabs => {
            state.open_media_preview(image.to_string_lossy().to_string());
            state.open_media_preview(video.to_string_lossy().to_string());
            state.side_split_ratio = 0.60;
        }
        Scene::NonMedia => {
            state.open_file_tab(workspace.join("src").join("main.rs").to_string_lossy().to_string());
            state.side_file_tree_open = true;
            *state.side_file_tree_width.borrow_mut() = 210.0;
            state.active_side_tab = state
                .side_tabs
                .iter()
                .position(|tab| *tab == SideTabKind::FileTab)
                .unwrap_or(0);
        }
    }
    state.ensure_pane_controls();
}

fn wait_for(state: &std::rc::Rc<std::cell::RefCell<UiState>>, mut ready: impl FnMut(&UiState) -> bool) {
    for _ in 0..300 {
        {
            let mut state = state.borrow_mut();
            state.poll_previews();
            if ready(&state) {
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn main() -> anyhow::Result<()> {
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
    std::fs::create_dir_all(&out)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    let store_dir = tempfile::tempdir()?;
    let (_workspace_dir, workspace) = write_workspace()?;

    let scenes = [
        Scene::ImageFit,
        Scene::ImageZoom,
        Scene::ImageTransparent,
        Scene::VideoPaused,
        Scene::VideoPlaying,
        Scene::VideoSeek,
        Scene::VideoFullscreen,
        Scene::MultipleTabs,
        Scene::NonMedia,
    ];
    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        for scene in scenes {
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
            let state = view.state_rc();
            seed(&mut state.borrow_mut(), scene, &workspace);
            let mut root: Box<dyn Element> = Box::new(view);

            // First frame settles the window, the side panel and the file read;
            // then wait for the background image/video reader.
            let _ = raster::render_commands(&mut root, vec2f(WIDTH, HEIGHT), &app);
            if scene != Scene::NonMedia {
                wait_for(&state, |state| {
                    state.preview_tabs.iter().any(|tab| {
                        tab.data.borrow().image.is_some()
                            || tab.video_state.borrow().status
                                == goble_ui::elements::VideoStatus::Ready
                            || tab.data.borrow().image_error.is_some()
                    })
                });
            }

            match scene {
                Scene::ImageZoom => {
                    if let Some(tab) = state.borrow().preview_tabs.first() {
                        tab.image_state.borrow_mut().zoom_by(2.0);
                        tab.image_state.borrow_mut().pan = vec2f(-70.0, -30.0);
                    }
                }
                Scene::VideoPlaying => {
                    let id = state.borrow().preview_tabs.first().map(|tab| tab.id);
                    if let Some(id) = id {
                        state
                            .borrow_mut()
                            .apply_media_preview_action(MediaPreviewAction::TogglePlay(id));
                        std::thread::sleep(Duration::from_millis(220));
                        {
                            let mut state = state.borrow_mut();
                            state.poll_previews();
                        }
                    }
                }
                Scene::VideoSeek => {
                    let id = state.borrow().preview_tabs.first().map(|tab| tab.id);
                    if let Some(id) = id {
                        state
                            .borrow_mut()
                            .apply_media_preview_action(MediaPreviewAction::Seek(id, 0.45));
                        std::thread::sleep(Duration::from_millis(80));
                        {
                            let mut state = state.borrow_mut();
                            state.poll_previews();
                        }
                    }
                }
                Scene::VideoFullscreen => {
                    state.borrow_mut().side_panel_maximized = true;
                    if let Some(tab) = state.borrow().preview_tabs.first() {
                        tab.video_state.borrow_mut().fullscreen = true;
                    }
                }
                _ => {}
            }

            let path = out.join(format!("preview-{}-{label}.png", scene.name()));
            let _ = raster::render_element_to_png(
                &assets, &app, &mut root, WIDTH, HEIGHT, 2.0, None, &path,
            )?;
            println!("wrote {}", path.display());
        }
    }
    Ok(())
}
