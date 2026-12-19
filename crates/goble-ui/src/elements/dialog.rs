use std::cell::RefCell;
use std::rc::Rc;

use crate::color::ColorU;
use crate::elements::{
    AppContext, Element, EventContext, LayoutContext, PaintContext, Point, SizeConstraint,
};
use crate::event::DispatchedEvent;
use crate::geometry::{vec2f, PointF, RectF, Size2F, Vector2F};

/// Default width of a dialog panel.
pub const DIALOG_DEFAULT_WIDTH: f32 = 480.0;

/// Dimmed backdrop color used while a dialog is open.
const BACKDROP_COLOR: ColorU = ColorU::new(0, 0, 0, 110);

/// A centered modal panel with a dimmed backdrop.
///
/// When `open` is false the dialog occupies zero space and ignores events, so
/// the underlying UI is fully interactive. When open it paints a dimmed
/// backdrop over the whole area plus the panel centered in it; clicking the
/// backdrop fires `on_close`.
///
/// `with_inset` swaps the centered box for a panel that fills the area minus
/// the inset on every side — the shape a full-surface menu (Settings) wants,
/// where the panel reads as the window's own surface rather than a floating
/// card.
pub struct Dialog {
    child: Box<dyn Element>,
    open: bool,
    width: f32,
    /// The largest share of the available height the panel may take. A model
    /// editor overlays the Settings sheet without covering it, so it keeps a
    /// visibly lower cap than the full-height sheet.
    height_fraction: f32,
    /// An optional absolute height cap (in points) applied on top of the
    /// fraction. A compact modal uses both so a tall window does not grow the
    /// panel past the form's own measure while a short window still clamps it.
    max_height: Option<f32>,
    /// When set, the panel fills the constraint minus this inset all round and
    /// `width` is ignored.
    inset: Option<f32>,
    /// Space kept free at the top (the window's own chrome) so the dialog does
    /// not cover or capture the topbar.
    top_inset: f32,
    on_close: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    /// Whether Escape closes it. Off by default: the shortcuts panel and
    /// onboarding handle Escape themselves before a dialog would.
    close_on_escape: bool,
    size: Option<Vector2F>,
    origin: Option<Point>,
    panel_origin: Vector2F,
    panel_size: Vector2F,
    /// The pointer position from the last move, so scroll events (which carry
    /// no position) can be consumed while the dialog is up.
    cursor: Option<Vector2F>,
}

impl Dialog {
    pub fn new(child: Box<dyn Element>) -> Self {
        Self {
            child,
            open: false,
            width: DIALOG_DEFAULT_WIDTH,
            height_fraction: 0.9,
            max_height: None,
            inset: None,
            top_inset: 0.0,
            on_close: None,
            close_on_escape: false,
            size: None,
            origin: None,
            panel_origin: Vector2F::zero(),
            panel_size: Vector2F::zero(),
            cursor: None,
        }
    }

    pub fn with_open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    pub fn with_width(mut self, width: f32) -> Self {
        self.width = width.max(0.0);
        self
    }

    /// Cap the panel at this share of the available height (0.9 by default).
    /// The cap also clamps to the window, so a short window still shows the
    /// whole panel and only its content scrolls.
    pub fn with_height_fraction(mut self, fraction: f32) -> Self {
        self.height_fraction = fraction.clamp(0.1, 1.0);
        self
    }

    /// Cap the panel at this absolute height in points, on top of the height
    /// fraction. The panel still sizes to its content below the cap.
    pub fn with_max_height(mut self, height: f32) -> Self {
        self.max_height = Some(height.max(0.0));
        self
    }

    /// Make the panel fill the constraint minus `inset` on every side instead
    /// of being a centered box of `width`. `width` is then ignored.
    pub fn with_inset(mut self, inset: f32) -> Self {
        self.inset = Some(inset.max(0.0));
        self
    }

    /// Reserve `top` points at the top of the window (the general topbar) and
    /// lay the dialog out in the remaining area.
    pub fn with_top_inset(mut self, top: f32) -> Self {
        self.top_inset = top.max(0.0);
        self
    }

    /// Close on Escape as well as on a backdrop click.
    pub fn with_close_on_escape(mut self, close: bool) -> Self {
        self.close_on_escape = close;
        self
    }

    pub fn with_on_close<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_close = Some(Rc::new(RefCell::new(callback)));
        self
    }
}

impl Element for Dialog {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        if !self.open {
            self.size = Some(Vector2F::zero());
            self.panel_origin = Vector2F::zero();
            self.panel_size = Vector2F::zero();
            return Vector2F::zero();
        }
        let area = vec2f(
            constraint.max.x,
            (constraint.max.y - self.top_inset).max(0.0),
        );
        if let Some(inset) = self.inset {
            // Inset mode: the panel is the window surface minus a small margin,
            // anchored at the top-left rather than centered.
            let inset = inset
                .min(constraint.max.x * 0.5)
                .min(constraint.max.y * 0.5);
            let panel_width = (area.x - inset * 2.0).max(0.0);
            let panel_height = (area.y - inset * 2.0).max(0.0);
            let panel_constraint = SizeConstraint::new(
                vec2f(panel_width, panel_height),
                vec2f(panel_width, panel_height),
            );
            self.child.layout(panel_constraint, ctx, app);
            self.panel_origin = vec2f(inset, self.top_inset + inset);
            self.panel_size = vec2f(panel_width, panel_height);
            let size = vec2f(constraint.max.x, constraint.max.y);
            self.size = Some(size);
            return size;
        }
        let panel_width = self.width.min(constraint.max.x).max(0.0);
        // Force the panel to the dialog width so the form fields fill it, and
        // cap the height so a tall panel stays centered on screen.
        let mut max_height = (area.y * self.height_fraction).max(0.0);
        if let Some(cap) = self.max_height {
            max_height = max_height.min(cap);
        }
        let panel_constraint =
            SizeConstraint::new(vec2f(panel_width, 0.0), vec2f(panel_width, max_height));
        let child_size = self.child.layout(panel_constraint, ctx, app);
        self.panel_origin = vec2f(
            ((constraint.max.x - panel_width) * 0.5).max(0.0),
            self.top_inset + ((area.y - child_size.y) * 0.5).max(0.0),
        );
        self.panel_size = vec2f(panel_width, child_size.y);
        let size = vec2f(constraint.max.x, constraint.max.y);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        if !self.open {
            return;
        }
        let size = self.size.unwrap_or(Vector2F::zero());
        if let Some(renderer) = ctx.renderer.as_mut() {
            // The scrim covers the whole window, including the general
            // topbar; only the panel's layout is inset below that bar.
            let backdrop = RectF::new(PointF::new(origin.x, origin.y), Size2F::new(size.x, size.y));
            renderer.fill_rounded_rect(backdrop, BACKDROP_COLOR, 0.0);
        }
        let child_origin = vec2f(
            origin.x + self.panel_origin.x,
            origin.y + self.panel_origin.y,
        );
        self.child.paint(child_origin, ctx, app);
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
        if !self.open {
            // A backdrop press dismissed a dialog; the release that follows
            // belongs to that dismissal, not to whatever the scrim uncovered.
            return matches!(event, DispatchedEvent::MouseUp { .. })
                && app.modal_dismiss_press.replace(false);
        }
        let origin = match self.origin {
            Some(p) => p.xy(),
            None => return false,
        };
        let full_bounds = match self.bounds() {
            Some(b) => b,
            None => return false,
        };
        let panel_bounds = RectF::new(
            PointF::new(
                origin.x + self.panel_origin.x,
                origin.y + self.panel_origin.y,
            ),
            Size2F::new(self.panel_size.x, self.panel_size.y),
        );
        let cb = self.on_close.clone();
        if let DispatchedEvent::MouseMove { position } = event {
            self.cursor = Some(*position);
            let point = PointF::new(position.x, position.y);
            // A modal owns the pointer: the app behind it must not see hover,
            // but the sheet's own rows and its Scrollable still do.
            if panel_bounds.contains(point) {
                let _ = self.child.dispatch_event(event, ctx, app);
            }
            return full_bounds.contains(point);
        }
        if let DispatchedEvent::Scroll { .. } = event {
            if let Some(cursor) = self.cursor {
                if full_bounds.contains(PointF::new(cursor.x, cursor.y)) {
                    // 333: the wheel belongs to the sheet's own Scrollable, not
                    // to the modal wrapper; still consume it so the shell behind
                    // does not scroll.
                    let _ = self.child.dispatch_event(event, ctx, app);
                    return true;
                }
            }
        }

        match event {
            DispatchedEvent::KeyDown { key, .. } if self.close_on_escape && key == "Escape" => {
                if let Some(cb) = cb.as_ref() {
                    (cb.borrow_mut())();
                }
                true
            }
            // A dialog without its own Escape handling still leaves Escape to
            // the surface (the shortcuts panel clears its filter first).
            DispatchedEvent::KeyDown { key, .. } if !self.close_on_escape && key == "Escape" => {
                self.child.dispatch_event(event, ctx, app)
            }
            // Every other key is the modal's: dispatch it into the sheet and
            // consume it whether or not the content used it, so a Tab, arrow
            // or letter can never reach the surface behind the scrim.
            DispatchedEvent::KeyDown { .. } => {
                let _ = self.child.dispatch_event(event, ctx, app);
                true
            }
            DispatchedEvent::MouseDown { position, .. } => {
                // A fresh press belongs to this dialog, never to an older
                // dismissal's release.
                app.modal_dismiss_press.set(false);
                if panel_bounds.contains(PointF::new(position.x, position.y)) {
                    // A press inside the sheet always belongs to the sheet,
                    // even on its padding where no child claims it.
                    let _ = self.child.dispatch_event(event, ctx, app);
                    return true;
                }
                if full_bounds.contains(PointF::new(position.x, position.y)) {
                    // Click on the backdrop closes the dialog. Remember the
                    // press so the matching release is swallowed too.
                    app.modal_dismiss_press.set(true);
                    if let Some(cb) = cb.as_ref() {
                        (cb.borrow_mut())();
                    }
                    return true;
                }
                false
            }
            DispatchedEvent::MouseUp { position, .. } => {
                if app.modal_dismiss_press.replace(false) {
                    return true;
                }
                if panel_bounds.contains(PointF::new(position.x, position.y)) {
                    let _ = self.child.dispatch_event(event, ctx, app);
                    return true;
                }
                full_bounds.contains(PointF::new(position.x, position.y))
            }
            _ => self.child.dispatch_event(event, ctx, app),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elements::{
        AppContext, Container, CrossAxisAlignment, Empty, Fill, Flex, LayoutContext, MainAxisSize,
        PaintContext, Text,
    };
    use crate::event::DispatchedEvent;
    use crate::geometry::vec2f;
    use crate::render::RenderCommand;
    use crate::test_util::{command_counts, render_element};

    fn app() -> AppContext {
        AppContext::default()
    }

    #[test]
    fn closed_dialog_renders_nothing() {
        let app = app();
        let mut element = Dialog::new(Text::new("hi").finish()).finish();
        let commands = render_element(&mut element, vec2f(400.0, 400.0), &app);
        let counts = command_counts(&commands);
        assert_eq!(
            counts.fill_rect, 0,
            "closed dialog should paint no backdrop"
        );
    }

    #[test]
    fn open_dialog_fills_backdrop_and_centers_panel() {
        let app = app();
        let backdrop_color = crate::color::ColorU::new(0, 0, 0, 110);
        let mut element = Dialog::new(
            Container::new(Text::new("hi").finish())
                .with_background(Fill::Solid(
                    app.theme.color(crate::theme::ColorToken::Surface),
                ))
                .finish(),
        )
        .with_open(true)
        .with_width(200.0)
        .finish();
        let commands = render_element(&mut element, vec2f(400.0, 400.0), &app);

        let has_backdrop = commands.iter().any(
            |c| matches!(c, RenderCommand::FillRect { color, .. } if *color == backdrop_color),
        );
        assert!(has_backdrop, "open dialog should paint a dimmed backdrop");

        let counts = command_counts(&commands);
        assert_eq!(counts.fill_rect, 2, "backdrop + panel background");
        assert!(counts.draw_text > 0, "panel content should render text");
    }

    #[test]
    fn inset_dialog_fills_the_viewport_minus_the_inset() {
        let app = app();
        let mut element = Dialog::new(
            Container::new(Text::new("hi").finish())
                .with_background(Fill::Solid(
                    app.theme.color(crate::theme::ColorToken::Surface),
                ))
                .finish(),
        )
        .with_open(true)
        .with_inset(12.0)
        .finish();
        let commands = render_element(&mut element, vec2f(400.0, 300.0), &app);

        let panel = commands.iter().find_map(|c| match c {
            RenderCommand::FillRect { rect, color, .. }
                if *color == app.theme.color(crate::theme::ColorToken::Surface) =>
            {
                Some(*rect)
            }
            _ => None,
        });
        let panel = panel.expect("inset dialog should paint its panel background");
        assert_eq!(panel.min_x(), 12.0);
        assert_eq!(panel.min_y(), 12.0);
        assert_eq!(panel.width(), 400.0 - 24.0);
        assert_eq!(panel.height(), 300.0 - 24.0);
    }

    #[test]
    fn height_fraction_caps_a_tall_panel_and_keeps_it_centered() {
        let app = app();
        let mut element = Dialog::new(
            Container::new(
                Flex::column()
                    .with_main_axis_size(MainAxisSize::Max)
                    .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
                    .finish(),
            )
            .with_background(Fill::Solid(
                app.theme.color(crate::theme::ColorToken::Surface),
            ))
            .finish(),
        )
        .with_open(true)
        .with_width(200.0)
        .with_height_fraction(0.5)
        .finish();
        let commands = render_element(&mut element, vec2f(400.0, 400.0), &app);
        let panel = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. }
                    if *color == app.theme.color(crate::theme::ColorToken::Surface) =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .expect("the dialog panel background");
        assert_eq!(panel.height(), 200.0, "half the 400pt viewport");
        assert_eq!(panel.min_y(), 100.0, "the capped panel stays centered");
    }

    #[test]
    fn click_outside_fires_on_close() {
        let app = app();
        let closed = Rc::new(RefCell::new(false));
        let closed_clone = closed.clone();
        let mut element = Dialog::new(Text::new("hi").finish())
            .with_open(true)
            .with_width(200.0)
            .with_on_close(move || *closed_clone.borrow_mut() = true)
            .finish();

        element.layout(
            SizeConstraint::loose(vec2f(400.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        element.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);

        let mut event_ctx = crate::elements::EventContext::default();
        let handled = element.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: vec2f(5.0, 5.0),
                button: 0,
            },
            &mut event_ctx,
            &app,
        );
        assert!(handled, "backdrop click should be consumed");
        assert!(*closed.borrow(), "backdrop click should fire on_close");
    }

    #[test]
    fn escape_closes_only_when_asked() {
        let app = app();
        let closed = Rc::new(RefCell::new(false));
        let closed_clone = closed.clone();
        let mut element = Dialog::new(Text::new("hi").finish())
            .with_open(true)
            .with_width(200.0)
            .with_close_on_escape(true)
            .with_on_close(move || *closed_clone.borrow_mut() = true)
            .finish();
        element.layout(
            SizeConstraint::loose(vec2f(400.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        element.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);
        let mut ctx = crate::elements::EventContext::default();
        let handled = element.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "Escape".to_string(),
                modifiers: Default::default(),
            },
            &mut ctx,
            &app,
        );
        assert!(handled, "the overlay consumes its Escape");
        assert!(*closed.borrow(), "Escape asked the overlay to close");

        // Without the flag the dialog leaves Escape to the surface (the
        // shortcuts panel clears its filter before closing).
        let mut plain = Dialog::new(Text::new("hi").finish())
            .with_open(true)
            .with_width(200.0)
            .with_on_close(|| {})
            .finish();
        plain.layout(
            SizeConstraint::loose(vec2f(400.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        plain.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);
        let handled = plain.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "Escape".to_string(),
                modifiers: Default::default(),
            },
            &mut ctx,
            &app,
        );
        assert!(!handled, "the default dialog does not eat Escape");
    }

    #[test]
    #[test]
    fn click_inside_panel_dispatches_to_child() {
        let app = app();
        let closed = Rc::new(RefCell::new(false));
        let closed_clone = closed.clone();
        let mut element = Dialog::new(Text::new("hi").finish())
            .with_open(true)
            .with_width(200.0)
            .with_on_close(move || *closed_clone.borrow_mut() = true)
            .finish();

        element.layout(
            SizeConstraint::loose(vec2f(400.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        element.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);

        // The panel is 200 wide centered in a 400 viewport, so the center
        // (200, 200) is inside the panel.
        let mut event_ctx = crate::elements::EventContext::default();
        let handled = element.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: vec2f(200.0, 200.0),
                button: 0,
            },
            &mut event_ctx,
            &app,
        );
        assert!(!*closed.borrow(), "click inside panel should not close");
        assert!(handled, "an open modal consumes a press inside its sheet");
    }

    #[test]
    fn a_click_inside_the_panel_is_consumed_even_when_no_child_takes_it() {
        let app = app();
        let closed = Rc::new(RefCell::new(false));
        let closed_clone = closed.clone();
        let mut element = Dialog::new(Text::new("hi").finish())
            .with_open(true)
            .with_width(200.0)
            .with_on_close(move || *closed_clone.borrow_mut() = true)
            .finish();
        element.layout(
            SizeConstraint::loose(vec2f(400.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        element.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);
        let mut ctx = crate::elements::EventContext::default();
        for event in [
            DispatchedEvent::MouseDown {
                position: vec2f(200.0, 200.0),
                button: 0,
            },
            DispatchedEvent::MouseUp {
                position: vec2f(200.0, 200.0),
                button: 0,
            },
        ] {
            assert!(
                element.dispatch_event(&event, &mut ctx, &app),
                "the modal consumes {event:?} even when the child ignores it"
            );
        }
        assert!(
            !*closed.borrow(),
            "a press inside the sheet never dismisses it"
        );
    }

    #[test]
    fn a_release_after_a_backdrop_dismissal_is_swallowed_across_a_rebuild() {
        let app = app();
        let closed = Rc::new(RefCell::new(false));
        let closed_clone = closed.clone();
        let mut element = Dialog::new(Empty::new().finish())
            .with_open(true)
            .with_width(200.0)
            .with_on_close(move || *closed_clone.borrow_mut() = true)
            .finish();
        element.layout(
            SizeConstraint::loose(vec2f(400.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        element.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);
        let mut ctx = crate::elements::EventContext::default();
        assert!(element.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: vec2f(5.0, 5.0),
                button: 0,
            },
            &mut ctx,
            &app,
        ));
        assert!(*closed.borrow(), "the backdrop press dismisses the dialog");

        // The next frame builds a closed dialog (the open one is gone); the
        // release still belongs to the dismissal, not to the sheet below.
        let mut rebuilt = Dialog::new(Empty::new().finish())
            .with_open(false)
            .finish();
        let up = DispatchedEvent::MouseUp {
            position: vec2f(5.0, 5.0),
            button: 0,
        };
        assert!(
            rebuilt.dispatch_event(&up, &mut ctx, &app),
            "the release after a scrim dismissal is swallowed"
        );
        assert!(
            !rebuilt.dispatch_event(&up, &mut ctx, &app),
            "only the matching release is swallowed"
        );
    }

    #[test]
    fn an_open_dialog_consumes_keys_it_does_not_use() {
        let app = app();
        let mut element = Dialog::new(Empty::new().finish())
            .with_open(true)
            .with_width(200.0)
            .finish();
        element.layout(
            SizeConstraint::loose(vec2f(400.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        element.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);
        let mut ctx = crate::elements::EventContext::default();
        for key in ["Tab", "a", "ArrowDown", "Enter"] {
            assert!(
                element.dispatch_event(
                    &DispatchedEvent::KeyDown {
                        key: key.to_string(),
                        modifiers: Default::default(),
                    },
                    &mut ctx,
                    &app,
                ),
                "the open modal consumes {key}"
            );
        }
    }
}
