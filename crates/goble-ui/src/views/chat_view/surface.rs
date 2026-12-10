//! The transcript's selectable surface: the scrollable transcript plus the
//! recording and highlight that make its text draggable.
//!
//! The tree is rebuilt every frame, so the view cannot hold the elements' line
//! boxes. This wrapper clears a shared [`SelectableText`] before painting the
//! transcript (each text element appends the rows it drew) and then paints the
//! live selection over them. It also publishes its viewport, which is what the
//! view hit-tests a press against.

use std::cell::RefCell;
use std::rc::Rc;

use crate::elements::{
    AppContext, Element, LayoutContext, PaintContext, Point, SelectableText, SizeConstraint,
    TranscriptSelection,
};
use crate::geometry::{rectf, RectF, Vector2F};

pub(super) struct TranscriptSurface {
    child: Box<dyn Element>,
    recording: Rc<RefCell<SelectableText>>,
    selection: Rc<RefCell<TranscriptSelection>>,
    viewport: Rc<RefCell<Option<RectF>>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl TranscriptSurface {
    pub(super) fn new(
        child: Box<dyn Element>,
        recording: Rc<RefCell<SelectableText>>,
        selection: Rc<RefCell<TranscriptSelection>>,
        viewport: Rc<RefCell<Option<RectF>>>,
    ) -> Self {
        Self {
            child,
            recording,
            selection,
            viewport,
            size: None,
            origin: None,
        }
    }
}

impl Element for TranscriptSurface {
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
        let Some(size) = self.size else {
            return;
        };
        let bounds = rectf(origin.x, origin.y, size.x, size.y);
        *self.viewport.borrow_mut() = Some(bounds);

        // This frame's recording replaces the last one: a row that is no longer
        // drawn must not answer a press.
        {
            let mut recording = self.recording.borrow_mut();
            recording.clear();
        }
        self.child.paint(origin, ctx, app);

        // The recording keeps every row the transcript painted, including the
        // ones the scrollable clipped away. Autoscroll needs the rows just
        // outside the viewport ready to be selected as they come in, and
        // `point_at_if_over_text` still only answers a pointer that is actually
        // on a recorded row, so a clip-hidden row cannot catch a press in a
        // gap.
        let selection = self.selection.borrow();
        let rects = selection.highlight_rects();
        if rects.is_empty() {
            return;
        }
        let fragments = selection.selected_fragments();
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };
        // The live Appearance accent supplies the band: the accent mixed toward
        // the background, so a custom accent repaints the highlight and its
        // selected glyphs together. The ink is the theme side that stays
        // furthest from the band, which keeps custom accents readable.
        let band = crate::elements::accent::highlight_band(app);
        let contrast = crate::elements::accent::highlight_ink(app, band);
        renderer.clip_rect(bounds);
        for rect in rects {
            renderer.fill_rect(rect, band);
        }
        for fragment in fragments {
            renderer.draw_text_with_font(
                Vector2F::new(fragment.left, fragment.top),
                fragment.text,
                fragment.metrics.font_size,
                contrast,
                f32::INFINITY,
                fragment.metrics.line_height,
                fragment.metrics.weight,
                fragment.metrics.family,
                fragment.metrics.italic,
            );
        }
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
        event: &crate::event::DispatchedEvent,
        ctx: &mut crate::elements::EventContext,
        app: &AppContext,
    ) -> bool {
        // The wrapper adds recording, not behaviour: points, clicks and the
        // wheel keep reaching the transcript under it.
        self.child.dispatch_event(event, ctx, app)
    }
}
