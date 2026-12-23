//! The live Appearance accent's treatments across the chat and the sidebar.
//!
//! Three surfaces share one hue family and one live value:
//!
//! * the chat text highlight is the accent pulled toward the background — a
//!   darkened band under the selected glyphs;
//! * an inline chip's fill is the same accent pulled much further toward the
//!   message surface, so it is a low-chroma tint rather than a second accent;
//! * a sidebar folder's icon/label uses a readable form of the accent on the
//!   surface it sits on.
//!
//! Every function reads [`AppContext::theme`]'s [`Theme::live_accent`], so a
//! custom accent from Settings → Appearance repaints all three on the next
//! frame. Nothing here carries a fixed blue or green.

use crate::color::ColorU;
use crate::elements::AppContext;
use crate::theme::ColorToken;

/// How far the live accent is pulled toward the background for the chat
/// selection band. The band still belongs to the accent's hue, but it is a
/// step away from both the accent and the surface under it.
pub const HIGHLIGHT_BG_MIX: f32 = 0.55;

/// How far the live accent is pulled toward the message surface for an inline
/// chip's fill: heavy enough that the chip reads as a quiet tint.
pub const CHIP_BG_MIX: f32 = 0.86;

/// The WCAG AA contrast a readable accent ink must reach against its surface.
pub const MIN_ACCENT_CONTRAST: f32 = 4.5;

/// The chat selection band: the live accent mixed toward the background.
pub fn highlight_band(app: &AppContext) -> ColorU {
    app.theme
        .live_accent()
        .mix(&app.theme.color(ColorToken::Bg), HIGHLIGHT_BG_MIX)
}

/// The selected glyphs' colour on `band`: theme text or background, whichever
/// stays further from the band, so a custom accent never leaves the selected
/// text unreadable.
pub fn highlight_ink(app: &AppContext, band: ColorU) -> ColorU {
    let text = app.theme.color(ColorToken::Text);
    let background = app.theme.color(ColorToken::Bg);
    if text.contrast_ratio(&band) >= background.contrast_ratio(&band) {
        text
    } else {
        background
    }
}

/// An inline chip's fill over `surface`: the live accent mixed heavily toward
/// the surface, keeping the hue but dropping most of the chroma.
pub fn chip_fill(app: &AppContext, surface: ColorU) -> ColorU {
    app.theme.live_accent().mix(&surface, CHIP_BG_MIX)
}

/// The black or white ink for glyphs over `fill`.
///
/// White is kept whenever it reaches WCAG AA (4.5:1) — the default Appearance
/// blue and the other dark accents keep the familiar white label — and a
/// lighter accent (yellow, mint, purple, orange) flips to black, which always
/// clears the threshold. The same rule is used by the accent-filled action
/// buttons, so a custom light accent never leaves white text on a pale fill.
pub fn contrast_ink(fill: ColorU) -> ColorU {
    const WHITE: ColorU = ColorU::new(0xff, 0xff, 0xff, 0xff);
    const BLACK: ColorU = ColorU::new(0x00, 0x00, 0x00, 0xff);
    if WHITE.contrast_ratio(&fill) >= MIN_ACCENT_CONTRAST {
        WHITE
    } else {
        BLACK
    }
}

/// The live accent as readable ink on `surface`: the accent itself when it
/// already reaches AA contrast, otherwise the smallest mix toward the theme's
/// text that does. The result stays in the accent's hue family for the sidebar
/// folder rows and inline chips.
pub fn readable_accent(app: &AppContext, surface: ColorU) -> ColorU {
    let accent = app.theme.live_accent();
    if accent.contrast_ratio(&surface) >= MIN_ACCENT_CONTRAST {
        return accent;
    }
    let text = app.theme.color(ColorToken::Text);
    // Twenty steps is fine enough that the first readable mix is still visibly
    // the accent rather than the plain text colour.
    for step in 1..=20 {
        let candidate = accent.mix(&text, step as f32 / 20.0);
        if candidate.contrast_ratio(&surface) >= MIN_ACCENT_CONTRAST {
            return candidate;
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::{hsv_to_rgb, rgb_to_hsv};
    use crate::theme::Theme;

    fn app(theme: Theme) -> AppContext {
        AppContext {
            theme,
            ..AppContext::default()
        }
    }

    /// The default live accent is the Appearance page's blue, not the neutral
    /// built-in `Accent` token.
    #[test]
    fn the_default_live_accent_is_the_appearance_blue() {
        let app = app(Theme::dark());
        assert_eq!(
            app.theme.live_accent(),
            ColorU::hex(crate::theme::DEFAULT_APPEARANCE_ACCENT)
        );
    }

    /// The highlight band is the live accent pulled toward the background and
    /// its ink stays readable; a custom accent changes both.
    #[test]
    fn the_highlight_band_follows_a_custom_accent_with_readable_ink() {
        for theme in [Theme::dark(), Theme::light()] {
            for accent in [ColorU::hex(0x2f71e3), ColorU::hex(0xef4444)] {
                let mut theme = theme.clone();
                theme.custom_accent = Some(accent);
                let app = app(theme);
                let band = highlight_band(&app);
                assert_eq!(
                    band,
                    accent.mix(&app.theme.color(ColorToken::Bg), HIGHLIGHT_BG_MIX),
                    "{}: the band is the custom accent mixed toward the background",
                    app.theme.name
                );
                let ink = highlight_ink(&app, band);
                assert!(
                    ink.contrast_ratio(&band) >= MIN_ACCENT_CONTRAST,
                    "{}: selected text stays readable on the highlight: {:?} on {:?}",
                    app.theme.name,
                    ink,
                    band
                );
            }
        }
    }

    /// A chip's fill keeps the accent's hue at a much lower chroma, and its
    /// readable ink reaches AA on that fill.
    #[test]
    fn a_chip_is_a_low_chroma_accent_with_readable_ink() {
        for theme in [Theme::dark(), Theme::light()] {
            let app = app(theme);
            let surface = app.theme.color(ColorToken::ContentBg);
            for accent in [app.theme.live_accent(), ColorU::hex(0x8b5cf6)] {
                let mut app = app.clone();
                app.theme.custom_accent = Some(accent);
                let fill = chip_fill(&app, surface);
                let (accent_hue, accent_sat, _) = rgb_to_hsv(accent);
                let (fill_hue, fill_sat, _) = rgb_to_hsv(fill);
                assert!(
                    (accent_hue - fill_hue).abs() < 8.0,
                    "{}: the chip keeps the accent hue ({accent_hue} vs {fill_hue})",
                    app.theme.name
                );
                assert!(
                    fill_sat < accent_sat,
                    "{}: the chip is desaturated ({accent_sat} vs {fill_sat})",
                    app.theme.name
                );
                let ink = readable_accent(&app, fill);
                assert!(
                    ink.contrast_ratio(&fill) >= MIN_ACCENT_CONTRAST,
                    "{}: the chip ink is readable: {:?} on {:?}",
                    app.theme.name,
                    ink,
                    fill
                );
            }
        }
    }

    /// The sidebar folder accent is readable on both the dark and the light
    /// surface, including the lighter presets that fail at full strength.
    #[test]
    fn folder_ink_is_readable_on_the_sidebar_surface() {
        for theme in [Theme::dark(), Theme::light()] {
            let surface = theme.color(ColorToken::Surface);
            for accent in [
                ColorU::hex(0x2f71e3),
                ColorU::hex(0x8b5cf6),
                ColorU::hex(0x10b981),
                ColorU::hex(0xf97316),
            ] {
                let mut theme = theme.clone();
                theme.custom_accent = Some(accent);
                let app = app(theme);
                let ink = readable_accent(&app, surface);
                assert!(
                    ink.contrast_ratio(&surface) >= MIN_ACCENT_CONTRAST,
                    "{}: folder ink for {accent:?} is readable: {ink:?} on {surface:?}",
                    app.theme.name
                );
                let (accent_hue, _, _) = rgb_to_hsv(accent);
                let (ink_hue, _, _) = rgb_to_hsv(ink);
                assert!(
                    (accent_hue - ink_hue).abs() < 12.0 || (accent_hue - ink_hue).abs() > 348.0,
                    "{}: the folder ink stays in the accent hue: {accent_hue} vs {ink_hue}",
                    app.theme.name
                );
            }
        }
    }

    /// A neutral accent (the palette can still supply one) produces a neutral
    /// band rather than a blue one.
    #[test]
    fn a_custom_neutral_accent_stays_neutral() {
        let mut app = app(Theme::dark());
        app.theme.custom_accent = Some(hsv_to_rgb(0.0, 0.0, 0.6));
        let band = highlight_band(&app);
        let (_, sat, _) = rgb_to_hsv(band);
        assert!(sat < 0.2, "a grey accent makes a grey band: {band:?}");
    }

    /// The accent button ink keeps white on the dark default blue and flips to
    /// black for light accents, always clearing WCAG AA; the two candidates are
    /// compared directly against the fill.
    #[test]
    fn accent_ink_keeps_aa_contrast_for_dark_and_light_accents() {
        let white = ColorU::new(255, 255, 255, 255);
        let black = ColorU::new(0, 0, 0, 255);
        assert_eq!(
            contrast_ink(ColorU::hex(crate::theme::DEFAULT_APPEARANCE_ACCENT)),
            white,
            "the default Appearance blue keeps white ink"
        );
        for accent in [
            0x2f71e3u32,
            0x8b5cf6,
            0xf5c542,
            0x9ff5c0,
            0xf97316,
            0xef4444,
            0x10b981,
        ] {
            let fill = ColorU::hex(accent);
            let ink = contrast_ink(fill);
            assert!(
                ink.contrast_ratio(&fill) >= MIN_ACCENT_CONTRAST,
                "#{accent:06x}: ink {ink:?} must reach AA on {fill:?}"
            );
            if accent == 0xf5c542 || accent == 0x9ff5c0 || accent == 0x8b5cf6 {
                assert_eq!(ink, black, "#{accent:06x} is a light accent: dark ink");
            }
        }
    }
}
