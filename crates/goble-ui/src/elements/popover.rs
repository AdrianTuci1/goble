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
/// The share of the window's height a popover's body may take. A menu never
/// grows past this share of the window, and the placement rule may shrink it
/// further to the room left on the side it opens towards.
pub const MAX_HEIGHT_FRACTION: f32 = 0.7;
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
/// where [`max_height`] is 537.6. The fixed value keeps a host that has no
/// window height from drawing an unbounded menu; a host that knows the window
/// passes [`max_height`] instead.
pub const MAX_HEIGHT: f32 = 537.6;

use crate::geometry::Vector2F;

/// The width a card takes on a surface `available` points wide: the reference
/// width, shrunk to the surface, never narrower than [`MIN_WIDTH`] unless the
/// surface itself is.
pub fn width(available: f32) -> f32 {
    if !available.is_finite() {
        return WIDTH;
    }
    WIDTH
        .min(available.max(0.0))
        .max(MIN_WIDTH.min(available.max(0.0)))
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

/// The room a floating panel has on `side` of `anchor`, inside `window`, keeping
/// `margin` from the window's edge and `gap` from the anchor.
///
/// A caller that wants a panel never to cover its anchor measures this before
/// it lays the panel out: the panel's body is capped to the roomier side, which
/// is the side [`place`] will choose once the panel is that short.
pub fn room_for_side(
    anchor: crate::geometry::RectF,
    window: crate::geometry::RectF,
    side: PlacementSide,
    gap: f32,
    margin: f32,
) -> f32 {
    let margin = margin.max(0.0);
    let top = window.min_y() + margin;
    let bottom = (window.max_y() - margin).max(top);
    match side {
        PlacementSide::Below => (bottom - (anchor.max_y() + gap)).max(0.0),
        PlacementSide::Above => (anchor.min_y() - gap - top).max(0.0),
    }
}

/// The side of `anchor` with the most room, preferring `preferred` when the two
/// are equal, and that side's room. The pair is what a caller caps a panel to
/// before [`place`] runs, so a panel taller than both sides is shortened to the
/// roomier one instead of being pushed over the anchor.
pub fn roomier_side(
    anchor: crate::geometry::RectF,
    window: crate::geometry::RectF,
    preferred: PlacementSide,
    gap: f32,
    margin: f32,
) -> (PlacementSide, f32) {
    let below = room_for_side(anchor, window, PlacementSide::Below, gap, margin);
    let above = room_for_side(anchor, window, PlacementSide::Above, gap, margin);
    match preferred {
        PlacementSide::Below if below >= above => (PlacementSide::Below, below),
        PlacementSide::Above if above >= below => (PlacementSide::Above, above),
        PlacementSide::Below => (PlacementSide::Above, above),
        PlacementSide::Above => (PlacementSide::Below, below),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{size2f, vec2f};

    #[test]
    fn the_width_never_balloons_past_the_reference() {
        assert_eq!(width(f32::INFINITY), WIDTH);
        assert_eq!(width(800.0), WIDTH);
        assert_eq!(width(300.0), 300.0);
        assert_eq!(width(100.0), 100.0);
    }

    #[test]
    fn the_height_is_the_overview_share_with_a_floor() {
        assert!((max_height(768.0) - 537.6).abs() < 0.01);
        assert_eq!(max_height(100.0), MIN_MAX_HEIGHT);
        assert_eq!(max_height(f32::INFINITY), MAX_HEIGHT);
    }

    fn window() -> crate::geometry::RectF {
        crate::geometry::rectf(0.0, 0.0, 800.0, 600.0)
    }

    fn trigger() -> crate::geometry::RectF {
        crate::geometry::rectf(700.0, 500.0, 40.0, 32.0)
    }

    #[test]
    fn a_panel_near_the_bottom_right_flips_above_and_left() {
        let placed = place(
            trigger(),
            vec2f(340.0, 180.0),
            window(),
            PlacementSide::Below,
            PlacementAlign::Start,
            6.0,
        );
        assert_eq!(placed.side, PlacementSide::Above, "no room below");
        assert_eq!(placed.align, PlacementAlign::End, "no room right");
        assert!(placed.flipped);
        assert!(placed.rect.max_y() <= trigger().min_y() - 6.0 + 0.01);
        assert!(placed.rect.max_x() <= window().max_x() - EDGE_MARGIN + 0.01);
        assert!(placed.rect.min_x() >= EDGE_MARGIN - 0.01);
        assert_eq!(placed.rect.width(), 340.0, "drawn whole");
        assert_eq!(placed.rect.height(), 180.0, "drawn whole");
    }

    #[test]
    fn the_roomier_side_is_the_one_a_tall_panel_is_capped_to() {
        let window = crate::geometry::rectf(0.0, 0.0, 800.0, 400.0);
        let anchor = crate::geometry::rectf(200.0, 180.0, 40.0, 32.0);
        let below = room_for_side(
            anchor,
            window,
            PlacementSide::Below,
            GAP,
            EDGE_MARGIN,
        );
        let above = room_for_side(
            anchor,
            window,
            PlacementSide::Above,
            GAP,
            EDGE_MARGIN,
        );
        assert!((below - (400.0 - EDGE_MARGIN - 180.0 - 32.0 - GAP)).abs() < 0.01);
        assert!((above - (180.0 - GAP - EDGE_MARGIN)).abs() < 0.01);
        let (side, room) = roomier_side(anchor, window, PlacementSide::Below, GAP, EDGE_MARGIN);
        assert_eq!(side, PlacementSide::Below);
        assert!((room - below).abs() < 0.01);

        // A trigger near the top makes the below side the roomier one even
        // though Above was asked for; a panel capped to that room then fits
        // without covering the anchor.
        let anchor = crate::geometry::rectf(200.0, 30.0, 40.0, 32.0);
        let (side, room) = roomier_side(anchor, window, PlacementSide::Above, GAP, EDGE_MARGIN);
        assert_eq!(side, PlacementSide::Below);
        let placed = place(
            anchor,
            vec2f(320.0, room),
            window,
            PlacementSide::Above,
            PlacementAlign::Start,
            GAP,
        );
        assert_eq!(placed.side, PlacementSide::Below);
        assert!(placed.rect.min_y() >= anchor.max_y() + GAP - 0.01);
    }

    #[test]
    fn a_panel_with_room_below_stays_on_its_preferred_side() {
        let placed = place(
            crate::geometry::rectf(100.0, 80.0, 40.0, 32.0),
            vec2f(220.0, 120.0),
            window(),
            PlacementSide::Below,
            PlacementAlign::Start,
            6.0,
        );
        assert_eq!(placed.side, PlacementSide::Below);
        assert_eq!(placed.align, PlacementAlign::Start);
        assert!(!placed.flipped);
        assert_eq!(placed.rect.min_x(), 100.0);
        assert_eq!(placed.rect.min_y(), 80.0 + 32.0 + 6.0);
    }

    #[test]
    fn a_panel_larger_than_the_window_is_fitted_and_clamped() {
        let placed = place(
            trigger(),
            vec2f(1200.0, 900.0),
            window(),
            PlacementSide::Below,
            PlacementAlign::Start,
            6.0,
        );
        assert!(placed.rect.min_x() >= EDGE_MARGIN - 0.01);
        assert!(placed.rect.min_y() >= EDGE_MARGIN - 0.01);
        assert!(placed.rect.max_x() <= window().max_x() - EDGE_MARGIN + 0.01);
        assert!(placed.rect.max_y() <= window().max_y() - EDGE_MARGIN + 0.01);
        assert_eq!(
            placed.rect.size,
            size2f(800.0 - EDGE_MARGIN * 2.0, 600.0 - EDGE_MARGIN * 2.0)
        );
        assert_eq!(
            size2f(
                fit_size(vec2f(1200.0, 900.0), vec2f(800.0, 600.0)).x,
                fit_size(vec2f(1200.0, 900.0), vec2f(800.0, 600.0)).y,
            ),
            placed.rect.size
        );
    }
}

/// Which side of its anchor a floating panel prefers: under the trigger, or
/// over it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlacementSide {
    Below,
    Above,
}

/// How a floating panel lines up with its anchor horizontally.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlacementAlign {
    /// The panel's leading edge on the anchor's leading edge.
    Start,
    /// The panel centred on the anchor.
    Center,
    /// The panel's trailing edge on the anchor's trailing edge.
    End,
}

/// Where a floating panel was actually placed, after the available space
/// flipped it and clamped it inside the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub rect: crate::geometry::RectF,
    pub side: PlacementSide,
    pub align: PlacementAlign,
    /// Whether the preferred side/alignment had to be abandoned to stay inside
    /// the window. Kept so a caller (and the preview tests) can tell a flip from
    /// an ordinary placement.
    pub flipped: bool,
}

/// Place a panel of `size` against `anchor` inside `window`.
///
/// This is the one rule every floating surface uses (menus, trays, tooltips,
/// the model card, the slash card): prefer the requested side, flip to the
/// other side when the panel does not fit, then flip the horizontal alignment
/// when the requested edge overflows, and finally clamp the whole panel inside
/// the window's [`EDGE_MARGIN`]. The returned rectangle is always wholly inside
/// the window whenever the panel itself is no larger than the window minus its
/// margins, which is why callers cap their measured size with [`fit_size`]
/// first.
pub fn place(
    anchor: crate::geometry::RectF,
    size: Vector2F,
    window: crate::geometry::RectF,
    preferred_side: PlacementSide,
    preferred_align: PlacementAlign,
    gap: f32,
) -> Placement {
    place_with_margin(
        anchor,
        size,
        window,
        preferred_side,
        preferred_align,
        gap,
        EDGE_MARGIN,
    )
}

/// [`place`] with the caller's own edge inset (the composer's card keeps its
/// 12pt portal inset, the pointer menu its 6pt gutter).
#[allow(clippy::too_many_arguments)]
pub fn place_with_margin(
    anchor: crate::geometry::RectF,
    size: Vector2F,
    window: crate::geometry::RectF,
    preferred_side: PlacementSide,
    preferred_align: PlacementAlign,
    gap: f32,
    margin: f32,
) -> Placement {
    let margin = margin.max(0.0);
    let left = window.min_x() + margin;
    let right = (window.max_x() - margin).max(left);
    let top = window.min_y() + margin;
    let bottom = (window.max_y() - margin).max(top);

    // A panel larger than the window is filled to the window: it can never be
    // drawn whole, but it is never clipped *and* offset at the same time.
    let width = size.x.max(0.0).min((right - left).max(0.0));
    let height = size.y.max(0.0).min((bottom - top).max(0.0));

    let room_below = (bottom - (anchor.max_y() + gap)).max(0.0);
    let room_above = (anchor.min_y() - gap - top).max(0.0);
    let fits_below = height <= room_below + 0.01;
    let fits_above = height <= room_above + 0.01;

    let mut flipped = false;
    let side = match preferred_side {
        PlacementSide::Below if fits_below => PlacementSide::Below,
        PlacementSide::Below if fits_above => {
            flipped = true;
            PlacementSide::Above
        }
        PlacementSide::Above if fits_above => PlacementSide::Above,
        PlacementSide::Above if fits_below => {
            flipped = true;
            PlacementSide::Below
        }
        // Neither side holds the whole panel: take the roomier one. The panel
        // is clamped below, so it stays inside the window even then.
        PlacementSide::Below => {
            if room_above > room_below {
                PlacementSide::Above
            } else {
                PlacementSide::Below
            }
        }
        PlacementSide::Above => {
            if room_below > room_above {
                PlacementSide::Below
            } else {
                PlacementSide::Above
            }
        }
    };
    let y = match side {
        PlacementSide::Below => anchor.max_y() + gap,
        PlacementSide::Above => anchor.min_y() - gap - height,
    }
    .clamp(top, (bottom - height).max(top));

    let start = anchor.min_x();
    let end = anchor.max_x() - width;
    let center = (anchor.min_x() + anchor.max_x() - width) / 2.0;
    let fits_start = start >= left - 0.01 && start + width <= right + 0.01;
    let fits_end = end >= left - 0.01 && end + width <= right + 0.01;

    let mut align = preferred_align;
    let x = match preferred_align {
        PlacementAlign::Start if fits_start => start,
        PlacementAlign::Start if fits_end => {
            flipped = true;
            align = PlacementAlign::End;
            end
        }
        PlacementAlign::End if fits_end => end,
        PlacementAlign::End if fits_start => {
            flipped = true;
            align = PlacementAlign::Start;
            start
        }
        PlacementAlign::Center => center,
        // Neither edge of the anchor holds the panel: clamp it to the window.
        PlacementAlign::Start => {
            align = PlacementAlign::End;
            (right - width).max(left)
        }
        PlacementAlign::End => {
            align = PlacementAlign::Start;
            left
        }
    };
    let x = x.clamp(left, (right - width).max(left));

    Placement {
        rect: crate::geometry::rectf(x, y, width, height),
        side,
        align,
        flipped,
    }
}

/// The largest a floating panel may measure on a `window`: the window less the
/// shared edge inset on every side. A caller passes this as the panel's max
/// constraint before measuring, so wide rows and long bodies reflow instead of
/// spilling past the window on a resize.
pub fn fit_size(desired: Vector2F, window: Vector2F) -> Vector2F {
    let max_width = (window.x - EDGE_MARGIN * 2.0).max(0.0);
    let max_height = (window.y - EDGE_MARGIN * 2.0).max(0.0);
    crate::geometry::vec2f(desired.x.min(max_width), desired.y.min(max_height))
}
