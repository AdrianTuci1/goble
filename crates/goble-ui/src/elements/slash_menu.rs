//! The rich input's full-width menu card: the commands the draft can run, and
//! the models a pane's turns can run, drawn in the slot above the input.
//!
//! The design follows DeepSeek Harness's composer menus
//! (`ui-input-trigger`'s `MenuView` for the slash list, `ui-model-selection`'s
//! `ModelSelect` for the model card): a rounded menu surface with a 4pt casing,
//! one source/section heading, and 34pt rows that read
//! `glyph · title · right-aligned description`, with a single shared
//! highlight that both the pointer and the keyboard move.
//!
//! The bands are not overlays and they do not take the keyboard: the editor
//! keeps the caret and the draft stays the query, so the command list narrows
//! as the user types after the `/`. The composer routes the keys that take a
//! row — Up and Down to move, Enter or Tab to take the selection, Escape to put
//! the list away — and a band draws what it was given and reports what the
//! pointer chose.
//!
//! The slash `@`/`/` band is not a content-sized sheet: it takes the composer
//! card's exact width, edge for edge, so its rows are full-width hit targets and
//! the menu reads as the input's own surface. A list taller than the room above
//! the composer stops at [`SLASH_MENU_ROWS`] (or the room the host gives it) and
//! scrolls inside the card instead of growing over the transcript. The legacy
//! model list keeps the shared popover width with the same [`MenuBand`], so the
//! two cards can never drift apart in their geometry or in how a row answers the
//! pointer.
//!
//! Self-drawn rather than composed from children: every row has the same fixed
//! height, so the panel's own geometry is the hit-test geometry, and the row
//! bounds `layout` computes (which has no cursor) are the ones `paint` and
//! `dispatch_event` (which have no layout pass) use.

use std::cell::RefCell;
use std::rc::Rc;

use crate::elements::icon::icon_atlas_name;
use crate::elements::interactive::{contains, handle_mouse_event, InteractiveState};
use crate::elements::{
    popover, AppContext, Element, EventContext, LayoutContext, MenuClose, MenuId, MenuPointer,
    PaintContext, Point, PopupMenuItem, SizeConstraint,
};
use crate::event::DispatchedEvent;
use crate::geometry::{rectf, RectF, Vector2F};
use crate::platform::text_atlas::{advance_width, measure_text_family, FontWeight};
use crate::theme::{ColorToken, FontFamily};

/// How many rows are drawn at once. A longer list scrolls inside the card
/// instead of growing up over the transcript.
pub const SLASH_MENU_ROWS: usize = 8;

/// The scrollbar's width and the inset it keeps from the card's trailing edge.
const SCROLLBAR_WIDTH: f32 = 3.0;
const SCROLLBAR_INSET: f32 = 5.0;
const SCROLLBAR_MIN_HEIGHT: f32 = 16.0;

/// The width the band falls back to when its constraint is unbounded. The host
/// hands it the input's own width, so this only covers a caller that measures it
/// with no width at all.
const FALLBACK_WIDTH: f32 = 360.0;

/// The side inset the legacy model band keeps inside its full-width slot. The
/// slash band fills its slot, which is already the composer card's exact width.
const CARD_INSET: f32 = 12.0;
/// The casing's padding: the shared popover inset.
const CARD_PADDING: f32 = popover::PADDING;
/// The air the in-flow model band keeps under its card. The slash band is an
/// overlay and the host's anchor supplies the gap, so it has none of its own.
const MODEL_BAND_TAIL_GAP: f32 = 4.0;
/// The radius of the menu card and of the row highlight inside it.
const CARD_RADIUS: f32 = popover::RADIUS;
const ROW_RADIUS: f32 = popover::ROW_RADIUS;

/// One row: the Overview popover's measured row height, its content inset and
/// the 6pt gap between the glyph, the title and the description.
const ROW_HEIGHT: f32 = popover::ROW_HEIGHT;
const ROW_PAD_X: f32 = popover::ROW_PADDING_X;
const ROW_GAP: f32 = 6.0;
const ICON_SIZE: f32 = popover::ICON_SIZE;
const CHECK_SIZE: f32 = popover::ICON_SIZE;

/// A source/section heading row: 4pt above, the 13.2pt line, 2pt below.
const HEADING_HEIGHT: f32 = 22.0;
const HEADING_PAD_X: f32 = popover::ROW_PADDING_X;
const HEADING_PAD_TOP: f32 = 4.0;

/// The status row a list with nothing to say draws inside its card.
const STATUS_HEIGHT: f32 = 28.0;

const NAME_FONT_SIZE: f32 = popover::LABEL_SIZE;
const NAME_LINE_HEIGHT: f32 = 15.0;
const DESCRIPTION_FONT_SIZE: f32 = popover::META_SIZE;
const DESCRIPTION_LINE_HEIGHT: f32 = 13.0;
const HEADING_FONT_SIZE: f32 = popover::SECTION_SIZE;
const HEADING_LINE_HEIGHT: f32 = 13.2;

/// The title keeps its own column: a long command name never runs into what the
/// description says about it.
const NAME_COLUMN_SHARE: f32 = 0.4;

/// `text` cut to one line that fits `max_width`, with an ellipsis where it was
/// cut. The menu rows are a fixed height, so a long label or description must
/// never fold into the row under it.
fn ellipsize(text: &str, font_size: f32, line_height: f32, max_width: f32) -> String {
    if max_width <= 0.0 {
        return String::new();
    }
    if !max_width.is_finite() {
        return text.to_string();
    }
    let natural = measure_text_family(
        text,
        font_size,
        line_height,
        f32::INFINITY,
        FontWeight::Regular,
        FontFamily::System,
        false,
    )
    .x;
    if natural <= max_width {
        return text.to_string();
    }
    let ellipsis = advance_width(
        "…",
        font_size,
        FontWeight::Regular,
        FontFamily::System,
        false,
    );
    let mut out = String::new();
    let mut width = 0.0;
    for ch in text.chars() {
        let mut buffer = [0u8; 4];
        let advance = advance_width(
            ch.encode_utf8(&mut buffer),
            font_size,
            FontWeight::Regular,
            FontFamily::System,
            false,
        );
        if width + advance + ellipsis > max_width {
            out.push('…');
            return out;
        }
        out.push(ch);
        width += advance;
    }
    out
}

/// The slash band's scroll position, owned by the host.
///
/// The element is rebuilt every frame, so the first visible row has to live
/// outside it exactly like the highlighted row does. `revealed` remembers which
/// row the offset was last moved to show: arrow keys move the selection and the
/// card follows it, while a wheel moves the offset without dragging the
/// selection back on screen.
#[derive(Clone, Debug, Default)]
pub struct SlashMenuScroll {
    offset: Rc<RefCell<usize>>,
    revealed: Rc<RefCell<Option<usize>>>,
}

impl SlashMenuScroll {
    pub fn new() -> Self {
        Self::default()
    }

    /// The first row drawn, as a row index.
    pub fn offset(&self) -> usize {
        *self.offset.borrow()
    }

    /// Put the list back at its first row (a new draft's list starts at the top).
    pub fn reset(&self) {
        *self.offset.borrow_mut() = 0;
        *self.revealed.borrow_mut() = None;
    }

    /// Keep `selected` inside the window. The offset only moves when the
    /// selection changes, so a wheel scroll is not undone by the next frame.
    fn reveal(&self, selected: Option<usize>, visible: usize, max: usize) {
        let Some(selected) = selected else {
            return;
        };
        if *self.revealed.borrow() == Some(selected) {
            return;
        }
        let offset = *self.offset.borrow();
        let next = if selected < offset {
            selected
        } else if selected >= offset + visible.max(1) {
            selected + 1 - visible.max(1)
        } else {
            offset
        };
        *self.offset.borrow_mut() = next.min(max);
        *self.revealed.borrow_mut() = Some(selected);
    }

    /// Clamp the offset after a resize or a filtered list narrowed.
    fn clamp(&self, max: usize) {
        let mut offset = self.offset.borrow_mut();
        *offset = (*offset).min(max);
    }

    /// Move by `steps` rows (positive scrolls towards the end). Returns whether
    /// the offset actually moved.
    fn scroll_by(&self, steps: i32, max: usize) -> bool {
        let before = *self.offset.borrow();
        let next = (before as i64 + steps as i64).clamp(0, max as i64) as usize;
        *self.offset.borrow_mut() = next;
        next != before
    }
}

/// What a draft's first character asks the input to list: the harness's
/// commands, the skills it can load, or the workspace's paths.
///
/// The reference client reads all three from the session it is attached to, and
/// opens the same band over the prompt for each. Here the prefix is the whole
/// protocol: what the host serves for it is the harness's own list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftTrigger {
    Command,
    Skill,
    Mention,
}

impl DraftTrigger {
    /// The character that opens this band.
    pub fn prefix(self) -> char {
        match self {
            DraftTrigger::Command => '/',
            DraftTrigger::Skill => '$',
            DraftTrigger::Mention => '@',
        }
    }

    /// The source heading the band draws over its rows: DSH names the command
    /// source `Commands` and the skill source `Skills`; the path source is
    /// Goble's own and reads `Paths`.
    pub fn heading(self) -> &'static str {
        match self {
            DraftTrigger::Command => "Commands",
            DraftTrigger::Skill => "Skills",
            DraftTrigger::Mention => "Paths",
        }
    }

    /// The band a draft asks for, when it starts with one of the prefixes.
    pub fn from_draft(draft: &str) -> Option<Self> {
        let trimmed = draft.trim_start();
        let mut chars = trimmed.chars();
        let first = chars.next()?;
        // What follows the prefix. A skill and a path are one word each, so a
        // space after the token means it is complete and the band belongs to
        // the prompt again — which is what keeps an inserted `$skill ` from
        // reopening its own list.
        let rest = chars.as_str();
        let one_word = rest.is_empty() || !rest.contains(char::is_whitespace);
        match first {
            // A command keeps its band open while its arguments are typed.
            '/' => Some(DraftTrigger::Command),
            '$' if one_word => Some(DraftTrigger::Skill),
            '@' if one_word => Some(DraftTrigger::Mention),
            _ => None,
        }
    }

    /// What was typed after the prefix, up to the first word: the band's query.
    pub fn query(self, draft: &str) -> String {
        let trimmed = draft.trim_start();
        let rest = trimmed.strip_prefix(self.prefix()).unwrap_or(trimmed);
        rest.split_whitespace().next().unwrap_or("").to_string()
    }
}

/// Whether a draft opens a band: it starts with one of the trigger prefixes and
/// Escape has not put this draft's list away. The host and the editor both read
/// it, so what the editor routes and what is drawn can never disagree.
pub fn slash_menu_open(draft: &str, dismissed: bool) -> bool {
    !dismissed && DraftTrigger::from_draft(draft).is_some()
}

/// One command the menu offers: the name as it is typed after the prefix, what
/// running it does, and the glyph that names its kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlashMenuItem {
    pub name: String,
    pub description: String,
    /// The character the row is typed with: `/` for a command, `$` for a
    /// skill, `@` for a path.
    pub prefix: char,
    /// The glyph drawn at the row's leading edge, as an icon-atlas name. `None`
    /// draws a text-only row.
    pub icon: Option<&'static str>,
}

impl SlashMenuItem {
    pub fn new(name: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            prefix: '/',
            icon: None,
        }
    }

    /// Draw this row under another prefix: the same list element serves the
    /// skills and the paths.
    pub fn with_prefix(mut self, prefix: char) -> Self {
        self.prefix = prefix;
        self
    }

    /// Draw this row with a glyph at its leading edge.
    pub fn with_icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    /// The command as the row draws it: the name with the prefix it is typed
    /// with.
    pub fn typed(&self) -> String {
        format!("{}{}", self.prefix, self.name)
    }
}

/// One row of a band: what it reads, the muted description that ends the row on
/// the right, whether it is the value in force (which draws a trailing check,
/// the DSH selection marker), and its glyph.
struct BandRow {
    label: String,
    description: String,
    current: bool,
    icon: Option<&'static str>,
}

/// One drawn row: the row it shows, where it sits relative to the band's
/// origin, and its own pointer state.
#[derive(Clone)]
struct DrawnRow {
    row: usize,
    rect: RectF,
    state: InteractiveState,
}

/// A band: the card's rows, the window around the selection, and the callbacks
/// a row reports to.
///
/// Both menus are this element — see the module docs — so the geometry, the hit
/// testing and the paint live here once.
struct MenuBand {
    rows: Vec<BandRow>,
    /// The source/section heading over the rows. `None` draws no heading. The
    /// two bands that share this element must both carry one (or neither): the
    /// host draws them in one slot and their first rows must line up.
    heading: Option<&'static str>,
    /// What a band with no rows at all says.
    empty_text: &'static str,
    /// The chosen row, host-owned: the element is rebuilt every frame, so an
    /// index kept inside it would reset on every one of them.
    index: Rc<RefCell<usize>>,
    on_move: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    on_accept: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    drawn: Vec<DrawnRow>,
    /// The window's shared open-menu identity, when the band is drawn as a menu
    /// (the slash card and the model card are). `None` leaves a bare band — the
    /// one a test lays out — out of the open-menu state.
    menu: Option<(MenuId, MenuClose)>,
    /// Whether the card fills the band's slot edge to edge (the slash band) or
    /// keeps the shared popover width inside it (the legacy model band).
    fill_width: bool,
    /// The air under the card that belongs to the band instead of the host's
    /// anchor.
    tail_gap: f32,
    /// The slash band's host-owned scroll position. `None` leaves the band
    /// windowed around the selection (the in-flow model list).
    scroll: Option<SlashMenuScroll>,
    /// The card's left edge inside the band's own full-width slot.
    card_left: f32,
    card_width: f32,
    /// How many rows fit the height the host allowed.
    visible: usize,
    /// The first drawn row.
    first: usize,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl MenuBand {
    fn new(
        rows: Vec<BandRow>,
        heading: Option<&'static str>,
        empty_text: &'static str,
        index: Rc<RefCell<usize>>,
        fill_width: bool,
        tail_gap: f32,
    ) -> Self {
        Self {
            rows,
            heading,
            empty_text,
            index,
            on_move: None,
            on_accept: None,
            drawn: Vec::new(),
            menu: None,
            fill_width,
            tail_gap,
            scroll: None,
            card_left: 0.0,
            card_width: 0.0,
            visible: 0,
            first: 0,
            size: None,
            origin: None,
        }
    }

    /// Read the slash band's scroll from the host cell and keep the selection
    /// visible when it moves.
    fn with_scroll(mut self, scroll: SlashMenuScroll) -> Self {
        self.scroll = Some(scroll);
        self
    }

    /// Carry the host menu identity a [`SlashMenu`]/[`ModelMenu`] was given into
    /// the band it builds each frame.
    fn apply_menu(mut self, menu: Option<(MenuId, MenuClose)>) -> Self {
        self.menu = menu;
        self
    }

    /// Fired when the selection moves (arrow keys, or the pointer onto a row).
    fn with_on_move(mut self, callback: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>) -> Self {
        self.on_move = callback;
        self
    }

    fn with_on_accept(mut self, callback: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>) -> Self {
        self.on_accept = callback;
        self
    }

    /// Hand the card's surface to the window and end the menu paint, so the
    /// pointer over the card belongs to it and nothing behind it hovers there.
    /// Called on every path out of `paint` once the card started painting.
    fn publish(&self, ctx: &mut PaintContext, app: &AppContext, card: RectF) {
        ctx.leave_menu_surface();
        if let Some((id, close)) = self.menu.clone() {
            app.open_menus
                .report(id, close, vec![card], MenuPointer::Events);
        }
    }

    /// The selection, clamped to the rows this band was given.
    fn selection(&self) -> Option<usize> {
        if self.rows.is_empty() {
            return None;
        }
        Some((*self.index.borrow()).min(self.rows.len() - 1))
    }

    /// How many rows are drawn: the rows that fit the host's height, capped at
    /// [`SLASH_MENU_ROWS`].
    fn visible_rows(&self) -> usize {
        if self.rows.is_empty() {
            return 0;
        }
        self.visible.clamp(1, SLASH_MENU_ROWS).min(self.rows.len())
    }

    /// The first row drawn when the band has no host scroll: the window that
    /// keeps the selection visible.
    fn selection_window(&self, visible: usize) -> usize {
        if self.rows.len() <= visible {
            return 0;
        }
        match self.selection() {
            Some(selected) if selected >= visible => {
                (selected + 1 - visible).min(self.rows.len() - visible)
            }
            _ => 0,
        }
    }

    /// How many rows the height the host allowed can show. The card's padding,
    /// heading and the band's own tail air are all outside the row body.
    fn visible_for_height(&self, max_height: f32) -> usize {
        if self.rows.is_empty() {
            return 0;
        }
        let heading = if self.heading.is_some() {
            HEADING_HEIGHT
        } else {
            0.0
        };
        let body = (max_height - self.tail_gap - CARD_PADDING * 2.0 - heading).max(0.0);
        ((body / ROW_HEIGHT).floor() as usize)
            .clamp(1, SLASH_MENU_ROWS)
            .min(self.rows.len())
    }

    /// The heading row's height, when the band draws one.
    fn heading_height(&self) -> f32 {
        if self.heading.is_some() && !self.rows.is_empty() {
            HEADING_HEIGHT
        } else {
            0.0
        }
    }

    /// The card's height, excluding the band's own tail air.
    fn card_height(&self) -> f32 {
        let body = if self.rows.is_empty() {
            STATUS_HEIGHT
        } else {
            self.visible_rows().max(1) as f32 * ROW_HEIGHT
        };
        CARD_PADDING * 2.0 + self.heading_height() + body
    }

    /// The drawn bounds of one visible row, relative to the band's origin.
    fn row_rect(&self, position: usize, width: f32) -> RectF {
        rectf(
            self.card_left + CARD_PADDING,
            CARD_PADDING + self.heading_height() + position as f32 * ROW_HEIGHT,
            width.max(0.0),
            ROW_HEIGHT,
        )
    }

    /// A row's bounds in the frame's coordinates.
    fn absolute(&self, rect: RectF) -> RectF {
        match self.origin {
            Some(origin) => rectf(
                origin.x() + rect.min_x(),
                origin.y() + rect.min_y(),
                rect.width(),
                rect.height(),
            ),
            None => rect,
        }
    }

    /// The drawn row a pointer position falls in.
    fn row_at(&self, position: Vector2F) -> Option<usize> {
        self.drawn
            .iter()
            .position(|row| contains(self.absolute(row.rect), position))
    }

    /// Track the pointer: the highlight follows the row under it. Written once
    /// per change, never per frame.
    fn track_hover(&self, ctx: &PaintContext) {
        let Some(on_move) = self.on_move.clone() else {
            return;
        };
        let hovered = self
            .drawn
            .iter()
            .find(|row| ctx.hovered(self.absolute(row.rect)))
            .map(|row| row.row);
        if let Some(row) = hovered {
            if self.selection() != Some(row) {
                (on_move.borrow_mut())(row);
            }
        }
    }

    /// Draw one line of `font_size` at the row's vertical centre.
    fn line_y(bounds: RectF, line_height: f32) -> f32 {
        bounds.min_y() + (ROW_HEIGHT - line_height).max(0.0) / 2.0
    }
}

impl Element for MenuBand {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        let width = if constraint.max.x.is_finite() && constraint.max.x > 0.0 {
            constraint.max.x
        } else {
            FALLBACK_WIDTH
        };
        if self.fill_width {
            // The slash band is handed the composer card's exact width by the
            // overlay: it fills that slot edge for edge, never a content sheet.
            self.card_left = 0.0;
            self.card_width = width;
        } else {
            // The legacy model band keeps the shared popover width, centred in
            // the full-width slot it was given.
            let available = (width - CARD_INSET * 2.0).max(0.0);
            let card_width = available.min(popover::WIDTH);
            self.card_left = CARD_INSET + (available - card_width).max(0.0) / 2.0;
            self.card_width = card_width;
        }
        let max_height = if constraint.max.y.is_finite() {
            constraint.max.y.max(0.0)
        } else {
            f32::INFINITY
        };
        self.visible = if self.fill_width || self.scroll.is_some() {
            self.visible_for_height(max_height)
        } else {
            self.rows.len().min(SLASH_MENU_ROWS)
        };
        let visible = self.visible_rows();
        self.first = match self.scroll.as_ref() {
            Some(scroll) => {
                let max = self.rows.len().saturating_sub(visible);
                scroll.reveal(self.selection(), visible, max);
                scroll.clamp(max);
                scroll.offset().min(max)
            }
            None => self.selection_window(visible),
        };
        let row_width = (self.card_width - CARD_PADDING * 2.0).max(0.0);
        self.drawn = (0..visible)
            .filter_map(|position| {
                let row = self.first + position;
                (row < self.rows.len()).then(|| DrawnRow {
                    row,
                    rect: self.row_rect(position, row_width),
                    state: InteractiveState::default(),
                })
            })
            .collect();

        let size = Vector2F::new(width, self.card_height() + self.tail_gap);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        // The card is one of the window's menus while it paints: it claims the
        // shared state (closing any other menu) and owns the pointer over its
        // own surface.
        if let Some((id, close)) = self.menu.clone() {
            if app.open_menus.id() != Some(id) {
                app.open_menus.open(id, close);
            }
        }
        ctx.enter_menu_surface();
        // The hover query reads the paint context, and taking the renderer
        // borrows it, so the pointer is resolved first.
        self.track_hover(ctx);

        let size = self.size.unwrap_or(Vector2F::zero());
        let card = rectf(
            origin.x + self.card_left,
            origin.y,
            self.card_width,
            (size.y - self.tail_gap).max(0.0),
        );
        let radius = CARD_RADIUS;
        let height = self.heading_height();
        let selected = self.selection();
        let drawn = self.drawn.clone();
        let rows = &self.rows;
        let heading = self.heading;
        let empty_text = self.empty_text;
        let renderer = match ctx.renderer.as_mut() {
            Some(renderer) => renderer,
            None => {
                self.publish(ctx, app, card);
                return;
            }
        };
        // The DSH menu surface: one rounded card over the input block, with the
        // surface's own fill and a hairline so it separates from the card under
        // it. The slash band's card is exactly as wide as the composer card.
        renderer.fill_rounded_rect(card, app.theme.color(ColorToken::SurfaceRaised), radius);
        renderer.stroke_rect(card, app.theme.color(ColorToken::Border), 1.0, radius);

        if rows.is_empty() {
            renderer.draw_text(
                Vector2F::new(
                    card.min_x() + CARD_PADDING + HEADING_PAD_X,
                    card.min_y() + CARD_PADDING + (STATUS_HEIGHT - DESCRIPTION_LINE_HEIGHT) / 2.0,
                ),
                empty_text.to_string(),
                DESCRIPTION_FONT_SIZE,
                app.theme.color(ColorToken::Muted),
                (card.width() - CARD_PADDING * 2.0 - HEADING_PAD_X * 2.0).max(0.0),
                DESCRIPTION_LINE_HEIGHT / DESCRIPTION_FONT_SIZE,
            );
            self.publish(ctx, app, card);
            return;
        }

        // The source/section heading, DSH's small grey row over the list.
        if let Some(heading) = heading.filter(|_| height > 0.0) {
            renderer.draw_text(
                Vector2F::new(
                    card.min_x() + CARD_PADDING + HEADING_PAD_X,
                    card.min_y() + CARD_PADDING + HEADING_PAD_TOP,
                ),
                heading.to_string(),
                HEADING_FONT_SIZE,
                app.theme.color(ColorToken::Muted),
                (card.width() - CARD_PADDING * 2.0 - HEADING_PAD_X * 2.0).max(0.0),
                HEADING_LINE_HEIGHT / HEADING_FONT_SIZE,
            );
        }

        for drawn in &drawn {
            let bounds = self.absolute(drawn.rect);
            if selected == Some(drawn.row) {
                renderer.fill_rounded_rect(
                    bounds,
                    app.theme.color(ColorToken::Selected),
                    ROW_RADIUS,
                );
            }
            let row = &rows[drawn.row];
            let content_left = bounds.min_x() + ROW_PAD_X;
            let mut text_left = content_left;
            if let Some(icon) = row.icon {
                renderer.draw_icon(
                    Vector2F::new(
                        content_left,
                        bounds.min_y() + (ROW_HEIGHT - ICON_SIZE).max(0.0) / 2.0,
                    ),
                    icon_atlas_name(icon),
                    ICON_SIZE,
                    app.theme.color(ColorToken::Muted),
                );
                text_left += ICON_SIZE + ROW_GAP;
            }
            let check_width = if row.current {
                CHECK_SIZE + ROW_GAP
            } else {
                0.0
            };
            let available = (bounds.max_x() - ROW_PAD_X - text_left - check_width).max(0.0);
            let measured_name = measure_text_family(
                &row.label,
                NAME_FONT_SIZE,
                NAME_LINE_HEIGHT / NAME_FONT_SIZE,
                f32::INFINITY,
                FontWeight::Regular,
                FontFamily::System,
                false,
            )
            .x;
            let name_area = measured_name.min(available * NAME_COLUMN_SHARE);
            let name_y = Self::line_y(bounds, NAME_LINE_HEIGHT);
            // One line, never a wrapped second row: a longer label is cut with
            // an ellipsis inside its column, and the extra point keeps the
            // rasterizer's glyph rounding from wrapping a label that just fits.
            let label = ellipsize(
                &row.label,
                NAME_FONT_SIZE,
                NAME_LINE_HEIGHT / NAME_FONT_SIZE,
                name_area,
            );
            renderer.draw_text(
                Vector2F::new(text_left, name_y),
                label,
                NAME_FONT_SIZE,
                app.theme.color(ColorToken::Text),
                name_area + 1.0,
                NAME_LINE_HEIGHT / NAME_FONT_SIZE,
            );
            if !row.description.is_empty() {
                let desc_area = (available - name_area - ROW_GAP).max(0.0);
                if desc_area > 0.0 {
                    // DSH right-aligns the description so every row ends on the
                    // same edge. A description too long for the column is cut
                    // with an ellipsis so it can never wrap onto the next row.
                    let description = ellipsize(
                        &row.description,
                        DESCRIPTION_FONT_SIZE,
                        DESCRIPTION_LINE_HEIGHT / DESCRIPTION_FONT_SIZE,
                        desc_area,
                    );
                    let measured = measure_text_family(
                        &description,
                        DESCRIPTION_FONT_SIZE,
                        DESCRIPTION_LINE_HEIGHT / DESCRIPTION_FONT_SIZE,
                        f32::INFINITY,
                        FontWeight::Regular,
                        FontFamily::System,
                        false,
                    )
                    .x;
                    let desc_x = (bounds.max_x() - ROW_PAD_X - check_width - measured)
                        .max(text_left + name_area + ROW_GAP);
                    renderer.draw_text(
                        Vector2F::new(desc_x, Self::line_y(bounds, DESCRIPTION_LINE_HEIGHT)),
                        description,
                        DESCRIPTION_FONT_SIZE,
                        app.theme.color(ColorToken::Muted),
                        desc_area + 1.0,
                        DESCRIPTION_LINE_HEIGHT / DESCRIPTION_FONT_SIZE,
                    );
                }
            }
            if row.current {
                renderer.draw_icon(
                    Vector2F::new(
                        bounds.max_x() - ROW_PAD_X - CHECK_SIZE,
                        bounds.min_y() + (ROW_HEIGHT - CHECK_SIZE).max(0.0) / 2.0,
                    ),
                    icon_atlas_name("check"),
                    CHECK_SIZE,
                    app.theme.color(ColorToken::Text),
                );
            }
        }
        // A capped list says there is more: a thin thumb on the card's trailing
        // edge tracks the visible window, inside the composer width.
        if self.scroll.is_some() && rows.len() > drawn.len() && !drawn.is_empty() {
            let body_top = card.min_y() + CARD_PADDING + height;
            let body_height = drawn.len() as f32 * ROW_HEIGHT;
            let thumb_height = (body_height * drawn.len() as f32 / rows.len() as f32)
                .max(SCROLLBAR_MIN_HEIGHT)
                .min(body_height);
            let max_first = rows.len().saturating_sub(drawn.len());
            let progress = if max_first == 0 {
                0.0
            } else {
                self.first as f32 / max_first as f32
            };
            let thumb = rectf(
                card.max_x() - SCROLLBAR_INSET - SCROLLBAR_WIDTH,
                body_top + progress * (body_height - thumb_height),
                SCROLLBAR_WIDTH,
                thumb_height,
            );
            renderer.fill_rounded_rect(thumb, app.theme.color(ColorToken::Border), 1.5);
        }
        self.publish(ctx, app, card);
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
        if let DispatchedEvent::Scroll { delta, .. } = event {
            let Some(scroll) = self.scroll.as_ref() else {
                return false;
            };
            let visible = self.visible_rows();
            if self.rows.len() <= visible {
                return false;
            }
            let mut steps = (-delta.y / ROW_HEIGHT).round() as i32;
            if steps == 0 && delta.y != 0.0 {
                steps = -delta.y.signum() as i32;
            }
            if steps == 0 {
                return false;
            }
            let max = self.rows.len().saturating_sub(visible);
            if scroll.scroll_by(steps, max) {
                app.note_scroll_move();
                return true;
            }
            return false;
        }
        let position = match event {
            DispatchedEvent::MouseMove { position } => *position,
            DispatchedEvent::MouseDown { position, .. }
            | DispatchedEvent::MouseUp { position, .. } => *position,
            _ => return false,
        };
        let Some(row_index) = self.row_at(position) else {
            return false;
        };
        let row = self.drawn[row_index].row;
        let bounds = self.absolute(self.drawn[row_index].rect);

        if matches!(event, DispatchedEvent::MouseMove { .. }) {
            if let Some(on_move) = self.on_move.clone() {
                if self.selection() != Some(row) {
                    (on_move.borrow_mut())(row);
                }
            }
            return false;
        }

        let on_accept = self.on_accept.clone();
        let mut accept = move || {
            if let Some(cb) = on_accept.as_ref() {
                (cb.borrow_mut())(row);
            }
        };
        handle_mouse_event(
            &mut self.drawn[row_index].state,
            event,
            bounds,
            ctx,
            &mut accept,
        )
    }
}

/// The slash-command list: the commands the draft can run, drawn over the input
/// block the host owns, above the editor.
pub struct SlashMenu {
    items: Rc<Vec<SlashMenuItem>>,
    index: Rc<RefCell<usize>>,
    on_move: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    on_accept: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    /// The window's open-menu identity while the card is up (the host names it
    /// and hands the dismiss handle). `None` for a card a caller draws outside
    /// the window's menu state (tests, the render tools).
    menu: Option<(MenuId, MenuClose)>,
    /// The host-owned scroll position, so a wheel notch survives the per-frame
    /// rebuild.
    scroll: SlashMenuScroll,
    band: Option<MenuBand>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl SlashMenu {
    pub fn new(
        items: impl Into<Rc<Vec<SlashMenuItem>>>,
        index: Rc<RefCell<usize>>,
    ) -> Self {
        Self {
            items: items.into(),
            index,
            on_move: None,
            on_accept: None,
            menu: None,
            scroll: SlashMenuScroll::new(),
            band: None,
            size: None,
            origin: None,
        }
    }

    /// Share the host's scroll position: the first row a wheel left the list
    /// on. The host owns it because the element is rebuilt every frame.
    pub fn with_scroll(mut self, scroll: SlashMenuScroll) -> Self {
        self.scroll = scroll;
        self
    }

    /// Register the card as the window's open menu while it is up: opening it
    /// closes any other menu, an outside press closes it through `close`, and
    /// the pointer over its card belongs to it. The host names the card
    /// (`"composer.slash"`) and passes the dismiss its own state uses.
    pub fn with_menu(mut self, id: MenuId, close: MenuClose) -> Self {
        self.menu = Some((id, close));
        self
    }

    /// Fired when the selection moves (arrow keys, or the pointer onto a row).
    pub fn with_on_move<F: FnMut(usize) + 'static>(mut self, callback: F) -> Self {
        self.on_move = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Fired when a row is clicked: the host runs that command.
    pub fn with_on_accept<F: FnMut(usize) + 'static>(mut self, callback: F) -> Self {
        self.on_accept = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// The source heading over the rows: DSH names the command source
    /// `Commands`, the skill source `Skills`; the path source reads `Paths`.
    fn heading(&self) -> Option<&'static str> {
        match self.items.first().map(|item| item.prefix) {
            Some('/') => Some(DraftTrigger::Command.heading()),
            Some('$') => Some(DraftTrigger::Skill.heading()),
            Some('@') => Some(DraftTrigger::Mention.heading()),
            _ => None,
        }
    }

    /// What the band says when the query matches nothing. The three lists empty
    /// out for different reasons — a command list has no name match, a skill
    /// list may have nothing installed — so the row says which it is.
    fn empty_label(&self) -> &'static str {
        match self.items.first().map(|item| item.prefix) {
            Some('$') => "No skills installed",
            Some('@') => "No matching paths",
            _ => "No matching commands",
        }
    }

    /// The band this menu draws: the commands as they are typed, each with its
    /// glyph and its description, and not one of them in force — a draft is not
    /// one of the commands until it is run.
    fn band(&self) -> MenuBand {
        MenuBand::new(
            self.items
                .iter()
                .map(|item| BandRow {
                    label: item.typed(),
                    description: item.description.clone(),
                    current: false,
                    icon: item.icon,
                })
                .collect(),
            self.heading(),
            self.empty_label(),
            self.index.clone(),
            true,
            0.0,
        )
        .with_scroll(self.scroll.clone())
        .with_on_move(self.on_move.clone())
        .with_on_accept(self.on_accept.clone())
        .apply_menu(self.menu.clone())
    }
}

impl Element for SlashMenu {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let mut band = self.band();
        let size = band.layout(constraint, ctx, app);
        self.band = Some(band);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        if let Some(band) = self.band.as_mut() {
            band.paint(origin, ctx, app);
        }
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
        self.band
            .as_mut()
            .map(|band| band.dispatch_event(event, ctx, app))
            .unwrap_or(false)
    }
}

/// The models a pane's turns can run, drawn as the same DSH card the slash
/// commands use. This is the legacy flat list the host draws in the band slot
/// (`ChatView::model_menu`) when it does not wire the composer's own model
/// popup; the composer's DSH model menu is [`super::model_tray`].
///
/// A row is the model's own name — the id the turn is run with — and the model
/// the pane runs now draws the trailing check, DSH's selection marker, so the
/// list says where the selection already is. The row of the model in force is
/// where the composer opens the selection, so Enter takes the model the pane
/// already has.
pub struct ModelMenu {
    items: Vec<PopupMenuItem>,
    index: Rc<RefCell<usize>>,
    on_move: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    on_accept: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    menu: Option<(MenuId, MenuClose)>,
    band: Option<MenuBand>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl ModelMenu {
    pub fn new(items: Vec<PopupMenuItem>, index: Rc<RefCell<usize>>) -> Self {
        Self {
            items,
            index,
            on_move: None,
            on_accept: None,
            menu: None,
            band: None,
            size: None,
            origin: None,
        }
    }

    /// Register the flat model list as the window's open menu while it is up,
    /// with the same claim/hover/dismiss rules as the slash card.
    pub fn with_menu(mut self, id: MenuId, close: MenuClose) -> Self {
        self.menu = Some((id, close));
        self
    }

    /// Fired when the selection moves (arrow keys, or the pointer onto a row).
    pub fn with_on_move<F: FnMut(usize) + 'static>(mut self, callback: F) -> Self {
        self.on_move = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Fired when a row is taken: the host runs the pane's turns on that model.
    pub fn with_on_accept<F: FnMut(usize) + 'static>(mut self, callback: F) -> Self {
        self.on_accept = Some(Rc::new(RefCell::new(callback)));
        self
    }

    fn band(&self) -> MenuBand {
        MenuBand::new(
            self.items
                .iter()
                .map(|item| BandRow {
                    label: item.label.clone(),
                    // A model is a name and nothing else: the description
                    // column belongs to the command list, which has to say
                    // what running a command does.
                    description: String::new(),
                    current: item.selected,
                    icon: item.icon,
                })
                .collect(),
            Some("Models"),
            "No models configured",
            self.index.clone(),
            false,
            MODEL_BAND_TAIL_GAP,
        )
        .with_on_move(self.on_move.clone())
        .with_on_accept(self.on_accept.clone())
        .apply_menu(self.menu.clone())
    }
}

impl Element for ModelMenu {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let mut band = self.band();
        let size = band.layout(constraint, ctx, app);
        self.band = Some(band);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        if let Some(band) = self.band.as_mut() {
            band.paint(origin, ctx, app);
        }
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
        self.band
            .as_mut()
            .map(|band| band.dispatch_event(event, ctx, app))
            .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::vec2f;
    use crate::render::{RenderCommand, Renderer};

    fn items() -> Vec<SlashMenuItem> {
        vec![
            SlashMenuItem::new("new", "Start a fresh conversation").with_icon("new-chat"),
            SlashMenuItem::new("clear", "Clear this conversation's transcript")
                .with_icon("trash-02"),
        ]
    }

    fn models() -> Vec<PopupMenuItem> {
        vec![
            PopupMenuItem::new("gpt-4o"),
            PopupMenuItem::new("o3-mini").selected(),
        ]
    }

    fn drawn(menu: &mut dyn Element, app: &AppContext) -> Vec<RenderCommand> {
        menu.layout(
            SizeConstraint::loose(vec2f(640.0, 400.0)),
            &mut LayoutContext::default(),
            app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        menu.paint(vec2f(0.0, 0.0), &mut ctx, app);
        ctx.renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default()
    }

    fn drawn_into(
        menu: &mut dyn Element,
        app: &AppContext,
        constraint: SizeConstraint,
    ) -> Vec<RenderCommand> {
        menu.layout(constraint, &mut LayoutContext::default(), app);
        let mut ctx = PaintContext::new(Renderer::new());
        menu.paint(vec2f(0.0, 0.0), &mut ctx, app);
        ctx.renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default()
    }

    fn texts(commands: &[RenderCommand]) -> Vec<String> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    /// A draft is a command while it starts with the slash; Escape puts the
    /// list away without touching what was typed.
    #[test]
    fn a_draft_is_a_command_until_escape_puts_it_away() {
        assert!(slash_menu_open("/new", false));
        assert!(slash_menu_open("   /", false));
        assert!(!slash_menu_open("/new", true));
        assert!(!slash_menu_open("hello", false));
    }

    /// The same band opens for the harness's skills and the workspace's paths,
    /// each under its own prefix, and each carries its own query and heading.
    #[test]
    fn a_skill_and_a_path_open_the_same_band_under_their_own_prefix() {
        assert_eq!(
            DraftTrigger::from_draft("$penpot"),
            Some(DraftTrigger::Skill)
        );
        assert_eq!(
            DraftTrigger::from_draft("  @src/ui"),
            Some(DraftTrigger::Mention)
        );
        assert_eq!(
            DraftTrigger::from_draft("/new"),
            Some(DraftTrigger::Command)
        );
        assert_eq!(DraftTrigger::from_draft("hello"), None);
        assert_eq!(DraftTrigger::Skill.query("$penpot"), "penpot");
        assert_eq!(DraftTrigger::Mention.query("@src/ui"), "src/ui");
        assert!(slash_menu_open("$penpot", false));
        assert!(slash_menu_open("@src", false));
        assert!(!slash_menu_open("@src", true), "escape dismisses the band");
        assert!(
            !slash_menu_open("$penpot explain the sinks", false),
            "a completed token leaves the band to the prompt"
        );
        assert_eq!(
            SlashMenuItem::new("penpot", "Design files")
                .with_prefix('$')
                .typed(),
            "$penpot"
        );
        assert_eq!(DraftTrigger::Command.heading(), "Commands");
        assert_eq!(DraftTrigger::Skill.heading(), "Skills");
        assert_eq!(DraftTrigger::Mention.heading(), "Paths");
    }

    /// The slash band is the composer card's exact width: it fills the slot it
    /// is given edge to edge, not a content-sized sheet.
    #[test]
    fn the_slash_band_fills_the_composer_width() {
        let app = AppContext::default();
        let mut menu = SlashMenu::new(items(), Rc::new(RefCell::new(0)));
        let size = menu.layout(
            SizeConstraint::loose(vec2f(640.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        assert_eq!(size.x, 640.0);
        let commands = drawn(&mut menu, &app);
        let card = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    color,
                    corner_radius,
                } if *color == app.theme.color(ColorToken::SurfaceRaised) => {
                    Some((*rect, *corner_radius))
                }
                _ => None,
            })
            .expect("the menu card is a raised fill");
        assert!(
            (card.0.width() - 640.0).abs() < 0.5,
            "the card is the full composer width, not popover::WIDTH: {card:?}"
        );
        assert!(
            card.0.min_x().abs() < 0.5 && (card.0.max_x() - 640.0).abs() < 0.5,
            "the card's edges are the slot's edges: {card:?}"
        );
        assert!(
            (card.1 - CARD_RADIUS).abs() < 0.01,
            "the card is rounded, not a slab"
        );
        assert!(
            (size.y - card.0.height()).abs() < 0.5,
            "the band's size is its card: the overlay owns the gap"
        );
    }

    /// The model band keeps the shared popover width and its old tail air: only
    /// the slash band changed to fill the composer.
    #[test]
    fn the_model_band_keeps_the_shared_popover_width() {
        let app = AppContext::default();
        let mut menu = ModelMenu::new(models(), Rc::new(RefCell::new(0)));
        let size = menu.layout(
            SizeConstraint::loose(vec2f(640.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let commands = drawn(&mut menu, &app);
        let card = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    color,
                    corner_radius,
                } if *color == app.theme.color(ColorToken::SurfaceRaised) => {
                    Some((*rect, *corner_radius))
                }
                _ => None,
            })
            .expect("the model card is a raised fill");
        assert!(
            (card.0.width() - popover::WIDTH).abs() < 0.5,
            "the model list keeps the shared width: {card:?}"
        );
        assert!(
            (size.y - (card.0.height() + MODEL_BAND_TAIL_GAP)).abs() < 0.5,
            "the in-flow model band keeps its own tail air"
        );
    }

    /// A list taller than the room the host allows stops at that height and
    /// scrolls inside the card: the wheel reveals later rows without moving the
    /// composer or the transcript.
    #[test]
    fn a_capped_list_scrolls_inside_the_card() {
        let app = AppContext::default();
        let items: Vec<SlashMenuItem> = (0..6)
            .map(|index| SlashMenuItem::new(format!("item-{index}"), format!("Row {index}")))
            .collect();
        let scroll = SlashMenuScroll::new();
        let mut menu = SlashMenu::new(items, Rc::new(RefCell::new(0))).with_scroll(scroll.clone());
        let cap = CARD_PADDING * 2.0 + HEADING_HEIGHT + ROW_HEIGHT * 3.0;
        let constraint = SizeConstraint::new(vec2f(400.0, 0.0), vec2f(400.0, cap));
        let size = menu.layout(constraint, &mut LayoutContext::default(), &app);
        assert!(
            size.y <= cap + 0.01,
            "the card stops at the room the host gave it: {size:?} vs {cap}"
        );
        let labels = texts(&drawn_into(&mut menu, &app, constraint));
        assert!(labels.iter().any(|text| text == "/item-0"), "{labels:?}");
        assert!(
            !labels.iter().any(|text| text == "/item-3"),
            "only the rows that fit are drawn: {labels:?}"
        );

        let scrolled = menu.dispatch_event(
            &DispatchedEvent::scroll(vec2f(0.0, -ROW_HEIGHT * 2.0)),
            &mut EventContext::default(),
            &app,
        );
        assert!(scrolled, "the wheel is the card's while the list overflows");
        assert_eq!(scroll.offset(), 2, "two rows of travel");
        menu.layout(constraint, &mut LayoutContext::default(), &app);
        let labels = texts(&drawn_into(&mut menu, &app, constraint));
        assert!(
            !labels.iter().any(|text| text == "/item-0"),
            "the first row scrolled away: {labels:?}"
        );
        assert!(
            labels.iter().any(|text| text == "/item-3"),
            "the next rows came into the card: {labels:?}"
        );
    }

    /// A long label or description is cut with an ellipsis inside the card:
    /// the row is one line and nothing spills past the composer width.
    #[test]
    fn long_rows_are_clipped_inside_the_composer_width() {
        let app = AppContext::default();
        let items = vec![SlashMenuItem::new(
            "a-really-long-command-name-that-would-never-fit-in-the-row",
            "An equally long description that would run past the suggestion card's width",
        )];
        let mut menu = SlashMenu::new(items, Rc::new(RefCell::new(0)));
        let constraint = SizeConstraint::loose(vec2f(260.0, 400.0));
        let commands = drawn_into(&mut menu, &app, constraint);
        let card = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    color,
                    corner_radius,
                } if *color == app.theme.color(ColorToken::SurfaceRaised)
                    && (*corner_radius - CARD_RADIUS).abs() < 0.01 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .expect("the menu card is drawn");
        let mut checked = 0;
        for command in &commands {
            if let RenderCommand::DrawText {
                text,
                origin,
                max_width,
                ..
            } = command
            {
                if text.starts_with("/a-really-long") || text.starts_with("An equally long") {
                    assert!(
                        text.ends_with('…'),
                        "the long row is ellipsized, not wrapped: {text:?}"
                    );
                    assert!(
                        origin.x + max_width <= card.max_x() + 0.5,
                        "the clipped row stays inside the card: {text:?} at {origin:?} + {max_width}"
                    );
                    checked += 1;
                }
            }
        }
        assert_eq!(checked, 2, "the label and the description are both clipped");
    }

    /// The list opens under a source heading (DSH's `Commands` group title) and
    /// every row is `icon · title · right-aligned description`: no chord and no
    /// second column of its own.
    #[test]
    fn a_row_is_the_glyph_the_command_and_what_it_does() {
        let app = AppContext::default();
        let mut menu = SlashMenu::new(items(), Rc::new(RefCell::new(0)));
        let commands = drawn(&mut menu, &app);
        let labels = texts(&commands);
        assert!(
            labels.iter().any(|text| text == "Commands"),
            "got {labels:?}"
        );
        assert!(labels.iter().any(|text| text == "/new"), "got {labels:?}");
        assert!(
            labels
                .iter()
                .any(|text| text == "Start a fresh conversation"),
            "got {labels:?}"
        );
        assert!(
            !labels
                .iter()
                .any(|text| text.contains('⌘') || text.contains('↵')),
            "no chord is drawn in the list: {labels:?}"
        );
        let icons: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawIcon { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            icons.iter().any(|name| name.contains("new-chat")),
            "the row's glyph is drawn: {icons:?}"
        );
        // The highlighted first row carries the shared fill; the rows below it
        // are cards drawn straight on the menu surface.
        let selected = commands.iter().any(|command| {
            matches!(command, RenderCommand::FillRect { color, .. }
                if *color == app.theme.color(ColorToken::Selected))
        });
        assert!(selected, "the highlighted row is the shared highlight");
    }

    /// The description is right-aligned: a short one ends on the card's right
    /// edge, which is what makes the titles read as one left column.
    #[test]
    fn the_description_is_right_aligned_on_the_row() {
        let app = AppContext::default();
        let mut menu = SlashMenu::new(items(), Rc::new(RefCell::new(0)));
        let commands = drawn(&mut menu, &app);
        let first = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "Start a fresh conversation" =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the description is drawn");
        let last = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "/new" => Some(*origin),
                _ => None,
            })
            .expect("the title is drawn");
        assert!(first.x > last.x, "the description follows the title");
        assert!(first.y > 0.0);
    }

    /// A query that matches nothing says so inside the card instead of drawing
    /// an empty band.
    #[test]
    fn an_empty_list_says_so() {
        let app = AppContext::default();
        let mut menu = SlashMenu::new(Vec::new(), Rc::new(RefCell::new(0)));
        let commands = drawn(&mut menu, &app);
        let labels = texts(&commands);
        assert!(
            labels.iter().any(|text| text == "No matching commands"),
            "got {labels:?}"
        );
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { color, .. }
                    if *color == app.theme.color(ColorToken::SurfaceRaised)
            )),
            "the empty state lives in the menu card: {commands:?}"
        );
    }

    /// The model menu is the same card in the same slot, one row per model, with
    /// the model the pane runs now drawing DSH's trailing check.
    #[test]
    fn the_model_menu_is_the_same_card_with_a_check_marker() {
        let app = AppContext::default();
        let mut menu = ModelMenu::new(models(), Rc::new(RefCell::new(0)));
        let size = menu.layout(
            SizeConstraint::loose(vec2f(640.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        assert_eq!(size.x, 640.0, "the card spans the slot it is given");

        let commands = drawn(&mut menu, &app);
        let labels = texts(&commands);
        assert!(labels.iter().any(|text| text == "Models"), "got {labels:?}");
        assert!(labels.iter().any(|text| text == "gpt-4o"), "got {labels:?}");
        assert!(
            labels.iter().any(|text| text == "o3-mini"),
            "got {labels:?}"
        );
        let checks = commands
            .iter()
            .filter(|command| {
                matches!(command, RenderCommand::DrawIcon { name, .. } if name.contains("check"))
            })
            .count();
        assert_eq!(checks, 1, "exactly the model in force is checked");
    }

    /// A model menu with nothing to offer says so, the way the command list
    /// does.
    #[test]
    fn a_model_menu_without_models_says_so() {
        let app = AppContext::default();
        let mut menu = ModelMenu::new(Vec::new(), Rc::new(RefCell::new(0)));
        let commands = drawn(&mut menu, &app);
        let labels = texts(&commands);
        assert!(
            labels.iter().any(|text| text == "No models configured"),
            "got {labels:?}"
        );
    }

    // ---- the window's shared open-menu state ------------------------------

    /// One frame of the real loop for a band: layout, seed the open-menu gate
    /// from the registry (as the root view does), paint, reconcile.
    fn band_frame(menu: &mut dyn Element, app: &AppContext, cursor: Option<Vector2F>) {
        menu.layout(
            SizeConstraint::loose(vec2f(640.0, 400.0)),
            &mut LayoutContext::default(),
            app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        if let Some(point) = cursor {
            ctx.cursor_position = point;
            ctx.cursor_inside = true;
        }
        ctx.open_menu_surfaces = app.open_menus.surfaces();
        app.open_menus.begin_paint();
        menu.paint(vec2f(0.0, 0.0), &mut ctx, app);
        app.open_menus.end_paint();
    }

    /// The slash card is one of the window's menus: it claims the shared state
    /// while it paints, the pointer over its card hovers the card and not the
    /// input block behind it, and the host's dismiss handle closes it.
    #[test]
    fn the_open_slash_card_claims_the_open_menu_state_and_owns_the_pointer() {
        use crate::elements::{HoverRow, Text};

        let app = AppContext::default();
        let dismissed = Rc::new(RefCell::new(false));
        let close: MenuClose = {
            let dismissed = Rc::clone(&dismissed);
            Rc::new(RefCell::new(move || *dismissed.borrow_mut() = true))
        };
        let mut menu: Box<dyn Element> = SlashMenu::new(items(), Rc::new(RefCell::new(0)))
            .with_menu("composer.slash", close)
            .finish();

        band_frame(&mut *menu, &app, None);
        assert_eq!(
            app.open_menus.id(),
            Some("composer.slash"),
            "the open slash card is the window's open menu"
        );
        let surface = app
            .open_menus
            .surfaces()
            .into_iter()
            .next()
            .expect("the card reported its face");

        // The pointer on the card: a row painted behind it must not hover.
        let point = vec2f(surface.min_x() + 20.0, surface.min_y() + 20.0);
        band_frame(&mut *menu, &app, Some(point));
        let mut ctx = PaintContext::new(Renderer::new());
        ctx.cursor_position = point;
        ctx.cursor_inside = true;
        ctx.open_menu_surfaces = app.open_menus.surfaces();
        let hover_cell: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let mut behind = HoverRow::new(Text::new("behind").finish())
            .with_hover_key(Rc::clone(&hover_cell), "behind");
        behind.layout(
            SizeConstraint::loose(vec2f(300.0, 40.0)),
            &mut LayoutContext::default(),
            &app,
        );
        behind.paint(vec2f(point.x - 20.0, point.y - 10.0), &mut ctx, &app);
        assert_eq!(
            *hover_cell.borrow(),
            None,
            "the input block behind the slash card must not hover"
        );

        // The root view's dismiss path closes it through the host's handle.
        app.open_menus.close();
        assert!(
            *dismissed.borrow(),
            "the registry closed the card through the host's dismiss"
        );
        assert!(!app.open_menus.is_open());
    }

    /// Opening the slash card closes a menu that was already up: one menu at a
    /// time across the window.
    #[test]
    fn opening_the_slash_card_closes_the_menu_that_was_open() {
        let app = AppContext::default();
        let previous_closed = Rc::new(RefCell::new(false));
        let previous_close: MenuClose = {
            let previous_closed = Rc::clone(&previous_closed);
            Rc::new(RefCell::new(move || *previous_closed.borrow_mut() = true))
        };
        app.open_menus.open("some.other.menu", previous_close);

        let dismissed = Rc::new(RefCell::new(false));
        let close: MenuClose = {
            let dismissed = Rc::clone(&dismissed);
            Rc::new(RefCell::new(move || *dismissed.borrow_mut() = true))
        };
        let mut menu: Box<dyn Element> = SlashMenu::new(items(), Rc::new(RefCell::new(0)))
            .with_menu("composer.slash", close)
            .finish();
        band_frame(&mut *menu, &app, None);

        assert_eq!(app.open_menus.id(), Some("composer.slash"));
        assert!(
            *previous_closed.borrow(),
            "the menu that was open was closed by the slash card opening"
        );
    }
}
