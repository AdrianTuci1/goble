//! A header/footer that stay put while the middle scrolls.
//!
//! A floating panel's cap belongs to its *scroll body*, not to the whole
//! casing: the title row that names the surface and the footer row that holds
//! its actions must stay visible even when the rows between them overflow. This
//! element composes that shape once — measure the pinned rows, give the body
//! whatever room is left, then stack the three — so every popover can share the
//! same rule instead of subtracting header heights by hand.

use crate::elements::{
    AppContext, Element, EventContext, LayoutContext, PaintContext, Point, SizeConstraint,
};
use crate::event::DispatchedEvent;
use crate::geometry::{vec2f, Vector2F};

/// A pinned header above, a scrolling/flexible body, and an optional pinned
/// footer below. The children are laid out in order; the body receives the
/// room left in the constraint and reports its own content height, so short
/// panels still shrink to their content.
pub struct PinnedScrollBody {
    header: Option<Box<dyn Element>>,
    body: Box<dyn Element>,
    footer: Option<Box<dyn Element>>,
    spacing: f32,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl PinnedScrollBody {
    pub fn new(header: Box<dyn Element>, body: Box<dyn Element>) -> Self {
        Self {
            header: Some(header),
            body,
            footer: None,
            spacing: 0.0,
            size: None,
            origin: None,
        }
    }

    /// None for a body with no pinned header.
    pub fn body_only(body: Box<dyn Element>) -> Self {
        Self {
            header: None,
            body,
            footer: None,
            spacing: 0.0,
            size: None,
            origin: None,
        }
    }

    pub fn with_footer(mut self, footer: Box<dyn Element>) -> Self {
        self.footer = Some(footer);
        self
    }

    pub fn with_spacing(mut self, spacing: f32) -> Self {
        self.spacing = spacing.max(0.0);
        self
    }
}

impl Element for PinnedScrollBody {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let bounded = constraint.max.y.is_finite();
        let width_limit = constraint.max.x;
        let pinned_constraint = SizeConstraint::loose(vec2f(
            width_limit,
            if bounded {
                constraint.max.y
            } else {
                f32::INFINITY
            },
        ));

        let mut pinned = 0.0_f32;
        let mut pinned_count = 0usize;
        let mut cross = 0.0_f32;
        if let Some(header) = self.header.as_mut() {
            let size = header.layout(pinned_constraint, ctx, app);
            pinned += size.y;
            cross = cross.max(size.x);
            pinned_count += 1;
        }
        if let Some(footer) = self.footer.as_mut() {
            let size = footer.layout(pinned_constraint, ctx, app);
            pinned += size.y;
            cross = cross.max(size.x);
            pinned_count += 1;
        }
        let gaps = self.spacing * pinned_count as f32;
        let body_max = if bounded {
            (constraint.max.y - pinned - gaps).max(0.0)
        } else {
            f32::INFINITY
        };
        let body_size = self.body.layout(
            SizeConstraint::new(vec2f(0.0, 0.0), vec2f(width_limit, body_max)),
            ctx,
            app,
        );
        cross = cross.max(body_size.x);
        let width = if width_limit.is_finite() {
            width_limit.max(0.0)
        } else {
            cross
        };
        let height = pinned + body_size.y + gaps;
        let size = vec2f(width, height);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let width = self.size.unwrap_or_default().x;
        let mut y = 0.0_f32;
        if let Some(header) = self.header.as_mut() {
            header.paint(origin + vec2f(0.0, y), ctx, app);
            y += header.size().unwrap_or_default().y + self.spacing;
        }
        self.body.paint(origin + vec2f(0.0, y), ctx, app);
        y += self.body.size().unwrap_or_default().y + self.spacing;
        if let Some(footer) = self.footer.as_mut() {
            footer.paint(origin + vec2f(0.0, y), ctx, app);
        }
        let _ = width;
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
        if let Some(header) = self.header.as_mut() {
            if header.dispatch_event(event, ctx, app) {
                return true;
            }
        }
        if self.body.dispatch_event(event, ctx, app) {
            return true;
        }
        if let Some(footer) = self.footer.as_mut() {
            if footer.dispatch_event(event, ctx, app) {
                return true;
            }
        }
        false
    }
}
