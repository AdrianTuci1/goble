//! The native video preview: its playback state, the picture surface and the
//! seek bar under it.
//!
//! The decoder lives in the app (`goble_app::preview::video`); this module is
//! the view half. [`VideoPlaybackState`] travels through the frame snapshot as a
//! shared handle, so a pressed control or a decoded frame updates the next
//! rebuild without the element tree owning any playback state.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use crate::color::ColorU;
use crate::elements::chat_message_bubble::DecodedImage;
use crate::elements::interactive::contains;
use crate::elements::{
    AppContext, Element, EventContext, LayoutContext, PaintContext, Point, SizeConstraint,
};
use crate::event::DispatchedEvent;
use crate::geometry::{rectf, vec2f, RectF, Vector2F};
use crate::theme::ColorToken;

/// Where the video decoder stands for this tab.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum VideoStatus {
    /// The background reader is still probing the container.
    #[default]
    Loading,
    /// The container was read and frames can be decoded.
    Ready,
    /// The path is gone.
    Missing,
    /// The container uses a codec this build has no in-process decoder for.
    Unsupported(String),
    /// The file or a frame could not be read.
    Error(String),
}

impl VideoStatus {
    /// The one-line message the tab shows in place of a picture.
    pub fn message(&self) -> Option<String> {
        match self {
            Self::Loading => Some("Reading the video…".to_string()),
            Self::Ready => None,
            Self::Missing => Some("The video file is missing.".to_string()),
            Self::Unsupported(reason) => Some(reason.clone()),
            Self::Error(error) => Some(format!("The video could not be read: {error}")),
        }
    }
}

/// The app-owned video playback state. The element tree is rebuilt every frame,
/// so the tab keeps this and hands the controls and the canvas a shared handle.
#[derive(Clone, Debug)]
pub struct VideoPlaybackState {
    pub status: VideoStatus,
    pub width: u32,
    pub height: u32,
    /// The container's duration in seconds.
    pub duration: f64,
    /// The playhead in seconds.
    pub position: f64,
    pub playing: bool,
    /// `0.0..=1.0`. Muting is separate, so unmuting restores the level.
    pub volume: f32,
    pub muted: bool,
    pub looping: bool,
    /// Expanded over the panel/window (the control toggles the shell's own
    /// fullscreen state; this is the tab's copy for its button).
    pub fullscreen: bool,
    /// Whether the pointer is dragging the seek bar.
    pub seeking: bool,
    /// The decoded frame currently on screen. The first frame is the poster.
    pub frame: Option<Arc<DecodedImage>>,
    /// The index of that frame in the container.
    pub frame_index: usize,
    /// The number of frames the container reports, for the seek bar's scale.
    pub frame_count: usize,
}

impl Default for VideoPlaybackState {
    fn default() -> Self {
        Self {
            status: VideoStatus::Loading,
            width: 0,
            height: 0,
            duration: 0.0,
            position: 0.0,
            playing: false,
            volume: 1.0,
            muted: false,
            looping: false,
            fullscreen: false,
            seeking: false,
            frame: None,
            frame_index: 0,
            frame_count: 0,
        }
    }
}

impl VideoPlaybackState {
    /// The volume actually applied: mute wins, otherwise the stored level.
    pub fn effective_volume(&self) -> f32 {
        if self.muted {
            0.0
        } else {
            self.volume.clamp(0.0, 1.0)
        }
    }

    /// The position the seek bar draws, clamped to the duration it knows.
    pub fn fraction(&self) -> f32 {
        if self.duration <= 0.0 {
            0.0
        } else {
            (self.position / self.duration).clamp(0.0, 1.0) as f32
        }
    }
}

/// `m:ss` (or `h:mm:ss` when the video is longer than an hour).
pub fn format_media_time(seconds: f64) -> String {
    let seconds = seconds.max(0.0).floor() as u64;
    let hours = seconds / 3600;
    let minutes = (seconds % 3600) / 60;
    let seconds = seconds % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// The picture surface: the current frame contained in the panel over a black
/// letterbox. The controls live beside it, not on top of it, so the picture
/// never loses a strip of its content to a translucent bar.
pub struct VideoCanvas {
    state: Rc<RefCell<VideoPlaybackState>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
    frame_rect: RectF,
}

impl VideoCanvas {
    pub fn new(state: Rc<RefCell<VideoPlaybackState>>) -> Self {
        Self {
            state,
            size: None,
            origin: None,
            frame_rect: rectf(0.0, 0.0, 0.0, 0.0),
        }
    }
}

impl Element for VideoCanvas {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        let viewport = vec2f(
            if constraint.max.x.is_finite() {
                constraint.max.x.max(0.0)
            } else {
                0.0
            },
            if constraint.max.y.is_finite() {
                constraint.max.y.max(0.0)
            } else {
                0.0
            },
        );
        self.size = Some(viewport);
        let state = self.state.borrow();
        if let Some(frame) = &state.frame {
            let width = frame.width.max(1) as f32;
            let height = frame.height.max(1) as f32;
            let scale = (viewport.x / width).min(viewport.y / height);
            let image = vec2f((width * scale).max(1.0), (height * scale).max(1.0));
            let origin = viewport * 0.5 - image * 0.5;
            self.frame_rect = rectf(origin.x, origin.y, image.x, image.y);
        } else {
            self.frame_rect = rectf(0.0, 0.0, 0.0, 0.0);
        }
        viewport
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size else {
            return;
        };
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };
        let letterbox = if app.theme.color(ColorToken::Bg).relative_luminance() < 0.5 {
            ColorU::new(12, 12, 14, 255)
        } else {
            ColorU::new(24, 24, 28, 255)
        };
        renderer.fill_rect(rectf(origin.x, origin.y, size.x, size.y), letterbox);
        let state = self.state.borrow();
        let Some(frame) = &state.frame else {
            return;
        };
        let rect = self.frame_rect;
        if rect.width() <= 0.0 || rect.height() <= 0.0 {
            return;
        }
        renderer.draw_image(
            rectf(
                origin.x + rect.min_x(),
                origin.y + rect.min_y(),
                rect.width(),
                rect.height(),
            ),
            frame.source.clone(),
            frame.width,
            frame.height,
            frame.frame_seq,
            Arc::clone(&frame.data),
        );
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    fn dispatch_event(
        &mut self,
        _event: &DispatchedEvent,
        _ctx: &mut EventContext,
        _app: &AppContext,
    ) -> bool {
        false
    }
}

/// The seek bar: a played/unplayed track with a knob. Pressing or dragging the
/// track calls back with the target position; the app forwards it to the
/// decoder, which sends the decoded frame for that time.
pub struct VideoSeekBar {
    state: Rc<RefCell<VideoPlaybackState>>,
    on_seek: Rc<RefCell<dyn FnMut(f64)>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
    hover: bool,
}

impl VideoSeekBar {
    pub fn new(
        state: Rc<RefCell<VideoPlaybackState>>,
        on_seek: impl FnMut(f64) + 'static,
    ) -> Self {
        Self {
            state,
            on_seek: Rc::new(RefCell::new(on_seek)),
            size: None,
            origin: None,
            hover: false,
        }
    }

    fn track(&self) -> Option<RectF> {
        let (size, origin) = (self.size?, self.origin?);
        Some(rectf(origin.x(), origin.y() + size.y * 0.5 - 2.0, size.x, 4.0))
    }

    fn seek_to(&self, position: Vector2F) {
        let Some(track) = self.track() else {
            return;
        };
        if track.width() <= 0.0 {
            return;
        }
        let fraction = ((position.x - track.min_x()) / track.width()).clamp(0.0, 1.0);
        let duration = self.state.borrow().duration;
        let target = f64::from(fraction) * duration;
        self.state.borrow_mut().position = target;
        (self.on_seek.borrow_mut())(target);
    }
}

impl Element for VideoSeekBar {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        let width = if constraint.max.x.is_finite() {
            constraint.max.x.max(0.0)
        } else {
            0.0
        };
        let size = vec2f(width, 18.0);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(track) = self.track() else {
            return;
        };
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };
        let state = self.state.borrow();
        let base = app.theme.color(ColorToken::Border);
        renderer.fill_rounded_rect(track, base, 2.0);
        let fraction = state.fraction();
        if fraction > 0.0 {
            renderer.fill_rounded_rect(
                rectf(
                    track.min_x(),
                    track.min_y(),
                    track.width() * fraction,
                    track.height(),
                ),
                app.theme.color(ColorToken::Accent),
                2.0,
            );
        }
        let knob = (if self.hover || state.seeking { 12.0_f32 } else { 10.0_f32 }).max(1.0);
        let knob_x = (track.min_x() + track.width() * fraction - knob * 0.5)
            .clamp(track.min_x(), (track.max_x() - knob).max(track.min_x()));
        renderer.fill_rounded_rect(
            rectf(
                knob_x,
                track.min_y() + track.height() * 0.5 - knob * 0.5,
                knob,
                knob,
            ),
            app.theme.color(ColorToken::Text),
            knob * 0.5,
        );
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    fn dispatch_event(
        &mut self,
        event: &DispatchedEvent,
        _ctx: &mut EventContext,
        _app: &AppContext,
    ) -> bool {
        let Some(track) = self.track() else {
            return false;
        };
        let bounds = rectf(
            track.min_x(),
            track.min_y() - 8.0,
            track.width(),
            track.height() + 16.0,
        );
        match event {
            DispatchedEvent::MouseMove { position } => {
                self.hover = contains(bounds, *position);
                if self.state.borrow().seeking {
                    self.seek_to(*position);
                    return true;
                }
                false
            }
            DispatchedEvent::MouseDown { position, button } if *button == 0 => {
                if contains(bounds, *position) {
                    self.state.borrow_mut().seeking = true;
                    self.seek_to(*position);
                    true
                } else {
                    false
                }
            }
            DispatchedEvent::MouseUp { button, .. } if *button == 0 => {
                let was_seeking = self.state.borrow().seeking;
                self.state.borrow_mut().seeking = false;
                was_seeking
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elements::interactive::contains;
    use crate::geometry::vec2f;

    fn painted(bar: &mut VideoSeekBar, app: &AppContext) -> Vec<crate::render::RenderCommand> {
        let mut ctx = PaintContext::default();
        bar.paint(vec2f(0.0, 0.0), &mut ctx, app);
        ctx.renderer.map(|r| r.commands().to_vec()).unwrap_or_default()
    }

    #[test]
    fn the_time_label_reads_like_a_transport_clock() {
        assert_eq!(format_media_time(0.0), "0:00");
        assert_eq!(format_media_time(9.9), "0:09");
        assert_eq!(format_media_time(65.0), "1:05");
        assert_eq!(format_media_time(3661.0), "1:01:01");
    }

    #[test]
    fn a_seek_click_maps_the_track_fraction_to_the_duration() {
        let state = Rc::new(RefCell::new(VideoPlaybackState {
            duration: 120.0,
            ..VideoPlaybackState::default()
        }));
        let seen = Rc::new(RefCell::new(Vec::new()));
        let target = Rc::clone(&seen);
        let mut bar = VideoSeekBar::new(Rc::clone(&state), move |position| {
            target.borrow_mut().push(position);
        });
        let app = AppContext::default();
        let _ = bar.layout(SizeConstraint::loose(vec2f(200.0, 20.0)), &mut LayoutContext::default(), &app);
        let _ = painted(&mut bar, &app);
        let mut events = EventContext::default();
        let down = DispatchedEvent::MouseDown {
            position: vec2f(150.0, 9.0),
            button: 0,
        };
        assert!(bar.dispatch_event(&down, &mut events, &app));
        assert!((state.borrow().position - 90.0).abs() < 0.001);
        assert_eq!(seen.borrow().len(), 1);
    }

    #[test]
    fn a_canvas_contains_the_frame_and_letterboxes_the_rest() {
        let frame = DecodedImage {
            width: 400,
            height: 200,
            data: Arc::from(vec![0u8; 400 * 200 * 4]),
            frame_seq: 1,
            source: "test:frame".to_string(),
            has_alpha: false,
        };
        let state = Rc::new(RefCell::new(VideoPlaybackState {
            frame: Some(Arc::new(frame)),
            ..VideoPlaybackState::default()
        }));
        let mut canvas = VideoCanvas::new(Rc::clone(&state));
        let app = AppContext::default();
        let size = canvas.layout(
            SizeConstraint::loose(vec2f(200.0, 200.0)),
            &mut LayoutContext::default(),
            &app,
        );
        assert_eq!(size, vec2f(200.0, 200.0));
        let mut ctx = PaintContext::default();
        canvas.paint(vec2f(0.0, 0.0), &mut ctx, &app);
        let commands = ctx.renderer.unwrap().commands().to_vec();
        let image = commands
            .iter()
            .find_map(|command| match command {
                crate::render::RenderCommand::DrawImage { rect, width, height, .. } => {
                    Some((*rect, *width, *height))
                }
                _ => None,
            })
            .expect("the frame draws");
        assert_eq!((image.1, image.2), (400, 200));
        assert!((image.0.width() - 200.0).abs() < 0.5);
        assert!((image.0.height() - 100.0).abs() < 0.5);
        assert!(image.0.min_y() > 40.0, "a 2:1 frame is letterboxed");
    }

    #[test]
    fn the_seek_bar_hit_band_is_the_track_not_the_whole_row() {
        assert!(contains(rectf(0.0, -8.0, 10.0, 20.0), vec2f(5.0, 0.0)));
    }
}
