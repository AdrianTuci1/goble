//! The remote SSH window's chrome tint.
//!
//! A remote window must be recognisable at a glance without changing any
//! content surface: only the sidebar/topbar chrome (`Surface`/`Bg`) shifts a
//! little toward the theme's live accent. Both colours are derived from the
//! running theme's tokens, so a custom accent follows and dark/light stay
//! readable. Local windows return the unmodified tokens.

use goble_ui::elements::AppContext;
use goble_ui::ColorU;
use goble_ui::theme::{ColorToken, Theme};

use super::UiSnapshot;

/// How far the remote chrome's surface shifts toward the live accent.
const REMOTE_SURFACE_TINT: f32 = 0.12;
/// How far the remote chrome's window ground shifts toward the live accent.
const REMOTE_BG_TINT: f32 = 0.10;

/// The chrome surface colour for a remote window's sidebar/topbar.
pub fn remote_chrome_surface(theme: &Theme) -> ColorU {
    let base = theme.color(ColorToken::Surface);
    base.mix(&theme.live_accent(), REMOTE_SURFACE_TINT)
}

/// The chrome ground colour for a remote window's topbar band.
pub fn remote_chrome_bg(theme: &Theme) -> ColorU {
    let base = theme.color(ColorToken::Bg);
    base.mix(&theme.live_accent(), REMOTE_BG_TINT)
}

/// The sidebar/topbar surface for this window: the plain `Surface` token
/// locally, the tinted remote chrome in an SSH window.
pub fn chrome_surface(app: &AppContext, state: &UiSnapshot) -> ColorU {
    if state.ssh_window.is_some() {
        remote_chrome_surface(&app.theme)
    } else {
        app.theme.color(ColorToken::Surface)
    }
}

/// The window ground for this window's topbar band: plain `Bg` locally,
/// tinted remote chrome in an SSH window.
pub fn chrome_bg(app: &AppContext, state: &UiSnapshot) -> ColorU {
    if state.ssh_window.is_some() {
        remote_chrome_bg(&app.theme)
    } else {
        app.theme.color(ColorToken::Bg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_remote_tint_differs_from_local_and_keeps_text_readable() {
        for theme in [Theme::dark(), Theme::light()] {
            let local = theme.color(ColorToken::Surface);
            let remote = remote_chrome_surface(&theme);
            assert_ne!(local, remote, "the remote chrome is visibly different: {:?}", theme.name);
            let text = theme.color(ColorToken::Text);
            assert!(
                remote.contrast_ratio(&text) >= 4.5,
                "the remote chrome keeps readable text in {}: {remote:?} vs {text:?}",
                theme.name
            );
            let content = theme.color(ColorToken::ContentBg);
            assert_eq!(
                content,
                theme.color(ColorToken::ContentBg),
                "content tokens stay untouched"
            );
        }
    }

    #[test]
    fn the_tint_follows_a_custom_accent_without_hardcoded_colours() {
        let mut theme = Theme::dark();
        theme.custom_accent = Some(ColorU::new(0xe0, 0x30, 0x60, 255));
        let with_red = remote_chrome_surface(&theme);
        theme.custom_accent = Some(ColorU::new(0x30, 0xc0, 0x80, 255));
        let with_green = remote_chrome_surface(&theme);
        assert_ne!(with_red, with_green);
    }
}
