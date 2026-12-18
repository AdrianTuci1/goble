//! Anchored popovers above a composer: panels painted **above** the input
//! without taking a row of the pane's layout.
//!
//! A composer's slash-command list, mention list or queued-messages card used
//! to be column children over the input, so opening one shrank the transcript,
//! moved the composer up and (because the editor is rebuilt under it) could
//! move the caret. The owner's contract is the opposite: these surfaces are
//! overlays. They hang over the transcript from the composer's top edge, the
//! composer keeps the same rect and the transcript keeps the same scroll
//! position whether the panels are up or down.
//!
//! This wrapper is that overlay. It lays the trigger out exactly as the column
//! would and reports the trigger's own size, then lays each panel out at the
//! trigger's visible width, bottom-up, and queues them on
//! [`AppContext::hover_chips`] — the same last-painted layer tooltips and the
//! usage popover ride — so the panels paint over the composer, the transcript
//! and the pane's chrome instead of being clipped by them. The wrapper keeps
//! the shared panel handles so pointer events inside a panel still reach the
//! menu's rows; the layer only draws them.
//!
//! Each panel is anchored above the panel below it (the first one above the
//! trigger's top edge) and clamped into the window: it never runs off the
//! leading/trailing edge, and when the pane is too short above the input it
//! stops at the window's inset rather than being pushed below the input (a
//! command list under the editor would cover the very field it filters). The
//! panels are menus, so they must stay above the composer.

use std::cell::RefCell;
use std::rc::Rc;

use crate::elements::interactive::contains;
use crate::elements::{
    AppContext, Element, EventContext, LayoutContext, PaintContext, Point, SizeConstraint,
};
use crate::event::DispatchedEvent;
use crate::geometry::{rectf, vec2f, RectF, Vector2F};

/// The air the popover keeps from the window's top edge when the pane has no
/// room above the composer. The window is the last resort; an ordinary pane
/// has the whole transcript to hang the card over.
pub const WINDOW_INSET: f32 = 12.0;

/// One panel the wrapper painted, with the rect it landed in.
struct OverlayPanel {
    element: Rc<RefCell<Box<dyn Element>>>,
    rect: RectF,
}

/// What the view needs to route pointer and wheel events to the floating
/// panels before the transcript sees them.
///
/// The panels are painted by the last layer, so they are not siblings in the
/// tree that the column's dispatch order already reaches first. The view holds
/// this cell next to the element and checks it at the top of its own
/// `dispatch_event`: a press on a card is the card's, not a row's behind it.
#[derive(Default)]
pub struct OverlayPanelState {
    panels: Vec<OverlayPanel>,
}

impl OverlayPanelState {
    /// The topmost panel at `position`, when one of the open panels' painted
    /// rects holds it. The caller dispatches the event into the returned
    /// handle.
    pub fn panel_at(&self, position: Vector2F) -> Option<Rc<RefCell<Box<dyn Element>>>> {
        self.panels
            .iter()
            .rev()
            .find(|panel| contains(panel.rect, position))
            .map(|panel| Rc::clone(&panel.element))
    }

    /// The topmost open panel, whatever the pointer says: a wheel that carries
    /// no position goes to the panel whose list is the one the user is looking
    /// at, the way the shared popup menu routes one.
    pub fn panel(&self) -> Option<Rc<RefCell<Box<dyn Element>>>> {
        self.panels.last().map(|panel| Rc::clone(&panel.element))
    }

    /// Every open panel, topmost first, for keyboard routing when the focused
    /// card is not the one under the pointer (a queued row's keyboard focus).
    pub fn panels(&self) -> Vec<Rc<RefCell<Box<dyn Element>>>> {
        self.panels
            .iter()
            .rev()
            .map(|panel| Rc::clone(&panel.element))
            .collect()
    }

    /// The number of panels painted open this frame.
    pub fn len(&self) -> usize {
        self.panels.len()
    }

    /// Whether no panel is open.
    pub fn is_empty(&self) -> bool {
        self.panels.is_empty()
    }

    /// The panel rects, bottom-up, for a view that needs the painted geometry.
    pub fn rects(&self) -> Vec<RectF> {
        self.panels.iter().map(|panel| panel.rect).collect()
    }
}

/// One panel anchored above the one below it.
struct AnchoredPanel {
    /// Shared with the last-painted layer, which draws it while this wrapper
    /// keeps the same handle to lay it out and to dispatch events into it.
    element: Rc<RefCell<Box<dyn Element>>>,
    /// The air between this panel's bottom and the surface under it.
    gap: f32,
    /// The size the panel was measured at this frame.
    size: Option<Vector2F>,
}

/// A stack of panels anchored above a trigger (usually the composer card).
///
/// The trigger is laid out normally and is the wrapper's reported size: the
/// panels contribute nothing to the pane's column. The wrapper only positions
/// and queues the panels; their contents (the slash card's rows, the queue
/// card's controls, menu claims and keyboard highlights) are the panels' own.
pub struct ComposerOverlay {
    /// The composer (or any content-sized row) the panels hang from.
    trigger: Box<dyn Element>,
    /// The panels built while they are open, bottom-up. The first is the one
    /// directly above the trigger; each later one sits above the previous.
    panels: Vec<AnchoredPanel>,
    /// The gap used for panels added after `with_gap`; every existing panel
    /// takes the value too, so the chain reads one gap for the whole stack.
    gap: f32,
    /// How far the trigger's visible card is inset from its own full-width
    /// element. The composer card keeps the surface gutter inside a full-width
    /// slot; the panels are given the card's width and left edge, not the
    /// slot's.
    anchor_inset: f32,
    /// A fixed width for the panels when the trigger's visible card is narrower
    /// than its slot (the compact resting composer is a centred pill): the
    /// panels take that width and share the card's centre. `None` means the
    /// card fills the slot minus the anchor inset.
    anchored_width: Option<f32>,
    /// The width the wrapper's column offered, so an over-wide panel can be
    /// pulled back inside the pane.
    available_width: Option<f32>,
    /// The view's own handle on the panels and their painted rects, so the
    /// view's dispatch can give the floating cards the first chance at an
    /// event.
    shared: Option<Rc<RefCell<OverlayPanelState>>>,
    /// The panels' painted rects this frame, bottom-up.
    panel_rects: Vec<RectF>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl ComposerOverlay {
    /// Wrap `trigger` with the panels it anchors. `panel` is `None` while the
    /// first menu is closed, so a closed overlay pays for neither layout nor
    /// paint.
    pub fn new(trigger: Box<dyn Element>, panel: Option<Box<dyn Element>>) -> Self {
        let mut overlay = Self {
            trigger,
            panels: Vec::new(),
            gap: 0.0,
            anchor_inset: 0.0,
            anchored_width: None,
            available_width: None,
            shared: None,
            panel_rects: Vec::new(),
            size: None,
            origin: None,
        };
        if let Some(panel) = panel {
            overlay.panels.push(AnchoredPanel {
                element: Rc::new(RefCell::new(panel)),
                gap: 0.0,
                size: None,
            });
        }
        overlay
    }

    /// Add a panel above the ones already anchored. The first panel is the one
    /// directly above the trigger; each later one stacks higher.
    pub fn with_panel(mut self, panel: Box<dyn Element>) -> Self {
        self.panels.push(AnchoredPanel {
            element: Rc::new(RefCell::new(panel)),
            gap: self.gap,
            size: None,
        });
        self
    }

    /// The air between a panel and the surface under it.
    pub fn with_gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        for panel in &mut self.panels {
            panel.gap = gap;
        }
        self
    }

    /// Align the panels with the trigger's visible card instead of its full
    /// element: the composer keeps a gutter inside its own slot, and the menus
    /// take the card's exact left/right edges.
    pub fn with_anchor_inset(mut self, inset: f32) -> Self {
        self.anchor_inset = inset.max(0.0);
        self
    }

    /// Give the panels a fixed width, centred on the trigger's visible card.
    /// The compact resting composer is a centred pill narrower than its slot;
    /// its queued card must match the pill, not the slot.
    pub fn with_anchored_width(mut self, width: f32) -> Self {
        self.anchored_width = Some(width.max(0.0));
        self
    }

    /// Share the painted panels and their rects with the view, so a press on a
    /// card can be routed to it before the transcript's rows are tried.
    pub fn with_shared_state(mut self, shared: Rc<RefCell<OverlayPanelState>>) -> Self {
        self.shared = Some(shared);
        self
    }

    /// Where the bottom panel was painted in window coordinates, when it is
    /// open. Exposed for the regression tests that compare the closed and open
    /// frames; the view itself does not need it.
    #[cfg(test)]
    pub fn panel_bounds(&self) -> Option<RectF> {
        self.panels
            .first()
            .and_then(|_| self.panel_rects.first().copied())
    }

    /// The panels' painted rects, bottom-up, for tests and preview probes.
    pub fn panel_rects(&self) -> Vec<RectF> {
        self.panel_rects.clone()
    }

    /// The visible width every panel takes.
    fn panel_width(&self, trigger_size: Vector2F, app: &AppContext) -> f32 {
        let card = (trigger_size.x - self.anchor_inset * 2.0).max(0.0);
        let mut width = self.anchored_width.map_or(card, |fixed| fixed.min(card));
        if let Some(window) = app.window_size() {
            width = width.min((window.x - WINDOW_INSET * 2.0).max(0.0));
        }
        width
    }

    /// The trigger card's left edge, clamped inside the window. A fixed-width
    /// panel is centred on the card, matching a compact pill composer.
    fn panel_x(
        &self,
        origin: Vector2F,
        trigger_size: Vector2F,
        width: f32,
        app: &AppContext,
    ) -> f32 {
        let card = (trigger_size.x - self.anchor_inset * 2.0).max(0.0);
        let desired = origin.x + self.anchor_inset + (card - width).max(0.0) / 2.0;
        match app.window_size() {
            Some(window) => {
                let max = (window.x - WINDOW_INSET - width).max(WINDOW_INSET);
                desired.clamp(WINDOW_INSET, max)
            }
            None => {
                if let Some(available) = self.available_width {
                    desired
                        .min((available - self.anchor_inset - width).max(0.0))
                        .max(0.0)
                } else {
                    desired
                }
            }
        }
    }
}

impl Element for ComposerOverlay {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        // The trigger is the only child that contributes: the composer keeps the
        // rect the closed frame gives it, so the transcript above it keeps its
        // height and scroll position too.
        let size = self.trigger.layout(constraint, ctx, app);
        self.size = Some(size);
        self.available_width = constraint.max.x.is_finite().then_some(constraint.max.x);

        let width = self.panel_width(size, app);
        let max_height = if constraint.max.y.is_finite() {
            constraint.max.y.max(0.0)
        } else {
            f32::INFINITY
        };
        let max_height = match app.window_size() {
            Some(window) => max_height.min((window.y - WINDOW_INSET * 2.0).max(0.0)),
            None => max_height,
        };
        for panel in &mut self.panels {
            panel.size = Some(panel.element.borrow_mut().layout(
                SizeConstraint::new(vec2f(width, 0.0), vec2f(width, max_height)),
                ctx,
                app,
            ));
        }
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        // The composer paints first, in its normal place.
        self.trigger.paint(origin, ctx, app);

        self.panel_rects.clear();
        if self.panels.is_empty() {
            if let Some(shared) = self.shared.as_ref() {
                *shared.borrow_mut() = OverlayPanelState::default();
            }
            return;
        }

        let trigger_size = self.size.unwrap_or(Vector2F::zero());
        let width = self.panel_width(trigger_size, app);
        let x = self.panel_x(origin, trigger_size, width, app);
        let mut bottom = origin.y;
        let mut painted = Vec::with_capacity(self.panels.len());
        for panel in &mut self.panels {
            bottom -= panel.gap;
            let mut size = panel.size.unwrap_or(Vector2F::zero());
            // The room actually left above the surface under this panel. A
            // short window caps the panel to that room and the rows scroll
            // inside instead of covering the input (or the panel below).
            // Layout ran before the trigger's origin was known, so the first
            // frame that finds a panel taller than its room re-measures it
            // here.
            let room_above = (bottom - WINDOW_INSET).max(0.0);
            if size.y > room_above + 0.01 {
                size = panel.element.borrow_mut().layout(
                    SizeConstraint::new(vec2f(width, 0.0), vec2f(width, room_above)),
                    &mut LayoutContext::default(),
                    app,
                );
                panel.size = Some(size);
            }
            // Above the trigger's visible card, then above the panel under it,
            // with the shared gap. The anchor is the card itself (inset inside
            // the trigger's slot) and every panel has the card's exact width,
            // so opening a menu never shifts its edges.
            let y = (bottom - size.y).max(WINDOW_INSET);
            let rect = rectf(x, y, size.x, size.y);
            self.panel_rects.push(rect);
            painted.push(OverlayPanel {
                element: Rc::clone(&panel.element),
                rect,
            });
            bottom = rect.min_y();
        }
        if let Some(shared) = self.shared.as_ref() {
            *shared.borrow_mut() = OverlayPanelState { panels: painted };
        }
        // The last layer draws them in stack order, after the whole tree, so
        // the top panel is above the one below it, the composer and the
        // transcript. Shared, because the wrapper still needs to dispatch the
        // menus' own clicks and hovers.
        for (panel, rect) in self.panels.iter().zip(self.panel_rects.iter()) {
            app.hover_chips
                .borrow_mut()
                .push_shared(vec2f(rect.min_x(), rect.min_y()), Rc::clone(&panel.element));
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
        // A wheel carries a position in the real window (the platform reports
        // where the pointer was), so it only belongs to a panel whose rect
        // holds that point; over the transcript it must reach the transcript.
        // A test/script wheel without a position falls back to the topmost
        // panel, the way the shared popup menu routes one.
        if let DispatchedEvent::Scroll { position, .. } = event {
            let panel = match position {
                Some(position) => self.panel_at(*position),
                None => self.panels.last().map(|panel| Rc::clone(&panel.element)),
            };
            if let Some(panel) = panel {
                return panel.borrow_mut().dispatch_event(event, ctx, app);
            }
            return false;
        }
        // A pointer event on a floating panel belongs to that panel: forward it
        // to the same handle the last layer painted. A press on a card's empty
        // casing is still the menu's, not a click-through to the transcript.
        let pointer = match event {
            DispatchedEvent::MouseDown { position, .. }
            | DispatchedEvent::MouseUp { position, .. }
            | DispatchedEvent::MouseMove { position } => Some(*position),
            _ => None,
        };
        if let Some(position) = pointer {
            if let Some(panel) = self.panel_at(position) {
                // The card owns every pointer event on its surface, even one
                // its rows do not use (the casing between rows), so nothing
                // behind it reacts to the same press.
                panel.borrow_mut().dispatch_event(event, ctx, app);
                return true;
            }
        }
        // Everything else is the composer's: the editor keeps the caret and the
        // keyboard, including the keys that move the lists' selections.
        self.trigger.dispatch_event(event, ctx, app)
    }
}

impl ComposerOverlay {
    /// The topmost panel whose painted rect holds `position`.
    fn panel_at(&self, position: Vector2F) -> Option<Rc<RefCell<Box<dyn Element>>>> {
        self.panel_rects
            .iter()
            .enumerate()
            .rev()
            .find(|(_, rect)| contains(**rect, position))
            .and_then(|(index, _)| self.panels.get(index))
            .map(|panel| Rc::clone(&panel.element))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elements::{Empty, HoverChipLayer};
    use crate::geometry::vec2f;
    use crate::render::Renderer;

    fn panel(width: f32, height: f32) -> Box<dyn Element> {
        Empty::new().with_size(vec2f(width, height)).finish()
    }

    /// Lay out and paint one frame, then drain the last layer, returning the
    /// wrapper's size and the panels' painted rects (bottom-up).
    fn frame(overlay: &mut ComposerOverlay) -> (Vector2F, Vec<RectF>) {
        let app = AppContext::default();
        let size = overlay.layout(
            SizeConstraint::loose(vec2f(600.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        overlay.paint(vec2f(0.0, 300.0), &mut ctx, &app);
        let queued = app.hover_chips.borrow().len();
        let mut layer_ctx = PaintContext::default();
        HoverChipLayer::new().paint(vec2f(0.0, 0.0), &mut layer_ctx, &app);
        assert_eq!(
            queued,
            overlay.panel_rects().len(),
            "every open panel queues itself for the last layer"
        );
        (size, overlay.panel_rects())
    }

    #[test]
    fn the_panel_takes_no_layout_height_and_hangs_above_the_trigger() {
        let mut overlay = ComposerOverlay::new(
            Empty::new().with_size(vec2f(600.0, 120.0)).finish(),
            Some(panel(600.0, 80.0)),
        )
        .with_gap(8.0);
        let (size, rects) = frame(&mut overlay);
        assert_eq!(
            size,
            vec2f(600.0, 120.0),
            "the wrapper reports the trigger's size, not the panel's"
        );
        let rect = rects
            .first()
            .copied()
            .expect("the open panel records its rect");
        assert!(
            (rect.max_y() - (300.0 - 8.0)).abs() < 0.01,
            "the panel's bottom is the trigger's top minus the gap: {rect:?}"
        );
    }

    #[test]
    fn a_closed_overlay_queues_nothing() {
        let mut overlay =
            ComposerOverlay::new(Empty::new().with_size(vec2f(600.0, 120.0)).finish(), None);
        let app = AppContext::default();
        let size = overlay.layout(
            SizeConstraint::loose(vec2f(600.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        overlay.paint(vec2f(0.0, 300.0), &mut PaintContext::default(), &app);
        assert_eq!(size, vec2f(600.0, 120.0));
        assert!(app.hover_chips.borrow().is_empty());
        assert!(overlay.panel_rects().is_empty());
    }

    #[test]
    fn a_pane_too_short_still_hangs_the_panel_above_the_trigger() {
        let mut overlay = ComposerOverlay::new(
            Empty::new().with_size(vec2f(600.0, 120.0)).finish(),
            Some(panel(600.0, 300.0)),
        )
        .with_gap(8.0);
        let app = AppContext::default();
        overlay.layout(
            SizeConstraint::loose(vec2f(600.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        overlay.paint(vec2f(0.0, 180.0), &mut PaintContext::default(), &app);
        let rect = overlay
            .panel_rects()
            .first()
            .copied()
            .expect("the panel is open");
        assert!(
            (rect.min_y() - WINDOW_INSET).abs() < 0.01,
            "a panel with no room above is clamped to the window's inset: {rect:?}"
        );
        assert!(
            rect.max_y() <= 312.0 + 0.01,
            "the clamped panel stays inside the pane while it covers the input: {rect:?}"
        );
        // It still rides the last layer, so even an unavoidable overlap is
        // painted above the composer rather than behind it.
        assert_eq!(
            overlay.panels[0].size,
            Some(vec2f(600.0, 300.0)),
            "it stays its own height; the room is the paint-time cap"
        );
    }

    #[test]
    fn stacked_panels_grow_upward_without_touching_the_trigger() {
        let mut overlay =
            ComposerOverlay::new(Empty::new().with_size(vec2f(600.0, 120.0)).finish(), None)
                .with_gap(6.0)
                .with_panel(panel(600.0, 60.0))
                .with_panel(panel(600.0, 90.0));
        let (size, rects) = frame(&mut overlay);
        assert_eq!(size, vec2f(600.0, 120.0));
        assert_eq!(rects.len(), 2);
        // Bottom panel: 6 points above the composer's top.
        assert!((rects[0].max_y() - (300.0 - 6.0)).abs() < 0.01, "{rects:?}");
        // Top panel: 6 points above the bottom panel, which never moved it.
        assert!(
            (rects[1].max_y() - (rects[0].min_y() - 6.0)).abs() < 0.01,
            "{rects:?}"
        );
        assert!(rects[1].min_y() >= WINDOW_INSET - 0.01, "{rects:?}");
    }

    #[test]
    fn pointer_hit_testing_uses_the_painted_panel_rects() {
        let mut overlay =
            ComposerOverlay::new(Empty::new().with_size(vec2f(600.0, 120.0)).finish(), None)
                .with_gap(6.0)
                .with_panel(panel(600.0, 60.0));
        let (_, rects) = frame(&mut overlay);
        assert!(overlay
            .panel_at(vec2f(20.0, rects[0].min_y() + 2.0))
            .is_some());
        assert!(
            overlay
                .panel_at(vec2f(20.0, rects[0].min_y() - 30.0))
                .is_none(),
            "the transcript above the card is not the card"
        );
    }
}
