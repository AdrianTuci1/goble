//! The moving highlight drawn on text that is still running.
//!
//! The engine has no per-glyph gradient and a filled band over the row would
//! read as a translucent box between the letters. Instead the wrapper keeps the
//! text runs the child painted, then re-paints only those glyphs in the theme's
//! primary ink, clipped to a moving window. The result is a sweep on the glyphs
//! themselves: no rectangle, no band, no frame and no box over the row.

use crate::color::ColorU;
use crate::elements::{
    AppContext, Element, EventContext, LayoutContext, PaintContext, Point, SizeConstraint,
};
use crate::event::DispatchedEvent;
use crate::geometry::{rectf, RectF, Vector2F};
use crate::platform::text_atlas::FontWeight;
use crate::render::{RenderCommand, Renderer};
use crate::theme::{ColorToken, FontFamily};

/// A child drawn with a moving highlight over its own glyphs.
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

/// One text run the child painted, kept so the wrapper can re-draw its glyphs
/// under the moving window.
struct TextRun {
    origin: Vector2F,
    text: String,
    font_size: f32,
    max_width: f32,
    line_height: f32,
    font_weight: FontWeight,
    font_family: FontFamily,
    font_italic: bool,
}

impl TextRun {
    fn from_command(command: &RenderCommand) -> Option<Self> {
        let RenderCommand::DrawText {
            origin,
            text,
            font_size,
            max_width,
            line_height,
            font_weight,
            font_family,
            font_italic,
            ..
        } = command
        else {
            return None;
        };
        Some(Self {
            origin: *origin,
            text: text.clone(),
            font_size: *font_size,
            max_width: *max_width,
            line_height: *line_height,
            font_weight: *font_weight,
            font_family: *font_family,
            font_italic: *font_italic,
        })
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
        // Mark where the child's own commands start, then paint it normally.
        // The wrapper reads those commands back and repeats only its text runs,
        // so the running row keeps exactly the layout and ink it laid out with.
        let first = ctx
            .renderer
            .as_ref()
            .map(Renderer::command_count)
            .unwrap_or(0);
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
        let runs: Vec<TextRun> = renderer
            .commands_since(first)
            .iter()
            .filter_map(TextRun::from_command)
            .collect();
        if runs.is_empty() {
            return;
        }

        // The sweep is the theme's primary ink over the quiet running row: a
        // soft leading window followed by the brighter core. Both windows are
        // painted by re-drawing the glyphs, never by filling their boxes.
        let ink = app.theme.color(ColorToken::Text);
        let soft = ColorU::new(ink.r, ink.g, ink.b, 96);
        let core = ColorU::new(ink.r, ink.g, ink.b, 232);
        let (soft_window, core_window) = highlight_windows(origin, size, self.phase);
        for (window, color) in [(soft_window, soft), (core_window, core)] {
            renderer.clip_rect(window);
            for run in &runs {
                renderer.draw_text_with_font(
                    run.origin,
                    run.text.clone(),
                    run.font_size,
                    color,
                    run.max_width,
                    run.line_height,
                    run.font_weight,
                    run.font_family,
                    run.font_italic,
                );
            }
            renderer.pop_clip();
        }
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
        // advances, leaving a static highlight (or none).
        self.enabled
    }
}

/// The two windows the moving highlight covers for a text box at `origin`:
/// the soft lead and the bright core, both full-height so a multi-line run is
/// swept as one. Exposed to tests so the sweep's motion and clip are asserted
/// without duplicating the maths.
pub(super) fn highlight_windows(origin: Vector2F, size: Vector2F, phase: f32) -> (RectF, RectF) {
    let phase = phase.rem_euclid(1.0);
    let travel = size.x + size.x * 0.6;
    let lead = -size.x * 0.55 + phase * travel;
    (
        rectf(origin.x + lead, origin.y, size.x * 0.55, size.y),
        rectf(
            origin.x + lead + size.x * 0.17,
            origin.y,
            size.x * 0.22,
            size.y,
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elements::{AppContext, InlineText, TextSpan};
    use crate::geometry::vec2f;
    use crate::test_util::render_element;
    use crate::theme::ColorToken;

    fn text_commands(commands: &[RenderCommand]) -> Vec<&RenderCommand> {
        commands
            .iter()
            .filter(|command| matches!(command, RenderCommand::DrawText { .. }))
            .collect()
    }

    fn clip_xs(commands: &[RenderCommand]) -> Vec<f32> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::ClipRect(rect) => Some(rect.min_x()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_highlight_redraws_only_glyphs_and_moves_with_the_phase() {
        let app = AppContext::default();
        let text = || {
            InlineText::new(vec![
                TextSpan::plain("Working").with_color(app.theme.color(ColorToken::Muted))
            ])
            .with_font_size(14.0)
            .with_line_height(24.0)
            .finish()
        };

        let (one, _) = highlight_windows(vec2f(10.0, 4.0), vec2f(120.0, 24.0), 0.1);
        let (two, _) = highlight_windows(vec2f(10.0, 4.0), vec2f(120.0, 24.0), 0.7);
        assert!(
            two.min_x() > one.min_x(),
            "the sweep travels with the phase"
        );

        let mut running = Shimmer::new(text(), 0.4, true).finish();
        let commands = render_element(&mut running, vec2f(200.0, 40.0), &app);
        assert_eq!(
            text_commands(&commands)
                .iter()
                .filter(|command| matches!(command, RenderCommand::DrawText { text, .. } if text == "Working"))
                .count(),
            3,
            "the row is drawn once and its glyphs are re-drawn under the two windows"
        );
        assert!(
            !commands
                .iter()
                .any(|command| matches!(command, RenderCommand::FillRect { .. })),
            "the sweep paints no rectangle or band over the row: {commands:?}"
        );
        let windows = clip_xs(&commands);
        assert_eq!(windows.len(), 2, "both highlight windows are clipped");
        assert!(windows[0] < windows[1], "the core trails the soft lead");

        let mut still = Shimmer::new(text(), 0.4, false).finish();
        let commands = render_element(&mut still, vec2f(200.0, 40.0), &app);
        assert_eq!(
            text_commands(&commands).len(),
            1,
            "reduced motion draws the row once, with no highlight"
        );
        assert!(clip_xs(&commands).is_empty(), "no motion draws no window");
    }
}
