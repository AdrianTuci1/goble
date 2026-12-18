//! The shared soft-edge fade used by the chat surfaces.
//!
//! Both chat edge treatments are the same component, only the edge differs:
//! the top of the transcript dissolves under the titlebar/topbar, and the
//! bottom of the transcript dissolves immediately above the floating composer
//! card. The fill runs through [`Renderer::fill_rect_fade_top`] /
//! [`Renderer::fill_rect_fade_bottom`], whose shader curve is the same
//! Gaussian-like stop set the CSV/markdown table side fades use
//! (`edge_fade_alpha` in the rectangle shader): fully opaque at the solid
//! edge, fully transparent at the content edge, with the transition eased
//! through a logistic/Gaussian CDF instead of a flat linear ramp. The renderer
//! has no backdrop-blur pass, so the gradient dissolve is the "blur" layer.
//!
//! The element never handles events. It is painted as an overlay above the
//! transcript and below the composer/popovers, so it must let pointer presses
//! and wheel deltas through to the transcript underneath it.

use std::cell::RefCell;
use std::rc::Rc;

use crate::color::ColorU;
use crate::elements::{
    AppContext, Element, EventContext, LayoutContext, PaintContext, Point, ScrollState,
    SizeConstraint,
};
use crate::event::DispatchedEvent;
use crate::geometry::{rectf, Vector2F};

/// How tall the chat edge fades are. Taller than the table's 24 pt side fade
/// because a transcript reads as a stack of lines and the composer card is
/// wide: a short band would cut a line instead of dissolving it. Both chat
/// edges share the height so the two surfaces read as one treatment.
pub const CHAT_EDGE_FADE_HEIGHT: f32 = 44.0;

/// Which edge of the chat column the fade sits on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeFadeEdge {
    /// Opaque at the top, transparent towards the transcript.
    Top,
    /// Transparent towards the transcript, opaque at the composer edge.
    Bottom,
}

/// A soft fade over one edge of the chat column.
///
/// With a [`ScrollState`] attached the fade shows only while it has content to
/// dissolve: the top edge once the transcript is scrolled off its start, the
/// bottom edge while more content remains below the viewport. A short or empty
/// conversation (zero scroll range) draws neither, so the first and last rows
/// never sit under a band they do not need.
pub struct EdgeFade {
    edge: EdgeFadeEdge,
    height: f32,
    color: ColorU,
    scroll: Option<Rc<RefCell<ScrollState>>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl EdgeFade {
    pub fn new(edge: EdgeFadeEdge, color: ColorU) -> Self {
        Self {
            edge,
            height: CHAT_EDGE_FADE_HEIGHT,
            color,
            scroll: None,
            size: None,
            origin: None,
        }
    }

    pub fn top(color: ColorU) -> Self {
        Self::new(EdgeFadeEdge::Top, color)
    }

    pub fn bottom(color: ColorU) -> Self {
        Self::new(EdgeFadeEdge::Bottom, color)
    }

    pub fn with_height(mut self, height: f32) -> Self {
        self.height = height.max(0.0);
        self
    }

    /// Tie visibility to the transcript's scroll metrics. Without a state the
    /// fade is always drawn (a preview/host that knows its own content).
    pub fn with_scroll_state(mut self, scroll: Rc<RefCell<ScrollState>>) -> Self {
        self.scroll = Some(scroll);
        self
    }

    /// Whether the fade has content to dissolve this frame.
    fn visible(&self) -> bool {
        let Some(scroll) = self.scroll.as_ref() else {
            return true;
        };
        let scroll = scroll.borrow();
        let max = scroll.max_offset();
        if max <= 0.5 {
            return false;
        }
        let offset = scroll.painted_offset();
        match self.edge {
            EdgeFadeEdge::Top => offset > 0.5,
            EdgeFadeEdge::Bottom => offset < max - 0.5,
        }
    }

    /// The fade's rect at `origin` for the laid-out size.
    fn fade_rect(&self, origin: Vector2F) -> Option<crate::geometry::RectF> {
        let size = self.size?;
        if size.x <= 0.0 || size.y <= 0.0 {
            return None;
        }
        let height = self.height.min(size.y);
        if height <= 0.0 {
            return None;
        }
        Some(match self.edge {
            EdgeFadeEdge::Top => rectf(origin.x, origin.y, size.x, height),
            EdgeFadeEdge::Bottom => rectf(origin.x, origin.y + size.y - height, size.x, height),
        })
    }
}

impl Element for EdgeFade {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        // The overlay is laid out with the transcript's own constraint and
        // spans it, so the fade always covers the chat column's full width.
        let size = Vector2F::new(
            if constraint.max.x.is_finite() {
                constraint.max.x
            } else {
                0.0
            },
            if constraint.max.y.is_finite() {
                constraint.max.y
            } else {
                0.0
            },
        );
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, _app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        if !self.visible() {
            return;
        }
        let Some(rect) = self.fade_rect(origin) else {
            return;
        };
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };
        match self.edge {
            EdgeFadeEdge::Top => renderer.fill_rect_fade_top(rect, self.color, 0.0),
            EdgeFadeEdge::Bottom => renderer.fill_rect_fade_bottom(rect, self.color, 0.0),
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
        _event: &DispatchedEvent,
        _ctx: &mut EventContext,
        _app: &AppContext,
    ) -> bool {
        // A dissolve is paint, not a surface: presses and wheels belong to the
        // transcript under it.
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elements::{LayoutContext, PaintContext, SizeConstraint};
    use crate::geometry::vec2f;
    use crate::render::{RenderCommand, Renderer};
    use crate::test_util::render_element;

    fn state_with(content: f32, viewport: f32) -> Rc<RefCell<ScrollState>> {
        let state = Rc::new(RefCell::new(ScrollState::default()));
        // Measure the region through a throwaway Scrollable so the fade sees
        // the same metrics the transcript would publish.
        let mut probe = crate::elements::Scrollable::new(
            crate::elements::Empty::new()
                .with_size(vec2f(10.0, content))
                .finish(),
            crate::elements::Axis::Vertical,
        )
        .with_state(state.clone())
        .finish();
        let app = AppContext::default();
        let _ = probe.layout(
            SizeConstraint::tight(vec2f(240.0, viewport)),
            &mut LayoutContext::default(),
            &app,
        );
        state
    }

    fn faded_rect(commands: &[RenderCommand], top: bool) -> Option<crate::geometry::RectF> {
        commands.iter().find_map(|command| match command {
            RenderCommand::FillRectFadeTop { rect, .. } if top => Some(*rect),
            RenderCommand::FillRectFadeBottom { rect, .. } if !top => Some(*rect),
            _ => None,
        })
    }

    #[test]
    fn the_body_fade_bands_have_the_intended_height_and_width() {
        let app = AppContext::default();
        let color = app.theme.color(crate::theme::ColorToken::ContentBg);
        let mut fade = EdgeFade::top(color).finish();
        let commands = render_element(&mut fade, vec2f(320.0, 200.0), &app);
        let rect = faded_rect(&commands, true).expect("a top fade is drawn");
        assert_eq!(rect.width(), 320.0);
        assert_eq!(rect.height(), CHAT_EDGE_FADE_HEIGHT);
        assert_eq!(rect.min_y(), 0.0);
    }

    #[test]
    fn a_short_or_empty_transcript_draws_no_edge_band() {
        let app = AppContext::default();
        let color = app.theme.color(crate::theme::ColorToken::ContentBg);
        let scroll = state_with(80.0, 200.0);
        assert_eq!(scroll.borrow().max_offset(), 0.0);
        for edge in [true, false] {
            let mut fade = if edge {
                EdgeFade::top(color)
            } else {
                EdgeFade::bottom(color)
            }
            .with_scroll_state(scroll.clone())
            .finish();
            let commands = render_element(&mut fade, vec2f(320.0, 200.0), &app);
            assert!(faded_rect(&commands, edge).is_none());
        }
    }

    #[test]
    fn the_top_band_appears_only_after_scrolling_off_the_start() {
        let app = AppContext::default();
        let color = app.theme.color(crate::theme::ColorToken::ContentBg);
        let scroll = state_with(1200.0, 200.0);
        assert!(scroll.borrow().max_offset() > 0.0);

        let mut at_start = EdgeFade::top(color)
            .with_scroll_state(scroll.clone())
            .finish();
        let commands = render_element(&mut at_start, vec2f(320.0, 200.0), &app);
        assert!(
            faded_rect(&commands, true).is_none(),
            "the first row is not under a band at the top of the transcript"
        );

        scroll.borrow_mut().scroll_by(140.0);
        let mut scrolled = EdgeFade::top(color)
            .with_scroll_state(scroll.clone())
            .finish();
        let commands = render_element(&mut scrolled, vec2f(320.0, 200.0), &app);
        assert!(faded_rect(&commands, true).is_some());
    }

    #[test]
    fn the_bottom_band_shows_while_content_remains_and_clears_at_the_end() {
        let app = AppContext::default();
        let color = app.theme.color(crate::theme::ColorToken::ContentBg);
        let scroll = state_with(1200.0, 200.0);
        let mut at_start = EdgeFade::bottom(color)
            .with_scroll_state(scroll.clone())
            .finish();
        let commands = render_element(&mut at_start, vec2f(320.0, 200.0), &app);
        let rect = faded_rect(&commands, false).expect("more content remains below");
        assert_eq!(rect.max_y(), 200.0);
        assert_eq!(rect.height(), CHAT_EDGE_FADE_HEIGHT);

        scroll.borrow_mut().scroll_by(10_000.0);
        let mut at_end = EdgeFade::bottom(color)
            .with_scroll_state(scroll.clone())
            .finish();
        let commands = render_element(&mut at_end, vec2f(320.0, 200.0), &app);
        assert!(
            faded_rect(&commands, false).is_none(),
            "the newest row stays crisp at the end of the stream"
        );
    }

    #[test]
    fn the_overlay_never_takes_pointer_or_wheel_events() {
        let app = AppContext::default();
        let color = app.theme.color(crate::theme::ColorToken::ContentBg);
        let mut fade = EdgeFade::top(color).finish();
        let _ = fade.layout(
            SizeConstraint::tight(vec2f(320.0, 200.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = EventContext::default();
        for event in [
            DispatchedEvent::MouseDown {
                position: vec2f(10.0, 10.0),
                button: 0,
            },
            DispatchedEvent::MouseMove {
                position: vec2f(10.0, 10.0),
            },
            DispatchedEvent::Scroll {
                delta: vec2f(0.0, -40.0),
                precise: false,
                position: None,
            },
        ] {
            assert!(
                !fade.dispatch_event(&event, &mut ctx, &app),
                "the fade must not intercept {event:?}"
            );
        }
        // Keep the renderer import honest: a fade that paints no event still
        // produces commands through the normal paint path.
        let renderer = Renderer::new();
        let _ = PaintContext::new(renderer);
    }
}
