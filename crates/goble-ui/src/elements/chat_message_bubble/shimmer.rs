//! The moving light band drawn over text that is still running.
//!
//! The engine has no per-glyph gradient, so the sweep is a translucent band
//! clipped to the text element's own box and painted after it. Its position is
//! a pure function of the frame phase, which is why a reduced-motion build can
//! simply not draw it (and why a completed row never does).

use crate::color::ColorU;
use crate::elements::{
    AppContext, Element, EventContext, LayoutContext, PaintContext, Point, SizeConstraint,
};
use crate::event::DispatchedEvent;
use crate::geometry::{rectf, vec2f, RectF, Vector2F};
use crate::theme::ColorToken;

/// A child drawn with a moving highlight band over its own bounds.
pub(super) struct Shimmer {
    child: Box<dyn Element>,
    phase: f32,
    enabled: bool,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl Shimmer {
    pub(super) fn new(child: Box<dyn Element>, phase: f32, enabled: bool) -> Self {
        Self {
            child,
            phase: phase.rem_euclid(1.0),
            enabled,
            size: None,
            origin: None,
        }
    }
}

/// Wrap `child` in a shimmer while `running` and animations are on. A finished
/// row, or a reduced-motion build, gets the child back untouched.
pub(super) fn shimmer_if(
    child: Box<dyn Element>,
    running: bool,
    phase: f32,
    animations: bool,
) -> Box<dyn Element> {
    if running && animations {
        Shimmer::new(child, phase, true).finish()
    } else {
        child
    }
}

impl Element for Shimmer {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = self.child.layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        self.child.paint(origin, ctx, app);
        if !self.enabled {
            return;
        }
        let Some(size) = self.size else {
            return;
        };
        if size.x <= 0.0 || size.y <= 0.0 {
            return;
        }
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };
        // The band is light on a dark surface and a soft shadow on a light one:
        // the same sweep reads at either base without changing the text ink.
        let bg = app.theme.color(ColorToken::Bg);
        let light = u16::from(bg.r) + u16::from(bg.g) + u16::from(bg.b) > 382;
        let (soft, core) = if light {
            (
                ColorU::new(0, 0, 0, 10),
                ColorU::new(0, 0, 0, 22),
            )
        } else {
            (
                ColorU::new(255, 255, 255, 20),
                ColorU::new(255, 255, 255, 52),
            )
        };
        let bounds = rectf(origin.x, origin.y, size.x, size.y);
        let (soft_band, core_band) = band_rects(origin, size, self.phase);
        // A thin, continuous highlight line travelling along the text's own
        // glyph run. Drawing two extra 1 px shoulders keeps the edge soft and
        // anti-aliased; a full-height rectangle reads as a square tile between
        // the glyphs, which is the bug this replaces.
        renderer.clip_rect(bounds);
        let shoulder = soft_band.height();
        renderer.fill_rect(
            rectf(soft_band.min_x(), soft_band.min_y() - shoulder, soft_band.width(), shoulder),
            soft,
        );
        renderer.fill_rect(
            rectf(soft_band.min_x(), soft_band.max_y(), soft_band.width(), shoulder),
            soft,
        );
        renderer.fill_rect(core_band, core);
        renderer.pop_clip();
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
        ctx: &mut EventContext,
        app: &AppContext,
    ) -> bool {
        self.child.dispatch_event(event, ctx, app)
    }

    fn wants_animation(&self) -> bool {
        // Without this the app can stop presenting frames and the phase never
        // advances, leaving a static band (or none).
        self.enabled
    }
}

/// The band's own rectangle for a text box at `origin`, exposed to tests so the
/// sweep's motion and clip are asserted without duplicating the maths.
pub(super) fn band_rects(origin: Vector2F, size: Vector2F, phase: f32) -> (RectF, RectF) {
    let phase = phase.rem_euclid(1.0);
    let travel = size.x + size.x * 0.6;
    let lead = -size.x * 0.55 + phase * travel;
    let band_h = (size.y * 0.42).clamp(3.0, 9.0);
    let y = origin.y + (size.y - band_h) * 0.5;
    (
        rectf(origin.x + lead, y, size.x * 0.55, band_h),
        rectf(
            origin.x + lead + size.x * 0.17,
            y,
            size.x * 0.22,
            band_h,
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elements::{AppContext, Empty};
    use crate::geometry::vec2f;
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    #[test]
    fn the_band_moves_with_the_phase_and_stays_clipped_to_the_text() {
        let app = AppContext::default();
        let text = vec2f(120.0, 20.0);
        let (one, _) = band_rects(vec2f(10.0, 4.0), text, 0.1);
        let (two, _) = band_rects(vec2f(10.0, 4.0), text, 0.7);
        assert!(two.min_x() > one.min_x(), "the sweep travels with the phase");

        let mut running = Shimmer::new(
            Empty::new().with_size(vec2f(120.0, 20.0)).finish(),
            0.4,
            true,
        )
        .finish();
        let commands = render_element(&mut running, vec2f(200.0, 40.0), &app);
        let clip = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::ClipRect(rect) => Some(*rect),
                _ => None,
            })
            .expect("the band is clipped to the text");
        assert!((clip.width() - 120.0).abs() < 0.5);
        assert!((clip.height() - 20.0).abs() < 0.5);
        // A thin continuous line, not a full-height square tile over the text.
        for rect in commands.iter().filter_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. } if color.a < 255 => Some(*rect),
            _ => None,
        }) {
            assert!(
                rect.height() <= 12.0,
                "the sweep is a thin band, got {rect:?}"
            );
            assert!(rect.width() > 20.0, "the band spans glyphs, got {rect:?}");
        }

        let mut still = Shimmer::new(
            Empty::new().with_size(vec2f(120.0, 20.0)).finish(),
            0.4,
            false,
        )
        .finish();
        let commands = render_element(&mut still, vec2f(200.0, 40.0), &app);
        assert!(
            !commands
                .iter()
                .any(|command| matches!(command, RenderCommand::ClipRect(_))),
            "no motion draws no band"
        );
    }
}
