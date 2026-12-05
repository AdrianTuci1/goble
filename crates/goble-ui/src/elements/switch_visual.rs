//! The one visual grammar every app toggle shares.
//!
//! A toggle is a fully round pill track with a circular knob inset 2pt from the
//! edge. Checked fills the track with the live Appearance accent (the custom
//! accent when one is set, otherwise the default `#2f71e3` the Appearance page
//! shows); unchecked keeps a muted track. Hover lifts the track a step and the
//! knob slides between the two ends instead of jumping.
//!
//! [`Switch`](crate::elements::Switch), the composer's Teamwork control and
//! [`SettingsToggle`](crate::elements::SettingsToggle) all paint through this
//! module, so there is exactly one switch look in the app.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Instant;

use crate::color::ColorU;
use crate::elements::AppContext;
use crate::geometry::{rectf, RectF, Vector2F};
use crate::render::Renderer;
use crate::theme::ColorToken;

/// The Appearance page's default Accent channel. The theme's built-in neutral
/// accent (`#9a9a9a`) is not what that page shows for an unset accent.
pub const DEFAULT_SWITCH_ACCENT: u32 = 0x2f71e3;
/// The knob's inset from the track's edge.
pub const KNOB_INSET: f32 = 2.0;
/// How long the knob takes to cross the track.
const TRAVEL_SECS: f32 = 0.14;

/// The live accent a switch fills with: the Appearance override when one is
/// set, otherwise the preset accent (and the default Appearance accent instead
/// of the neutral built-in grey).
pub fn live_accent(app: &AppContext) -> ColorU {
    app.theme.custom_accent.unwrap_or_else(|| {
        let base = app.theme.accent.color();
        if base == ColorU::hex(0x9a9a9a) {
            ColorU::hex(DEFAULT_SWITCH_ACCENT)
        } else {
            base
        }
    })
}

#[derive(Clone, Copy)]
struct Anim {
    target: bool,
    progress: f32,
    last: Option<Instant>,
}

thread_local! {
    /// One slide per switch, keyed by its painted origin so rebuilt frames at
    /// the same place continue the same animation. Different toggles on screen
    /// animate independently.
    static ANIMS: RefCell<HashMap<(i32, i32), Anim>> = RefCell::new(HashMap::new());
}

fn key(origin: Vector2F) -> (i32, i32) {
    (origin.x.round() as i32, origin.y.round() as i32)
}

/// Drop every recorded slide. Tests and headless previews call this so a scene
/// starts from a deterministic position.
pub fn reset_switch_animation() {
    ANIMS.with(|anims| anims.borrow_mut().clear());
}

/// The knob's position in `0..1` for this frame. `animated` false snaps to the
/// target (the headless/preview path); true slides across [`TRAVEL_SECS`].
pub fn progress_for(origin: Vector2F, checked: bool, animated: bool) -> f32 {
    let target = checked;
    if !animated {
        ANIMS.with(|anims| {
            anims.borrow_mut().insert(
                key(origin),
                Anim {
                    target,
                    progress: if target { 1.0 } else { 0.0 },
                    last: None,
                },
            );
        });
        return if target { 1.0 } else { 0.0 };
    }
    ANIMS.with(|anims| {
        let mut anims = anims.borrow_mut();
        let entry = anims.entry(key(origin)).or_insert(Anim {
            target,
            progress: if target { 1.0 } else { 0.0 },
            last: None,
        });
        if entry.target != target {
            entry.target = target;
            entry.last = Some(Instant::now());
        }
        if let Some(last) = entry.last {
            let now = Instant::now();
            let step = now.duration_since(last).as_secs_f32() / TRAVEL_SECS;
            entry.last = Some(now);
            let goal = if target { 1.0 } else { 0.0 };
            if goal > entry.progress {
                entry.progress = (entry.progress + step).min(goal);
            } else {
                entry.progress = (entry.progress - step).max(goal);
            }
            if (entry.progress - goal).abs() < f32::EPSILON {
                entry.progress = goal;
                entry.last = None;
            }
        }
        entry.progress
    })
}

/// Whether a switch at `origin` still has to slide. The root view keeps frames
/// coming while this is true.
pub fn wants_animation(origin: Vector2F, checked: bool, animated: bool) -> bool {
    if !animated {
        return false;
    }
    let target = if checked { 1.0 } else { 0.0 };
    ANIMS.with(|anims| {
        anims
            .borrow()
            .get(&key(origin))
            .map(|anim| (anim.progress - target).abs() > f32::EPSILON)
            .unwrap_or(false)
    })
}

/// Paint the shared track and knob into `track`. The caller may draw a hover
/// band behind it.
pub fn paint_round_switch(
    renderer: &mut Renderer,
    app: &AppContext,
    track: RectF,
    checked: bool,
    progress: f32,
    hovered: bool,
    disabled: bool,
) {
    let accent = live_accent(app);
    let bg = app.theme.color(ColorToken::Bg);
    let track_color = if disabled {
        app.theme
            .color(ColorToken::SurfaceRaised)
            .mix(&app.theme.color(ColorToken::Muted), 0.25)
    } else if checked {
        if hovered {
            accent.mix(&app.theme.color(ColorToken::Text), 0.08)
        } else {
            accent
        }
    } else if hovered {
        app.theme
            .color(ColorToken::Border)
            .mix(&app.theme.color(ColorToken::Hover), 0.7)
    } else {
        app.theme.color(ColorToken::Border)
    };
    renderer.fill_rounded_rect(track, track_color, track.height() / 2.0);

    let knob_size = (track.height() - KNOB_INSET * 2.0).max(0.0);
    let travel = (track.width() - knob_size - KNOB_INSET * 2.0).max(0.0);
    let knob_x = track.min_x() + KNOB_INSET + travel * progress.clamp(0.0, 1.0);
    let knob_color = if disabled {
        bg.mix(&app.theme.color(ColorToken::Text), 0.4)
    } else if checked {
        bg
    } else {
        app.theme.color(ColorToken::Muted)
    };
    renderer.fill_rounded_rect(
        rectf(knob_x, track.min_y() + KNOB_INSET, knob_size, knob_size),
        knob_color,
        knob_size / 2.0,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_live_accent_is_the_custom_colour_or_the_appearance_default() {
        let mut app = AppContext::default();
        assert_eq!(live_accent(&app), ColorU::hex(DEFAULT_SWITCH_ACCENT));
        app.theme.custom_accent = Some(ColorU::hex(0x12ab34));
        assert_eq!(live_accent(&app), ColorU::hex(0x12ab34));
    }

    #[test]
    fn the_animation_snaps_when_off_and_slides_when_on() {
        reset_switch_animation();
        let origin = Vector2F::new(10.0, 10.0);
        assert_eq!(progress_for(origin, true, false), 1.0);
        assert_eq!(progress_for(origin, false, false), 0.0);
        assert!(!wants_animation(origin, false, false));
        reset_switch_animation();
        assert_eq!(progress_for(origin, true, true), 1.0, "first paint snaps");
        assert!(!wants_animation(origin, true, true));
    }
}
