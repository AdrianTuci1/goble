//! Native photo/video preview tabs: routing, one-tab-per-path, image
//! fit/zoom/transparency, video transport and decoder lifetime.

use std::cell::RefCell;
use std::sync::Arc;
use std::time::Duration;

use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{
    AppContext, Element, ImagePreview, LayoutContext, PaintContext, SizeConstraint, VideoStatus,
};
use goble_ui::geometry::{vec2f, Vector2F};
use goble_ui::render::{RenderCommand, Renderer};
use goble_ui::theme::Theme;

use crate::root_view::RootView;
use crate::state::{MediaPreviewAction, PreviewKind, SideTabKind, UiState};

fn png(colour: image::Rgba<u8>, width: u32, height: u32) -> Vec<u8> {
    let mut buffer = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(width, height, colour)
        .write_to(&mut buffer, image::ImageFormat::Png)
        .expect("encode png");
    buffer.into_inner()
}

fn write_png(dir: &std::path::Path, name: &str, size: (u32, u32), pixel: [u8; 4]) -> String {
    let path = dir.join(name);
    std::fs::write(
        &path,
        png(
            image::Rgba(pixel),
            size.0,
            size.1,
        ),
    )
    .expect("write png");
    path.to_string_lossy().to_string()
}

fn jpeg(colour: [u8; 3], width: u32, height: u32) -> Vec<u8> {
    let mut buffer = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        width,
        height,
        image::Rgba([colour[0], colour[1], colour[2], 255]),
    ))
    .to_rgb8()
    .write_to(&mut buffer, image::ImageFormat::Jpeg)
        .expect("encode jpeg");
    buffer.into_inner()
}

fn write_avi(dir: &std::path::Path, name: &str, colours: &[[u8; 3]]) -> String {
    let frames: Vec<Vec<u8>> = colours
        .iter()
        .map(|colour| jpeg(*colour, 32, 18))
        .collect();
    let path = dir.join(name);
    std::fs::write(
        &path,
        crate::preview::video::build_mjpeg_avi(32, 18, 10, &frames),
    )
    .expect("write avi");
    path.to_string_lossy().to_string()
}

fn wait_for(state: &mut UiState, mut ready: impl FnMut(&UiState) -> bool) -> bool {
    for _ in 0..300 {
        state.poll_previews();
        if ready(state) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

#[test]
fn an_image_or_video_opens_a_preview_tab_and_the_same_path_reactivates_it() {
    let dir = tempfile::tempdir().expect("temp dir");
    let image = write_png(dir.path(), "shot.png", (40, 20), [30, 90, 200, 255]);
    let mut state = UiState::mock();
    let initial_tabs = state.side_tabs.clone();

    assert!(state.open_media_preview(image.clone()));
    assert_eq!(state.preview_tabs.len(), 1);
    assert_eq!(state.preview_tabs[0].kind, PreviewKind::Image);
    assert_eq!(state.active_preview_tab().map(|tab| tab.id), Some(1));
    assert!(matches!(
        state.active_side_tab_kind(),
        SideTabKind::ImagePreview(1)
    ));
    assert_eq!(
        state.side_tabs.len(),
        initial_tabs.len() + 1,
        "one chip is added"
    );

    // The same path reactivates the existing chip instead of adding a second
    // tab or a second decoder.
    let active = state.active_side_tab;
    assert!(state.open_media_preview(image.clone()));
    assert_eq!(state.preview_tabs.len(), 1);
    assert_eq!(state.active_side_tab, active);
    assert_eq!(state.preview_next_id, 2);
}

#[test]
fn different_media_open_separate_tabs_and_closing_drops_the_decoder() {
    let dir = tempfile::tempdir().expect("temp dir");
    let first = write_png(dir.path(), "one.png", (20, 20), [255, 0, 0, 255]);
    let second = write_png(dir.path(), "two.png", (20, 20), [0, 255, 0, 255]);
    let mut state = UiState::mock();
    state.open_media_preview(first);
    state.open_media_preview(second);
    assert_eq!(state.preview_tabs.len(), 2);
    assert_eq!(state.side_tabs.iter().filter(|tab| tab.is_preview()).count(), 2);

    let active_id = state.active_preview_tab().expect("active preview").id;
    let index = state
        .side_tabs
        .iter()
        .position(|tab| tab.preview_id() == Some(active_id))
        .expect("chip");
    state.close_side_tab(index);
    assert_eq!(state.preview_tabs.len(), 1);
    assert!(state
        .side_tabs
        .iter()
        .all(|tab| tab.preview_id() != Some(active_id)));
}

#[test]
fn a_non_media_file_keeps_the_ordinary_file_tab() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("notes.rs");
    std::fs::write(&path, "fn main() {}\n").expect("write");
    let path = path.to_string_lossy().to_string();
    let mut state = UiState::mock();
    state.open_file_side(path.clone());
    assert!(state.preview_tabs.is_empty());
    assert!(state.side_tabs.contains(&SideTabKind::Files));
    assert_eq!(state.side_file.as_deref(), Some(path.as_str()));
}

#[test]
fn the_image_viewer_fits_and_then_draws_at_one_to_one() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = write_png(dir.path(), "wide.png", (400, 100), [10, 20, 30, 255]);
    let app = AppContext::default();
    let decoded = Arc::new(goble_ui::elements::decode_image_path(&path).expect("decode"));
    let shared = std::rc::Rc::new(RefCell::new(
        goble_ui::elements::ImagePreviewState::default(),
    ));
    let mut view = ImagePreview::new(decoded, std::rc::Rc::clone(&shared), &app);
    let _ = view.layout(
        SizeConstraint::loose(vec2f(200.0, 200.0)),
        &mut LayoutContext::default(),
        &app,
    );
    let mut ctx = PaintContext::default();
    view.paint(vec2f(0.0, 0.0), &mut ctx, &app);
    let fitted = ctx
        .renderer
        .unwrap()
        .commands()
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawImage { rect, .. } => Some(*rect),
            _ => None,
        })
        .expect("the fitted image draws");
    assert!((fitted.width() - 200.0).abs() < 0.5);
    assert!((fitted.height() - 50.0).abs() < 0.5);

    shared.borrow_mut().one_to_one();
    let mut view = ImagePreview::new(
        Arc::new(goble_ui::elements::decode_image_path(&path).expect("decode")),
        std::rc::Rc::clone(&shared),
        &app,
    );
    let _ = view.layout(
        SizeConstraint::loose(vec2f(200.0, 200.0)),
        &mut LayoutContext::default(),
        &app,
    );
    let mut ctx = PaintContext::default();
    view.paint(vec2f(0.0, 0.0), &mut ctx, &app);
    let native = ctx
        .renderer
        .unwrap()
        .commands()
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawImage { rect, .. } => Some(*rect),
            _ => None,
        })
        .expect("the native image draws");
    assert!((native.width() - 400.0).abs() < 0.5);
    assert!((native.height() - 100.0).abs() < 0.5);
}

#[test]
fn a_transparent_image_paints_the_checkerboard_and_an_opaque_one_does_not() {
    let dir = tempfile::tempdir().expect("temp dir");
    let clear = write_png(dir.path(), "clear.png", (20, 20), [0, 0, 0, 0]);
    let opaque = write_png(dir.path(), "opaque.png", (20, 20), [0, 0, 0, 255]);
    let app = AppContext::default();
    let count = |path: &str| {
        let decoded = Arc::new(goble_ui::elements::decode_image_path(path).expect("decode"));
        assert_eq!(
            decoded.has_alpha,
            path.ends_with("clear.png"),
            "alpha is detected from the pixels, not the extension"
        );
        let mut view = ImagePreview::new(
            decoded,
            std::rc::Rc::new(RefCell::new(
                goble_ui::elements::ImagePreviewState::default(),
            )),
            &app,
        );
        let _ = view.layout(
            SizeConstraint::loose(vec2f(100.0, 100.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = PaintContext::default();
        view.paint(vec2f(0.0, 0.0), &mut ctx, &app);
        ctx.renderer
            .unwrap()
            .commands()
            .iter()
            .filter(|command| matches!(command, RenderCommand::FillRect { .. }))
            .count()
    };
    assert!(count(&clear) > 40, "the transparent image gets a checkerboard");
    assert_eq!(count(&opaque), 1, "an opaque image gets only its background");
}

#[test]
fn the_image_zoom_and_pan_are_shared_state() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = write_png(dir.path(), "zoom.png", (400, 400), [10, 20, 30, 255]);
    let app = AppContext::default();
    let state = std::rc::Rc::new(RefCell::new(
        goble_ui::elements::ImagePreviewState::default(),
    ));
    let mut view = ImagePreview::new(
        Arc::new(goble_ui::elements::decode_image_path(&path).expect("decode")),
        std::rc::Rc::clone(&state),
        &app,
    );
    let _ = view.layout(
        SizeConstraint::loose(vec2f(200.0, 200.0)),
        &mut LayoutContext::default(),
        &app,
    );
    assert!((state.borrow().last_scale - 0.5).abs() < 0.001);
    state.borrow_mut().zoom_by(2.0);
    assert_eq!(state.borrow().mode, goble_ui::elements::ImageFitMode::Custom);
    assert!((state.borrow().zoom - 1.0).abs() < 0.001);
    state.borrow_mut().fit();
    assert!(state.borrow().is_fit());
}

#[test]
fn a_transparent_image_tab_reports_dimensions_and_size_metadata() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = write_png(dir.path(), "meta.png", (64, 32), [1, 2, 3, 0]);
    let mut state = UiState::mock();
    state.open_media_preview(path);
    assert!(
        wait_for(&mut state, |state| {
            state
                .preview_tabs
                .first()
                .is_some_and(|tab| tab.data.borrow().image.is_some())
        }),
        "the background image decode lands"
    );
    let tab = &state.preview_tabs[0];
    let data = tab.data.borrow();
    let image = data.image.as_ref().expect("decoded");
    assert_eq!((image.width, image.height), (64, 32));
    assert!(image.has_alpha);
    assert!(data.bytes > 0);
    assert_eq!(data.format, "PNG");
}

#[test]
fn a_missing_image_reports_the_missing_state_instead_of_a_blank_tab() {
    let mut state = UiState::mock();
    state.open_media_preview("/definitely/not/here/photo.png".to_string());
    assert!(
        wait_for(&mut state, |state| {
            state.preview_tabs.first().is_some_and(|tab| {
                tab.data.borrow().image_error == Some(goble_ui::elements::ImageDecodeError::Missing)
            })
        }),
        "the decode worker reports the missing file"
    );
}

#[test]
fn a_video_tab_opens_on_its_poster_and_plays_seeks_and_loops() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = write_avi(
        dir.path(),
        "clip.avi",
        &[[220, 20, 20], [20, 220, 20], [20, 20, 220], [220, 220, 20]],
    );
    let mut state = UiState::mock();
    state.open_media_preview(path);
    assert!(
        wait_for(&mut state, |state| {
            state
                .preview_tabs
                .first()
                .is_some_and(|tab| tab.video_state.borrow().status == VideoStatus::Ready)
        }),
        "the in-process AVI probe and poster decode land"
    );
    let id = state.preview_tabs[0].id;
    {
        let tab = &state.preview_tabs[0];
        let video = tab.video_state.borrow();
        assert!(!video.playing, "a preview opens paused");
        assert!(video.duration > 0.0);
        assert!(video.frame.is_some(), "the first frame is the poster");
        assert_eq!((video.width, video.height), (32, 18));
        assert_eq!(video.frame_count, 4);
    }

    state.apply_media_preview_action(MediaPreviewAction::TogglePlay(id));
    assert!(state.preview_tabs[0].video_state.borrow().playing);
    assert!(
        wait_for(&mut state, |state| {
            state.preview_tabs.first().is_some_and(|tab| {
                let video = tab.video_state.borrow();
                video.position > 0.0 && video.frame_index >= 1
            })
        }),
        "the decoder delivers the next frame while playing"
    );

    state.apply_media_preview_action(MediaPreviewAction::Seek(id, 0.2));
    assert!((state.preview_tabs[0].video_state.borrow().position - 0.2).abs() < 0.001);
    assert!(
        wait_for(&mut state, |state| {
            state.preview_tabs.first().is_some_and(|tab| {
                let video = tab.video_state.borrow();
                (video.position - 0.2).abs() < 0.001 && video.frame_index == 2
            })
        }),
        "seek decodes the frame at the target time"
    );

    state.apply_media_preview_action(MediaPreviewAction::ToggleLoop(id));
    assert!(state.preview_tabs[0].video_state.borrow().looping);
    state.apply_media_preview_action(MediaPreviewAction::ToggleMute(id));
    assert!(state.preview_tabs[0].video_state.borrow().muted);
    state.apply_media_preview_action(MediaPreviewAction::AdjustVolume(id, -0.4));
    let video = state.preview_tabs[0].video_state.borrow();
    assert!((video.volume - 0.6).abs() < 0.001);
    assert!(!video.muted, "raising the level clears mute");
    assert!((video.effective_volume() - 0.6).abs() < 0.001);
    drop(video);

    // Close: the tab and its decoder record both go.
    let index = state
        .side_tabs
        .iter()
        .position(|tab| tab.preview_id() == Some(id))
        .expect("video chip");
    state.close_side_tab(index);
    assert!(state.preview_tabs.is_empty());
}

#[test]
fn an_unsupported_video_container_keeps_the_tab_and_reports_why() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("movie.mp4");
    std::fs::write(&path, b"not an avi container at all").expect("write");
    let mut state = UiState::mock();
    state.open_media_preview(path.to_string_lossy().to_string());
    assert!(
        wait_for(&mut state, |state| {
            state.preview_tabs.first().is_some_and(|tab| {
                matches!(tab.video_state.borrow().status, VideoStatus::Unsupported(_))
            })
        }),
        "an unsupported container reports its state"
    );
    assert_eq!(state.preview_tabs.len(), 1, "the tab still exists");
    assert_eq!(
        state.active_side_tab_kind(),
        SideTabKind::VideoPreview(state.preview_tabs[0].id)
    );
}

#[test]
fn preview_chips_are_typed_icons_and_the_tab_kind_names_them() {
    assert_eq!(SideTabKind::ImagePreview(7).title(), "Image");
    assert_eq!(SideTabKind::ImagePreview(7).icon(), "image");
    assert_eq!(SideTabKind::VideoPreview(7).title(), "Video");
    assert_eq!(SideTabKind::VideoPreview(7).icon(), "video");
    assert_eq!(SideTabKind::ImagePreview(7).preview_id(), Some(7));
    assert!(!SideTabKind::FileTab.is_preview());
}

/// The native image preview is a product side-panel tab, not an isolated
/// widget mock: mounting the real [`RootView`] must draw the image surface
/// inside the real sidebar, tab strip and panel topbar.
#[test]
fn an_image_preview_renders_inside_the_real_root_view() {
    let dir = tempfile::tempdir().expect("temp dir");
    let image = write_png(dir.path(), "shot.png", (64, 40), [20, 120, 240, 255]);
    let store_dir = tempfile::tempdir().expect("temp thread-store dir");
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory().expect("in-memory store"),
        ThreadStore::new(store_dir.path()).expect("thread store"),
    ));
    let app = AppContext::default();
    let view = RootView::new(&app, &desktop, None);
    let state = view.state_rc();
    {
        let mut state = state.borrow_mut();
        state.show_workspace_choice = false;
        state.show_llm_key_banner = false;
        state.show_onboarding_tip = false;
        state.sidebar_visible = true;
        state.right_sidebar_open = true;
        state.set_active_pane_path(dir.path().to_string_lossy().to_string());
        state.open_media_preview(image);
        state.ensure_pane_controls();
    }
    assert!(
        wait_for(&mut state.borrow_mut(), |state| {
            state
                .preview_tabs
                .first()
                .is_some_and(|tab| tab.data.borrow().image.is_some())
        }),
        "the real image decoder finishes"
    );

    let size = vec2f(1380.0, 920.0);
    let mut root: Box<dyn Element> = Box::new(view);
    let _ = root.layout(
        SizeConstraint::loose(size),
        &mut LayoutContext::default(),
        &app,
    );
    let mut ctx = PaintContext::new(Renderer::new());
    root.paint(Vector2F::zero(), &mut ctx, &app);
    let commands = ctx
        .renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default();

    let text = |needle: &str| {
        commands.iter().any(
            |command| matches!(command, RenderCommand::DrawText { text, .. } if text == needle),
        )
    };
    assert!(text("New conversation"), "the real sidebar draws");
    assert!(text("shot.png"), "the real side tab chip draws");
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. }
                if text.starts_with("64 × 40") && text.contains("PNG")
        )),
        "the image surface's real metadata strip draws"
    );
    assert!(
        commands
            .iter()
            .any(|command| matches!(command, RenderCommand::DrawImage { .. })),
        "the decoded image is painted"
    );
}
