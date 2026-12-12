use std::cell::RefCell;
use std::rc::Rc;

use crate::color::ColorU;
use crate::elements::interactive::{handle_mouse_event, InteractiveState};
use crate::elements::{
    AppContext, Element, EventContext, LayoutContext, PaintContext, Point, SizeConstraint,
};
use crate::event::DispatchedEvent;
use crate::geometry::{rectf, vec2f, Vector2F};
use crate::theme::SpacingToken;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonVariant {
    Default,
    Primary,
    Ghost,
    /// A bare outline with no fill — the secondary control for a surface that
    /// is already dark, where a raised fill would read as another panel. The
    /// outline is a light gray (the text color) unless `border_color` says
    /// otherwise; the child keeps its own color.
    Outline,
}

impl Default for ButtonVariant {
    fn default() -> Self {
        ButtonVariant::Default
    }
}

pub struct Button {
    child: Box<dyn Element>,
    state: InteractiveState,
    variant: ButtonVariant,
    disabled: bool,
    /// The fill's corner radius. `None` uses the theme's radius.
    corner_radius: Option<f32>,
    /// Draw the fill and outline as a full pill: the radius is half the
    /// laid-out height, so it stays round at any height.
    pill: bool,
    /// An override for the primary variant's fill. Hover and pressed shades
    /// are derived from this base, so a caller can pass the app's live accent
    /// without the button hardcoding a colour.
    primary_color: Option<ColorU>,
    /// The default variant's outline colour. `None` uses `ColorToken::Border`.
    border_color: Option<ColorU>,
    on_click: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl Button {
    pub fn new(child: Box<dyn Element>) -> Self {
        Self {
            child,
            state: InteractiveState::default(),
            variant: ButtonVariant::Default,
            disabled: false,
            corner_radius: None,
            pill: false,
            primary_color: None,
            border_color: None,
            on_click: None,
            size: None,
            origin: None,
        }
    }

    pub fn with_variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Set the fill's corner radius instead of the theme's. A control inside a
    /// flat surface passes `0.0` so its fill is a square band.
    pub fn with_corner_radius(mut self, radius: f32) -> Self {
        self.corner_radius = Some(radius);
        self
    }

    /// Make the fill a full pill: its radius follows half the laid-out height
    /// instead of a fixed corner value, so a short control and a tall control
    /// both read as capsules.
    pub fn with_pill_radius(mut self) -> Self {
        self.pill = true;
        self
    }

    /// Override the primary variant's fill with the app's live accent. Hover
    /// and pressed states lift and sink that same colour instead of falling
    /// back to a hardcoded one.
    pub fn with_primary_color(mut self, color: impl Into<ColorU>) -> Self {
        self.primary_color = Some(color.into());
        self
    }

    /// Set the default variant's outline instead of the hairline `Border`. A
    /// control whose label carries the app's own colour passes that colour, so
    /// the box matches the text it holds rather than fading into the surface.
    /// The primary and ghost variants have no outline to colour.
    pub fn with_border_color(mut self, color: impl Into<ColorU>) -> Self {
        self.border_color = Some(color.into());
        self
    }

    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn with_on_click<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_click = Some(Rc::new(RefCell::new(callback)));
        self
    }

    fn horizontal_padding(&self, app: &AppContext) -> f32 {
        app.theme.spacing_px(SpacingToken::Md)
    }

    fn vertical_padding(&self, app: &AppContext) -> f32 {
        app.theme.spacing_px(SpacingToken::Sm)
    }
}

impl Element for Button {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let h_pad = self.horizontal_padding(app);
        let v_pad = self.vertical_padding(app);
        let inner_max = vec2f(
            (constraint.max.x - h_pad * 2.0).max(0.0),
            (constraint.max.y - v_pad * 2.0).max(0.0),
        );
        let inner_min = vec2f(
            (constraint.min.x - h_pad * 2.0).max(0.0),
            (constraint.min.y - v_pad * 2.0).max(0.0),
        );
        let child_size = self
            .child
            .layout(SizeConstraint::new(inner_min, inner_max), ctx, app);
        let size = vec2f(child_size.x + h_pad * 2.0, child_size.y + v_pad * 2.0);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let size = self.size.unwrap_or(Vector2F::zero());
        let h_pad = self.horizontal_padding(app);
        let v_pad = self.vertical_padding(app);

        let bounds = rectf(origin.x, origin.y, size.x, size.y);
        let hovered = ctx.hovered(bounds);
        // A raised fill and a 1px outline: the default button is the app's
        // secondary control, so it reads as a button on a flat surface instead
        // of dissolving into it. The ghost variant is the low-emphasis one and
        // stays a bare fill; the primary carries the accent.
        let primary = self
            .primary_color
            .unwrap_or_else(|| app.theme.color(crate::theme::ColorToken::Accent));
        let primary_fill = if self.state.pressed {
            primary.mix(&app.theme.color(crate::theme::ColorToken::Bg), 0.18)
        } else if hovered {
            primary.mix(&app.theme.color(crate::theme::ColorToken::Text), 0.08)
        } else {
            primary
        };
        let (bg_color, outline) = match self.variant {
            ButtonVariant::Primary => (Some(primary_fill), None),
            ButtonVariant::Default => (
                Some(if hovered {
                    app.theme.color(crate::theme::ColorToken::Hover)
                } else {
                    app.theme.color(crate::theme::ColorToken::SurfaceRaised)
                }),
                Some(
                    self.border_color
                        .unwrap_or_else(|| app.theme.color(crate::theme::ColorToken::Border)),
                ),
            ),
            ButtonVariant::Ghost => (
                Some(if hovered {
                    app.theme.color(crate::theme::ColorToken::Hover)
                } else {
                    app.theme.color(crate::theme::ColorToken::Surface)
                }),
                None,
            ),
            // No fill at all: the outline alone carries the button, so it
            // reads as a control over a black page rather than as a plaque.
            ButtonVariant::Outline => (
                None,
                Some(
                    self.border_color
                        .unwrap_or_else(|| app.theme.color(crate::theme::ColorToken::Text)),
                ),
            ),
        };
        let corner_radius = if self.pill {
            size.y / 2.0
        } else {
            self.corner_radius.unwrap_or_else(|| app.theme.radius_px())
        };
        if let Some(renderer) = ctx.renderer.as_mut() {
            let rect = crate::geometry::RectF::new(
                crate::geometry::PointF::new(origin.x, origin.y),
                crate::geometry::Size2F::new(size.x, size.y),
            );
            if let Some(bg_color) = bg_color {
                renderer.fill_rounded_rect(rect, bg_color, corner_radius);
            }
            if let Some(outline) = outline {
                renderer.stroke_rect(rect, outline, 1.0, corner_radius);
            }
        }

        let child_size = self.child.size().unwrap_or(Vector2F::zero());
        let child_origin = vec2f(
            origin.x + h_pad + (size.x - child_size.x - h_pad * 2.0).max(0.0) / 2.0,
            origin.y + v_pad + (size.y - child_size.y - v_pad * 2.0).max(0.0) / 2.0,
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
        _app: &AppContext,
    ) -> bool {
        if self.disabled {
            return false;
        }
        let bounds = match self.bounds() {
            Some(b) => b,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elements::Empty;
    use crate::event::DispatchedEvent;

    #[test]
    fn button_click_fires_callback() {
        let clicked = Rc::new(RefCell::new(false));
        let clicked_clone = clicked.clone();
        let mut button = Button::new(Empty::new().with_size(vec2f(80.0, 32.0)).finish())
            .with_on_click(move || *clicked_clone.borrow_mut() = true);

        let mut layout_ctx = LayoutContext::default();
        let app = AppContext::default();
        button.layout(
            SizeConstraint::loose(vec2f(200.0, 200.0)),
            &mut layout_ctx,
            &app,
        );
        button.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);

        let mut event_ctx = EventContext::default();
        let down = DispatchedEvent::MouseDown {
            position: vec2f(10.0, 10.0),
            button: 0,
        };
        let up = DispatchedEvent::MouseUp {
            position: vec2f(10.0, 10.0),
            button: 0,
        };

        assert!(button.dispatch_event(&down, &mut event_ctx, &app));
        assert!(button.dispatch_event(&up, &mut event_ctx, &app));
        assert!(*clicked.borrow());
    }

    #[test]
    fn button_click_fires_when_rebuilt_between_down_and_up() {
        // The element tree is rebuilt every frame (root_view::layout calls
        // rebuild()), so the Button that receives the MouseUp is a *fresh*
        // instance whose `state.pressed` was never set by the matching
        // MouseDown. A release that lands inside the bounds must still fire.
        let app = AppContext::default();

        // First instance consumes the MouseDown and sets its local press state.
        let mut down_button = Button::new(Empty::new().with_size(vec2f(80.0, 32.0)).finish());
        down_button.layout(
            SizeConstraint::loose(vec2f(200.0, 200.0)),
            &mut LayoutContext::default(),
            &app,
        );
        down_button.paint(vec2f(40.0, 40.0), &mut PaintContext::default(), &app);

        let mut event_ctx = EventContext::default();
        let down = DispatchedEvent::MouseDown {
            position: vec2f(50.0, 50.0),
            button: 0,
        };
        assert!(down_button.dispatch_event(&down, &mut event_ctx, &app));

        // A fresh Button (as the next frame builds) handles the MouseUp.
        let clicked = Rc::new(RefCell::new(false));
        let clicked_clone = clicked.clone();
        let mut up_button = Button::new(Empty::new().with_size(vec2f(80.0, 32.0)).finish())
            .with_on_click(move || *clicked_clone.borrow_mut() = true);
        up_button.layout(
            SizeConstraint::loose(vec2f(200.0, 200.0)),
            &mut LayoutContext::default(),
            &app,
        );
        up_button.paint(vec2f(40.0, 40.0), &mut PaintContext::default(), &app);

        let up = DispatchedEvent::MouseUp {
            position: vec2f(50.0, 50.0),
            button: 0,
        };
        assert!(up_button.dispatch_event(&up, &mut event_ctx, &app));
        assert!(
            *clicked.borrow(),
            "a MouseUp inside a freshly rebuilt button must fire its click"
        );
    }

    /// `with_corner_radius` reaches the fill **and** the outline: a control
    /// that asks to be square is square all the way to its border, which is
    /// what a button inside a square band needs.
    #[test]
    fn a_requested_radius_reaches_the_fill_and_the_border() {
        use crate::render::Renderer;

        let app = AppContext::default();
        let mut button = Button::new(Empty::new().with_size(vec2f(80.0, 32.0)).finish())
            .with_corner_radius(0.0)
            .with_on_click(|| {});
        button.layout(
            SizeConstraint::loose(vec2f(200.0, 200.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        button.paint(vec2f(0.0, 0.0), &mut ctx, &app);
        let commands = ctx
            .renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default();

        let fill = commands.iter().find_map(|command| match command {
            crate::render::RenderCommand::FillRect { corner_radius, .. } => Some(*corner_radius),
            _ => None,
        });
        let stroke = commands.iter().find_map(|command| match command {
            crate::render::RenderCommand::StrokeRect { corner_radius, .. } => Some(*corner_radius),
            _ => None,
        });
        assert_eq!(fill, Some(0.0), "the fill is square: {commands:?}");
        assert_eq!(stroke, Some(0.0), "and so is the outline: {commands:?}");
    }

    #[test]
    fn disabled_button_ignores_events() {
        let clicked = Rc::new(RefCell::new(false));
        let clicked_clone = clicked.clone();
        let mut button = Button::new(Empty::new().with_size(vec2f(80.0, 32.0)).finish())
            .with_on_click(move || *clicked_clone.borrow_mut() = true)
            .with_disabled(true);

        let mut layout_ctx = LayoutContext::default();
        let app = AppContext::default();
        button.layout(
            SizeConstraint::loose(vec2f(200.0, 200.0)),
            &mut layout_ctx,
            &app,
        );
        button.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);

        let mut event_ctx = EventContext::default();
        let down = DispatchedEvent::MouseDown {
            position: vec2f(10.0, 10.0),
            button: 0,
        };
        let up = DispatchedEvent::MouseUp {
            position: vec2f(10.0, 10.0),
            button: 0,
        };

        assert!(!button.dispatch_event(&down, &mut event_ctx, &app));
        assert!(!button.dispatch_event(&up, &mut event_ctx, &app));
        assert!(!*clicked.borrow());
    }

    /// The outline variant is a secondary control on a dark page: no fill, a
    /// light outline, and nothing else painted by the button itself.
    #[test]
    fn the_outline_variant_paints_an_outline_and_no_fill() {
        use crate::render::{RenderCommand, Renderer};

        let app = AppContext::default();
        let mut button = Button::new(Empty::new().with_size(vec2f(80.0, 32.0)).finish())
            .with_variant(ButtonVariant::Outline);
        button.layout(
            SizeConstraint::loose(vec2f(200.0, 200.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        button.paint(vec2f(0.0, 0.0), &mut ctx, &app);
        let commands = ctx
            .renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default();

        assert!(
            !commands
                .iter()
                .any(|command| matches!(command, RenderCommand::FillRect { .. })),
            "the secondary button draws no background: {commands:?}"
        );
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::StrokeRect { color, .. }
                    if *color == app.theme.color(crate::theme::ColorToken::Text)
            )),
            "and a light outline: {commands:?}"
        );
    }
}
