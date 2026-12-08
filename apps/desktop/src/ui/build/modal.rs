use goble_ui::elements::{
    AppContext, Element, EventContext, LayoutContext, PaintContext, Point, SizeConstraint,
};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::Vector2F;

/// Keeps the shell behind an open modal from reacting to the pointer's hover,
/// while the modal's own sheet still paints its hover. The shell is painted
/// before the modal, so clearing `cursor_inside` for that subtree is what stops
/// a sidebar/topbar row lighting up under the scrim.
pub(crate) struct ModalHoverGate {
    child: Box<dyn Element>,
    suppress: bool,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl ModalHoverGate {
    pub(super) fn new(child: Box<dyn Element>, suppress: bool) -> Self {
        Self {
            child,
            suppress,
            size: None,
            origin: None,
        }
    }

    pub(super) fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for ModalHoverGate {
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
        let saved = ctx.cursor_inside;
        if self.suppress {
            ctx.cursor_inside = false;
        }
        self.child.paint(origin, ctx, app);
        ctx.cursor_inside = saved;
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    fn wants_animation(&self) -> bool {
        self.child.wants_animation()
    }

    fn dispatch_event(
        &mut self,
        event: &DispatchedEvent,
        ctx: &mut EventContext,
        app: &AppContext,
    ) -> bool {
        self.child.dispatch_event(event, ctx, app)
    }
}
