use std::cell::RefCell;
use std::rc::Rc;

use crate::elements::interactive::{handle_mouse_event, InteractiveState};
use crate::elements::switch_visual::{
    live_accent, paint_round_switch, progress_for, wants_animation,
};
use crate::elements::{
    AppContext, Element, EventContext, LayoutContext, PaintContext, Point, SizeConstraint,
};
use crate::event::DispatchedEvent;
use crate::geometry::{rectf, vec2f, Vector2F};
use crate::theme::ColorToken;

/// The app's shared toggle: a fully round pill track with a circular knob
/// inset 2pt from the edge. Checked fills the track with the live Appearance
/// accent; unchecked keeps a muted track; the knob slides between the ends.
/// Every app toggle paints through [`crate::elements::switch_visual`], so the
/// composer's Teamwork switch and the Settings rows cannot drift apart.
pub struct Switch {
    state: InteractiveState,
    checked: bool,
    disabled: bool,
    size: Vector2F,
    animated: bool,
    progress_override: Option<f32>,
    on_change: Option<Rc<RefCell<dyn FnMut(bool) + 'static>>>,
    layout_size: Option<Vector2F>,
    origin: Option<Point>,
}

impl Switch {
    pub fn new() -> Self {
        Self {
            state: InteractiveState::default(),
            checked: false,
            disabled: false,
            size: vec2f(32.0, 18.0),
            animated: true,
            progress_override: None,
            on_change: None,
            layout_size: None,
            origin: None,
        }
    }

    pub fn with_checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn with_size(mut self, size: Vector2F) -> Self {
        self.size = size;
        self
    }

    /// Slide the knob between states. On by default; a headless preview or a
    /// one-frame test can turn it off for a deterministic position.
    pub fn with_animation(mut self, animated: bool) -> Self {
        self.animated = animated;
        self
    }

    /// Pin the knob to `progress` (`0` off, `1` on) for a deterministic frame.
    pub fn with_knob_progress(mut self, progress: f32) -> Self {
        self.progress_override = Some(progress.clamp(0.0, 1.0));
        self
    }

    pub fn with_on_change<F: FnMut(bool) + 'static>(mut self, callback: F) -> Self {
        self.on_change = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn checked(&self) -> bool {
        self.checked
    }

    fn progress(&self, origin: Vector2F) -> f32 {
        if let Some(progress) = self.progress_override {
            return progress;
        }
        progress_for(origin, self.checked, self.animated)
    }
}

impl Default for Switch {
    fn default() -> Self {
        Self::new()
    }
}

impl Element for Switch {
    fn layout(
        &mut self,
        _constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        self.layout_size = Some(self.size);
        self.size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let track = rectf(origin.x, origin.y, self.size.x, self.size.y);
        let checked = self.checked;
        let disabled = self.disabled;
        let progress = self.progress(origin);
        let hovered = !disabled && self.state.hover;
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };
        paint_round_switch(renderer, app, track, checked, progress, hovered, disabled);
    }

    fn size(&self) -> Option<Vector2F> {
        self.layout_size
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

        let change = self.on_change.clone();
        let mut toggle = || {
            self.checked = !self.checked;
            if let Some(cb) = change.as_ref() {
                (cb.borrow_mut())(self.checked);
            }
        };

        handle_mouse_event(&mut self.state, event, bounds, ctx, &mut toggle)
    }

    fn wants_animation(&self) -> bool {
        if self.progress_override.is_some() || !self.animated {
            return false;
        }
        let Some(origin) = self.origin else {
            return false;
        };
        wants_animation(vec2f(origin.x(), origin.y()), self.checked, self.animated)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elements::switch_visual::{reset_switch_animation, DEFAULT_SWITCH_ACCENT};
    use crate::elements::{LayoutContext, SizeConstraint};
    use crate::event::DispatchedEvent;
    use crate::geometry::{RectF, Vector2F};
    use crate::render::{RenderCommand, Renderer};
    use crate::test_util::render_element;

    fn fills(commands: &[RenderCommand]) -> Vec<(RectF, crate::color::ColorU, f32)> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    color,
                    corner_radius,
                } => Some((*rect, *color, *corner_radius)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_track_is_a_capsule_and_the_knob_circular_in_every_state() {
        let app = AppContext::default();
        for (checked, disabled) in [(false, false), (true, false), (false, true), (true, true)] {
            reset_switch_animation();
            let mut switch = Switch::new()
                .with_checked(checked)
                .with_disabled(disabled)
                .with_animation(false)
                .finish();
            let commands = render_element(&mut switch, vec2f(200.0, 200.0), &app);
            let fills = fills(&commands);
            assert_eq!(fills.len(), 2, "track + knob: {fills:?}");
            let (track, _, track_radius) = fills[0];
            let (knob, _, knob_radius) = fills[1];
            assert_eq!(track, rectf(0.0, 0.0, 32.0, 18.0));
            assert_eq!(track_radius, 9.0, "track radius = height / 2");
            assert!((knob_radius - 7.0).abs() < 0.01, "knob radius = size / 2");
            let expected_x = if checked { 32.0 - 14.0 - 2.0 } else { 2.0 };
            assert_eq!(knob.min_x(), expected_x, "the knob is inset at its end");
        }
    }

    #[test]
    fn on_fills_with_the_live_accent_and_off_is_muted() {
        let app = AppContext::default();
        let accent = crate::color::ColorU::hex(DEFAULT_SWITCH_ACCENT);
        reset_switch_animation();
        let mut on = Switch::new()
            .with_checked(true)
            .with_animation(false)
            .finish();
        let commands = render_element(&mut on, vec2f(200.0, 200.0), &app);
        assert_eq!(
            fills(&commands)[0].1,
            accent,
            "the on track uses the accent"
        );

        reset_switch_animation();
        let mut off = Switch::new().with_animation(false).finish();
        let commands = render_element(&mut off, vec2f(200.0, 200.0), &app);
        assert_eq!(
            fills(&commands)[0].1,
            app.theme.color(ColorToken::Border),
            "the off track is muted"
        );
    }

    #[test]
    fn a_custom_appearance_accent_reaches_every_switch() {
        let mut app = AppContext::default();
        app.theme.custom_accent = Some(crate::color::ColorU::hex(0xff8800));
        reset_switch_animation();
        let mut on = Switch::new()
            .with_checked(true)
            .with_animation(false)
            .finish();
        let commands = render_element(&mut on, vec2f(200.0, 200.0), &app);
        assert_eq!(
            fills(&commands)[0].1,
            crate::color::ColorU::hex(0xff8800),
            "the custom Appearance accent is live"
        );
    }

    #[test]
    fn hover_lifts_the_track() {
        let app = AppContext::default();
        reset_switch_animation();
        let mut switch = Switch::new().with_animation(false);
        switch.layout(
            SizeConstraint::loose(vec2f(200.0, 200.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        switch.paint(Vector2F::zero(), &mut ctx, &app);
        let idle = fills(ctx.renderer.take().expect("renderer").commands())[0].1;
        let mut ectx = EventContext::default();
        switch.dispatch_event(
            &DispatchedEvent::MouseMove {
                position: vec2f(10.0, 10.0),
            },
            &mut ectx,
            &app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        switch.paint(Vector2F::zero(), &mut ctx, &app);
        let hovered = fills(ctx.renderer.take().expect("renderer").commands())[0].1;
        assert_ne!(idle, hovered, "hover lifts the muted track");
    }

    #[test]
    fn a_click_flips_toggles_and_reports() {
        let app = AppContext::default();
        let checked = Rc::new(RefCell::new(false));
        let checked_clone = checked.clone();
        let mut switch = Switch::new().with_on_change(move |v| *checked_clone.borrow_mut() = v);
        switch.layout(
            SizeConstraint::loose(vec2f(200.0, 200.0)),
            &mut LayoutContext::default(),
            &app,
        );
        switch.paint(
            Vector2F::zero(),
            &mut PaintContext::new(Renderer::new()),
            &app,
        );
        let mut ectx = EventContext::default();
        let point = vec2f(10.0, 10.0);
        assert!(switch.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: point,
                button: 0
            },
            &mut ectx,
            &app
        ));
        assert!(switch.dispatch_event(
            &DispatchedEvent::MouseUp {
                position: point,
                button: 0
            },
            &mut ectx,
            &app
        ));
        assert!(*checked.borrow());
        assert!(switch.checked());
    }
}
