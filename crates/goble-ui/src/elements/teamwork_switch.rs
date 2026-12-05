//! The composer footer's agent-teamwork switch.
//!
//! It is the app's shared toggle grammar (see
//! [`crate::elements::switch_visual`]) with an optional "Teamwork" label and a
//! footer hover band: a fully round track, a circular knob inset 2pt, the live
//! Appearance accent when on, a muted track when off, and a knob that slides
//! between the ends. Settings toggles and this footer control therefore read as
//! the same control in two homes.

use std::cell::RefCell;

use crate::color::ColorU;
use crate::elements::interactive::{handle_mouse_event, InteractiveState};
use crate::elements::switch_visual::{paint_round_switch, progress_for, wants_animation};
use crate::elements::{
    AppContext, Element, EventContext, LayoutContext, PaintContext, Point, SizeConstraint,
    COMPOSER_CONTROL_RADIUS,
};
use crate::event::DispatchedEvent;
use crate::geometry::{rectf, vec2f, Vector2F};
use crate::platform::text_atlas::measure_text_family;
use crate::theme::{ColorToken, FontFamily};

/// The switch track's own size: pill-shaped and compact enough for the footer.
pub const TEAMWORK_TRACK_WIDTH: f32 = 28.0;
pub const TEAMWORK_TRACK_HEIGHT: f32 = 16.0;
/// The footer control's own height, matching the chips beside it.
pub const TEAMWORK_CONTROL_HEIGHT: f32 = 24.0;
/// The label's size, matching the footer's other controls.
const LABEL_SIZE: f32 = 13.0;
/// The gap between the "Teamwork" label and the track.
const LABEL_GAP: f32 = 6.0;
/// The hover band's side padding around the label/track pair.
const CONTROL_PAD_X: f32 = 4.0;

/// The footer's Teamwork switch: an optional 13pt label and the shared round
/// 28x16 track with an inset circular knob.
pub struct TeamworkSwitch {
    state: InteractiveState,
    checked: bool,
    label: Option<String>,
    animated: bool,
    progress_override: Option<f32>,
    on_change: Option<std::rc::Rc<RefCell<dyn FnMut(bool) + 'static>>>,
    label_color: ColorU,
    layout_size: Option<Vector2F>,
    origin: Option<Point>,
    track_origin: Option<Vector2F>,
}

impl TeamworkSwitch {
    pub fn new(checked: bool) -> Self {
        Self {
            state: InteractiveState::default(),
            checked,
            label: None,
            animated: false,
            progress_override: None,
            on_change: None,
            label_color: ColorU::default(),
            layout_size: None,
            origin: None,
            track_origin: None,
        }
    }

    /// Draw the word "Teamwork" before the track. A narrow footer may omit it;
    /// the tooltip still names the mode and its state.
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn with_label_color(mut self, color: ColorU) -> Self {
        self.label_color = color;
        self
    }

    pub fn with_on_change<F: FnMut(bool) + 'static>(mut self, callback: F) -> Self {
        self.on_change = Some(std::rc::Rc::new(RefCell::new(callback)));
        self
    }

    /// Slide the knob between states across rebuilt frames. Off by default so
    /// one painted frame is deterministic.
    pub fn with_animation(mut self, animated: bool) -> Self {
        self.animated = animated;
        self
    }

    /// Pin the knob to `progress` (`0` = off/left, `1` = on/right).
    pub fn with_knob_progress(mut self, progress: f32) -> Self {
        self.progress_override = Some(progress.clamp(0.0, 1.0));
        self
    }
}

impl Default for TeamworkSwitch {
    fn default() -> Self {
        Self::new(false)
    }
}

impl Element for TeamworkSwitch {
    fn layout(
        &mut self,
        _constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        let label_width = self.label.as_ref().map_or(0.0, |label| {
            measure_text_family(
                label,
                LABEL_SIZE,
                1.2,
                f32::INFINITY,
                crate::platform::text_atlas::FontWeight::Regular,
                FontFamily::System,
                false,
            )
            .x
        });
        let gap = if self.label.is_some() { LABEL_GAP } else { 0.0 };
        let size = vec2f(
            CONTROL_PAD_X * 2.0 + label_width + gap + TEAMWORK_TRACK_WIDTH,
            TEAMWORK_CONTROL_HEIGHT,
        );
        self.layout_size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.layout_size else { return };
        let hovered = self.state.hover
            || self.state.is_active()
            || ctx.hovered(rectf(origin.x, origin.y, size.x, size.y));
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };

        // The footer's hover band: the shared control radius, so the switch
        // reads as one more quiet footer control. It does not colour the track.
        if hovered {
            renderer.fill_rounded_rect(
                rectf(origin.x, origin.y, size.x, size.y),
                app.theme.color(ColorToken::ContentBg),
                COMPOSER_CONTROL_RADIUS,
            );
        }

        let mut content_x = origin.x + CONTROL_PAD_X;
        if let Some(label) = self.label.as_ref() {
            let label_color = if self.label_color.a == 0 {
                app.theme.color(if self.checked {
                    ColorToken::Text
                } else {
                    ColorToken::Muted
                })
            } else {
                self.label_color
            };
            let label_width = size.x - CONTROL_PAD_X * 2.0 - TEAMWORK_TRACK_WIDTH - LABEL_GAP;
            renderer.draw_text(
                vec2f(content_x, origin.y + (size.y - LABEL_SIZE * 1.2) / 2.0),
                label.clone(),
                LABEL_SIZE,
                label_color,
                label_width.max(0.0),
                1.2,
            );
            content_x += label_width + LABEL_GAP;
        }

        let track = rectf(
            content_x,
            origin.y + (size.y - TEAMWORK_TRACK_HEIGHT) / 2.0,
            TEAMWORK_TRACK_WIDTH,
            TEAMWORK_TRACK_HEIGHT,
        );
        self.track_origin = Some(vec2f(track.min_x(), track.min_y()));
        let progress = self.progress_override.unwrap_or_else(|| {
            progress_for(
                vec2f(track.min_x(), track.min_y()),
                self.checked,
                self.animated,
            )
        });
        paint_round_switch(renderer, app, track, self.checked, progress, hovered, false);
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
        let Some(bounds) = self.bounds() else {
            return false;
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
        let Some(track_origin) = self.track_origin else {
            return false;
        };
        wants_animation(track_origin, self.checked, self.animated)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::ColorU;
    use crate::elements::switch_visual::{reset_switch_animation, DEFAULT_SWITCH_ACCENT};
    use crate::elements::{LayoutContext, SizeConstraint};
    use crate::event::DispatchedEvent;
    use crate::geometry::RectF;
    use crate::render::{RenderCommand, Renderer};
    use crate::test_util::render_element;

    fn fills(commands: &[RenderCommand]) -> Vec<(RectF, ColorU, f32)> {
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
    fn the_track_is_a_capsule_and_the_knob_is_circular() {
        let app = AppContext::default();
        reset_switch_animation();
        let mut off = TeamworkSwitch::new(false)
            .with_label("Teamwork")
            .with_animation(false)
            .finish();
        let commands = render_element(&mut off, vec2f(200.0, 40.0), &app);
        let (track, _, track_radius) = fills(&commands)
            .into_iter()
            .find(|(rect, _, _)| (rect.height() - TEAMWORK_TRACK_HEIGHT).abs() < 0.01)
            .expect("the track draws");
        assert!((track_radius - TEAMWORK_TRACK_HEIGHT / 2.0).abs() < 0.01);
        let (knob, _, knob_radius) = fills(&commands)
            .into_iter()
            .find(|(rect, _, _)| (rect.height() - 12.0).abs() < 0.01)
            .expect("the knob draws");
        assert!((knob_radius - 6.0).abs() < 0.01, "the knob is circular");
        assert!((knob.min_x() - (track.min_x() + 2.0)).abs() < 0.01);
    }

    #[test]
    fn on_fills_with_the_live_accent_and_moves_the_knob_to_the_end() {
        let app = AppContext::default();
        reset_switch_animation();
        let mut on = TeamworkSwitch::new(true).with_animation(false).finish();
        let commands = render_element(&mut on, vec2f(200.0, 40.0), &app);
        let fills = fills(&commands);
        let (track, _, _) = fills
            .iter()
            .find(|(rect, _, _)| (rect.height() - TEAMWORK_TRACK_HEIGHT).abs() < 0.01)
            .copied()
            .expect("track");
        let (knob, _, _) = fills
            .iter()
            .find(|(rect, _, _)| (rect.height() - 12.0).abs() < 0.01)
            .copied()
            .expect("knob");
        assert_eq!(
            fills[0].1,
            ColorU::hex(DEFAULT_SWITCH_ACCENT),
            "the on track is the live accent"
        );
        assert!((knob.max_x() - (track.max_x() - 2.0)).abs() < 0.01);
    }

    #[test]
    fn a_custom_appearance_accent_is_live() {
        let mut app = AppContext::default();
        app.theme.custom_accent = Some(ColorU::hex(0x12ab34));
        reset_switch_animation();
        let mut on = TeamworkSwitch::new(true).with_animation(false).finish();
        let commands = render_element(&mut on, vec2f(200.0, 40.0), &app);
        assert!(fills(&commands)
            .iter()
            .any(|(_, color, _)| *color == ColorU::hex(0x12ab34)));
    }

    #[test]
    fn a_mid_travel_frame_places_the_knob_between_the_ends() {
        let app = AppContext::default();
        let mut half = TeamworkSwitch::new(true).with_knob_progress(0.5).finish();
        let commands = render_element(&mut half, vec2f(200.0, 40.0), &app);
        let (knob, _, _) = fills(&commands)
            .into_iter()
            .find(|(rect, _, _)| (rect.height() - 12.0).abs() < 0.01)
            .expect("the knob draws");
        let (track, _, _) = fills(&commands)
            .into_iter()
            .find(|(rect, _, _)| (rect.height() - TEAMWORK_TRACK_HEIGHT).abs() < 0.01)
            .expect("the track draws");
        let centre = knob.min_x() + knob.width() / 2.0;
        let track_centre = track.min_x() + track.width() / 2.0;
        assert!((centre - track_centre).abs() < 0.01);
    }

    #[test]
    fn a_click_toggles_and_reports_the_new_state() {
        let app = AppContext::default();
        let reported = std::rc::Rc::new(RefCell::new(None));
        let report = reported.clone();
        let mut switch = TeamworkSwitch::new(false)
            .with_on_change(move |value| *report.borrow_mut() = Some(value));
        switch.layout(
            SizeConstraint::loose(vec2f(200.0, 40.0)),
            &mut LayoutContext::default(),
            &app,
        );
        switch.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);
        let mut ctx = EventContext::default();
        let point = vec2f(10.0, 10.0);
        assert!(switch.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: point,
                button: 0
            },
            &mut ctx,
            &app
        ));
        assert!(switch.dispatch_event(
            &DispatchedEvent::MouseUp {
                position: point,
                button: 0
            },
            &mut ctx,
            &app
        ));
        assert_eq!(*reported.borrow(), Some(true));
    }

    #[test]
    fn hovering_draws_the_footer_hover_band() {
        let app = AppContext::default();
        let mut switch = TeamworkSwitch::new(true);
        switch.layout(
            SizeConstraint::loose(vec2f(200.0, 40.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        switch.paint(vec2f(0.0, 0.0), &mut ctx, &app);
        let mut ectx = EventContext::default();
        switch.dispatch_event(
            &DispatchedEvent::MouseMove {
                position: vec2f(10.0, 10.0),
            },
            &mut ectx,
            &app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        ctx.cursor_position = vec2f(10.0, 10.0);
        ctx.cursor_inside = true;
        switch.paint(vec2f(0.0, 0.0), &mut ctx, &app);
        let commands = ctx.renderer.take().expect("renderer").commands().to_vec();
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { rect, color, corner_radius }
                    if *corner_radius > 0.0
                        && *color == app.theme.color(ColorToken::ContentBg)
                        && rect.height() >= TEAMWORK_CONTROL_HEIGHT - 0.01
            )),
            "the hover band uses the footer token"
        );
    }
}
