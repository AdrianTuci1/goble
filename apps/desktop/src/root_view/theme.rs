//! Writing the live theme into the shared [`AppContext`] each frame.

use goble_ui::color::ColorU;
use goble_ui::theme::{FontFamily, Theme, ThemePreset};

use super::RootView;
use crate::ui::settings::fields;

impl RootView {
    /// Write the live theme into the shared `AppContext` so every element
    /// re-renders with the current base theme + custom color-wheel overrides.
    ///
    /// A preset is the base when one is selected; the dark-mode switch styles
    /// the Default base only. Selecting a preset clears the five channel
    /// overrides, so the preset is shown exactly; editing a channel afterward
    /// applies the override on top of the base in force.
    pub(super) fn apply_theme(&mut self) {
        let Some(app_context) = self.app_context.clone() else {
            return;
        };
        let s = self.state.borrow();
        // The System choice has no portable OS hook in this build, so it keeps
        // the stored dark base; Light and Dark force their own scheme.
        let dark = match fields::theme_text(&s.settings, "mode").as_deref() {
            Some("light") => false,
            Some("dark") => true,
            _ => s.settings_dark_mode,
        };
        let mut theme = match s.theme_preset.as_deref().and_then(ThemePreset::from_key) {
            Some(preset) => Theme::preset(preset),
            None if dark => Theme::dark(),
            None => Theme::light(),
        };
        let primary = s.theme_primary.as_deref().and_then(ColorU::from_hex);
        let secondary = s.theme_secondary.as_deref().and_then(ColorU::from_hex);
        let accent = s.theme_accent.as_deref().and_then(ColorU::from_hex);
        let bg = s.theme_bg.as_deref().and_then(ColorU::from_hex);
        let surface = s.theme_surface.as_deref().and_then(ColorU::from_hex);
        theme = theme.with_overrides(primary, secondary, accent, bg, surface);
        theme = theme.with_contrast(fields::theme_contrast_index(&s.settings) == 1);
        if fields::app_text(&s.settings, "font_family") == "Hack" {
            theme.font = FontFamily::Mono;
        }
        app_context.borrow_mut().theme = theme;
    }
}
