//! Shared element wrappers used by the transcript's per-row render cache.
//!
//! The app rebuilds its element tree every frame. A row whose message and fold
//! state did not change keeps the exact same child element instead of being
//! reconstructed: this wrapper lets the cache hold that child across frames and
//! the tree borrow it for layout, paint and events. It forwards every element
//! hook, so a cached row behaves exactly like a freshly built one.

use std::cell::RefCell;
use std::rc::Rc;

use crate::elements::{
    AppContext, Element, EventContext, LayoutContext, PaintContext, Point, SizeConstraint, Vector2F,
};
use crate::event::DispatchedEvent;

/// An element that delegates to a boxed child shared across frames.
pub struct MemoizedElement {
    inner: Rc<RefCell<Box<dyn Element>>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl MemoizedElement {
    pub fn new(inner: Rc<RefCell<Box<dyn Element>>>) -> Self {
        Self {
            inner,
            size: None,
            origin: None,
        }
    }
}

impl Element for MemoizedElement {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = self.inner.borrow_mut().layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }

    fn after_layout(&mut self, ctx: &mut crate::elements::AfterLayoutContext, app: &AppContext) {
        self.inner.borrow_mut().after_layout(ctx, app);
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        self.inner.borrow_mut().paint(origin, ctx, app);
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    fn wants_animation(&self) -> bool {
        self.inner.borrow().wants_animation()
    }

    fn dispatch_event(
        &mut self,
        event: &DispatchedEvent,
        ctx: &mut EventContext,
        app: &AppContext,
    ) -> bool {
        self.inner.borrow_mut().dispatch_event(event, ctx, app)
    }
}
