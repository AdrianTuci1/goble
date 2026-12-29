//! The native photo and video preview surfaces in the side panel.
//!
//! Both are file-like tabs: the chrome owns the chip, the breadcrumb/path row
//! and the context menu, and this module draws the body under them. An image is
//! the `goble-ui` native `ImagePreview` (fit / 1:1 / zoom / pan, checkerboard
//! for transparency); a video is the `VideoCanvas` plus a transport bar wired to
//! the app's in-process decoder worker. Nothing here embeds a webview or opens
//! the OS player.
//!
//! Decoding and playback run off the UI thread (`state::ui_state::preview` and
//! `preview::video`). The elements only read the latest shared state and send
//! [`MediaPreviewAction`]s back.

use std::cell::RefCell;
use std::rc::Rc;

use goble_ui::elements::{
    AppContext, Container, CrossAxisAlignment, EdgeInsets, Element, Empty, Expanded, Fill, Flex,
    Icon, ImagePreview, KeyHandler, MainAxisSize, SettingsSlider, Spacer, Text, Tooltip,
    TooltipPosition, TopbarButton, VideoCanvas, VideoPlaybackState, VideoSeekBar, VideoStatus,
};
use goble_ui::platform::text_atlas::FontWeight;
use goble_ui::theme::{ColorToken, SpacingToken};

use crate::state::{MediaPreviewAction, PreviewTabSnapshot};

use super::{UiActions, UiSnapshot};

/// The transport row's height and button box. They match the File topbar's
/// 24 pt controls so the preview reads as the same panel, not a media app.
const TRANSPORT_BUTTON: f32 = 24.0;
const TRANSPORT_ICON: f32 = 14.0;

/// Build the active preview's body. `None` when the id names no open record.
pub fn build_preview_surface(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
    kind: crate::state::PreviewKind,
    id: u32,
) -> Option<Box<dyn Element>> {
    let tab = state.preview_tabs.iter().find(|tab| tab.id == id)?;
    let body = match kind {
        crate::state::PreviewKind::Image => image_surface(app, tab),
        crate::state::PreviewKind::Video => video_surface(app, tab, actions),
    };
    let on_action = actions.on_media_preview.clone();
    let key_id = id;
    let keys = KeyHandler::new(body, move |key, modifiers| {
        if modifiers.command || modifiers.ctrl || modifiers.alt {
            return false;
        }
        let action = match key {
            " " => MediaPreviewAction::TogglePlay(key_id),
            "ArrowLeft" => MediaPreviewAction::SeekBy(key_id, -5.0),
            "ArrowRight" => MediaPreviewAction::SeekBy(key_id, 5.0),
            "ArrowUp" => MediaPreviewAction::AdjustVolume(key_id, 0.1),
            "ArrowDown" => MediaPreviewAction::AdjustVolume(key_id, -0.1),
            "m" | "M" => MediaPreviewAction::ToggleMute(key_id),
            "l" | "L" => MediaPreviewAction::ToggleLoop(key_id),
            "f" | "F" => MediaPreviewAction::ToggleFullscreen,
            "0" => MediaPreviewAction::Fit(key_id),
            "1" => MediaPreviewAction::OneToOne(key_id),
            "+" | "=" => MediaPreviewAction::ZoomBy(key_id, 1.25),
            "-" | "_" => MediaPreviewAction::ZoomBy(key_id, 0.8),
            _ => return false,
        };
        (on_action.borrow_mut())(action);
        true
    });
    Some(Box::new(keys))
}

/// The preview topbar's trailing controls. The image surface gets fit / 1:1 /
/// zoom; both media types keep the file kebab, which opens the same path menu
/// the File tab and tree rows use.
pub fn build_preview_controls(
    app: &AppContext,
    actions: &UiActions,
    tab: &PreviewTabSnapshot,
) -> Box<dyn Element> {
    let on_action = actions.on_media_preview.clone();
    let mut row = Flex::row()
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(2.0);
    if tab.kind == crate::state::PreviewKind::Image {
        let state = tab.image_state.borrow();
        let fit = state.is_fit();
        let one_to_one = state.is_one_to_one();
        drop(state);
        let fit_action = on_action.clone();
        let fit_id = tab.id;
        row = row.with_child(transport_button(
            app,
            "maximize-01",
            "Fit to panel (0)",
            fit,
            false,
            move || (fit_action.borrow_mut())(MediaPreviewAction::Fit(fit_id)),
        ));
        let actual_action = on_action.clone();
        let actual_id = tab.id;
        row = row.with_child(
            Tooltip::new(
                TopbarButton::new(
                    Text::new("1:1")
                        .with_font_size(10.5)
                        .with_weight(FontWeight::Medium)
                        .with_theme_color(ColorToken::Text, app)
                        .finish(),
                )
                .with_size(TRANSPORT_BUTTON)
                .with_corner_radius(6.0)
                .with_active(one_to_one)
                .with_on_click(move || {
                    (actual_action.borrow_mut())(MediaPreviewAction::OneToOne(actual_id))
                })
                .finish(),
                "Actual size (1)",
            )
            .with_position(TooltipPosition::Below)
            .finish(),
        );
        let zoom_out_action = on_action.clone();
        let zoom_out_id = tab.id;
        row = row.with_child(transport_button(
            app,
            "zoom-out",
            "Zoom out (-)",
            false,
            false,
            move || (zoom_out_action.borrow_mut())(MediaPreviewAction::ZoomBy(zoom_out_id, 0.8)),
        ));
        let zoom_in_action = on_action.clone();
        let zoom_in_id = tab.id;
        row = row.with_child(transport_button(
            app,
            "zoom-in",
            "Zoom in (+)",
            false,
            false,
            move || (zoom_in_action.borrow_mut())(MediaPreviewAction::ZoomBy(zoom_in_id, 1.25)),
        ));
    }
    // The kebab is the clickable twin of the chip's / path row's secondary
    // press: both open the shared file menu (Copy path, reveal, open, …).
    let on_menu = actions.on_file_menu.clone();
    let path = tab.path.clone();
    let menu_path = path.clone();
    let window = app.window_size();
    let kebab = TopbarButton::new(
        Icon::new("dots-vertical")
            .with_size(TRANSPORT_ICON)
            .with_theme_color(ColorToken::Text, app)
            .finish(),
    )
    .with_size(TRANSPORT_BUTTON)
    .with_corner_radius(6.0)
    .with_on_click(move || {
        let at = window
            .map(|size| goble_ui::vec2f((size.x - 44.0).max(0.0), 94.0))
            .unwrap_or_else(goble_ui::Vector2F::zero);
        (on_menu.borrow_mut())(menu_path.clone(), path.clone(), at);
    })
    .finish();
    row.with_child(kebab).finish()
}

/// A short byte count for the metadata strip (1.4 MB, 820 B).
fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}


fn image_surface(app: &AppContext, tab: &PreviewTabSnapshot) -> Box<dyn Element> {
    let data = tab.data.borrow();
    let body: Box<dyn Element> = if let Some(decoded) = data.image.clone() {
        ImagePreview::new(decoded, Rc::clone(&tab.image_state), app).finish()
    } else if let Some(error) = &data.image_error {
        let detail = data
            .remote_error
            .clone()
            .unwrap_or_else(|| error.to_string());
        placeholder(
            app,
            "image",
            "This image cannot be previewed",
            &detail,
        )
    } else {
        placeholder(app, "image", "Loading image…", "Decoding the picture off the UI thread.")
    };
    let metadata = match &data.image {
        Some(decoded) => format!(
            "{} × {} · {} · {}",
            decoded.width,
            decoded.height,
            data.format,
            format_bytes(data.bytes)
        ),
        None => format!("{} · {}", data.format, format_bytes(data.bytes)),
    };
    drop(data);
    let footer = metadata_strip(app, &metadata);
    Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(Expanded::new(body).finish())
        .with_child(footer)
        .finish()
}

fn video_surface(
    app: &AppContext,
    tab: &PreviewTabSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    let video = Rc::clone(&tab.video_state);
    let status = video.borrow().status.clone();
    let body: Box<dyn Element> = if status == VideoStatus::Ready {
        VideoCanvas::new(Rc::clone(&video)).finish()
    } else {
        let (title, detail) = match &status {
            VideoStatus::Loading => (
                "Loading video…".to_string(),
                "Reading the container and decoding the poster frame.".to_string(),
            ),
            VideoStatus::Missing => (
                "This video cannot be previewed".to_string(),
                "The file is missing.".to_string(),
            ),
            VideoStatus::Unsupported(reason) => (
                "This video cannot be previewed".to_string(),
                reason.clone(),
            ),
            VideoStatus::Error(error) => (
                "This video cannot be previewed".to_string(),
                error.clone(),
            ),
            VideoStatus::Ready => (String::new(), String::new()),
        };
        placeholder(app, "video", &title, &detail)
    };
    let transport = transport_bar(app, &tab.video_state, actions, tab.id);
    Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(Expanded::new(body).finish())
        .with_child(transport)
        .finish()
}

fn transport_bar(
    app: &AppContext,
    video: &Rc<RefCell<VideoPlaybackState>>,
    actions: &UiActions,
    id: u32,
) -> Box<dyn Element> {
    let state = video.borrow();
    let ready = state.status == VideoStatus::Ready;
    let playing = state.playing;
    let position = goble_ui::elements::format_media_time(state.position);
    let duration = goble_ui::elements::format_media_time(state.duration);
    let muted = state.muted;
    let volume = state.volume;
    let looping = state.looping;
    drop(state);
    let on_action = actions.on_media_preview.clone();
    let play_action = on_action.clone();
    let seek_action = on_action.clone();
    let mute_action = on_action.clone();
    let volume_action = on_action.clone();
    let loop_action = on_action.clone();
    let expand_action = on_action.clone();
    let fullscreen_action = on_action;

    let play = transport_button(
        app,
        if playing { "pause" } else { "play" },
        if playing { "Pause (Space)" } else { "Play (Space)" },
        playing,
        !ready,
        move || (play_action.borrow_mut())(MediaPreviewAction::TogglePlay(id)),
    );
    let seek = VideoSeekBar::new(
        Rc::clone(video),
        move |position| (seek_action.borrow_mut())(MediaPreviewAction::Seek(id, position)),
    )
    .finish();
    let mute = transport_button(
        app,
        if muted { "volume-x" } else { "volume" },
        if muted { "Unmute (M)" } else { "Mute (M)" },
        muted,
        !ready,
        move || (mute_action.borrow_mut())(MediaPreviewAction::ToggleMute(id)),
    );
    let volume_slider = SettingsSlider::new(volume, 0.0, 1.0)
        .with_width(64.0)
        .with_disabled(!ready)
        .with_on_change(move |volume| {
            (volume_action.borrow_mut())(MediaPreviewAction::SetVolume(id, volume))
        })
        .finish();
    let loop_button = transport_button(
        app,
        "repeat",
        if looping { "Loop on" } else { "Loop off" },
        looping,
        !ready,
        move || (loop_action.borrow_mut())(MediaPreviewAction::ToggleLoop(id)),
    );
    let expand = transport_button(
        app,
        "maximize-01",
        "Expand side panel",
        false,
        false,
        move || (expand_action.borrow_mut())(MediaPreviewAction::ToggleExpand),
    );
    let fullscreen = transport_button(
        app,
        "fullscreen-enter",
        "Fullscreen (F)",
        false,
        false,
        move || (fullscreen_action.borrow_mut())(MediaPreviewAction::ToggleFullscreen),
    );

    let first_row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(4.0)
        .with_child(play)
        .with_child(
            Text::new(position)
                .with_font_size(11.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .with_child(Expanded::new(seek).finish())
        .with_child(
            Text::new(duration)
                .with_font_size(11.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .finish();
    let second_row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(4.0)
        .with_child(mute)
        .with_child(volume_slider)
        .with_child(loop_button)
        .with_child(Expanded::new(Box::new(Spacer::new())).finish())
        .with_child(expand)
        .with_child(fullscreen)
        .finish();
    Container::new(
        Flex::column()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(1.0)
            .with_child(first_row)
            .with_child(second_row)
            .finish(),
    )
    .with_padding(EdgeInsets::new(8.0, 4.0, 8.0, 4.0))
    .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
    .finish()
}

fn transport_button(
    app: &AppContext,
    icon: &'static str,
    tooltip: &'static str,
    active: bool,
    disabled: bool,
    on_click: impl FnMut() + 'static,
) -> Box<dyn Element> {
    Tooltip::new(
        TopbarButton::new(
            Icon::new(icon)
                .with_size(TRANSPORT_ICON)
                .with_theme_color(if disabled {
                    ColorToken::Muted
                } else {
                    ColorToken::Text
                }, app)
                .finish(),
        )
        .with_size(TRANSPORT_BUTTON)
        .with_corner_radius(6.0)
        .with_active(active)
        .with_disabled(disabled)
        .with_on_click(on_click)
        .finish(),
        tooltip,
    )
    .with_position(TooltipPosition::Above)
    .finish()
}

fn metadata_strip(app: &AppContext, text: &str) -> Box<dyn Element> {
    let sm = app.theme.spacing_px(SpacingToken::Sm);
    Container::new(
        Text::new(text)
            .with_font_size(10.5)
            .with_weight(FontWeight::Regular)
            .with_theme_color(ColorToken::Muted, app)
            .with_max_lines(1)
            .finish(),
    )
    .with_padding(EdgeInsets::new(sm, 3.0, sm, 4.0))
    .with_background(Fill::Solid(app.theme.color(ColorToken::ContentBg)))
    .finish()
}

fn placeholder(
    app: &AppContext,
    icon: &'static str,
    title: &str,
    detail: &str,
) -> Box<dyn Element> {
    let sm = app.theme.spacing_px(SpacingToken::Sm);
    let md = app.theme.spacing_px(SpacingToken::Md);
    Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(goble_ui::elements::MainAxisAlignment::Center)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(sm)
        .with_child(
            Icon::new(icon)
                .with_size(28.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .with_child(
            Text::new(title)
                .with_font_size(13.0)
                .with_weight(FontWeight::Medium)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        )
        .with_child(
            Container::new(
                Text::new(detail.to_string())
                    .with_font_size(11.5)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_padding(EdgeInsets::new(md * 2.0, 0.0, md * 2.0, 0.0))
            .finish(),
        )
        .with_child(Empty::new().with_size(goble_ui::vec2f(0.0, sm)).finish())
        .finish()
}
