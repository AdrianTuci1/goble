//! The Chat Layout context indicator: an empty circular ring with a progress
//! arc. It is a reading, never a label — no text, percentage or tooltip — and
//! sits beside the composer's access-mode control while the Appearance →
//! Chat Layout option is enabled.
//!
//! The renderer has no arc primitive, so the ring follows the same approach as
//! [`RunningIndicator`](crate::elements::RunningIndicator): the track is a
//! circle stroked with the shared rounded-rect SDF and the progress arc is a
//! run of small round segments along the circumference, starting at twelve
//! o'clock and sweeping clockwise. The centre stays empty in every state.

use crate::color::ColorU;
use crate::elements::{AppContext, Element, LayoutContext, PaintContext, Point, SizeConstraint};
use crate::geometry::{rectf, vec2f, Vector2F};
use crate::render::Renderer;
use crate::theme::ColorToken;

/// The ring's diameter in logical points. It matches the 14 pt glyphs of the
/// composer's surrounding pills, so the footer reads as one optical size, and
/// the row's centre alignment keeps its optical centre on their line.
pub const CONTEXT_RING_SIZE: f32 = 14.0;

/// The ring's stroke thickness in logical points.
pub const CONTEXT_RING_STROKE: f32 = 1.5;

/// The track's opacity over the composer surface. It is visible in both dark
/// and light themes without competing with the progress arc.
const TRACK_ALPHA: u8 = 84;

/// How far along the ring the context window is, as a `0..=1` fraction.
///
/// The latest reported model call's prompt input is the context in use; the
/// model's configured window is the whole. Either half being unknown (no call
/// reported yet, or no configured context window) is honestly zero progress —
/// the empty ring — never an invented percentage.
pub fn context_usage_fraction(last_input: Option<u64>, context_window: Option<u64>) -> f32 {
    let (Some(used), Some(window)) = (last_input, context_window) else {
        return 0.0;
    };
    if window == 0 {
        return 0.0;
    }
    (used.min(window) as f32 / window as f32).clamp(0.0, 1.0)
}

/// An empty circle ring with a progress arc/segment in the accent colour.
pub struct ContextRing {
    progress: f32,
    size: f32,
    stroke: f32,
    /// The ink of the unfilled track and of the progress arc. `None` uses the
    /// theme's muted ink for the track and its live accent for the arc.
    track: Option<ColorToken>,
    progress_color: Option<ColorToken>,
    size_cache: Option<Vector2F>,
    origin: Option<Point>,
}

impl ContextRing {
    /// A ring showing `progress`, clamped to `0..=1`.
    pub fn new(progress: f32) -> Self {
        Self {
            progress: if progress.is_finite() {
                progress.clamp(0.0, 1.0)
            } else {
                0.0
            },
            size: CONTEXT_RING_SIZE,
            stroke: CONTEXT_RING_STROKE,
            track: None,
            progress_color: None,
            size_cache: None,
            origin: None,
        }
    }

    pub fn with_size(mut self, size: f32) -> Self {
        self.size = size.max(0.0);
        self
    }

    pub fn with_stroke(mut self, stroke: f32) -> Self {
        self.stroke = stroke.max(0.0);
        self
    }

    pub fn with_track_color(mut self, color: ColorToken) -> Self {
        self.track = Some(color);
        self
    }

    pub fn with_progress_color(mut self, color: ColorToken) -> Self {
        self.progress_color = Some(color);
        self
    }

    pub fn progress(&self) -> f32 {
        self.progress
    }

    pub fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for ContextRing {
    fn layout(
        &mut self,
        _constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        let size = vec2f(self.size, self.size);
        self.size_cache = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size_cache else { return };
        if size.x <= 0.0 || size.y <= 0.0 {
            return;
        }
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };
        let track_color = self
            .track
            .map(|token| app.theme.color(token))
            .unwrap_or_else(|| {
                let muted = app.theme.color(ColorToken::Muted);
                ColorU::new(muted.r, muted.g, muted.b, TRACK_ALPHA)
            });
        let progress_color = self
            .progress_color
            .map(|token| app.theme.color(token))
            .unwrap_or_else(|| app.theme.live_accent());
        paint_context_ring(
            renderer,
            origin,
            size,
            self.stroke,
            self.progress,
            track_color,
            progress_color,
        );
    }

    fn size(&self) -> Option<Vector2F> {
        self.size_cache
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

/// Paint the empty track ring and its progress arc at `origin`. Shared so the
/// element's tests and previews paint exactly the same geometry.
pub(crate) fn paint_context_ring(
    renderer: &mut Renderer,
    origin: Vector2F,
    size: Vector2F,
    stroke: f32,
    progress: f32,
    track_color: ColorU,
    progress_color: ColorU,
) {
    if size.x <= 0.0 || size.y <= 0.0 || stroke <= 0.0 {
        return;
    }
    let diameter = size.x.min(size.y);
    let stroke = stroke.min(diameter / 2.0);
    let box_size = vec2f(diameter, diameter);
    let rect = rectf(origin.x, origin.y, box_size.x, box_size.y);
    // The track is the full empty circle: stroked just inside the box's edge,
    // leaving the centre transparent.
    renderer.stroke_rect(rect, track_color, stroke, diameter / 2.0);
    let progress = if progress.is_finite() {
        progress.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if progress <= 0.0 {
        return;
    }
    if progress >= 1.0 {
        renderer.stroke_rect(rect, progress_color, stroke, diameter / 2.0);
        return;
    }
    // A full ring is drawn as a full stroke; a partial one sweeps clockwise
    // from twelve o'clock as overlapping round segments along the stroke's
    // centreline. The step is well under the cap diameter so the arc is
    // continuous at both 1x and 2x.
    let centre = vec2f(origin.x + diameter / 2.0, origin.y + diameter / 2.0);
    let radius = (diameter - stroke) / 2.0;
    if radius <= 0.0 {
        return;
    }
    let sweep = std::f32::consts::TAU * progress;
    let arc_len = radius * sweep;
    let step = (stroke * 0.35).max(0.25);
    let steps = (arc_len / step).ceil().max(2.0) as usize;
    let start = -std::f32::consts::FRAC_PI_2;
    for index in 0..=steps {
        let angle = start + sweep * index as f32 / steps as f32;
        let cx = centre.x + radius * angle.cos();
        let cy = centre.y + radius * angle.sin();
        renderer.fill_rounded_rect(
            rectf(cx - stroke / 2.0, cy - stroke / 2.0, stroke, stroke),
            progress_color,
            stroke / 2.0,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::vec2f;
    use crate::render::{RenderCommand, Renderer};
    use crate::theme::Theme;

    fn paint(progress: f32, theme: Theme) -> (Vec<RenderCommand>, AppContext) {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let mut ring: Box<dyn Element> = ContextRing::new(progress).finish();
        let size = ring.layout(
            SizeConstraint::loose(vec2f(100.0, 100.0)),
            &mut LayoutContext::default(),
            &app,
        );
        assert_eq!(size, vec2f(CONTEXT_RING_SIZE, CONTEXT_RING_SIZE));
        let mut ctx = PaintContext::new(Renderer::new());
        ring.paint(vec2f(10.0, 20.0), &mut ctx, &app);
        let commands = ctx
            .renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default();
        (commands, app)
    }

    fn strokes(commands: &[RenderCommand]) -> Vec<(crate::geometry::RectF, ColorU, f32, f32)> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::StrokeRect {
                    rect,
                    color,
                    width,
                    corner_radius,
                } => Some((*rect, *color, *width, *corner_radius)),
                _ => None,
            })
            .collect()
    }

    fn progress_segments(commands: &[RenderCommand]) -> Vec<crate::geometry::RectF> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect { rect, .. } => Some(*rect),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_empty_ring_is_a_centred_stroked_circle_with_no_text() {
        let (commands, _) = paint(0.0, Theme::dark());
        let track = strokes(&commands);
        assert_eq!(track.len(), 1, "only the empty track is stroked");
        let (rect, _, width, radius) = track[0];
        assert_eq!((rect.min_x(), rect.min_y()), (10.0, 20.0));
        assert_eq!(
            (rect.width(), rect.height()),
            (CONTEXT_RING_SIZE, CONTEXT_RING_SIZE)
        );
        assert_eq!(width, CONTEXT_RING_STROKE);
        assert_eq!(radius, CONTEXT_RING_SIZE / 2.0, "the track is a circle");
        assert!(progress_segments(&commands).is_empty());
        assert!(
            !commands
                .iter()
                .any(|command| matches!(command, RenderCommand::DrawText { .. })),
            "the ring never draws text or a percentage"
        );
    }

    #[test]
    fn progress_is_a_segment_along_the_ring_between_quarter_and_full() {
        let (quarter, _) = paint(0.25, Theme::dark());
        let (half, _) = paint(0.5, Theme::dark());
        let (full, _) = paint(1.0, Theme::dark());
        let quarter_len = progress_segments(&quarter).len();
        let half_len = progress_segments(&half).len();
        assert!(quarter_len >= 2, "a quarter still draws a visible arc");
        assert!(half_len > quarter_len, "half fills more of the ring");
        assert_eq!(strokes(&quarter).len(), 1, "the track is still stroked");
        assert_eq!(strokes(&half).len(), 1);
        assert_eq!(
            strokes(&full).len(),
            2,
            "a full ring is a second full stroke"
        );
        assert!(progress_segments(&full).is_empty());
        // The segments stay inside the ring's own 14 pt box.
        for rect in progress_segments(&half) {
            assert!(rect.min_x() >= 10.0 - 0.01 && rect.max_x() <= 24.0 + 0.01);
            assert!(rect.min_y() >= 20.0 - 0.01 && rect.max_y() <= 34.0 + 0.01);
        }
    }

    #[test]
    fn dark_and_light_draw_the_track_and_progress_in_their_own_inks() {
        for theme in [Theme::dark(), Theme::light()] {
            let (commands, app) = paint(0.6, theme);
            let track = strokes(&commands)[0];
            let segment = progress_segments(&commands)[0];
            let progress_color = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::FillRect { color, .. } => Some(*color),
                    _ => None,
                })
                .expect("a progress segment is painted");
            assert_ne!(track.1, progress_color, "track and arc are distinct inks");
            assert_eq!(progress_color, app.theme.live_accent());
            assert_ne!(
                progress_color,
                app.theme.color(ColorToken::Muted),
                "progress is not muted ink"
            );
            assert!((segment.width() - CONTEXT_RING_STROKE).abs() < 0.01);
        }
    }

    #[test]
    fn context_usage_fraction_is_honest_about_unknowns() {
        assert_eq!(context_usage_fraction(None, Some(100)), 0.0);
        assert_eq!(context_usage_fraction(Some(50), None), 0.0);
        assert_eq!(context_usage_fraction(Some(50), Some(0)), 0.0);
        assert_eq!(context_usage_fraction(Some(25), Some(100)), 0.25);
        assert_eq!(context_usage_fraction(Some(150), Some(100)), 1.0);
    }
}
