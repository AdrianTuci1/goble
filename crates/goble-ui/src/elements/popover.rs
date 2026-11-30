//! The shared scale of every floating menu and popover.
//!
//! The Overview popover is the reference surface: it is the largest popover the
//! shell opens, and its dimensions are measured from the real element rather
//! than guessed. The constants here are those measurements, and every other
//! popover — the model selector and its nested panes, the approval card, the
//! topbar menus, the review/commit dropdowns, the sidebar and session trays,
//! the add menus, the view options and the slash menu — is built from them.
//!
//! The width has a range, not one fixed number: [`WIDTH`] is the natural card
//! width and [`MIN_WIDTH`] is the narrowest a card may shrink to when the
//! surface it opens over is smaller. A card never grows past its surface, so a
//! narrow composer or a sidebar row cannot be made to "balloon".
//!
//! The height is a share of the window, with a floor for a very short window:
//! content sizes the card, and once it would pass [`max_height`] the body
//! scrolls inside instead of running off the surface. This is one rule for
//! every menu, so no popover can outgrow the Overview.

/// The Overview popover's natural width, and the cap every other popover uses.
pub const WIDTH: f32 = 344.0;
/// The narrowest a popover shrinks to before it starts clipping its rows. A
/// surface narrower than this still clamps the card to its own width.
pub const MIN_WIDTH: f32 = 220.0;
/// The share of the window's height a popover's body may take.
pub const MAX_HEIGHT_FRACTION: f32 = 0.6;
/// The floor under [`MAX_HEIGHT_FRACTION`] for a short window.
pub const MIN_MAX_HEIGHT: f32 = 160.0;
/// The room a floating panel keeps from the window's edges.
pub const EDGE_MARGIN: f32 = 8.0;
/// The gap under (or above) the trigger a panel hangs from.
pub const GAP: f32 = 6.0;
/// The panel's own inset around its rows.
pub const PADDING: f32 = 8.0;
/// The panel casing's corner radius.
pub const RADIUS: f32 = 12.0;
/// The hairline around a panel.
pub const BORDER: f32 = 1.0;
/// One action row's height: the 12.5pt label's 15pt line plus the 5pt padding
/// above and below. This is the Overview's real measured row height.
pub const ROW_HEIGHT: f32 = 25.0;
/// The gap between two rows.
pub const ROW_SPACING: f32 = 2.0;
/// A row's horizontal content inset.
pub const ROW_PADDING_X: f32 = 6.0;
/// A row's vertical content padding.
pub const ROW_PADDING_Y: f32 = 5.0;
/// A row's hover/selected band radius.
pub const ROW_RADIUS: f32 = 6.0;
/// A two-line row (a label with a muted description under it): the label's
/// 15pt line, the 2pt gap and a 13.2pt description, plus the row's padding.
pub const ROW_WITH_DESCRIPTION_HEIGHT: f32 = 40.0;
/// The row label's type size.
pub const LABEL_SIZE: f32 = 12.5;
/// The panel title's type size.
pub const TITLE_SIZE: f32 = 13.0;
/// A section heading's type size.
pub const SECTION_SIZE: f32 = 11.0;
/// A description, count or secondary value's type size.
pub const META_SIZE: f32 = 10.5;
/// The empty-state line's type size.
pub const EMPTY_SIZE: f32 = 12.0;
/// A row's leading glyph.
pub const ICON_SIZE: f32 = 14.0;
/// A section heading's disclosure chevron.
pub const SECTION_ICON_SIZE: f32 = 11.0;
/// The close control's glyph.
pub const CLOSE_ICON_SIZE: f32 = 12.0;
/// The close control's box.
pub const CLOSE_BOX_SIZE: f32 = 22.0;
/// The largest body a popover draws at the reference window height (768 pt),
/// where [`max_height`] is 460.8. The fixed value keeps a host that has no
/// window height from drawing an unbounded menu; a host that knows the window
/// passes [`max_height`] instead.
pub const MAX_HEIGHT: f32 = 460.0;

/// The width a card takes on a surface `available` points wide: the reference
/// width, shrunk to the surface, never narrower than [`MIN_WIDTH`] unless the
/// surface itself is.
pub fn width(available: f32) -> f32 {
    if !available.is_finite() {
        return WIDTH;
    }
    WIDTH.min(available.max(0.0)).max(MIN_WIDTH.min(available.max(0.0)))
}

/// The most a popover's body may take on a window `window_height` points tall.
pub fn max_height(window_height: f32) -> f32 {
    if !window_height.is_finite() {
        return MAX_HEIGHT;
    }
    (window_height * MAX_HEIGHT_FRACTION).max(MIN_MAX_HEIGHT)
}

/// The vertical room a row of `height` leaves for its content after the shared
/// row padding.
pub fn row_content_height(height: f32) -> f32 {
    (height - ROW_PADDING_Y * 2.0).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_width_never_balloons_past_the_reference() {
        assert_eq!(width(f32::INFINITY), WIDTH);
        assert_eq!(width(800.0), WIDTH);
        assert_eq!(width(300.0), 300.0);
        assert_eq!(width(100.0), 100.0);
    }

    #[test]
    fn the_height_is_the_overview_share_with_a_floor() {
        assert!((max_height(768.0) - 460.8).abs() < 0.01);
        assert_eq!(max_height(100.0), MIN_MAX_HEIGHT);
        assert_eq!(max_height(f32::INFINITY), MAX_HEIGHT);
    }
}
