//! One actable half of a joined split control.
//!
//! The Automations page's `New` control and the Review pane's `Commit` control
//! are the same construction: one solid casing split by a hairline into a
//! primary segment and a secondary menu segment, each its own hover target.
//! The segment paints its own rounded fill rather than going through a themed
//! `HoverRow`, because the two controls choose their fill from a live colour
//! (the inverse surface, or the Appearance accent) and a theme `Hover` token
//! would wash that colour out.

use std::cell::RefCell;
use std::rc::Rc;

use goble_ui::color::ColorU;
use goble_ui::elements::interactive::{handle_mouse_event, InteractiveState};
use goble_ui::elements::{
    AppContext, Element, EventContext, LayoutContext, PaintContext, Point, SizeConstraint,
};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::{rectf, vec2f, Vector2F};

/// The black or white ink that reads against `fill`.
///
/// The two candidates' WCAG contrast ratios are compared directly, so a light
/// accent (yellow, mint) gets dark glyphs and a saturated blue gets white.
pub(crate) fn contrast_ink(fill: ColorU) -> ColorU {
    fn channel(value: u8) -> f32 {
        let value = f32::from(value) / 255.0;
        if value <= 0.039_28 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    }
    let luma = 0.2126 * channel(fill.r) + 0.7152 * channel(fill.g) + 0.0722 * channel(fill.b);
    // The saturated default blue sits just under this threshold and must keep
    // white ink; a light accent (yellow, mint) flips to black.
    if luma < 0.35 {
        ColorU::new(255, 255, 255, 255)
    } else {
        ColorU::new(0, 0, 0, 255)
    }
}

/// A rounded fill with arbitrary content, hovered and clicked as one control.
pub(crate) struct SplitSegment {
    content: Box<dyn Element>,
    fill: ColorU,
    hover_fill: ColorU,
    corner_radius: f32,
    height: f32,
    on_click: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    state: InteractiveState,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl SplitSegment {
    pub(crate) fn new(
        content: Box<dyn Element>,
        fill: ColorU,
        hover_fill: ColorU,
        corner_radius: f32,
        height: f32,
    ) -> Self {
        Self {
            content,
            fill,
            hover_fill,
            corner_radius,
            height,
            on_click: None,
            state: InteractiveState::default(),
            size: None,
            origin: None,
        }
    }

    pub(crate) fn with_on_click<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_click = Some(Rc::new(RefCell::new(callback)));
        self
    }
}

impl Element for SplitSegment {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let content = self.content.layout(constraint, ctx, app);
        let size = vec2f(content.x, content.y.max(self.height));
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let size = self.size.unwrap_or(Vector2F::zero());
        let bounds = rectf(origin.x, origin.y, size.x, size.y);
        let fill = if ctx.hovered(bounds) {
            self.hover_fill
        } else {
            self.fill
        };
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.fill_rounded_rect(bounds, fill, self.corner_radius);
        }
        let content_size = self.content.size().unwrap_or(Vector2F::zero());
        self.content.paint(
            vec2f(origin.x, origin.y + (size.y - content_size.y) / 2.0),
            ctx,
            app,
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
        ctx: &mut EventContext,
        _app: &AppContext,
    ) -> bool {
        let bounds = match self.bounds() {
            Some(bounds) => bounds,
            None => return false,
        };
        let cb = self.on_click.clone();
        let mut on_click = move || {
            if let Some(cb) = cb.as_ref() {
                (cb.borrow_mut())();
            }
        };
        handle_mouse_event(&mut self.state, event, bounds, ctx, &mut on_click)
    }
}
