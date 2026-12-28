use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::elements::interactive::{contains, handle_mouse_event, InteractiveState};
use crate::elements::switch_visual::{
    paint_round_switch, progress_for, wants_animation as switch_wants_animation,
};
use crate::elements::{
    AppContext, Axis, Clipped, ConstrainedBox, Container, CrossAxisAlignment, Divider, EdgeInsets,
    Element, Empty, EventContext, Expanded, Fill, Flex, Icon, LayoutContext, MainAxisSize,
    MenuClose, MenuId, MenuPointer, Padding, PaintContext, Point, ScrollState, Scrollable,
    SearchInput, SizeConstraint, Text, DEFAULT_MENU_ID,
};
use crate::event::{DispatchedEvent, BUTTON_PRIMARY};
use crate::geometry::{rectf, vec2f, PointF, RectF, Size2F, Vector2F};
use crate::platform::text_atlas::{advance_width, measure_text_family, FontWeight};
use crate::render::{RenderCommand, Renderer};
use crate::theme::{ColorToken, FontFamily};

// Every menu row and casing comes from the Overview popover's measured scale
// (`popover`), so no menu can drift into a larger or smaller design.
use crate::elements::popover;

const POPUP_MAX_WIDTH: f32 = popover::WIDTH;
const POPUP_ITEM_HEIGHT: f32 = popover::ROW_HEIGHT;
/// The height of a row that carries a second line: a short description under
/// the label, the way the environment menu names what each medium does.
const POPUP_ITEM_WITH_DESCRIPTION_HEIGHT: f32 = popover::ROW_WITH_DESCRIPTION_HEIGHT;
const POPUP_ITEM_SPACING: f32 = popover::ROW_SPACING;
/// The label size of a menu row, and of the muted description under it: the
/// Overview popover's type scale.
const POPUP_ITEM_LABEL_SIZE: f32 = popover::LABEL_SIZE;
const POPUP_ITEM_DESCRIPTION_SIZE: f32 = popover::META_SIZE;
/// The horizontal inset of a row's content from its own band.
const POPUP_ITEM_PADDING_X: f32 = popover::ROW_PADDING_X;
/// The height a pane separator takes in the panel's flow: the 1px `Border` rule
/// with four points above and below it (the reference's "Work in a New
/// Worktree" divider).
const POPUP_SEPARATOR_HEIGHT: f32 = 9.0;
/// The panel's own inset around its rows. The rows are rounded boxes inside it
/// (the reference menu casing), so the panel needs a gutter to hold them.
const POPUP_PANEL_PADDING: f32 = popover::PADDING;
/// The rounding of a row's hover/highlight fill. It is smaller than the
/// panel's own radius so the two curves read as one casing: the row is a
/// control inside the panel, not a second panel.
const POPUP_ITEM_RADIUS: f32 = popover::ROW_RADIUS;
/// The panel's default corner radius (§ reference menu casing).
pub const POPUP_PANEL_RADIUS: f32 = popover::RADIUS;
/// How many rows a capped panel draws before its list scrolls.
///
/// A menu whose content is taller than this still scrolls inside its body; the
/// row cap is the natural unit for a list of equal rows, while
/// [`popover::MAX_HEIGHT`] is the hard limit every menu shares.
pub const MENU_MAX_VISIBLE_ROWS: usize = 8;
const POPUP_GAP: f32 = popover::GAP;
/// The gap between the hovered row and its tray (warp-new's action sidecar).
const TRAY_GAP: f32 = 4.0;
/// A flyout submenu shares its parent's edge: zero points between the two
/// casings, so the pointer crosses from the parent row straight into the
/// flyout without a gutter to fall through.
const SUBMENU_GAP: f32 = 0.0;
/// The hover grace window: the time a flyout stays up after the pointer leaves
/// its parent row (or its casing) before it closes or swaps to another parent.
/// It is what lets the pointer cross a diagonal path to the flyout, and what
/// keeps a fast pass over another parent row from flickering the submenu.
pub const SUBMENU_GRACE: Duration = Duration::from_millis(160);

/// One pending hover-intent transition for an open flyout.
#[derive(Clone, Copy)]
struct GraceIntent {
    /// The parent row the pointer moved to (`Some`), or `None` when it left
    /// both menus and the flyout should close.
    target: Option<usize>,
    since: Instant,
}

#[derive(Default)]
struct GraceState {
    pending: Option<GraceIntent>,
}

thread_local! {
    /// Hover grace must survive the per-frame element rebuild, exactly like the
    /// app-owned submenu cell. Menus are single-threaded and one is open at a
    /// time, so keying the timer by the menu's shared id is enough.
    static SUBMENU_GRACES: RefCell<HashMap<MenuId, GraceState>> =
        RefCell::new(HashMap::new());
    /// Whether a hover/keyboard-driven submenu change still needs the frame
    /// that lays out and paints its flyout. The flyout is built during layout
    /// from the shared submenu cell, while hover is decided during paint; when
    /// paint opens or swaps a flyout, the window must schedule one more frame
    /// even if the pointer has come to rest. Cleared by the next layout of the
    /// open menu (or when it closes).
    static SUBMENU_LAYOUT_PENDING: Cell<bool> = Cell::new(false);
}

fn mark_submenu_relayout() {
    SUBMENU_LAYOUT_PENDING.with(|pending| pending.set(true));
}

fn clear_submenu_relayout() {
    SUBMENU_LAYOUT_PENDING.with(|pending| pending.set(false));
}

fn clear_grace(id: MenuId) {
    SUBMENU_GRACES.with(|graces| {
        if let Some(state) = graces.borrow_mut().get_mut(&id) {
            state.pending = None;
        }
    });
}

fn start_grace(id: MenuId, target: Option<usize>) {
    SUBMENU_GRACES.with(|graces| {
        graces.borrow_mut().entry(id).or_default().pending = Some(GraceIntent {
            target,
            since: Instant::now(),
        });
    });
}

/// The pending target and whether its grace window has elapsed. An elapsed
/// intent is consumed; a live one is left for the next frame.
fn poll_grace(id: MenuId) -> Option<(Option<usize>, bool)> {
    SUBMENU_GRACES.with(|graces| {
        let mut graces = graces.borrow_mut();
        let state = graces.entry(id).or_default();
        let intent = state.pending?;
        let elapsed = intent.since.elapsed() >= SUBMENU_GRACE;
        if elapsed {
            state.pending = None;
        }
        Some((intent.target, elapsed))
    })
}

/// Whether a flyout is inside its hover-grace window. The host's frame clock
/// asks this so the pending swap/close lands after [`SUBMENU_GRACE`] even when
/// the pointer has come to rest (an idle window would otherwise not paint the
/// frame that applies it).
pub fn hover_grace_pending() -> bool {
    SUBMENU_LAYOUT_PENDING.with(|pending| pending.get())
        || SUBMENU_GRACES.with(|graces| {
            graces
                .borrow()
                .values()
                .any(|state| state.pending.is_some())
        })
}

/// Drop every ephemeral interaction state this module keeps for its menus:
/// the shared panel/submenu scroll offsets and the submenu hover-grace timers.
///
/// These cells are keyed only by a static [`MenuId`] and live on the thread, so
/// two independently mounted app trees (previews, render tests) that open the
/// same menu in turn would otherwise inherit each other's scroll position or a
/// pending hover timer. Previews and tests call this between scenes/tests; the
/// real window keeps one app tree alive for the process lifetime, so its open
/// menus keep their state as before.
#[doc(hidden)]
pub fn reset_menu_interactions() {
    SUBMENU_GRACES.with(|graces| graces.borrow_mut().clear());
    clear_submenu_relayout();
    MENU_SCROLLS.with(|scrolls| scrolls.borrow_mut().clear());
    SUBMENU_SCROLLS.with(|scrolls| scrolls.borrow_mut().clear());
}
/// The shared switch a row may carry as its trailing control. The geometry is
/// the app's one switch shape: a 32x18 capsule track with an 18/2 radius and a
/// circular knob, so a menu row's toggle cannot drift from Settings.
const POPUP_SWITCH_WIDTH: f32 = 32.0;
const POPUP_SWITCH_HEIGHT: f32 = 18.0;

/// The visual scale of a menu casing. The app's shared menus keep the Overview
/// measured defaults; the composer's Pie-style popovers ask for the reference's
/// 14/12 type and its `Surface` casing with `SurfaceRaised` row bands.
#[derive(Clone, Copy, Debug)]
pub struct PopupMenuStyle {
    /// A row label's type size.
    pub label_size: f32,
    /// A row description's type size.
    pub description_size: f32,
    /// A plain row's height; `None` keeps the Overview's measured 25pt row.
    pub row_height: Option<f32>,
    /// A row's hover/highlight band radius; `None` keeps the shared 6pt.
    pub row_radius: Option<f32>,
    /// A row's height when it carries a description.
    pub description_row_height: f32,
    /// The total vertical padding a row adds around its own content, split
    /// evenly above and below. When set, it sizes the row from its type
    /// (label, optional description, and the two lines' gap) instead of the
    /// fixed `row_height` / `description_row_height` measurements.
    pub row_padding_y: Option<f32>,
    /// The fill under the pointer / keyboard row. `None` keeps the shared
    /// casing's quiet `SurfaceRaised`-over-`Selected` band.
    pub hover_fill: Option<ColorToken>,
    /// The panel's own fill.
    pub panel_fill: ColorToken,
    /// Draw the soft drop shadow under the casing.
    pub shadow: bool,
    /// The width a submenu flyout asks for; `None` keeps the shared 80% cap.
    pub submenu_width: Option<f32>,
    /// The panel casing's horizontal inset around its rows.
    pub panel_padding: f32,
    /// The panel casing's vertical inset (top and bottom) around its rows.
    pub panel_padding_y: f32,
    /// The vertical gap between adjacent rows/separators.
    pub item_spacing: f32,
    /// The height of a pane separator rule in the row flow.
    pub separator_height: f32,
    /// The vertical padding around a separator rule.
    pub separator_padding_y: f32,
    /// A row's horizontal content padding.
    pub row_padding_x: f32,
    /// The gap between a row's leading icon and its label.
    pub content_gap: f32,
    /// The vertical breathing room a row leaves around its content.
    pub content_inset_y: f32,
    /// A plain section heading's height.
    pub header_height: f32,
    /// A section heading with an icon's height.
    pub header_with_icon_height: f32,
    /// The trailing switch's track dimensions.
    pub switch_width: f32,
    pub switch_height: f32,
    /// The trailing check/disclosure glyph size.
    pub indicator_size: f32,
}

impl PopupMenuStyle {
    /// The current popover scale: the Pie menus' 14pt label and 12pt
    /// description over the `Surface` casing, a `SurfaceRaised` hover band and
    /// the soft shadow every floating surface draws. The sidebar's view
    /// options and the composer's approval modes share this scale.
    pub fn popover() -> Self {
        Self {
            label_size: 14.0,
            description_size: 12.0,
            row_height: Some(30.0),
            row_radius: Some(8.0),
            description_row_height: 44.0,
            row_padding_y: None,
            hover_fill: Some(ColorToken::SurfaceRaised),
            panel_fill: ColorToken::Surface,
            shadow: true,
            submenu_width: None,
            panel_padding: popover::PADDING,
            panel_padding_y: popover::PADDING,
            item_spacing: POPUP_ITEM_SPACING,
            separator_height: POPUP_SEPARATOR_HEIGHT,
            separator_padding_y: 4.0,
            row_padding_x: POPUP_ITEM_PADDING_X,
            content_gap: 8.0,
            content_inset_y: 8.0,
            header_height: 26.0,
            header_with_icon_height: 34.0,
            switch_width: POPUP_SWITCH_WIDTH,
            switch_height: POPUP_SWITCH_HEIGHT,
            indicator_size: 14.0,
        }
    }

    /// The composer MODEL popover chain's compact scale: text is one step up
    /// from the original compact sizing (13pt labels, 11pt descriptions, with
    /// 12pt icons/indicators) and the card's row heights, padding, gaps,
    /// separators, width and radii derive from that scale. The rows, headers,
    /// casing inset and spacing stay tightened so the picker keeps its compact
    /// height cap, while the card adds one point of vertical padding top and
    /// bottom (5pt) over its 4pt horizontal padding. Only the model tray asks
    /// for this; every other menu keeps the shared popover/default scale
    /// unchanged.
    pub fn compact_model() -> Self {
        let base = Self::popover();
        Self {
            label_size: 13.0,
            description_size: 11.0,
            row_height: Some(18.0),
            row_radius: Some(6.0),
            description_row_height: 28.0,
            submenu_width: Some(168.0),
            panel_padding: 4.0,
            panel_padding_y: 5.0,
            item_spacing: 1.0,
            separator_height: 5.0,
            separator_padding_y: 2.0,
            row_padding_x: 5.0,
            content_gap: 7.0,
            content_inset_y: 2.0,
            header_height: 17.0,
            header_with_icon_height: 19.0,
            switch_width: 28.0,
            switch_height: 16.0,
            indicator_size: 12.0,
            ..base
        }
    }

    /// Size every row from its content plus `padding` of vertical breathing
    /// room, the rhythm the sidebar's checklist-style options ask for.
    pub fn with_row_padding_y(mut self, padding: f32) -> Self {
        self.row_padding_y = Some(padding.max(0.0));
        self
    }
}

impl Default for PopupMenuStyle {
    fn default() -> Self {
        Self {
            label_size: POPUP_ITEM_LABEL_SIZE,
            description_size: POPUP_ITEM_DESCRIPTION_SIZE,
            row_height: None,
            row_radius: None,
            description_row_height: POPUP_ITEM_WITH_DESCRIPTION_HEIGHT,
            row_padding_y: None,
            hover_fill: None,
            panel_fill: ColorToken::SurfaceRaised,
            shadow: false,
            submenu_width: None,
            panel_padding: POPUP_PANEL_PADDING,
            panel_padding_y: POPUP_PANEL_PADDING,
            item_spacing: POPUP_ITEM_SPACING,
            separator_height: POPUP_SEPARATOR_HEIGHT,
            separator_padding_y: 4.0,
            row_padding_x: POPUP_ITEM_PADDING_X,
            content_gap: 8.0,
            content_inset_y: 8.0,
            header_height: 26.0,
            header_with_icon_height: 34.0,
            switch_width: POPUP_SWITCH_WIDTH,
            switch_height: POPUP_SWITCH_HEIGHT,
            indicator_size: 14.0,
        }
    }
}

/// The search field at the top of a submenu: the app owns the query and caret
/// (the element tree is rebuilt every frame), and the host rebuilds the child
/// rows already filtered by [`query`](Self::query).
#[derive(Clone, Debug)]
pub struct PopupMenuSearch {
    pub query: Rc<RefCell<String>>,
    pub caret: Rc<RefCell<usize>>,
    pub placeholder: String,
}

impl PopupMenuSearch {
    pub fn new(
        query: Rc<RefCell<String>>,
        caret: Rc<RefCell<usize>>,
        placeholder: impl Into<String>,
    ) -> Self {
        Self {
            query,
            caret,
            placeholder: placeholder.into(),
        }
    }

    /// Type one character at the caret and report the new query.
    pub fn insert(&self, ch: char) {
        let mut query = self.query.borrow_mut();
        let mut caret = self.caret.borrow_mut();
        let at = query
            .char_indices()
            .nth(*caret)
            .map(|(at, _)| at)
            .unwrap_or(query.len());
        query.insert(at, ch);
        *caret = (*caret + 1).min(query.chars().count());
    }

    /// Delete the character before the caret and report whether there was one.
    pub fn backspace(&self) -> bool {
        let mut query = self.query.borrow_mut();
        let mut caret = self.caret.borrow_mut();
        if *caret == 0 {
            return false;
        }
        let Some((at, ch)) = query.char_indices().nth(*caret - 1) else {
            return false;
        };
        query.replace_range(at..at + ch.len_utf8(), "");
        *caret -= 1;
        true
    }

    pub fn clear(&self) {
        self.query.borrow_mut().clear();
        *self.caret.borrow_mut() = 0;
    }
}

/// The line counts drawn at the trailing edge of a menu row: a changed file's
/// additions and deletions, in the same green and red as the diff control.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PopupMenuDiff {
    pub added: u32,
    pub removed: u32,
}

/// One entry in a [`PopupMenu`].
#[derive(Clone)]
pub struct PopupMenuItem {
    pub label: String,
    pub icon: Option<&'static str>,
    /// Reserve the leading icon slot even when `icon` is `None`, so an iconless
    /// row keeps its label aligned with iconed rows in the same list.
    pub reserve_icon_slot: bool,
    pub selected: bool,
    pub disabled: bool,
    /// The file's line counts, right-aligned on the row. `None` for a plain
    /// menu item.
    pub diff: Option<PopupMenuDiff>,
    /// A second, muted line under the label saying what the item does — the
    /// environment menu's "Clones this repo in a cloud environment…". `None`
    /// leaves the row one line tall.
    pub description: Option<String>,
    /// A right-aligned key chip (DSH menu shortcut), e.g. `⌘ Space`.
    pub shortcut: Option<String>,
    /// A right-aligned muted value that is not a shortcut (the resource menu's
    /// "Not connected"). Unlike `shortcut` it keeps the menu's system face and
    /// label size, so it reads as a state beside the label.
    pub trailing: Option<String>,
    /// Draw the description as a wrapped paragraph under the label instead of
    /// cutting it to one ellipsized line (the Agent teamwork side popover).
    pub description_wrap: bool,
    /// Draw the shared switch at the row's trailing edge, checked or not. The
    /// whole row remains the control: a press or Enter toggles it instead of
    /// opening a submenu. `None` keeps the row switchless.
    pub switch: Option<bool>,
    /// Draw a trailing disclosure chevron. Unlike [`Self::children`] it does
    /// not open a flyout; the row itself reports its action, which is what the
    /// model list uses to open its second stage in the same casing.
    pub chevron: bool,
    /// Keep the panel open after this row runs. Stage transitions and the
    /// Teamwork switch use it; a normal pick still closes the menu.
    pub keep_open: bool,
    /// Draw the panel's 1px pane separator above this row. The reference's
    /// branch menu separates the branches from "Work in a New Worktree" with
    /// it; `None` keeps the row in the ordinary flow.
    pub separator_before: bool,
    /// A submenu opened by hovering (or Right/Enter on) this row. The panel is
    /// drawn as a flyout beside the row: right normally, flipped left when the
    /// window edge leaves no room. An empty list makes this an ordinary row.
    pub children: Vec<PopupMenuItem>,
    /// Width override for this row's submenu flyout; `None` keeps the menu's
    /// style width. The Agent teamwork pane asks for a wide enough card to wrap
    /// its description while Thinking effort keeps the compact flyout.
    pub submenu_width: Option<f32>,
    /// A group heading / project header: drawn as a label, never hovered,
    /// never selected and skipped by the keyboard. A header with an icon is a
    /// stronger project heading; one without is a quiet section heading.
    pub header: bool,
    /// A search field above this row's children. The flyout filters nothing
    /// itself: the host rebuilds `children` from the shared query, so the
    /// filter can name only what it means to search.
    pub search: Option<PopupMenuSearch>,
    /// A row's own action, used by submenu rows (whose selection is not the
    /// parent menu's index). Parent rows without children keep using the
    /// menu-level `on_select(index)` callback.
    pub on_select: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
}

impl std::fmt::Debug for PopupMenuItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The row's action is a closure (not Debug); the snapshot types keep
        // their Debug derive, so print the fields that describe the row.
        f.debug_struct("PopupMenuItem")
            .field("label", &self.label)
            .field("icon", &self.icon)
            .field("reserve_icon_slot", &self.reserve_icon_slot)
            .field("selected", &self.selected)
            .field("disabled", &self.disabled)
            .field("shortcut", &self.shortcut)
            .field("trailing", &self.trailing)
            .field("description_wrap", &self.description_wrap)
            .field("switch", &self.switch)
            .field("chevron", &self.chevron)
            .field("children", &self.children.len())
            .field("submenu_width", &self.submenu_width)
            .finish()
    }
}

impl PopupMenuItem {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            reserve_icon_slot: false,
            selected: false,
            disabled: false,
            diff: None,
            description: None,
            description_wrap: false,
            shortcut: None,
            trailing: None,
            switch: None,
            chevron: false,
            keep_open: false,
            separator_before: false,
            children: Vec::new(),
            submenu_width: None,
            header: false,
            search: None,
            on_select: None,
        }
    }

    /// Right-align a changed file's additions and deletions on the row.
    pub fn with_diff(mut self, added: u32, removed: u32) -> Self {
        self.diff = Some(PopupMenuDiff { added, removed });
        self
    }

    pub fn with_icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Keep the leading icon slot reserved when this row has no icon, so its
    /// label stays aligned with iconed rows in the same list.
    pub fn with_icon_slot(mut self) -> Self {
        self.reserve_icon_slot = true;
        self
    }

    pub fn selected(mut self) -> Self {
        self.selected = true;
        self
    }

    /// Mark the row selected when `selected` is true.
    pub fn selected_if(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn disabled(mut self) -> Self {
        self.disabled = true;
        self
    }

    /// Right-align a key-chip shortcut on the row.
    pub fn with_shortcut(mut self, shortcut: impl Into<String>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    /// A right-aligned muted value beside the label (the resource menu's
    /// connection state).
    pub fn with_trailing(mut self, trailing: impl Into<String>) -> Self {
        self.trailing = Some(trailing.into());
        self
    }

    /// A muted second line under the label saying what the item does. Long
    /// text is cut to one line with an ellipsis unless [`Self::with_wrapped_description`]
    /// asks it to wrap.
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// A muted paragraph under the label that wraps to the row's width instead
    /// of being ellipsized, sizing the row to the wrapped lines (the Agent
    /// teamwork side pane's explanation).
    pub fn with_wrapped_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self.description_wrap = true;
        self
    }

    /// Draw the shared switch at the row's trailing edge. The row remains the
    /// hit target; `checked` is only the visual state the caller owns.
    pub fn with_switch(mut self, checked: bool) -> Self {
        self.switch = Some(checked);
        self
    }

    /// Draw a trailing disclosure chevron for a row that opens a second stage
    /// in the same panel (not a flyout).
    pub fn with_chevron(mut self) -> Self {
        self.chevron = true;
        self
    }

    /// Keep the panel open after this row's action.
    pub fn with_keep_open(mut self) -> Self {
        self.keep_open = true;
        self
    }

    /// Draw the 1px pane separator above this row.
    pub fn with_separator_before(mut self) -> Self {
        self.separator_before = true;
        self
    }

    /// Give this row a submenu flyout. Hovering the row (or pressing Right or
    /// Enter on it) opens the flyout beside the menu; the parent row itself
    /// takes no action.
    pub fn with_children(mut self, children: Vec<PopupMenuItem>) -> Self {
        self.children = children;
        self
    }

    /// Give this row's submenu flyout an explicit width instead of the menu's
    /// style width.
    pub fn with_submenu_width(mut self, width: f32) -> Self {
        self.submenu_width = Some(width.max(0.0));
        self
    }

    /// `true` when this row opens a submenu rather than acting.
    pub fn has_children(&self) -> bool {
        !self.children.is_empty()
    }

    /// Draw this row as a non-interactive heading. With an icon it is the
    /// project header the branch menu leads with; without one it is a muted
    /// group label like "Recent" or "SSH Config".
    pub fn as_header(mut self) -> Self {
        self.header = true;
        self.disabled = true;
        self
    }

    /// Give this submenu parent a search field above its children.
    pub fn with_search(mut self, search: PopupMenuSearch) -> Self {
        self.search = Some(search);
        self
    }

    /// The row's own action, for a submenu child (or any row whose action should
    /// not go through the parent menu's index callback).
    pub fn with_on_select<F: FnMut() + 'static>(mut self, action: F) -> Self {
        self.on_select = Some(Rc::new(RefCell::new(action)));
        self
    }

    /// Whether Up/Down and Enter may land on this row.
    pub fn is_selectable(&self) -> bool {
        !self.disabled && !self.header
    }

    /// The row's own height: one line, or two when it carries a description.
    pub fn height(&self) -> f32 {
        if self.description.is_some() {
            POPUP_ITEM_WITH_DESCRIPTION_HEIGHT
        } else {
            POPUP_ITEM_HEIGHT
        }
    }
}

/// Where a [`PopupMenu`] panel appears relative to its trigger.
///
/// The `*End` variants align the panel's trailing edge with the trigger's, so a
/// trigger that sits near the right edge of its pane opens the panel leftwards,
/// inside the window, instead of spilling past the edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopupMenuPosition {
    Below,
    Above,
    BelowEnd,
    AboveEnd,
}

impl Default for PopupMenuPosition {
    fn default() -> Self {
        Self::Below
    }
}

/// A tray drawn beside the row under the pointer, following warp-new's action
/// sidecar: it appears next to the hovered item (to its right, or to its left
/// when it would leave the window) and carries that item's own actions, so a
/// menu row can offer more than the one thing a click on it does.
struct HoverTray {
    width: f32,
    /// Content for the hovered item's index, or `None` for an item that carries
    /// no tray.
    build: Rc<dyn Fn(usize, &AppContext) -> Option<Box<dyn Element>>>,
}

/// A capped panel's scroll offset and the row the offset was last moved to
/// reveal.
///
/// The tree is rebuilt every frame, so the app owns one of these — like the
/// menu's open flag — and hands it to [`PopupMenu::with_panel_scroll`]. The
/// revealed row is remembered beside the offset, for the same reason and so
/// that a wheel scroll away from the highlighted row is not undone by the next
/// frame's reveal: only a *change* of the highlighted row moves the offset.
#[derive(Clone, Debug, Default)]
pub struct PanelScroll {
    offset: Rc<RefCell<ScrollState>>,
    revealed: Rc<RefCell<Option<usize>>>,
}

impl PanelScroll {
    pub fn new() -> Self {
        Self::default()
    }

    /// The offset the [`Scrollable`] inside the panel reads and writes.
    pub fn state(&self) -> Rc<RefCell<ScrollState>> {
        Rc::clone(&self.offset)
    }

    /// The row the offset was last moved to reveal, if any.
    pub fn revealed(&self) -> Option<usize> {
        *self.revealed.borrow()
    }

    fn mark_revealed(&self, index: usize) {
        *self.revealed.borrow_mut() = Some(index);
    }
}

thread_local! {
    /// The default scroll offset of every named menu: the app rebuilds a menu
    /// element each frame, so an offset kept in the element would reset before
    /// the next wheel notch. Keyed by the menu's shared id; only one menu is
    /// open at a time, so the entry cannot be shared by two visible panels.
    static MENU_SCROLLS: RefCell<HashMap<MenuId, PanelScroll>> =
        RefCell::new(HashMap::new());
    /// The scroll offset of each parent row's flyout. Keyed by the menu and the
    /// parent row, so switching rows starts that flyout where it was left.
    static SUBMENU_SCROLLS: RefCell<HashMap<(MenuId, usize), PanelScroll>> =
        RefCell::new(HashMap::new());
}

fn shared_panel_scroll(id: MenuId) -> PanelScroll {
    MENU_SCROLLS.with(|scrolls| scrolls.borrow_mut().entry(id).or_default().clone())
}

fn reset_shared_panel_scroll(id: MenuId) {
    MENU_SCROLLS.with(|scrolls| {
        if let Some(scroll) = scrolls.borrow().get(&id) {
            scroll.state().borrow_mut().reset();
            *scroll.revealed.borrow_mut() = None;
        }
    });
}

fn shared_submenu_scroll(id: MenuId, row: usize) -> PanelScroll {
    SUBMENU_SCROLLS.with(|scrolls| scrolls.borrow_mut().entry((id, row)).or_default().clone())
}

/// A trigger that opens a floating item menu.
///
/// The open flag is app-owned (`Rc<RefCell<bool>>`) so it survives the
/// per-frame element rebuild. While open the panel is drawn over the trigger's
/// neighbours; clicking outside it (or selecting an item) closes it.
pub struct PopupMenu {
    trigger: Box<dyn Element>,
    items: Vec<PopupMenuItem>,
    /// A small header drawn above the rows, used by the Overview's section
    /// checklist. `None` keeps every existing menu headerless.
    title: Option<String>,
    open: Rc<RefCell<bool>>,
    position: PopupMenuPosition,
    on_select: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    /// Keep the panel open after a row action (the section checklist toggles
    /// several rows in a row).
    keep_open_on_select: bool,
    hover_tray: Option<HoverTray>,
    /// The item the pointer is over, shared with the app. The tree is rebuilt
    /// every frame, so this cannot live in the element: it is written by
    /// `paint` (where hover is decided) and read by the next frame's `layout`,
    /// which is what builds the tray.
    hover_index: Rc<RefCell<Option<usize>>>,
    /// The item the keyboard is on, shared with the app. Like the hover cell
    /// the tree is rebuilt every frame, so the row Up/Down moved to has to live
    /// outside the element. `None` on open and while the menu is closed; the
    /// first Up/Down starts the highlight.
    highlight_index: Rc<RefCell<Option<usize>>>,
    /// The parent row whose submenu flyout is open, shared with the app like
    /// the hover cell. `None` leaves every flyout closed.
    submenu_index: Rc<RefCell<Option<usize>>>,
    /// The row the keyboard is on inside the open flyout.
    submenu_highlight: Rc<RefCell<usize>>,
    /// Whether the open flyout was opened from the keyboard (sticky until
    /// Left/Escape/selection) rather than by hover (closes on leave).
    submenu_keyboard: Rc<Cell<bool>>,
    /// A row drawn after every item, in the panel's own flow — the tab menu's
    /// colour dots, which are a row of controls rather than a labelled item.
    /// `None` leaves the panel exactly the items it was given. Shared so the
    /// footer survives a resize, where the panel is rebuilt around new caps.
    footer_row: Option<Rc<RefCell<Box<dyn Element>>>>,
    /// The first item index that belongs to a pinned footer list: those rows
    /// render below the scrolling body, under a divider, so a long model list
    /// never pushes the Goble footer out of the popover.
    footer_start: Option<usize>,
    /// The measured height of the pinned footer items, used to place their row
    /// bounds from the panel's bottom edge.
    footer_items_height: f32,
    /// Told when the menu closes *itself* — a press outside the panel — so the
    /// app's own open state hears about it. Without this the app would not know
    /// the menu had closed and would open it again on the next frame.
    on_close: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    /// The label this menu registers under in the window's shared open-menu
    /// state ([`crate::elements::OpenMenus`]). Opening it closes whatever menu
    /// was open before, and while it is up the pointer over its panel belongs
    /// to it — nothing painted behind it hovers. The default is
    /// [`DEFAULT_MENU_ID`]; the app names the menus that matter
    /// (`"sidebar.view-options"`, `"composer.dir"`…).
    menu_id: MenuId,
    /// Paint the open panel and its tray on the frame's highest layer instead
    /// of at this element's tree position. The trigger still paints and
    /// dispatches in the tree, so the chip dims with its composer while the
    /// popover chain stays above every surface. The composer model popover
    /// sets this; every ordinary menu paints in place or uses `TopLayer`.
    last_layer_panel: bool,
    /// Whether an open menu takes the keyboard. A background pane's popover
    /// sets this false so the active pane keeps its keys.
    keys_enabled: bool,
    /// An optional action the trigger itself runs when it OPENS the menu (the
    /// model chip focuses its composer). Closing through the trigger does not
    /// run it.
    on_trigger: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    state: InteractiveState,
    panel: Option<Box<dyn Element>>,
    panel_size: Option<Vector2F>,
    panel_origin: Vector2F,
    /// A nudge applied to the panel after it is placed: the composer's
    /// environment menu sits 10pt past its trigger symbol's right edge so the
    /// casing ends a few points inside the card, the way the reference's does.
    panel_offset: Vector2F,
    /// How many rows the panel draws before its list scrolls. `None` leaves the
    /// panel at its natural height — every row, the way it has always been — so
    /// a menu that never asked for a cap is drawn exactly as before.
    max_visible_rows: Option<usize>,
    /// The app-owned scroll offset when the host passed one. `None` uses the
    /// menu-id-keyed offset every menu gets by default, so a capped menu still
    /// scrolls across the per-frame rebuild even if its host never wired one.
    panel_scroll: Option<PanelScroll>,
    /// The panel's widest row and the radius of its own box. The app's menus
    /// keep the defaults; the diff menu widens for file paths and squares its
    /// corners.
    max_width: f32,
    /// The app's type/casing scale for this menu. The shared menus keep the
    /// Overview's defaults; the composer's Pie popovers pass their own.
    style: PopupMenuStyle,
    /// The tallest the panel's body may grow before its rows scroll. The
    /// Overview popover's own measured cap is the default; an app that knows
    /// the window height passes [`popover::max_height`].
    max_height: f32,
    /// The effective panel cap for the current frame: `max_height`, further
    /// reduced by the real window so the whole panel fits between the edges and
    /// the trigger. Recomputed on every layout, which is what makes an open
    /// menu re-measure on a resize.
    panel_max_height: f32,
    /// The panel's measured limits (width, height) when it was last built. A
    /// The measured height of the pinned title and footer rows. They sit
    /// outside the scrolling body, so the body's cap is the panel cap less
    /// these and the casing padding around them.
    title_height: f32,
    footer_height: f32,
    /// The row geometry of an open flyout, so the keyboard can reveal a row
    /// inside its own scrolling body.
    submenu_row_tops: Vec<f32>,
    submenu_row_heights: Vec<f32>,
    /// The flyout's scroll state while it is open. `None` when the last-built
    /// flyout was short enough not to scroll.
    submenu_scroll: Option<PanelScroll>,
    /// resize changes them and retires the old panel so its rows re-wrap and
    /// its viewport re-windows.
    panel_limits: Option<(f32, f32)>,
    /// The main panel row's inner content width for the current layout, used to
    /// measure a wrapped description row's height before the row is built.
    row_content_width: f32,
    /// The scrolling body's visible height under the current cap (including
    /// any pinned title/footer exclusion), so hit-testing a row never lands on
    /// a row that is scrolled or clipped behind a pinned footer.
    body_viewport_height: f32,
    /// Whether the last-built panel scrolls its rows: set when the row cap or
    /// the height cap actually bites.
    scrollable: bool,
    /// The window width for the submenu's overflow test, when the app knows it.
    /// A topbar row can be laid out with an unbounded width (it shrinks to its
    /// content), so the layout constraint alone cannot tell the flyout where
    /// the window ends.
    window_width: Option<f32>,
    corner_radius: f32,
    /// The row glyph size (defaults to the shared casing's 14).
    icon_size: f32,
    /// The ink of the selected row's label. `None` keeps the shared casing's
    /// `Accent`; the Workspaces view-options menu asks for the web's accent
    /// cyan (`Focus`) so its current choice reads as bright as its neighbours.
    selected_color: Option<ColorToken>,
    tray: Option<Box<dyn Element>>,
    /// Whether the tray is a submenu flyout (flush edge) rather than the
    /// hovered row's action sidecar (`TRAY_GAP` away).
    tray_is_submenu: bool,
    tray_size: Option<Vector2F>,
    tray_origin: Vector2F,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl PopupMenu {
    pub fn new(trigger: Box<dyn Element>, items: Vec<PopupMenuItem>) -> Self {
        Self {
            trigger,
            items,
            title: None,
            open: Rc::new(RefCell::new(false)),
            position: PopupMenuPosition::default(),
            on_select: None,
            keep_open_on_select: false,
            hover_tray: None,
            hover_index: Rc::new(RefCell::new(None)),
            highlight_index: Rc::new(RefCell::new(None)),
            submenu_index: Rc::new(RefCell::new(None)),
            submenu_highlight: Rc::new(RefCell::new(0)),
            submenu_keyboard: Rc::new(Cell::new(false)),
            footer_row: None,
            footer_start: None,
            footer_items_height: 0.0,
            on_close: None,
            menu_id: DEFAULT_MENU_ID,
            last_layer_panel: false,
            keys_enabled: true,
            on_trigger: None,
            state: InteractiveState::default(),
            panel: None,
            panel_size: None,
            panel_origin: Vector2F::zero(),
            panel_offset: Vector2F::zero(),
            max_visible_rows: None,
            panel_scroll: None,
            max_width: POPUP_MAX_WIDTH,
            style: PopupMenuStyle::default(),
            max_height: f32::INFINITY,
            panel_max_height: popover::MAX_HEIGHT,
            title_height: 0.0,
            footer_height: 0.0,
            submenu_row_tops: Vec::new(),
            submenu_row_heights: Vec::new(),
            submenu_scroll: None,
            panel_limits: None,
            row_content_width: POPUP_MAX_WIDTH,
            body_viewport_height: 0.0,
            scrollable: false,
            window_width: None,
            corner_radius: POPUP_PANEL_RADIUS,
            icon_size: 14.0,
            selected_color: None,
            tray: None,
            tray_is_submenu: false,
            tray_size: None,
            tray_origin: Vector2F::zero(),
            size: None,
            origin: None,
        }
    }

    /// A header row above the items.
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Leave the panel open after selecting a row.
    pub fn with_keep_open(mut self) -> Self {
        self.keep_open_on_select = true;
        self
    }

    pub fn with_open(mut self, open: Rc<RefCell<bool>>) -> Self {
        self.open = open;
        self
    }

    /// Name this menu in the window's shared open-menu state. A named menu is
    /// the one that can be open: opening it closes any other menu first, and
    /// the pointer on its panel belongs to it alone (see
    /// [`crate::elements::OpenMenus`]).
    /// Tell the menu the window's width, so a submenu opens to the right only
    /// when it fits and flips left at the window's edge even when the row's own
    /// layout constraint is unbounded.
    pub fn with_window_width(mut self, width: f32) -> Self {
        self.window_width = Some(width);
        self
    }

    pub fn with_menu_id(mut self, id: MenuId) -> Self {
        self.menu_id = id;
        self
    }

    /// Paint the open panel (and its submenu tray) on the window's highest
    /// layer while keeping the trigger inline in the tree. The panel is
    /// captured during this element's paint and replayed after every other
    /// chip, so the model popover chain stays above the sidebar, panes,
    /// overlays, other menus and toasts.
    pub fn with_last_layer_panel(mut self, enabled: bool) -> Self {
        self.last_layer_panel = enabled;
        self
    }

    /// Let an open menu take the keyboard. Defaults to true; a composer in a
    /// background pane turns it off so the focused pane's menu keeps the keys.
    pub fn with_keyboard_enabled(mut self, enabled: bool) -> Self {
        self.keys_enabled = enabled;
        self
    }

    /// Run `callback` when the trigger opens the menu. The trigger's own press
    /// still belongs to the menu wrapper (the standard popover does not need a
    /// click handler of its own), so a host that needs focus-on-open passes it
    /// here.
    pub fn with_on_trigger<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_trigger = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Cap the panel's row list at `rows` rows ([`MENU_MAX_VISIBLE_ROWS`] is the
    /// value the app's directory menu uses): a longer list scrolls inside that
    /// height instead of growing past the pane it opens into.
    pub fn with_max_visible_rows(mut self, rows: usize) -> Self {
        self.max_visible_rows = Some(rows);
        self
    }

    /// Share the panel's scroll offset with the app, so it survives the
    /// per-frame rebuild (the open flag is app-owned for the same reason, as is
    /// the hovered row). Without one a capped panel still scrolls, but opens at
    /// the top again on the frame after the wheel moved it.
    pub fn with_panel_scroll(mut self, scroll: PanelScroll) -> Self {
        self.panel_scroll = Some(scroll);
        self
    }

    /// The scroll offset this menu's body uses. A host that passed one owns it;
    /// otherwise the menu's id keyed offset is shared across frames, which is
    /// what makes every capped menu scroll even though the app rebuilds its
    /// element each frame.
    fn scroll(&self) -> PanelScroll {
        self.panel_scroll
            .clone()
            .unwrap_or_else(|| shared_panel_scroll(self.menu_id))
    }

    /// Use the app's own type/casing scale for this menu.
    pub fn with_style(mut self, style: PopupMenuStyle) -> Self {
        self.style = style;
        self
    }

    /// The widest the panel's rows may be. A menu of file paths asks for more
    /// room than the default item list.
    pub fn with_max_width(mut self, width: f32) -> Self {
        self.max_width = width;
        self
    }

    /// The row labels' size. The default is the shared Overview scale; a
    /// dialog's full-width resource menu asks for its reference's 14pt row.
    pub fn with_label_size(mut self, size: f32) -> Self {
        let size = size.max(1.0);
        self.style.label_size = size;
        self
    }

    /// Cap the panel's body at `height` points: content taller than that
    /// scrolls inside the casing instead of running past it. Pass
    /// [`popover::max_height`] with the real window height when the host knows
    /// it; the default is the Overview cap at the reference window size.
    pub fn with_max_height(mut self, height: f32) -> Self {
        self.max_height = height.max(popover::MIN_MAX_HEIGHT);
        self
    }

    /// Set the panel's height cap without the shared Overview floor. Used by
    /// the composer model popover chain, whose 20%-smaller cap must survive a
    /// short window as well while every other menu keeps the shared floor.
    pub fn with_scaled_max_height(mut self, height: f32) -> Self {
        self.max_height = height.max(1.0);
        self
    }

    /// The panel's corner radius, and the source of its rows' radius. A row is
    /// as round as the panel: a full-bleed row sits on the panel's own edges, so
    /// the two must share the corner curve to keep the row inside the panel's
    /// rounded bounds. Zero squares both.
    /// Override the row height for this menu (the Workspaces view options use
    /// the web's 44pt rows and 16pt glyphs).
    pub fn with_row_height(mut self, height: f32) -> Self {
        self.style.row_height = Some(height);
        self
    }

    /// Set the row glyphs' size for this menu.
    pub fn with_icon_size(mut self, size: f32) -> Self {
        self.icon_size = size;
        self
    }

    /// The ink of the selected row's label. The default is the shared casing's
    /// `Accent` (the composer menus' look, unchanged); a menu whose selected
    /// label should read as bright as the others passes the app accent here.
    pub fn with_selected_color(mut self, token: ColorToken) -> Self {
        self.selected_color = Some(token);
        self
    }

    pub fn with_corner_radius(mut self, radius: f32) -> Self {
        self.corner_radius = radius;
        self
    }

    pub fn with_position(mut self, position: PopupMenuPosition) -> Self {
        self.position = position;
        self
    }

    /// Nudge the panel after it is placed, in window points. Used to align a
    /// trailing panel with the edge of the card it belongs to rather than with
    /// the width of its own trigger.
    pub fn with_panel_offset(mut self, offset: Vector2F) -> Self {
        self.panel_offset = offset;
        self
    }

    pub fn with_on_select<F: FnMut(usize) + 'static>(mut self, callback: F) -> Self {
        self.on_select = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Show a tray beside the item under the pointer, built from that item's
    /// index (`None` for items that carry no tray). The tray is laid out at
    /// `width` and hangs from the hovered row's top edge.
    ///
    /// Hover is decided at paint time (see [`PaintContext::hovered`]) because
    /// the tree is rebuilt every frame, so the tray for a row appears on the
    /// frame after the pointer reaches it. Pass the app's own cell to
    /// [`Self::with_hover_index`] when the menu is rebuilt every frame, as the
    /// app's menus are, otherwise that frame-to-frame memory is lost with the
    /// element.
    pub fn with_hover_tray<F>(mut self, width: f32, build: F) -> Self
    where
        F: Fn(usize, &AppContext) -> Option<Box<dyn Element>> + 'static,
    {
        self.hover_tray = Some(HoverTray {
            width,
            build: Rc::new(build),
        });
        self
    }

    /// Share the item-under-the-pointer cell with the app, so the tray survives
    /// the per-frame rebuild (the open flag is app-owned for the same reason).
    pub fn with_hover_index(mut self, hover_index: Rc<RefCell<Option<usize>>>) -> Self {
        self.hover_index = hover_index;
        self
    }

    /// Share the keyboard highlight with the app, so Up/Down/Enter survive the
    /// per-frame rebuild (the open flag is app-owned for the same reason). An
    /// open menu starts with no highlight; a closed menu resets the cell to
    /// `None`.
    pub fn with_highlight_index(mut self, highlight_index: Rc<RefCell<Option<usize>>>) -> Self {
        self.highlight_index = highlight_index;
        self
    }

    /// Share the open submenu's parent row and its keyboard row with the app,
    /// so a hover/keyboard-opened flyout survives the per-frame rebuild (the
    /// same reason `open` and the hover/highlight cells are shared).
    pub fn with_submenu_state(
        mut self,
        submenu_index: Rc<RefCell<Option<usize>>>,
        submenu_highlight: Rc<RefCell<usize>>,
        submenu_keyboard: Rc<Cell<bool>>,
    ) -> Self {
        self.submenu_index = submenu_index;
        self.submenu_highlight = submenu_highlight;
        self.submenu_keyboard = submenu_keyboard;
        self
    }

    /// Add a row after the items, in the panel's own column and at its own
    /// height: warp-new's tab menu carries the tab's colours as one such row —
    /// a strip of dots, each its own click target — rather than as a labelled
    /// item (see `app/src/tab.rs::dot_color_option_menu_items`).
    pub fn with_footer_row(mut self, row: Box<dyn Element>) -> Self {
        self.footer_row = Some(Rc::new(RefCell::new(row)));
        self
    }

    /// Pin every item from `start` onward below the scrolling body (the model
    /// popover's footer: Add model). The pinned rows stay in the same menu,
    /// keyboard order and action index space as the list.
    pub fn with_pinned_footer(mut self, start: Option<usize>) -> Self {
        self.footer_start = start.map(|start| start.min(self.items.len()));
        self
    }

    /// Called when the menu closes itself — a press outside the panel — so an
    /// app that rebuilds the element every frame can clear its own open state.
    /// An item's selection is reported through [`Self::with_on_select`] instead,
    /// which the menu calls before it closes.
    pub fn with_on_close<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_close = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn is_open(&self) -> bool {
        *self.open.borrow()
    }

    /// The id this menu registers under in the shared open-menu state.
    pub fn menu_id(&self) -> MenuId {
        self.menu_id
    }

    /// How to put this menu away from outside the element: the shared registry
    /// keeps it while the menu is the one open, so opening another menu closes
    /// this one, and a dismiss from the root view clears the app's own flag.
    fn close_handle(&self) -> MenuClose {
        let open = Rc::clone(&self.open);
        let on_close = self.on_close.clone();
        Rc::new(RefCell::new(move || {
            if !*open.borrow() {
                return;
            }
            *open.borrow_mut() = false;
            if let Some(cb) = on_close.as_ref() {
                (cb.borrow_mut())();
            }
        }))
    }

    /// The toggle a press on the trigger runs: opening claims the window's one
    /// open menu (closing whatever was up), closing puts this one away.
    fn trigger_toggle(&self, app: &AppContext) -> Rc<RefCell<dyn FnMut()>> {
        let menus = app.open_menus.clone();
        let id = self.menu_id;
        let open = Rc::clone(&self.open);
        let close = self.close_handle();
        let on_trigger = self.on_trigger.clone();
        let highlight = Rc::clone(&self.highlight_index);
        let submenu = Rc::clone(&self.submenu_index);
        let submenu_keyboard = Rc::clone(&self.submenu_keyboard);
        Rc::new(RefCell::new(move || {
            if *open.borrow() {
                *open.borrow_mut() = false;
                return;
            }
            if let Some(cb) = on_trigger.as_ref() {
                (cb.borrow_mut())();
            }
            menus.open(id, close.clone());
            *open.borrow_mut() = true;
            // A fresh opening starts with no row highlighted and no flyout:
            // the app-owned cells survive the per-frame rebuild, so they have
            // to be put back here rather than in the element.
            *highlight.borrow_mut() = None;
            *submenu.borrow_mut() = None;
            submenu_keyboard.set(false);
            clear_grace(id);
        }))
    }

    /// Place the already-measured panel against its trigger in the real
    /// window: flip it above when the preferred side has no room, flip it left
    /// when its leading edge would run past the trailing one, and clamp it
    /// wholly inside the window. The tray is shifted by the same delta so a
    /// nested pane stays attached to the row that opened it.
    ///
    /// Called from `paint`, which is the first point in the frame where both the
    /// trigger's absolute position and the window are known. With no window
    /// published (a loose test, an offline host) the relative layout stands.
    /// The requested side/alignment for this menu's position.
    fn preferred_placement(&self) -> (popover::PlacementSide, popover::PlacementAlign) {
        match self.position {
            PopupMenuPosition::Below => (
                popover::PlacementSide::Below,
                popover::PlacementAlign::Start,
            ),
            PopupMenuPosition::BelowEnd => {
                (popover::PlacementSide::Below, popover::PlacementAlign::End)
            }
            PopupMenuPosition::Above => (
                popover::PlacementSide::Above,
                popover::PlacementAlign::Start,
            ),
            PopupMenuPosition::AboveEnd => {
                (popover::PlacementSide::Above, popover::PlacementAlign::End)
            }
        }
    }

    /// The anchor the menu hangs from, in window coordinates.
    fn window_anchor(&self, origin: Vector2F) -> Option<RectF> {
        let trigger_size = self.size?;
        Some(rectf(
            origin.x + self.panel_offset.x,
            origin.y + self.panel_offset.y,
            trigger_size.x,
            trigger_size.y,
        ))
    }

    /// Shrink an open panel to the room left on its roomier side, then re-lay
    /// it out. The layout pass only knows the window and the trigger's size,
    /// not where the trigger sits, so this is the pass that can guarantee the
    /// panel opens above/below inside the window *and* never covers its anchor.
    fn fit_panel_to_room(&mut self, origin: Vector2F, app: &AppContext) {
        let (Some(window), Some(panel_size)) = (app.window_size(), self.panel_size) else {
            return;
        };
        let Some(anchor) = self.window_anchor(origin) else {
            return;
        };
        let (_, room) = popover::roomier_side(
            anchor,
            rectf(0.0, 0.0, window.x, window.y),
            self.preferred_placement().0,
            POPUP_GAP,
            popover::EDGE_MARGIN,
        );
        if panel_size.y <= room + 0.01 {
            return;
        }
        // A window too short to hold even a row cannot both show the menu and
        // keep the anchor clear; leave the panel at the window cap rather than
        // laying out a zero-height body.
        let cap = room.max(0.0);
        if cap < self.style.panel_padding_y * 2.0 {
            return;
        }
        self.panel_max_height = cap;
        self.panel = Some(self.build_panel(app));
        if let Some(panel) = self.panel.as_mut() {
            let size = panel.layout(
                SizeConstraint::loose(vec2f(panel_size.x, cap)),
                &mut LayoutContext::default(),
                app,
            );
            self.panel_size = Some(size);
        }
        self.reveal_highlighted_row();
    }

    fn place_panel_in_window(&mut self, origin: Vector2F, app: &AppContext) -> Vector2F {
        let (Some(window), Some(panel_size), Some(trigger_size)) =
            (app.window_size(), self.panel_size, self.size)
        else {
            return Vector2F::zero();
        };
        let (preferred_side, preferred_align) = self.preferred_placement();
        let anchor = rectf(
            origin.x + self.panel_offset.x,
            origin.y + self.panel_offset.y,
            trigger_size.x,
            trigger_size.y,
        );
        let placed = popover::place(
            anchor,
            panel_size,
            rectf(0.0, 0.0, window.x, window.y),
            preferred_side,
            preferred_align,
            POPUP_GAP,
        );
        let new_origin = vec2f(
            placed.rect.min_x() - origin.x,
            placed.rect.min_y() - origin.y,
        );
        let delta = new_origin - self.panel_origin;
        self.panel_origin = new_origin;
        self.tray_origin += delta;
        delta
    }

    fn panel_bounds(&self) -> Option<RectF> {
        let origin = self.origin?;
        let size = self.panel_size?;
        Some(RectF::new(
            PointF::new(
                origin.x() + self.panel_origin.x,
                origin.y() + self.panel_origin.y,
            ),
            Size2F::new(size.x, size.y),
        ))
    }

    fn tray_bounds(&self) -> Option<RectF> {
        let size = self.tray_size?;
        let origin = self.origin?;
        Some(RectF::new(
            PointF::new(
                origin.x() + self.tray_origin.x,
                origin.y() + self.tray_origin.y,
            ),
            Size2F::new(size.x, size.y),
        ))
    }

    /// The gap between `row` and its tray, while the tray sits beside it: the
    /// corridor the pointer crosses on its way from the row to the tray. A row
    /// stays hovered across it, so the tray can be reached — without it the
    /// tray would vanish the moment the pointer left the row, and a tray this
    /// far from its row could never be clicked.
    fn tray_corridor(&self, row: RectF) -> Option<RectF> {
        let tray = self.tray_bounds()?;
        let (left, right) = if tray.min_x() >= row.max_x() {
            (row.max_x(), tray.min_x())
        } else if tray.max_x() <= row.min_x() {
            (tray.max_x(), row.min_x())
        } else {
            // The tray overlaps the row horizontally: there is no gap to cross.
            return None;
        };
        // The corridor spans both heights: the tray is taller than a row (a
        // title and its button), and a diagonal path to the button must not
        // leave the row before it is over the tray.
        let top = row.min_y().min(tray.min_y());
        let bottom = row.max_y().max(tray.max_y());
        Some(RectF::new(
            PointF::new(left, top),
            Size2F::new((right - left).max(0.0), (bottom - top).max(0.0)),
        ))
    }

    /// One row's height under this menu's scale: a heading's compact line, a
    /// described row's lines, or a plain row.
    fn height_for(&self, item: &PopupMenuItem) -> f32 {
        self.height_for_width(item, self.row_content_width)
    }

    /// Like [`Self::height_for`] but measured against an explicit row content
    /// width, so a wrapped description knows how many lines it takes in a
    /// submenu flyout of a different width.
    fn height_for_width(&self, item: &PopupMenuItem, content_width: f32) -> f32 {
        if item.header {
            return if item.icon.is_some() || item.reserve_icon_slot {
                self.style.header_with_icon_height
            } else {
                self.style.header_height
            };
        }
        if item.description_wrap {
            if let Some(description) = item.description.as_deref() {
                let indent = if item.icon.is_some() || item.reserve_icon_slot {
                    self.icon_size + self.style.content_gap
                } else {
                    0.0
                };
                let available = (content_width - indent).max(1.0);
                let measured = measure_text_family(
                    description,
                    self.style.description_size,
                    1.2,
                    available,
                    FontWeight::Regular,
                    FontFamily::System,
                    false,
                );
                let mut label = self.style.label_size * 1.2;
                if item.switch.is_some() {
                    label = label.max(self.style.switch_height);
                }
                return (label + 2.0 + measured.y + self.style.content_inset_y)
                    .max(self.style.description_row_height);
            }
        }
        if let Some(padding) = self.style.row_padding_y {
            // The row's content is the label line plus, when present, the
            // two-point gap and the description line. Text uses the default
            // 1.2 line box (see `Text::DEFAULT_LINE_HEIGHT`), so the row can
            // be measured before its content is built.
            let label = self.style.label_size * 1.2;
            let description = item
                .description
                .as_ref()
                .map(|_| 2.0 + self.style.description_size * 1.2)
                .unwrap_or(0.0);
            return label + description + padding;
        }
        if item.description.is_some() {
            return self.style.description_row_height;
        }
        self.style
            .row_height
            .or_else(|| item.description.as_ref().map(|_| item.height()))
            .unwrap_or(POPUP_ITEM_HEIGHT)
    }

    /// The row's own height.
    fn item_height(&self, index: usize) -> f32 {
        self.items
            .get(index)
            .map(|item| self.height_for(item))
            .unwrap_or(POPUP_ITEM_HEIGHT)
    }

    /// The top of item `index`'s row, relative to the panel's content top: the
    /// rows and the pane separators between them, each on the column's spacing.
    fn item_top(&self, index: usize) -> f32 {
        let mut top = 0.0;
        for (i, item) in self.items.iter().enumerate().take(index + 1) {
            if i > 0 {
                top += self.style.item_spacing;
            }
            if item.separator_before {
                top += self.style.separator_height + self.style.item_spacing;
            }
            if i == index {
                break;
            }
            top += self.height_for(item);
        }
        top
    }

    /// The panel's scroll offset: zero for a panel with no cap, which draws
    /// every row from the top.
    fn scroll_offset(&self) -> f32 {
        if self.scrollable {
            self.scroll().state().borrow().offset()
        } else {
            0.0
        }
    }

    /// The bounds of item `index`'s row, in window coordinates. Rows are a
    /// fixed height with a fixed spacing between them, so a row's rect follows
    /// from the panel's geometry without asking the row element. A row is inset
    /// from the panel by its casing padding, and a capped panel draws its rows
    /// shifted by the scroll offset and clipped to the window, so a row scrolled
    /// out of sight has no bounds: nothing hangs from it and the pointer cannot
    /// hover it.
    fn row_bounds(&self, index: usize, _app: &AppContext) -> Option<RectF> {
        let origin = self.origin?;
        let panel_size = self.panel_size?;
        let padding_x = self.style.panel_padding;
        let padding_y = self.style.panel_padding_y;
        let x = origin.x() + self.panel_origin.x + padding_x;
        let width = (panel_size.x - padding_x * 2.0).max(0.0);
        let height = self.item_height(index);
        if let Some(offset) = self.footer_row_offset(index) {
            let y = origin.y() + self.panel_origin.y + panel_size.y
                - padding_y
                - self.footer_items_height
                + offset;
            return Some(RectF::new(PointF::new(x, y), Size2F::new(width, height)));
        }
        let top = self.item_top(index) - self.scroll_offset();
        if self.scrollable {
            let viewport = self.body_viewport_height.max(0.0);
            if top + height <= 0.0 || top >= viewport {
                return None;
            }
            let visible_top = top.max(0.0);
            let visible_bottom = (top + height).min(viewport);
            let visible_height = visible_bottom - visible_top;
            if visible_height <= 0.0 {
                return None;
            }
            let y = origin.y() + self.panel_origin.y + padding_y + visible_top;
            return Some(RectF::new(
                PointF::new(x, y),
                Size2F::new(width, visible_height),
            ));
        }
        let y = origin.y() + self.panel_origin.y + padding_y + top;
        Some(RectF::new(PointF::new(x, y), Size2F::new(width, height)))
    }

    /// Build the hovered row's tray and place it beside that row: to its right,
    /// or to its left when it would otherwise leave the window (warp-new's
    /// overflow rule). Called from `layout`, so the tray is in the tree and can
    /// take a click on the frame after the pointer reached the row.
    fn build_tray(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) {
        self.tray = None;
        self.tray_is_submenu = false;
        self.tray_size = None;
        self.tray_origin = Vector2F::zero();
        self.submenu_scroll = None;

        // A row with children opens a flyout; a menu that asked for a hover
        // tray keeps that sidecar for rows without children. The flyout has
        // priority so a menu cannot accidentally show both.
        let submenu = *self.submenu_index.borrow();
        self.tray_is_submenu = submenu.is_some();
        let (mut tray, width): (Box<dyn Element>, f32) = if let Some(index) = submenu {
            let Some(item) = self
                .items
                .get(index)
                .filter(|item| item.has_children())
                .cloned()
            else {
                return;
            };
            let tray_width = item
                .submenu_width
                .or(self.style.submenu_width)
                .unwrap_or(POPUP_MAX_WIDTH * 0.8);
            (self.build_submenu(index, &item, ctx, app), tray_width)
        } else {
            let (Some(index), Some(hover_tray)) =
                (*self.hover_index.borrow(), self.hover_tray.as_ref())
            else {
                return;
            };
            let Some(content) = (hover_tray.build)(index, app) else {
                return;
            };
            (content, hover_tray.width)
        };
        let Some(panel_size) = self.panel_size else {
            return;
        };
        // Menu-relative, like `panel_origin`: the tray hangs from the hovered
        // row's top edge and sits just past the panel's trailing edge. Rows
        // start one casing padding inside the panel's top edge; a pinned
        // footer row (Agent teamwork) hangs from the footer block at the
        // panel's bottom instead of the scrolling list's flow.
        let anchor_index = submenu
            .or_else(|| *self.hover_index.borrow())
            .unwrap_or(0);
        let row_top = if let Some(start) = self.footer_start {
            if anchor_index >= start {
                self.panel_origin.y + panel_size.y
                    - self.style.panel_padding_y
                    - self.footer_items_height
                    + self.footer_row_offset(anchor_index).unwrap_or(0.0)
            } else {
                self.panel_origin.y + self.style.panel_padding_y
                    + self.item_top(anchor_index)
                    - self.scroll_offset()
            }
        } else {
            self.panel_origin.y + self.style.panel_padding_y
                + self.item_top(anchor_index)
                - self.scroll_offset()
        };
        let panel_right = self.panel_origin.x + panel_size.x;

        let max_height = if constraint.max.y.is_finite() {
            constraint.max.y
        } else {
            POPUP_MAX_WIDTH
        };
        let size = tray.layout(SizeConstraint::loose(vec2f(width, max_height)), ctx, app);
        if submenu.is_some() {
            self.reveal_submenu_highlight();
        }

        // The overflow test needs the menu's position on screen, which layout
        // does not have: it comes from this element's own last paint, so a menu
        // the app rebuilds every frame knows only the panel's geometry. An
        // unbounded available width (a shrink-to-content row, as the topbar's
        // is) means there is no edge to run into, so the tray opens rightwards.
        let menu_left = self.origin.map(|o| o.x()).unwrap_or(0.0);
        let limit = self.window_width.unwrap_or(constraint.max.x);
        let gap = if submenu.is_some() {
            SUBMENU_GAP
        } else {
            TRAY_GAP
        };
        let fits_right = !limit.is_finite() || menu_left + panel_right + gap + size.x <= limit;
        let x = if fits_right {
            panel_right + gap
        } else {
            self.panel_origin.x - gap - size.x
        };
        self.tray_origin = vec2f(x, row_top);
        self.tray_size = Some(size);
        self.tray = Some(tray);
    }

    /// Build the flyout panel for `item`'s children: the same casing and rows
    /// as the parent menu, with the keyboard row marked and every row's own
    /// action on click. The panel is positioned by [`Self::build_tray`].
    fn build_submenu(
        &mut self,
        index: usize,
        item: &PopupMenuItem,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Box<dyn Element> {
        let highlight: Rc<RefCell<Option<usize>>> =
            Rc::new(RefCell::new(Some(*self.submenu_highlight.borrow())));
        let open = self.open.clone();
        let row_radius = self
            .style
            .row_radius
            .unwrap_or_else(|| self.corner_radius.min(POPUP_ITEM_RADIUS));
        let keep_open = self.keep_open_on_select;
        // The search field is the flyout's own pinned header: it stays above
        // the scrolling rows so the filter it edits is always reachable.
        let mut search = item.search.as_ref().map(|search| {
            SearchInput::new()
                .with_value(search.query.borrow().clone())
                .with_placeholder(search.placeholder.clone())
                .with_caret(search.caret.clone())
                .with_focused(true)
                .with_icon(true)
                .with_text_size(self.style.label_size)
                .with_border(false)
                .with_background(self.style.panel_fill)
                .finish()
        });
        let submenu_width = item
            .submenu_width
            .or(self.style.submenu_width)
            .unwrap_or(POPUP_MAX_WIDTH * 0.8);
        let inner_width = (submenu_width - self.style.panel_padding * 2.0).max(0.0);
        let child_content_width = (inner_width - self.style.row_padding_x * 2.0).max(0.0);
        let search_height = search
            .as_mut()
            .map(|field| {
                field
                    .layout(
                        SizeConstraint::loose(vec2f(inner_width, f32::INFINITY)),
                        ctx,
                        app,
                    )
                    .y
            })
            .unwrap_or(0.0);
        self.submenu_row_tops.clear();
        self.submenu_row_heights.clear();
        let mut column = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(self.style.item_spacing);
        let mut natural = 0.0_f32;
        for (child_index, child) in item.children.iter().enumerate() {
            if child.separator_before {
                column = column.with_child(
                    Container::new(Divider::horizontal().finish())
                        .with_padding(EdgeInsets::new(
                            0.0,
                            self.style.separator_padding_y,
                            0.0,
                            self.style.separator_padding_y,
                        ))
                        .finish(),
                );
                natural += self.style.separator_height + self.style.item_spacing;
            }
            let child_height = self.height_for_width(child, child_content_width);
            self.submenu_row_tops.push(natural);
            self.submenu_row_heights.push(child_height);
            natural += child_height + self.style.item_spacing;
            let action = child.on_select.clone();
            let is_open = open.clone();
            let disabled = child.disabled;
            let child_keeps_open = child.keep_open;
            let row = PopupMenuItemView::new(
                child_index,
                highlight.clone(),
                child.label.clone(),
                child.icon,
                child.reserve_icon_slot,
                child.selected,
                disabled,
                child.diff,
                child.description.clone(),
                child.description_wrap,
                child.shortcut.clone(),
                child.trailing.clone(),
                child.switch,
                child.chevron,
                self.style.label_size,
                false,
                child.header,
                self.selected_color.unwrap_or(ColorToken::Accent),
                self.max_width,
                row_radius,
                child_height,
                self.style.label_size,
                self.style.description_size,
                self.style.hover_fill,
                self.icon_size,
                self.style,
                None,
                move || {
                    if disabled {
                        return;
                    }
                    if let Some(action) = action.as_ref() {
                        (action.borrow_mut())();
                    }
                    if !keep_open && !child_keeps_open {
                        *is_open.borrow_mut() = false;
                    }
                },
            )
            .finish();
            column = column.with_child(row);
        }
        let natural = (natural - self.style.item_spacing).max(0.0);
        let gaps = if search.is_some() {
            self.style.item_spacing
        } else {
            0.0
        };
        let body_cap =
            (self.panel_max_height - self.style.panel_padding_y * 2.0 - search_height - gaps).max(0.0);
        let scrollable = natural > body_cap + 0.01;
        self.submenu_scroll = scrollable.then(|| shared_submenu_scroll(self.menu_id, index));
        let rows: Box<dyn Element> = if scrollable {
            let scroll = shared_submenu_scroll(self.menu_id, index);
            ConstrainedBox::new(
                Scrollable::new(column.finish(), Axis::Vertical)
                    .with_state(scroll.state())
                    .finish(),
            )
            .with_max_height(body_cap)
            .finish()
        } else {
            column.finish()
        };
        let mut content = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(self.style.item_spacing);
        if let Some(search) = search {
            content = content.with_child(search);
        }
        content = content.with_child(rows);
        Container::new(content.finish())
            .with_background(Fill::Solid(app.theme.color(self.style.panel_fill)))
            .with_border(app.theme.color(ColorToken::Border).into())
            .with_corner_radius(self.corner_radius)
            .with_padding(EdgeInsets::new(
                self.style.panel_padding,
                self.style.panel_padding_y,
                self.style.panel_padding,
                self.style.panel_padding_y,
            ))
            .finish()
    }

    /// Bring the flyout's keyboard row into its own scrolling body, exactly as
    /// [`Self::reveal_highlighted_row`] does for the parent panel.
    fn reveal_submenu_highlight(&mut self) {
        let Some(scroll) = self.submenu_scroll.clone() else {
            return;
        };
        let index = *self.submenu_highlight.borrow();
        let (Some(top), Some(height)) = (
            self.submenu_row_tops.get(index).copied(),
            self.submenu_row_heights.get(index).copied(),
        ) else {
            return;
        };
        if scroll.revealed() == Some(index) {
            return;
        }
        let state = scroll.state();
        let (offset, viewport) = {
            let state = state.borrow();
            (state.offset(), state.viewport())
        };
        if viewport <= 0.0 {
            return;
        }
        let bottom = top + height;
        let wanted = if top < offset {
            top
        } else if bottom > offset + viewport {
            bottom - viewport
        } else {
            offset
        };
        state.borrow_mut().scroll_by(wanted - offset);
        scroll.mark_revealed(index);
    }

    /// The soft drop shadow under the casing: three expanding, fading rounded
    /// layers. The renderer has no blur pass, so this is the standard trick —
    /// each layer is drawn behind the panel and clipped by the panel's own
    /// opaque fill, leaving a soft rim around it.
    fn paint_panel_shadow(&self, ctx: &mut PaintContext, _app: &AppContext) {
        let Some(bounds) = self.panel_bounds() else {
            return;
        };
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };
        for (expand, alpha) in [(6.0, 24u8), (3.5, 38), (1.5, 52)] {
            let rect = RectF::new(
                PointF::new(bounds.min_x() - expand, bounds.min_y() - expand + 2.0),
                Size2F::new(
                    bounds.width() + expand * 2.0,
                    bounds.height() + expand * 2.0 + 2.0,
                ),
            );
            renderer.fill_rounded_rect(
                rect,
                crate::color::ColorU::new(0, 0, 0, alpha),
                self.corner_radius + expand,
            );
        }
    }

    /// Drop this frame's laid-out tray so a submenu state change decided at
    /// paint time cannot leave the previous flyout (or a stale copy) painted.
    /// The next layout builds the flyout that matches the shared state.
    fn clear_tray(&mut self) {
        self.tray = None;
        self.tray_size = None;
        self.tray_is_submenu = false;
        self.submenu_scroll = None;
    }

    /// Open `index`'s flyout, resetting its keyboard row. `keyboard` marks a
    /// flyout that keeps its own sticky state (Right/click) rather than one the
    /// pointer is merely crossing.
    fn open_submenu(&self, index: usize, keyboard: bool) {
        let Some(item) = self.items.get(index).filter(|item| item.has_children()) else {
            self.close_submenu();
            return;
        };
        if *self.submenu_index.borrow() != Some(index) {
            let scroll = shared_submenu_scroll(self.menu_id, index);
            scroll.state().borrow_mut().reset();
            *scroll.revealed.borrow_mut() = None;
        }
        *self.hover_index.borrow_mut() = Some(index);
        *self.submenu_index.borrow_mut() = Some(index);
        *self.submenu_highlight.borrow_mut() = 0;
        self.submenu_keyboard.set(keyboard);
        if let Some(search) = item.search.as_ref() {
            search.clear();
        }
        clear_grace(self.menu_id);
    }

    fn close_submenu(&self) {
        *self.submenu_index.borrow_mut() = None;
        self.submenu_keyboard.set(false);
        clear_grace(self.menu_id);
    }

    /// Re-read which row the pointer is over from the paint-time cursor, which
    /// is where hover lives in this framework. The pointer over the tray itself
    /// keeps the tray open, so it can be moved onto and clicked, and so does a
    /// pointer in the corridor between the row and the tray (see
    /// [`Self::tray_corridor`]); a flyout shares its parent's edge, so that
    /// corridor is only the parent's own casing padding.
    ///
    /// A flyout is sticky: leaving its parent row starts a [`SUBMENU_GRACE`]
    /// timer instead of closing it at once, so the pointer can cross to the
    /// flyout and a quick pass over another parent row does not flicker it. Once
    /// the pointer is inside the flyout the timer is dropped; the flyout then
    /// stays until an outside click, another parent row replaces it, or Escape.
    fn track_hover(&mut self, ctx: &PaintContext, app: &AppContext) {
        let over_row = (0..self.items.len())
            .find(|i| self.row_bounds(*i, app).is_some_and(|row| ctx.hovered(row)));
        let current = *self.submenu_index.borrow();
        let hovered = *self.hover_index.borrow();
        let over_tray = self.tray_bounds().is_some_and(|tray| ctx.hovered(tray));
        let in_corridor = hovered
            .and_then(|index| self.row_bounds(index, app))
            .and_then(|row| self.tray_corridor(row))
            .is_some_and(|corridor| ctx.hovered(corridor));

        // On the flyout or in the corridor leading to it: the flyout owns the
        // pointer, no matter what row of the parent sits beside it.
        if over_tray || in_corridor {
            clear_grace(self.menu_id);
            if let Some(index) = current {
                *self.hover_index.borrow_mut() = Some(index);
            }
            return;
        }

        if let Some(index) = over_row {
            *self.hover_index.borrow_mut() = Some(index);
            if current == Some(index) {
                // The row that owns the open flyout.
                clear_grace(self.menu_id);
                return;
            }
            if current.is_some() {
                // Another parent row while a flyout is up: keep the flyout
                // through the grace window, then swap (or close on a leaf row).
                let target = self
                    .items
                    .get(index)
                    .filter(|item| item.has_children())
                    .map(|_| index);
                let expired = match poll_grace(self.menu_id) {
                    Some((pending, expired)) if pending == target => expired,
                    _ => {
                        if target.is_none() && self.submenu_keyboard.get() {
                            // A keyboard-opened flyout is not dismissed by the
                            // pointer passing over a leaf row.
                            clear_grace(self.menu_id);
                            return;
                        }
                        start_grace(self.menu_id, target);
                        false
                    }
                };
                if expired {
                    match target {
                        Some(index) => {
                            self.open_submenu(index, false);
                            self.clear_tray();
                            mark_submenu_relayout();
                        }
                        None => {
                            self.close_submenu();
                            self.clear_tray();
                        }
                    }
                }
                return;
            }
            // No flyout yet: hover intent opens a parent row immediately.
            if self.items[index].has_children() {
                self.open_submenu(index, false);
                self.clear_tray();
                mark_submenu_relayout();
            } else {
                clear_grace(self.menu_id);
            }
            return;
        }

        // Off the rows and off the flyout: drop the row highlight at once and
        // give the flyout the grace window before it goes.
        *self.hover_index.borrow_mut() = None;
        if current.is_some() && !self.submenu_keyboard.get() {
            let expired = match poll_grace(self.menu_id) {
                Some((None, expired)) => expired,
                _ => {
                    start_grace(self.menu_id, None);
                    false
                }
            };
            if expired {
                self.close_submenu();
                self.clear_tray();
            }
        } else {
            clear_grace(self.menu_id);
        }
    }

    /// The keys an open menu owns: Up/Down move the highlight through the
    /// enabled rows, Enter selects the highlighted row and closes the menu,
    /// Escape closes it through `on_close`. A closed menu consumes nothing and
    /// every other key is left to the surface behind it.
    fn handle_key(&mut self, event: &DispatchedEvent) -> bool {
        if !self.keys_enabled || !*self.open.borrow() {
            return false;
        }
        let DispatchedEvent::KeyDown { key, modifiers } = event else {
            return false;
        };
        // A chorded key is a shortcut of the surface behind the menu, not a
        // menu key: Cmd/Ctrl+Enter still belongs to the composer.
        if modifiers.command || modifiers.ctrl || modifiers.alt {
            return false;
        }
        // An open flyout owns the keys first: Up/Down move inside it, Enter
        // runs its row, Left/Escape closes the flyout (Escape from the parent
        // menu closes the menu itself).
        let open_submenu = *self.submenu_index.borrow();
        if let Some(parent) = open_submenu {
            let parent_item = self.items.get(parent);
            let children = parent_item
                .map(|item| item.children.as_slice())
                .unwrap_or(&[]);
            let len = children.len();
            // The flyout's search field owns typing first: the host filters the
            // rows from the same query on the next frame, so the field is the
            // filter and not a separate dialog.
            if let Some(search) = parent_item.and_then(|item| item.search.as_ref()) {
                match key.as_str() {
                    "Backspace" => {
                        search.backspace();
                        *self.submenu_highlight.borrow_mut() = 0;
                        return true;
                    }
                    "Escape" if !search.query.borrow().is_empty() => {
                        search.clear();
                        *self.submenu_highlight.borrow_mut() = 0;
                        return true;
                    }
                    key if key.len() == 1 => {
                        let ch = key.chars().next().expect("one character");
                        if !ch.is_control() {
                            search.insert(ch);
                            *self.submenu_highlight.borrow_mut() = 0;
                            return true;
                        }
                    }
                    _ => {}
                }
            }
            let mut current = (*self.submenu_highlight.borrow()).min(len.saturating_sub(1));
            if !children
                .get(current)
                .is_some_and(PopupMenuItem::is_selectable)
            {
                if let Some(next) = (current..len).find(|index| children[*index].is_selectable()) {
                    current = next;
                } else if let Some(prev) = (0..current)
                    .rev()
                    .find(|index| children[*index].is_selectable())
                {
                    current = prev;
                }
                *self.submenu_highlight.borrow_mut() = current;
            }
            match key.as_str() {
                "ArrowDown" | "ArrowUp" => {
                    if len == 0 {
                        return true;
                    }
                    let delta = if key == "ArrowDown" { 1 } else { -1 };
                    let mut index = current;
                    for _ in 0..len {
                        index = (index as isize + delta).rem_euclid(len as isize) as usize;
                        if children[index].is_selectable() {
                            *self.submenu_highlight.borrow_mut() = index;
                            break;
                        }
                    }
                    true
                }
                "Home" | "End" => {
                    if len == 0 {
                        return true;
                    }
                    let range: Vec<usize> = if key == "Home" {
                        (0..len).collect()
                    } else {
                        (0..len).rev().collect()
                    };
                    if let Some(index) = range
                        .into_iter()
                        .find(|index| children[*index].is_selectable())
                    {
                        *self.submenu_highlight.borrow_mut() = index;
                    }
                    true
                }
                "ArrowRight" => true,
                "ArrowLeft" | "Escape" => {
                    *self.submenu_index.borrow_mut() = None;
                    self.submenu_keyboard.set(false);
                    true
                }
                "Enter" => {
                    let Some(child) = children.get(current) else {
                        return true;
                    };
                    if child.is_selectable() {
                        if let Some(action) = child.on_select.as_ref() {
                            (action.borrow_mut())();
                        }
                        if !child.keep_open {
                            *self.open.borrow_mut() = false;
                            self.submenu_keyboard.set(false);
                        }
                    }
                    true
                }
                _ => false,
            }
        } else {
            match key.as_str() {
                "ArrowDown" | "ArrowUp" => {
                    let len = self.items.len();
                    if len == 0 {
                        return true;
                    }
                    let delta = if key == "ArrowDown" { 1 } else { -1 };
                    let current = *self.highlight_index.borrow();
                    let Some(current) = current else {
                        // Nothing is highlighted on open. The first Down starts
                        // at the top and the first Up at the bottom, so the
                        // keyboard is not already sitting on a row.
                        let start = if key == "ArrowDown" {
                            (0..len).find(|index| self.items[*index].is_selectable())
                        } else {
                            (0..len)
                                .rev()
                                .find(|index| self.items[*index].is_selectable())
                        };
                        *self.highlight_index.borrow_mut() = start;
                        return true;
                    };
                    let mut index = current.min(len - 1);
                    for _ in 0..len {
                        index = (index as isize + delta).rem_euclid(len as isize) as usize;
                        if self.items[index].is_selectable() {
                            *self.highlight_index.borrow_mut() = Some(index);
                            break;
                        }
                    }
                    true
                }
                "Home" | "End" => {
                    let len = self.items.len();
                    if len == 0 {
                        return true;
                    }
                    let range: Vec<usize> = if key == "Home" {
                        (0..len).collect()
                    } else {
                        (0..len).rev().collect()
                    };
                    if let Some(index) = range
                        .into_iter()
                        .find(|index| self.items[*index].is_selectable())
                    {
                        *self.highlight_index.borrow_mut() = Some(index);
                    }
                    true
                }
                "ArrowRight" | "Enter" => {
                    // The menu owns these keys even when no row is highlighted:
                    // opening highlights nothing, so Right/Enter before a move
                    // are a no-op rather than a shortcut for the surface behind.
                    let Some(index) = *self.highlight_index.borrow() else {
                        return true;
                    };
                    let Some(item) = self.items.get(index) else {
                        return false;
                    };
                    if !item.is_selectable() {
                        return true;
                    }
                    if item.has_children() {
                        // Open the flyout and put the keyboard in it.
                        *self.submenu_index.borrow_mut() = Some(index);
                        *self.submenu_highlight.borrow_mut() = 0;
                        self.submenu_keyboard.set(true);
                        *self.hover_index.borrow_mut() = Some(index);
                        if let Some(search) = item.search.as_ref() {
                            search.clear();
                        }
                        return true;
                    }
                    if key == "ArrowRight" {
                        return false;
                    }
                    if let Some(cb) = self.on_select.as_ref() {
                        (cb.borrow_mut())(index);
                    }
                    *self.open.borrow_mut() = false;
                    true
                }
                "ArrowLeft" => false,
                "Escape" => {
                    *self.open.borrow_mut() = false;
                    if let Some(cb) = self.on_close.as_ref() {
                        (cb.borrow_mut())();
                    }
                    true
                }
                _ => false,
            }
        }
    }

    /// How many items belong to the scrolling list (everything before a
    /// pinned footer).
    fn list_len(&self) -> usize {
        self.footer_start.unwrap_or(self.items.len()).min(self.items.len())
    }

    /// The stacked height of the scrolling list rows, separators included.
    fn rows_height(&self) -> f32 {
        match self.list_len() {
            0 => 0.0,
            len => self.item_top(len - 1) + self.height_for(&self.items[len - 1]),
        }
    }

    /// One pinned footer row's top, relative to the footer block's top.
    fn footer_row_offset(&self, index: usize) -> Option<f32> {
        let start = self.footer_start?;
        if index < start || index >= self.items.len() {
            return None;
        }
        let mut y = 0.0;
        let mut children = 0usize;
        for i in start..self.items.len() {
            let item = &self.items[i];
            if item.separator_before {
                if children > 0 {
                    y += self.style.item_spacing;
                }
                y += self.style.separator_height;
                children += 1;
            }
            if children > 0 {
                y += self.style.item_spacing;
            }
            if i == index {
                return Some(y);
            }
            y += self.height_for(item);
            children += 1;
        }
        None
    }

    /// The stacked height of the pinned footer items.
    fn footer_items_height(&self) -> f32 {
        let Some(start) = self.footer_start else {
            return 0.0;
        };
        if start >= self.items.len() {
            return 0.0;
        }
        let mut y = 0.0;
        let mut children = 0usize;
        for item in self.items.iter().skip(start) {
            if item.separator_before {
                if children > 0 {
                    y += self.style.item_spacing;
                }
                y += self.style.separator_height;
                children += 1;
            }
            if children > 0 {
                y += self.style.item_spacing;
            }
            y += self.height_for(item);
            children += 1;
        }
        y
    }

    fn rebuild(&mut self, app: &AppContext) {
        if !*self.open.borrow() {
            // A closed menu must not wipe the hover-grace timer or pending
            // relayout of the one open menu that shares its id (the main and
            // side-panel composers both use `composer.model`). Only clear the
            // shared cells when this element was the one that was open.
            let was_open = self.panel.is_some() || self.tray.is_some();
            self.panel = None;
            self.panel_size = None;
            self.tray = None;
            self.tray_size = None;
            *self.hover_index.borrow_mut() = None;
            *self.highlight_index.borrow_mut() = None;
            *self.submenu_index.borrow_mut() = None;
            self.submenu_keyboard.set(false);
            if was_open {
                clear_grace(self.menu_id);
                clear_submenu_relayout();
            }
            if self.panel_scroll.is_none() {
                // A closed menu opens at the top next time. The host that owns
                // its own offset resets it on the open transition instead.
                reset_shared_panel_scroll(self.menu_id);
            }
            return;
        }
        // Opening a menu must not highlight anything: the first row, and the
        // item in force, are drawn from their own state (label ink/check), not
        // as a hovered row. The pointer or a key starts the highlight.
        let mut highlight = self.highlight_index.borrow_mut();
        let stale = matches!(*highlight, Some(index) if !self.items.get(index).is_some_and(PopupMenuItem::is_selectable));
        if stale {
            *highlight = None;
        }
        drop(highlight);
        if self.panel.is_none() {
            self.panel = Some(self.build_panel(app));
        }
    }

    /// The pinned title above the scrolling rows. It is measured separately
    /// from the body so the body's cap can exclude it: a header that scrolls
    /// away is not a header.
    fn build_title(&self, app: &AppContext) -> Option<Box<dyn Element>> {
        let title = self.title.clone()?;
        Some(
            Padding::new(
                Text::new(title)
                    .with_font_size(11.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
                EdgeInsets::new(8.0, 6.0, 8.0, 6.0),
            )
            .finish(),
        )
    }

    /// Build one menu row view with its action closure, shared by the
    /// scrolling list and the pinned footer items.
    fn build_item_row(
        &self,
        index: usize,
        item: &PopupMenuItem,
        open: &Rc<RefCell<bool>>,
        highlight: &Rc<RefCell<Option<usize>>>,
        on_select: &Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    ) -> Box<dyn Element> {
        let menu_keeps_open = self.keep_open_on_select;
        let row_radius = self
            .style
            .row_radius
            .unwrap_or_else(|| self.corner_radius.min(POPUP_ITEM_RADIUS));
        let label = item.label.clone();
        let icon = item.icon;
        let reserve_icon_slot = item.reserve_icon_slot;
        let selected = item.selected;
        let disabled = item.disabled;
        let is_open = open.clone();
        let cb = on_select.clone();
        let own_action = item.on_select.clone();
        let diff = item.diff;
        let description = item.description.clone();
        let description_wrap = item.description_wrap;
        let shortcut = item.shortcut.clone();
        let trailing = item.trailing.clone();
        let switch = item.switch;
        let chevron = item.chevron;
        let row_keeps_open = item.keep_open;
        let has_children = item.has_children();
        let header = item.header;
        let item_search = item.search.clone();
        let submenu_index = self.submenu_index.clone();
        let submenu_highlight = self.submenu_highlight.clone();
        let submenu_keyboard = self.submenu_keyboard.clone();
        let hover_index = self.hover_index.clone();
        PopupMenuItemView::new(
            index,
            highlight.clone(),
            label,
            icon,
            reserve_icon_slot,
            selected,
            disabled,
            diff,
            description,
            description_wrap,
            shortcut,
            trailing,
            switch,
            chevron,
            self.style.label_size,
            has_children,
            header,
            self.selected_color.unwrap_or(ColorToken::Accent),
            self.max_width,
            row_radius,
            self.height_for(item),
            self.style.label_size,
            self.style.description_size,
            self.style.hover_fill,
            self.icon_size,
            self.style,
            Some(submenu_index.clone()),
            move || {
                if disabled {
                    return;
                }
                if has_children {
                    // A parent row opens its flyout instead of acting (and
                    // keeps the menu open behind it). A parent that also
                    // carries its own action (a model row with a Thinking
                    // effort flyout) runs it too, so picking the row still
                    // selects the model while its submenu opens beside it.
                    if let Some(action) = own_action.as_ref() {
                        (action.borrow_mut())();
                    }
                    *submenu_index.borrow_mut() = Some(index);
                    *submenu_highlight.borrow_mut() = 0;
                    // A click-opened flyout stays up (like the keyboard's)
                    // until Escape/Left/selection; otherwise a click with
                    // no pointer move would close it on the next frame.
                    submenu_keyboard.set(true);
                    *hover_index.borrow_mut() = Some(index);
                    if let Some(search) = item_search.as_ref() {
                        search.clear();
                    }
                    return;
                }
                if let Some(action) = own_action.as_ref() {
                    (action.borrow_mut())();
                } else if let Some(cb) = cb.as_ref() {
                    (cb.borrow_mut())(index);
                }
                if !menu_keeps_open && !row_keeps_open {
                    *is_open.borrow_mut() = false;
                }
            },
        )
        .finish()
    }

    fn build_panel(&mut self, app: &AppContext) -> Box<dyn Element> {
        let on_select = self.on_select.clone();
        let open = self.open.clone();
        let highlight = self.highlight_index.clone();
        let title = self.build_title(app);
        let mut column = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(self.style.item_spacing);
        // A row inside a rounded casing is a control of its own: it is as round
        // as the reference's menu rows, never as round as the panel (whose
        // curve holds it), and never square (the diff menu's old look is gone).
        let list_len = self.list_len();
        for (index, item) in self.items.iter().enumerate().take(list_len) {
            // A pane separator is a full-width 1px rule between two groups of
            // rows, with four points of air above and below it.
            if item.separator_before {
                column = column.with_child(
                    Container::new(Divider::horizontal().finish())
                        .with_padding(EdgeInsets::new(
                            0.0,
                            self.style.separator_padding_y,
                            0.0,
                            self.style.separator_padding_y,
                        ))
                        .finish(),
                );
            }
            let row = self.build_item_row(index, item, &open, &highlight, &on_select);
            column = column.with_child(row);
        }
        // A capped panel is a viewport over the rows — the explicit row cap,
        // the shared height cap, or the whole list when it is shorter, so a
        // three-row directory does not leave five rows of empty panel in the
        // tray. The viewport is the same mechanism in every case, which is what
        // keeps the wheel and the keyboard's reveal working on every menu.
        let natural = self.rows_height();
        // The panel cap covers the casing, the pinned title and the pinned
        // footer; only what is left is the scrolling body. Without this
        // subtraction a capped menu would push its footer past the casing.
        let has_footer_items = self
            .footer_start
            .is_some_and(|start| start < self.items.len());
        let has_footer = self.footer_row.is_some() || has_footer_items;
        let extra_gaps = self.style.item_spacing
            * (usize::from(title.is_some()) + usize::from(has_footer)) as f32;
        let max_body = (self.panel_max_height
            - self.style.panel_padding_y * 2.0
            - self.title_height
            - self.footer_height
            - extra_gaps)
            .max(0.0);
        let row_cap_height = self.max_visible_rows.map(|max_rows| {
            let visible = max_rows.max(1).min(list_len.max(1));
            if list_len == 0 {
                0.0
            } else {
                self.item_top(visible - 1) + self.height_for(&self.items[visible - 1])
            }
        });
        let height_cap = row_cap_height.map_or(max_body, |rows| rows.min(max_body));
        self.scrollable = row_cap_height.is_some() || natural > max_body + 0.01;
        self.body_viewport_height = if self.scrollable {
            height_cap.min(natural)
        } else {
            natural
        };
        let list: Box<dyn Element> = if self.scrollable {
            ConstrainedBox::new(
                Scrollable::new(column.finish(), Axis::Vertical)
                    .with_state(self.scroll().state())
                    .finish(),
            )
            .with_max_height(height_cap)
            .finish()
        } else {
            column.finish()
        };
        // The pinned rows live outside the list's viewport: the cap is a window
        // over the *items*, and a title or footer that is not an item is
        // neither scrolled away with them nor counted in.
        let mut content = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(self.style.item_spacing);
        if let Some(title) = title {
            content = content.with_child(title);
        }
        content = content.with_child(list);
        if let Some(row) = self.footer_row.clone() {
            content = content.with_child(crate::elements::MemoizedElement::new(row).finish());
        } else if let Some(start) = self.footer_start {
            if start < self.items.len() {
                let mut footer = Flex::column()
                    .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
                    .with_spacing(self.style.item_spacing);
                for (index, item) in self.items.iter().enumerate().skip(start) {
                    if item.separator_before {
                        footer = footer.with_child(
                            Container::new(Divider::horizontal().finish())
                                .with_padding(EdgeInsets::new(
                                    0.0,
                                    self.style.separator_padding_y,
                                    0.0,
                                    self.style.separator_padding_y,
                                ))
                                .finish(),
                        );
                    }
                    let row = self.build_item_row(index, item, &open, &highlight, &on_select);
                    footer = footer.with_child(row);
                }
                content = content.with_child(footer.finish());
            }
        }
        Container::new(content.finish())
            .with_background(Fill::Solid(app.theme.color(self.style.panel_fill)))
            .with_border(app.theme.color(ColorToken::Border).into())
            .with_corner_radius(self.corner_radius)
            .with_padding(EdgeInsets::new(
                self.style.panel_padding,
                self.style.panel_padding_y,
                self.style.panel_padding,
                self.style.panel_padding_y,
            ))
            .finish()
    }

    /// Bring the highlighted row into the panel's window when the panel is
    /// capped and the highlight has moved — the keyboard half of a scrollable
    /// tray. Called from `layout`, after the viewport has been measured.
    ///
    /// Only a change of row moves the offset, so the wheel keeps whatever the
    /// user scrolled to, and an open menu still shows the row it is on.
    fn reveal_highlighted_row(&mut self) {
        if !self.scrollable {
            return;
        }
        // Only an explicit pointer/keyboard highlight scrolls the panel; an
        // open menu showing no hover stays where it is.
        let Some(index) = *self.highlight_index.borrow() else {
            return;
        };
        if self.footer_start.is_some_and(|start| index >= start) {
            return;
        }
        let scroll = self.scroll();
        if scroll.revealed() == Some(index) {
            return;
        }
        let state = scroll.state();
        let (offset, viewport) = {
            let state = state.borrow();
            (state.offset(), state.viewport())
        };
        // Nothing has measured the viewport yet: leave the row for the next
        // layout rather than marking it revealed against a zero-height window.
        if viewport <= 0.0 {
            return;
        }
        let top = self.item_top(index);
        let bottom = top + self.item_height(index);
        let wanted = if top < offset {
            top
        } else if bottom > offset + viewport {
            bottom - viewport
        } else {
            offset
        };
        state.borrow_mut().scroll_by(wanted - offset);
        scroll.mark_revealed(index);
    }

    /// Paint the open panel and its side tray: the casing, shadow, rows and
    /// nested flyout. Called from [`Self::paint`] either in place or into a
    /// captured command list for the frame's highest layer.
    fn paint_panel_layers(
        &mut self,
        origin: Vector2F,
        ctx: &mut PaintContext,
        app: &AppContext,
    ) {
        // The pointer on the panel belongs to the menu: behind it, nothing
        // hovers while the menu paints over it (see `PaintContext::hovered`).
        ctx.enter_menu_surface();
        self.fit_panel_to_room(origin, app);
        self.place_panel_in_window(origin, app);
        // Place the tray in the window before resolving hover, so hit-testing
        // follows the flipped/clamped tray the frame actually paints.
        self.place_tray_in_window(origin, app);
        // Resolve pointer hover before painting the panel and tray: a hover
        // that opens, swaps or closes the flyout then shows the right row state
        // in this frame and cannot leave the previous flyout's commands in the
        // captured last-layer list.
        self.track_hover(ctx, app);
        if self.style.shadow {
            self.paint_panel_shadow(ctx, app);
        }
        if let Some(panel) = self.panel.as_mut() {
            panel.paint(origin + self.panel_origin, ctx, app);
        }
        if let Some(tray) = self.tray.as_mut() {
            tray.paint(origin + self.tray_origin, ctx, app);
        }
        ctx.leave_menu_surface();
    }

    /// Place the laid-out tray beside the panel in window coordinates: flip it
    /// left when it would run past the right edge, then clamp it vertically so
    /// a nested pane is never clipped. Done before hover tracking so the
    /// pointer hit-tests the same rect that is painted.
    fn place_tray_in_window(&mut self, origin: Vector2F, app: &AppContext) {
        let Some(tray_size) = self.tray_size else {
            return;
        };
        let window = app.window_size();
        let limit = self.window_width.or_else(|| window.map(|window| window.x));
        if let (Some(limit), Some(panel_size)) = (limit, self.panel_size) {
            let margin = popover::EDGE_MARGIN;
            let gap = if self.tray_is_submenu {
                SUBMENU_GAP
            } else {
                TRAY_GAP
            };
            let right = origin.x + self.panel_origin.x + panel_size.x + gap;
            let left = origin.x + self.panel_origin.x - gap - tray_size.x;
            let x = if right + tray_size.x <= limit - margin {
                right
            } else {
                left
            }
            .clamp(margin, (limit - tray_size.x - margin).max(margin));
            self.tray_origin.x = x - origin.x;
        }
        if let Some(window) = window {
            let margin = popover::EDGE_MARGIN;
            let y = (origin.y + self.tray_origin.y)
                .clamp(margin, (window.y - tray_size.y - margin).max(margin));
            self.tray_origin.y = y - origin.y;
        }
    }
}

impl Default for PopupMenu {
    fn default() -> Self {
        Self::new(Box::new(crate::elements::Empty::new()), Vec::new())
    }
}

impl Element for PopupMenu {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let trigger_size = self.trigger.layout(constraint, ctx, app);
        self.size = Some(trigger_size);

        // The width the panel may take: the box this menu was given, never more
        // than its own design width, and never past the real window's edges.
        let mut available_width = if constraint.max.x.is_finite() {
            constraint.max.x
        } else {
            self.max_width
        };
        // A host that knows the window gets the shared share of it even when it
        // never calls `with_max_height`; a host that asked for a smaller cap
        // keeps it. Without a window the fixed reference cap stands in.
        let mut panel_max_height = if app.window_size().is_some() {
            self.max_height
        } else {
            self.max_height.min(popover::MAX_HEIGHT)
        };
        if let Some(window) = app.window_size() {
            available_width = available_width.min((window.x - popover::EDGE_MARGIN * 2.0).max(0.0));
            // The whole casing has to fit on one side of the trigger: keep the
            // gap and the trigger's height out of the window's height. A short
            // window then scrolls the rows instead of painting past the edge.
            panel_max_height = panel_max_height.min(popover::max_height(window.y)).min(
                (window.y - popover::EDGE_MARGIN * 2.0 - POPUP_GAP - trigger_size.y)
                    .max(self.style.panel_padding_y * 2.0),
            );
        }
        available_width = available_width.min(self.max_width).max(0.0);
        self.panel_max_height = panel_max_height;
        let panel_width = available_width.min(self.max_width);
        self.row_content_width = (panel_width
            - self.style.panel_padding * 2.0
            - self.style.row_padding_x * 2.0)
            .max(0.0);

        // The pinned rows are measured before the panel is built, so the body's
        // cap can be the panel cap less what the pinned rows will occupy.
        let inner_width = (available_width - self.style.panel_padding * 2.0).max(0.0);
        self.title_height = self
            .build_title(app)
            .map(|mut title| {
                title
                    .layout(
                        SizeConstraint::loose(vec2f(inner_width, panel_max_height)),
                        ctx,
                        app,
                    )
                    .y
            })
            .unwrap_or(0.0);
        self.footer_items_height = self.footer_items_height();
        self.footer_height = self
            .footer_row
            .clone()
            .map(|row| {
                crate::elements::MemoizedElement::new(row)
                    .layout(
                        SizeConstraint::loose(vec2f(inner_width, panel_max_height)),
                        ctx,
                        app,
                    )
                    .y
            })
            .unwrap_or(self.footer_items_height);

        // A resize can change either cap; retire the old panel so its rows
        // re-wrap and its viewport re-windows on this very frame.
        let limits = (available_width, panel_max_height);
        if self.panel_limits != Some(limits) {
            self.panel = None;
            self.panel_limits = Some(limits);
        }
        self.rebuild(app);

        self.panel_origin = Vector2F::zero();
        if let Some(panel) = self.panel.as_mut() {
            let panel_size = panel.layout(
                SizeConstraint::loose(vec2f(available_width.min(self.max_width), panel_max_height)),
                ctx,
                app,
            );
            self.panel_size = Some(panel_size);
            // Default: right-align a panel narrower than its trigger so it sits
            // under the trigger, otherwise align to the trigger's leading edge.
            // A trailing-aligned panel keeps its right edge on the trigger's,
            // which is what lets a control near the window's right edge open to
            // the left rather than off-screen.
            let trailing = matches!(
                self.position,
                PopupMenuPosition::BelowEnd | PopupMenuPosition::AboveEnd
            );
            let mut x = if trailing {
                trigger_size.x - panel_size.x
            } else {
                (trigger_size.x - panel_size.x).max(0.0)
            };
            // Clamp so the whole panel stays within the available width (no
            // spill past the composer/window edge on a narrow or resized layout).
            let max_x = (available_width - panel_size.x).max(0.0);
            x = x.min(max_x);
            let y = match self.position {
                PopupMenuPosition::Below | PopupMenuPosition::BelowEnd => {
                    trigger_size.y + POPUP_GAP
                }
                PopupMenuPosition::Above | PopupMenuPosition::AboveEnd => {
                    -(panel_size.y + POPUP_GAP)
                }
            };
            // The offset is applied when the panel is placed at paint time, so
            // it takes part in the same edge clamp as the trigger.
            self.panel_origin = vec2f(x, y);
            self.reveal_highlighted_row();
        }
        if *self.open.borrow() {
            // This layout has built the flyout (if any) from the current
            // submenu cell; any paint-driven request for a relayout is done.
            clear_submenu_relayout();
        }
        self.build_tray(constraint, ctx, app);
        trigger_size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        self.trigger.paint(origin, ctx, app);
        // The menu may have been closed between layout and this paint (another
        // menu claimed the window, or the app cleared the flag): only the
        // trigger draws then.
        if !*self.open.borrow() {
            return;
        }
        if self.panel.is_some() {
            if self.last_layer_panel {
                // Paint the panel and its tray into a private command list now
                // (so the paint-time hover/submenu state still advances on the
                // tree pass), then replay those commands on the frame's highest
                // layer after every other surface.
                let previous = ctx.renderer.take();
                ctx.renderer = Some(Renderer::new());
                self.paint_panel_layers(origin, ctx, app);
                let commands = ctx
                    .renderer
                    .take()
                    .map(|renderer| renderer.commands().to_vec())
                    .unwrap_or_default();
                ctx.renderer = previous;
                if !commands.is_empty() {
                    app.hover_chips
                        .borrow_mut()
                        .push_top(Vector2F::zero(), Box::new(ReplayCommands { commands }));
                }
            } else {
                self.paint_panel_layers(origin, ctx, app);
            }
        }
        // Register the surface the menu owns. The root view reads it next frame
        // to gate hover behind it, and to decide that a press is inside the
        // menu rather than an outside dismiss.
        let mut surfaces = Vec::new();
        if let Some(panel) = self.panel_bounds() {
            surfaces.push(panel);
        }
        if let Some(tray) = self.tray_bounds() {
            surfaces.push(tray);
        }
        if let Some(corridor) = (*self.hover_index.borrow())
            .and_then(|index| self.row_bounds(index, app))
            .and_then(|row| self.tray_corridor(row))
        {
            surfaces.push(corridor);
        }
        app.open_menus.report(
            self.menu_id,
            self.close_handle(),
            surfaces,
            MenuPointer::Paint,
        );
        if let Some(anchor) = self.bounds() {
            app.open_menus.report_anchor(self.menu_id, anchor);
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    fn accessibility_label(&self) -> Option<&str> {
        self.trigger.accessibility_label()
    }

    fn dispatch_event(
        &mut self,
        event: &DispatchedEvent,
        ctx: &mut EventContext,
        app: &AppContext,
    ) -> bool {
        // The keyboard belongs to the menu whether or not this frame has
        // painted yet: a key can arrive in the same frame the popover opened.
        if *self.open.borrow() && self.handle_key(event) {
            return true;
        }
        let bounds = match self.bounds() {
            Some(b) => b,
            None => return false,
        };

        if *self.open.borrow() {
            // A wheel carries no position to hit-test with, so it goes to the
            // panel and is taken by whichever region was under the pointer at
            // the last paint — the row list of a capped tray.
            if matches!(event, DispatchedEvent::Scroll { .. }) {
                return self
                    .panel
                    .as_mut()
                    .map(|panel| panel.dispatch_event(event, ctx, app))
                    .unwrap_or(false);
            }
            // The tray is drawn beside the panel, so it sits outside the panel's
            // own bounds: route events there first, and consume them so a click
            // on the tray's controls neither closes the menu nor falls through
            // to the "outside the panel" close below.
            if let Some(position) = event_position(event) {
                if self
                    .tray_bounds()
                    .is_some_and(|tray| contains(tray, position))
                {
                    let _ = self
                        .tray
                        .as_mut()
                        .map(|t| t.dispatch_event(event, ctx, app));
                    return true;
                }
            }
            if let Some(panel_bounds) = self.panel_bounds() {
                if self.panel_is_inside(event, panel_bounds) {
                    let consumed = self
                        .panel
                        .as_mut()
                        .map(|p| p.dispatch_event(event, ctx, app))
                        .unwrap_or(false);
                    // The panel is a surface, not only its rows: a press in the
                    // gap between two of its controls is still a press on the
                    // open menu. Letting it through would reach whatever the
                    // panel is drawn over — the tab a tab menu hangs on would
                    // take the click as its own.
                    return consumed
                        || matches!(
                            event,
                            DispatchedEvent::MouseDown { .. } | DispatchedEvent::MouseUp { .. }
                        );
                }
            }
            // A press that lands on the trigger itself should toggle the menu
            // closed, not be swallowed by the "outside the panel" close below
            // (which would otherwise let the release re-open it).
            if let Some(position) = event_position(event) {
                if contains(bounds, position) {
                    let cb = self.trigger_toggle(app);
                    let mut toggle = move || (cb.borrow_mut())();
                    return handle_mouse_event(&mut self.state, event, bounds, ctx, &mut toggle);
                }
            }
            if matches!(
                event,
                DispatchedEvent::MouseDoubleClick { position, .. } if contains(bounds, *position)
            ) {
                return true;
            }
            // Clicking outside the panel (but somewhere in the window) closes
            // it. Only the primary button dismisses a menu: a right press is a
            // gesture of its own — it is what opens a tab's menu, and on the tab
            // that menu already belongs to it is what closes it again — so
            // treating it as a dismissal here would have the two cancel out and
            // leave the menu standing.
            if matches!(
                event,
                DispatchedEvent::MouseDown {
                    button: BUTTON_PRIMARY,
                    ..
                }
            ) {
                *self.open.borrow_mut() = false;
                if let Some(cb) = self.on_close.as_ref() {
                    (cb.borrow_mut())();
                }
            }
            return false;
        }

        let cb = self.trigger_toggle(app);
        let mut toggle = move || (cb.borrow_mut())();
        let handled = handle_mouse_event(&mut self.state, event, bounds, ctx, &mut toggle);
        if handled {
            return true;
        }
        // A double-click's second release is reported after the ordinary
        // click already ran: keep it on the trigger so an ancestor drag
        // surface (the custom title bar) cannot read it as a title-bar
        // double-click and maximize the window from a menu button.
        matches!(
            event,
            DispatchedEvent::MouseDoubleClick { position, .. } if contains(bounds, *position)
        )
    }
}

/// Replays a captured open-panel command list on the frame's highest layer.
struct ReplayCommands {
    commands: Vec<RenderCommand>,
}

impl Element for ReplayCommands {
    fn layout(
        &mut self,
        _constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        Vector2F::zero()
    }

    fn paint(&mut self, _origin: Vector2F, ctx: &mut PaintContext, _app: &AppContext) {
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.append_commands(&self.commands, Vector2F::zero());
        }
    }

    fn size(&self) -> Option<Vector2F> {
        None
    }

    fn origin(&self) -> Option<Point> {
        None
    }
}

/// The pointer position carried by a mouse event, if any.
fn event_position(event: &DispatchedEvent) -> Option<Vector2F> {
    match event {
        DispatchedEvent::MouseDown { position, .. }
        | DispatchedEvent::MouseUp { position, .. }
        | DispatchedEvent::MouseMove { position } => Some(*position),
        _ => None,
    }
}

trait PanelInside {
    fn panel_is_inside(&self, event: &DispatchedEvent, bounds: RectF) -> bool;
}

impl PanelInside for PopupMenu {
    fn panel_is_inside(&self, event: &DispatchedEvent, bounds: RectF) -> bool {
        match event {
            DispatchedEvent::MouseDown { position, .. }
            | DispatchedEvent::MouseUp { position, .. }
            | DispatchedEvent::MouseMove { position } => {
                bounds.contains(PointF::new(position.x, position.y))
            }
            _ => false,
        }
    }
}

/// The one trailing slot shared by a row's selected check and disclosure
/// chevron. Both glyphs are the same size and paint at the same origin, so the
/// slot never shifts when a selected row swaps its check for the chevron on
/// hover (or while its submenu stays open).
struct TrailingIndicator {
    selected: bool,
    disabled: bool,
    has_chevron: bool,
    /// Whether the row is currently hovered, highlighted or has its submenu
    /// open. Set by the row's paint pass before the content paints.
    active: Rc<Cell<bool>>,
    size: f32,
    check: Box<dyn Element>,
    chevron: Box<dyn Element>,
    layout_size: Option<Vector2F>,
    origin: Option<Point>,
}

impl TrailingIndicator {
    fn shows_chevron(&self) -> bool {
        if !self.has_chevron {
            return false;
        }
        if self.selected && !self.disabled {
            self.active.get()
        } else {
            true
        }
    }

    fn shows_check(&self) -> bool {
        self.selected && !self.disabled && !self.shows_chevron()
    }
}

impl Element for TrailingIndicator {
    fn layout(
        &mut self,
        _constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let slot = vec2f(self.size, self.size);
        let _ = self
            .check
            .layout(SizeConstraint::loose(slot), ctx, app);
        let _ = self
            .chevron
            .layout(SizeConstraint::loose(slot), ctx, app);
        self.layout_size = Some(slot);
        slot
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        if self.shows_chevron() {
            self.chevron.paint(origin, ctx, app);
        } else if self.shows_check() {
            self.check.paint(origin, ctx, app);
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.layout_size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

/// A single clickable row inside the popup panel.
struct PopupMenuItemView {
    index: usize,
    /// The app-owned keyboard highlight. The row paints its background from
    /// this, not from `selected`: the current value still marks the active item
    /// in its label colour, while the keyboard highlight moves on its own until
    /// Enter commits it.
    highlight: Rc<RefCell<Option<usize>>>,
    label: String,
    icon: Option<&'static str>,
    reserve_icon_slot: bool,
    selected: bool,
    disabled: bool,
    diff: Option<PopupMenuDiff>,
    /// A muted second line under the label, when the item has one.
    description: Option<String>,
    /// Draw the description wrapped as a paragraph instead of ellipsizing it.
    description_wrap: bool,
    /// Shared hover/active cell for the trailing check/chevron slot.
    active: Rc<Cell<bool>>,
    shortcut: Option<String>,
    trailing: Option<String>,
    /// The shared switch at the trailing edge, when the row carries one.
    switch: Option<bool>,
    /// A disclosure chevron that opens a second stage in the same panel.
    chevron: bool,
    /// Whether this row opens a submenu (draws the trailing chevron).
    submenu: bool,
    /// A quiet group heading or the branch menu's project header.
    header: bool,
    /// The ink of the selected label (the menu's own choice).
    selected_color: ColorToken,
    max_width: f32,
    corner_radius: f32,
    /// The row's measured height, from the menu's own scale.
    height: f32,
    label_size: f32,
    description_size: f32,
    /// The explicit pointer/keyboard band, when the menu asks for a token.
    hover_fill: Option<ColorToken>,
    icon_size: f32,
    /// The menu's compact/card scale, so row padding, gaps, switches and
    /// indicators shrink with the casing.
    style: PopupMenuStyle,
    /// The menu's shared open-submenu cell, for rows that can open a flyout.
    /// `None` on rows inside a flyout (whose index is local to that flyout).
    submenu_index: Option<Rc<RefCell<Option<usize>>>>,
    state: InteractiveState,
    on_select: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    content: Option<Box<dyn Element>>,
    /// The width `content` was built at: a description is ellipsized to the
    /// row's own width, so a resize has to rebuild it.
    content_width: f32,
    content_origin: Vector2F,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl PopupMenuItemView {
    #[allow(clippy::too_many_arguments)]
    fn new(
        index: usize,
        highlight: Rc<RefCell<Option<usize>>>,
        label: String,
        icon: Option<&'static str>,
        reserve_icon_slot: bool,
        selected: bool,
        disabled: bool,
        diff: Option<PopupMenuDiff>,
        description: Option<String>,
        description_wrap: bool,
        shortcut: Option<String>,
        trailing: Option<String>,
        switch: Option<bool>,
        chevron: bool,
        label_size: f32,
        submenu: bool,
        header: bool,
        selected_color: ColorToken,
        max_width: f32,
        corner_radius: f32,
        height: f32,
        label_size_style: f32,
        description_size: f32,
        hover_fill: Option<ColorToken>,
        icon_size: f32,
        style: PopupMenuStyle,
        submenu_index: Option<Rc<RefCell<Option<usize>>>>,
        on_select: impl FnMut() + 'static,
    ) -> Self {
        Self {
            index,
            highlight,
            label,
            icon,
            reserve_icon_slot,
            selected,
            disabled,
            diff,
            description,
            description_wrap,
            active: Rc::new(Cell::new(false)),
            shortcut,
            trailing,
            switch,
            chevron,
            submenu,
            header,
            selected_color,
            max_width,
            corner_radius,
            height,
            label_size: label_size_style,
            description_size,
            hover_fill,
            icon_size,
            style,
            submenu_index,
            state: InteractiveState::default(),
            on_select: Some(Rc::new(RefCell::new(on_select))),
            content: None,
            content_width: 0.0,
            content_origin: Vector2F::zero(),
            size: None,
            origin: None,
        }
    }

    fn build_content(&mut self, app: &AppContext, width: f32) {
        if self.content.is_some() && (self.content_width - width).abs() < 0.5 {
            return;
        }
        self.content_width = width;
        // A heading is not a control: the branch menu's project header is
        // primary ink, while a quiet section label ("Recent", "SSH Config") is
        // muted. Neither takes a hover band or a selected stamp.
        if self.header {
            let has_icon_slot = self.icon.is_some() || self.reserve_icon_slot;
            let heading_color = if has_icon_slot {
                ColorToken::Text
            } else {
                ColorToken::Muted
            };
            let mut line = Flex::row()
                .with_main_axis_size(MainAxisSize::Max)
                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                .with_spacing(self.style.content_gap);
            if let Some(icon_name) = self.icon.clone() {
                line = line.with_child(
                    Icon::new(icon_name)
                        .with_size(self.icon_size)
                        .with_theme_color(ColorToken::Muted, app)
                        .finish(),
                );
            } else if self.reserve_icon_slot {
                line = line.with_child(
                    Empty::new()
                        .with_size(vec2f(self.icon_size, self.icon_size))
                        .finish(),
                );
            }
            let size = self.label_size;
            let weight = if has_icon_slot {
                FontWeight::Medium
            } else {
                FontWeight::SemiBold
            };
            line = line.with_child(
                Text::new(self.label.clone())
                    .with_theme_color(heading_color, app)
                    .with_font_size(size)
                    .with_weight(weight)
                    .with_max_lines(1)
                    .finish(),
            );
            self.content = Some(line.finish());
            return;
        }
        let text_color = if self.disabled {
            ColorToken::Muted
        } else if self.selected {
            self.selected_color
        } else {
            ColorToken::Text
        };
        let text = Text::new(self.label.clone())
            .with_theme_color(text_color, app)
            .with_font_size(self.label_size)
            .with_max_lines(1);
        // The row's first line: the glyph, the label, and whatever marks the
        // row's value at its trailing edge (a file's counts, the current
        // item's check). The trailing mark is right-aligned, so every row's
        // label starts on the same pen.
        let mut line = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(self.style.content_gap);
        if let Some(icon_name) = self.icon.clone() {
            let icon = Icon::new(icon_name)
                .with_size(self.icon_size)
                .with_theme_color(ColorToken::Muted, app)
                .finish();
            let icon = if self.description.is_some() {
                crate::elements::Padding::new(
                    icon,
                    crate::elements::EdgeInsets::new(0.0, 8.0, 0.0, 0.0),
                )
                .finish()
            } else {
                icon
            };
            line = line.with_child(icon);
        } else if self.reserve_icon_slot {
            // Iconless rows keep the exact leading slot so their labels stay
            // aligned with iconed rows; selected/hover/disabled all use this
            // same build, so the slot never collapses.
            let slot = Empty::new()
                .with_size(vec2f(self.icon_size, self.icon_size))
                .finish();
            let slot = if self.description.is_some() {
                crate::elements::Padding::new(
                    slot,
                    crate::elements::EdgeInsets::new(0.0, 8.0, 0.0, 0.0),
                )
                .finish()
            } else {
                slot
            };
            line = line.with_child(slot);
        }
        match self.diff {
            // A changed file's row keeps the path on the left and its counts
            // on the right, the two ends of the row's full width.
            Some(diff) => {
                line = line
                    .with_child(Expanded::new(Clipped::new(text.finish()).finish()).finish())
                    .with_child(diff_counts(diff, app));
            }
            None => {
                line = line.with_child(Expanded::new(text.finish()).finish());
            }
        }
        if let Some(shortcut) = self.shortcut.clone() {
            // 424: plain muted text, flush with the row's trailing padding.
            line = line.with_child(
                Text::new(shortcut)
                    .with_font_family(FontFamily::Mono)
                    .with_font_size(11.0)
                    .with_line_height(16.0 / 11.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            );
        }
        if let Some(trailing) = self.trailing.clone() {
            // A state, not a key: the menu's own system face at the label size,
            // in the muted ink, at the trailing edge.
            line = line.with_child(
                Text::new(trailing)
                    .with_font_size(self.label_size)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            );
        }
        // A switch is painted by the row after its content; this box reserves
        // the shared 32x18 track's slot so the label and its state stay clear
        // of it. The row itself is still the press target.
        if self.switch.is_some() {
            line = line.with_child(
                Empty::new()
                    .with_size(vec2f(self.style.switch_width, self.style.switch_height))
                    .finish(),
            );
        }
        // The trailing slot holds at most one glyph: a submenu/stage row's
        // disclosure chevron or the item-in-force check. For a selected row
        // that owns a chevron the check is the default and the chevron takes
        // exactly the same slot while the row is hovered/active (including
        // while its submenu is open), so the row never shows both and never
        // shifts. Non-selected rows keep their chevron.
        let has_chevron = self.submenu || self.chevron;
        if has_chevron || (self.selected && !self.disabled) {
            let indicator = TrailingIndicator {
                selected: self.selected,
                disabled: self.disabled,
                has_chevron,
                active: Rc::clone(&self.active),
                size: self.style.indicator_size,
                check: Icon::new("check")
                    .with_size(self.style.indicator_size)
                    .with_theme_color(ColorToken::Text, app)
                    .finish(),
                chevron: Icon::new("chevron-right")
                    .with_size(self.style.indicator_size)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
                layout_size: None,
                origin: None,
            };
            line = line.with_child(indicator.finish());
        }
        let mut content = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(2.0)
            .with_child(line.finish());
        if let Some(description) = self.description.clone() {
            // A plain row description is one line cut with an ellipsis at the
            // row's own width (the reference menu shows `…`). A wrapped
            // description (the Agent teamwork pane) keeps the full paragraph
            // and folds across as many lines as the card's width needs.
            // The description starts on the label's pen: past the icon and
            // its gap, not at the row's own left padding.
            let indent = if self.icon.is_some() || self.reserve_icon_slot {
                self.icon_size + self.style.content_gap
            } else {
                0.0
            };
            let mut description = Text::new(if self.description_wrap {
                description
            } else {
                ellipsize(
                    &description,
                    self.description_size,
                    FontWeight::Regular,
                    FontFamily::System,
                    (width - indent).max(0.0),
                )
            })
            .with_theme_color(ColorToken::Muted, app)
            .with_font_size(self.description_size);
            if !self.description_wrap {
                description = description.with_max_lines(1);
            }
            content = content.with_child(
                crate::elements::Padding::new(
                    description.finish(),
                    crate::elements::EdgeInsets::new(indent, 0.0, 0.0, 0.0),
                )
                .finish(),
            );
        }
        self.content = Some(content.finish());
    }

    /// The row's own height, measured by the menu's scale.
    fn height(&self) -> f32 {
        self.height
    }
}

/// `text` cut to one line that fits `max_width`, with an ellipsis where it was
/// cut. A description has one row and the panel has a fixed width, so this is
/// what keeps it from folding into the label above it.
fn ellipsize(
    text: &str,
    font_size: f32,
    weight: FontWeight,
    family: FontFamily,
    max_width: f32,
) -> String {
    let ellipsis = advance_width("…", font_size, weight, family, false);
    let mut out = String::new();
    let mut width = 0.0;
    for ch in text.chars() {
        let mut buffer = [0u8; 4];
        let advance = advance_width(
            ch.encode_utf8(&mut buffer),
            font_size,
            weight,
            family,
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

/// The additions and deletions at a changed file row's trailing edge. An empty
/// category is left out, the way the diff control leaves out a zero count.
fn diff_counts(diff: PopupMenuDiff, app: &AppContext) -> Box<dyn Element> {
    let mut row = Flex::row()
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(4.0);
    if diff.added > 0 {
        row = row.with_child(
            Text::new(format!("+{}", diff.added))
                .with_theme_color(ColorToken::Success, app)
                .with_font_size(11.0)
                .with_weight(FontWeight::SemiBold)
                .finish(),
        );
    }
    if diff.removed > 0 {
        row = row.with_child(
            Text::new(format!("-{}", diff.removed))
                .with_theme_color(ColorToken::Error, app)
                .with_font_size(11.0)
                .with_weight(FontWeight::SemiBold)
                .finish(),
        );
    }
    if diff.added == 0 && diff.removed == 0 {
        row = row.with_child(
            Text::new("0")
                .with_theme_color(ColorToken::Muted, app)
                .with_font_size(11.0)
                .finish(),
        );
    }
    row.finish()
}

impl Element for PopupMenuItemView {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = vec2f(constraint.max.x.min(self.max_width), self.height());
        let content_width = (size.x - self.style.row_padding_x * 2.0).max(0.0);
        self.build_content(app, content_width);
        self.size = Some(size);
        let content = self.content.as_mut().unwrap();
        let _ = content.layout(
            SizeConstraint::loose(vec2f(
                content_width,
                (size.y - self.style.content_inset_y).max(0.0),
            )),
            ctx,
            app,
        );
        let content_size = content.size().unwrap_or(Vector2F::zero());
        self.content_origin = vec2f(
            self.style.row_padding_x,
            (size.y - content_size.y).max(0.0) / 2.0,
        );
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let size = self.size.unwrap_or(Vector2F::zero());
        let hit = rectf(origin.x, origin.y, size.x, size.y);
        // The row under the keyboard and the row under the pointer read as the
        // same raised band. It is the selection colour composited half over the
        // panel's own fill — the reference's selected row is only a few luma
        // above the casing, not a full selection step — so the band stays a
        // quiet tint under the label and the trailing check.
        let highlighted = *self.highlight.borrow() == Some(self.index);
        let submenu_open = self
            .submenu_index
            .as_ref()
            .is_some_and(|cell| *cell.borrow() == Some(self.index));
        self.active
            .set(highlighted || ctx.hovered(hit) || submenu_open);
        let bg = if !self.header && (highlighted || ctx.hovered(hit)) && !self.disabled {
            Some(match self.hover_fill {
                Some(token) => app.theme.color(token),
                None => app
                    .theme
                    .color(ColorToken::SurfaceRaised)
                    .mix(&app.theme.color(ColorToken::Selected), 0.5),
            })
        } else {
            None
        };
        if let (Some(color), Some(renderer)) = (bg, ctx.renderer.as_mut()) {
            renderer.fill_rounded_rect(hit, color, self.corner_radius);
        }
        if let Some(content) = self.content.as_mut() {
            content.paint(origin + self.content_origin, ctx, app);
        }
        let switch_hovered = !self.disabled && ctx.hovered(hit);
        if let (Some(checked), Some(renderer)) = (self.switch, ctx.renderer.as_mut()) {
            // A switch on a two-line row (the Agent teamwork pane) sits in the
            // title row at the top right, not centred against the whole
            // description paragraph.
            let switch_y = if self.description.is_some() {
                let title_line = (self.style.label_size * 1.2).max(self.style.switch_height);
                origin.y
                    + self.content_origin.y
                    + (title_line - self.style.switch_height) / 2.0
            } else {
                origin.y + (size.y - self.style.switch_height) / 2.0
            };
            let track = rectf(
                origin.x + size.x - self.style.row_padding_x - self.style.switch_width,
                switch_y,
                self.style.switch_width,
                self.style.switch_height,
            );
            let progress = progress_for(vec2f(track.min_x(), track.min_y()), checked, true);
            paint_round_switch(
                renderer,
                app,
                track,
                checked,
                progress,
                switch_hovered,
                self.disabled,
            );
        }
    }

    fn wants_animation(&self) -> bool {
        let Some(origin) = self.origin else {
            return false;
        };
        let Some(checked) = self.switch else {
            return false;
        };
        let size = self.size.unwrap_or(Vector2F::zero());
        let switch_y = if self.description.is_some() {
            let title_line = (self.style.label_size * 1.2).max(self.style.switch_height);
            origin.y() + self.content_origin.y + (title_line - self.style.switch_height) / 2.0
        } else {
            origin.y() + (size.y - self.style.switch_height) / 2.0
        };
        switch_wants_animation(
            vec2f(
                origin.x() + size.x - self.style.row_padding_x - self.style.switch_width,
                switch_y,
            ),
            checked,
            true,
        )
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
        let bounds = match self.bounds() {
            Some(b) => b,
            None => return false,
        };
        if self.header || self.disabled {
            return false;
        }
        let cb = self.on_select.clone();
        let mut on_select = move || {
            if let Some(cb) = cb.as_ref() {
                (cb.borrow_mut())();
            }
        };
        handle_mouse_event(&mut self.state, event, bounds, ctx, &mut on_select)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elements::{Button, Empty, HoverRow, Text};
    use crate::geometry::vec2f;
    use crate::render::{RenderCommand, Renderer};
    use crate::test_util::render_element;

    /// One frame of the real loop for a menu: lay out, seed the open-menu gate
    /// from the registry (as the root view does), paint, reconcile.
    fn frame(menu: &mut PopupMenu, app: &AppContext, cursor: Option<Vector2F>) {
        menu.layout(
            SizeConstraint::loose(vec2f(400.0, 400.0)),
            &mut LayoutContext::default(),
            app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        if let Some(cursor) = cursor {
            ctx.cursor_position = cursor;
            ctx.cursor_inside = true;
        }
        ctx.open_menu_surfaces = app.open_menus.surfaces();
        app.open_menus.begin_paint();
        menu.paint(vec2f(0.0, 0.0), &mut ctx, app);
        app.open_menus.end_paint();
    }

    fn click_at(menu: &mut PopupMenu, x: f32, y: f32, app: &AppContext) {
        let mut ctx = EventContext::default();
        for event in [
            DispatchedEvent::MouseDown {
                position: vec2f(x, y),
                button: 0,
            },
            DispatchedEvent::MouseUp {
                position: vec2f(x, y),
                button: 0,
            },
        ] {
            menu.dispatch_event(&event, &mut ctx, app);
        }
    }

    fn trigger() -> Box<dyn Element> {
        Empty::new().with_size(vec2f(40.0, 32.0)).finish()
    }

    fn click(menu: &mut PopupMenu, x: f32, y: f32, app: &AppContext) {
        let mut ctx = EventContext::default();
        let down = DispatchedEvent::MouseDown {
            position: vec2f(x, y),
            button: 0,
        };
        let up = DispatchedEvent::MouseUp {
            position: vec2f(x, y),
            button: 0,
        };
        menu.dispatch_event(&down, &mut ctx, app);
        menu.dispatch_event(&up, &mut ctx, app);
    }

    #[test]
    fn opens_on_trigger_click_and_selects_item() {
        let items = vec![
            PopupMenuItem::new("One").with_icon("cpu"),
            PopupMenuItem::new("Two"),
        ];
        let selected = Rc::new(RefCell::new(None));
        let selected_clone = selected.clone();
        let mut menu = PopupMenu::new(trigger(), items)
            .with_position(PopupMenuPosition::Above)
            .with_on_select(move |index| *selected_clone.borrow_mut() = Some(index));
        let app = AppContext::default();

        menu.layout(
            SizeConstraint::loose(vec2f(200.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        menu.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);

        // Click on the trigger opens the menu.
        click(&mut menu, 10.0, 16.0, &app);
        assert!(menu.is_open());

        // The app rebuilds the tree each frame, so layout again to build the panel.
        menu.layout(
            SizeConstraint::loose(vec2f(200.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        menu.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);

        // The panel appears above the trigger (negative y). Click the first
        // item, which sits a few pixels into the panel.
        click(&mut menu, 10.0, -64.0, &app);
        assert!(!menu.is_open());
        assert_eq!(*selected.borrow(), Some(0));
    }

    #[test]
    fn a_trailing_panel_aligns_its_right_edge_with_the_trigger() {
        let items = vec![
            PopupMenuItem::new("A long label"),
            PopupMenuItem::new("Another item"),
        ];
        let app = AppContext::default();
        let mut menu = PopupMenu::new(trigger(), items)
            .with_open(Rc::new(RefCell::new(true)))
            .with_position(PopupMenuPosition::BelowEnd);
        // The trigger is 40 wide and sits at the right end of a 360 wide row,
        // which is the dots button at the pane's right edge.
        menu.layout(
            SizeConstraint::loose(vec2f(360.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let size = menu.panel_size.expect("panel built");
        assert!(size.x > 40.0, "the panel is wider than its trigger");
        assert!(
            (menu.panel_origin.x + size.x - 40.0).abs() < 0.01,
            "the panel's right edge sits on the trigger's: origin {} size {}",
            menu.panel_origin.x,
            size.x
        );
    }

    #[test]
    fn panel_reanchors_and_stays_within_available_width_on_resize() {
        let items = vec![
            PopupMenuItem::new("A long label that wraps"),
            PopupMenuItem::new("Another long item"),
        ];
        let open = Rc::new(RefCell::new(true));
        let mut menu = PopupMenu::new(trigger(), items).with_open(open);
        let app = AppContext::default();

        // Narrow layout: the panel must not overflow the available width.
        menu.layout(
            SizeConstraint::loose(vec2f(120.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let narrow_size = menu.panel_size.expect("panel built");
        assert!(
            narrow_size.x <= 120.0,
            "panel width {} exceeds available width",
            narrow_size.x
        );
        assert!(menu.panel_origin.x >= 0.0);
        assert!(
            menu.panel_origin.x + narrow_size.x <= 120.0,
            "panel overflows available width on narrow layout"
        );

        // Widened layout: the panel re-anchors under the trigger and fits.
        menu.layout(
            SizeConstraint::loose(vec2f(360.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let wide_size = menu.panel_size.expect("panel built");
        assert!(wide_size.x <= POPUP_MAX_WIDTH);
        assert!(
            menu.panel_origin.x + wide_size.x <= 360.0,
            "panel overflows available width after resize"
        );
    }

    /// A menu whose second item carries a tray with a "Make default" button and
    /// whose first item carries none.
    fn menu_with_a_tray(clicked: Rc<RefCell<usize>>) -> (PopupMenu, Rc<RefCell<bool>>) {
        let open = Rc::new(RefCell::new(true));
        let items = vec![PopupMenuItem::new("One"), PopupMenuItem::new("Two")];
        let menu = PopupMenu::new(trigger(), items)
            .with_open(Rc::clone(&open))
            .with_hover_tray(180.0, move |index, _app| {
                (index == 1).then(|| {
                    let clicked = Rc::clone(&clicked);
                    Button::new(Text::new("Make default").finish())
                        .with_on_click(move || *clicked.borrow_mut() = index)
                        .finish()
                })
            });
        (menu, open)
    }

    /// Put the pointer over item `index` and lay the menu out again, so the tray
    /// that pointer calls for is in the tree (hover is read at paint time, one
    /// frame before the tray is built).
    fn hover_item(
        menu: &mut PopupMenu,
        index: usize,
        app: &AppContext,
        width: f32,
        origin: Vector2F,
    ) {
        let cursor = menu
            .row_bounds(index, app)
            .map(|row| vec2f(row.min_x() + 4.0, row.min_y() + 4.0))
            .expect("the panel is laid out, so its rows have bounds");
        let mut paint_ctx = PaintContext::default();
        paint_ctx.cursor_position = cursor;
        paint_ctx.cursor_inside = true;
        menu.paint(origin, &mut paint_ctx, app);
        menu.layout(
            SizeConstraint::loose(vec2f(width, 400.0)),
            &mut LayoutContext::default(),
            app,
        );
        menu.paint(origin, &mut paint_ctx, app);
    }

    fn lay_out_open(menu: &mut PopupMenu, app: &AppContext, width: f32, origin: Vector2F) {
        menu.layout(
            SizeConstraint::loose(vec2f(width, 400.0)),
            &mut LayoutContext::default(),
            app,
        );
        menu.paint(origin, &mut PaintContext::default(), app);
    }

    /// Move the paint-time cursor to `point` and rebuild the tree, the way a
    /// frame with the pointer there does: what the pointer holds open is what
    /// the next layout builds.
    fn move_pointer(
        menu: &mut PopupMenu,
        point: Vector2F,
        app: &AppContext,
        width: f32,
        origin: Vector2F,
    ) {
        let mut paint_ctx = PaintContext::default();
        paint_ctx.cursor_position = point;
        paint_ctx.cursor_inside = true;
        menu.paint(origin, &mut paint_ctx, app);
        menu.layout(
            SizeConstraint::loose(vec2f(width, 400.0)),
            &mut LayoutContext::default(),
            app,
        );
        menu.paint(origin, &mut paint_ctx, app);
    }

    /// A paint-time hover open must request the frame that lays out and paints
    /// the flyout, so a resting pointer still gets its submenu.
    #[test]
    fn hover_opening_a_flyout_schedules_the_layout_frame() {
        let fired = Rc::new(RefCell::new(Vec::new()));
        let (mut menu, _open, submenu, _highlight, _keyboard) =
            menu_with_a_submenu(Rc::clone(&fired));
        let app = AppContext::default();
        let at = vec2f(0.0, 0.0);
        lay_out_open(&mut menu, &app, 600.0, at);
        clear_submenu_relayout();
        let row = menu.row_bounds(1, &app).expect("parent row bounds");
        let point = vec2f(row.min_x() + 8.0, row.min_y() + row.height() / 2.0);
        let mut ctx = PaintContext::default();
        ctx.cursor_position = point;
        ctx.cursor_inside = true;
        menu.paint(at, &mut ctx, &app);
        assert_eq!(*submenu.borrow(), Some(1), "paint-time hover opens the submenu state");
        assert!(
            hover_grace_pending(),
            "the flyout layout frame stays scheduled even with the pointer at rest"
        );
        menu.layout(
            SizeConstraint::loose(vec2f(600.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        assert!(
            !hover_grace_pending(),
            "the next layout fulfils the relayout request and the window can idle"
        );
        assert!(menu.tray.is_some(), "that layout built the flyout");
    }

    #[test]
    fn compact_model_card_uses_five_point_vertical_and_four_point_horizontal_padding() {
        let app = AppContext::default();
        let items = vec![
            PopupMenuItem::new("First"),
            PopupMenuItem::new("Second"),
        ];
        let mut menu = PopupMenu::new(trigger(), items)
            .with_open(Rc::new(RefCell::new(true)))
            .with_style(PopupMenuStyle::compact_model())
            .with_position(PopupMenuPosition::Below);
        let at = vec2f(0.0, 0.0);
        lay_out_open(&mut menu, &app, 600.0, at);
        let panel = menu.panel_bounds().expect("panel bounds");
        let first = menu.row_bounds(0, &app).expect("first row bounds");
        let last = menu.row_bounds(1, &app).expect("last row bounds");
        assert!(
            (first.min_x() - panel.min_x() - 4.0).abs() < 0.01
                && (panel.max_x() - first.max_x() - 4.0).abs() < 0.01,
            "horizontal casing padding stays 4pt: panel {panel:?}, row {first:?}"
        );
        assert!(
            (first.min_y() - panel.min_y() - 5.0).abs() < 0.01,
            "top casing padding is 5pt: panel {panel:?}, row {first:?}"
        );
        assert!(
            (panel.max_y() - last.max_y() - 5.0).abs() < 0.01,
            "bottom casing padding is 5pt: panel {panel:?}, row {last:?}"
        );
    }

    #[test]
    fn hovering_a_row_shows_its_tray_beside_it() {
        let clicked = Rc::new(RefCell::new(usize::MAX));
        let (mut menu, _open) = menu_with_a_tray(Rc::clone(&clicked));
        let app = AppContext::default();
        let at = vec2f(0.0, 0.0);
        lay_out_open(&mut menu, &app, 600.0, at);
        assert!(
            menu.tray.is_none(),
            "no tray before the pointer is over a row"
        );

        hover_item(&mut menu, 1, &app, 600.0, at);
        let tray_size = menu
            .tray
            .as_ref()
            .and_then(|tray| tray.size())
            .expect("the hovered row's tray is laid out");
        let panel = menu.panel_bounds().expect("the panel has bounds");
        let row = menu.row_bounds(1, &app).expect("the hovered row");

        // Beside the panel the row belongs to, one `TRAY_GAP` away, hanging from
        // the row's top edge.
        let tray = menu.tray_bounds().expect("the tray has bounds");
        assert!(
            (tray.min_x() - (panel.max_x() + TRAY_GAP)).abs() < 0.01,
            "the tray sits {TRAY_GAP} px right of the panel (tray at {}, panel ends at {})",
            tray.min_x(),
            panel.max_x()
        );
        assert!(
            !tray.intersects(&panel),
            "and does not overlap the panel it belongs to"
        );
        assert!(
            (tray.min_y() - row.min_y()).abs() < 0.01,
            "the tray hangs from the hovered row's top edge (tray {}, row {})",
            tray.min_y(),
            row.min_y()
        );
        assert!(tray_size.x > 0.0 && tray_size.y > 0.0);

        // An item whose builder returns `None` shows no tray.
        hover_item(&mut menu, 0, &app, 600.0, at);
        assert!(
            menu.tray.is_none(),
            "the first item carries no tray, so none is drawn for it"
        );
    }

    /// The tray is four points past the panel, so the pointer crosses a gap to
    /// reach it: the row stays hovered while the pointer is in that gap, and
    /// the tray survives the crossing.
    #[test]
    fn the_pointer_can_cross_from_the_row_to_its_tray() {
        let clicked = Rc::new(RefCell::new(usize::MAX));
        let (mut menu, _open) = menu_with_a_tray(Rc::clone(&clicked));
        let app = AppContext::default();
        let at = vec2f(0.0, 0.0);
        lay_out_open(&mut menu, &app, 600.0, at);
        hover_item(&mut menu, 1, &app, 600.0, at);

        let row = menu.row_bounds(1, &app).expect("the hovered row");
        let tray = menu.tray_bounds().expect("the tray beside it");
        assert!(
            tray.min_x() > row.max_x(),
            "the tray sits to the right of its row: {tray:?} after {row:?}"
        );

        // In the gap, level with the row: still the row's tray.
        let gap = vec2f(
            (row.max_x() + tray.min_x()) / 2.0,
            row.min_y() + POPUP_ITEM_HEIGHT / 2.0,
        );
        move_pointer(&mut menu, gap, &app, 600.0, at);
        assert_eq!(
            *menu.hover_index.borrow(),
            Some(1),
            "the row stays hovered while the pointer crosses the gap"
        );
        assert!(
            menu.tray.is_some(),
            "and its tray is still drawn on the next frame"
        );

        // Onto the tray's own top-left: the pointer over the tray keeps it.
        let on_tray = vec2f(tray.min_x() + 4.0, tray.min_y() + 4.0);
        move_pointer(&mut menu, on_tray, &app, 600.0, at);
        assert!(
            menu.tray.is_some(),
            "the tray stays while the pointer is on it"
        );

        // Away from both: the tray closes.
        move_pointer(&mut menu, vec2f(0.0, 380.0), &app, 600.0, at);
        assert_eq!(*menu.hover_index.borrow(), None, "the row is left");
        assert!(menu.tray.is_none(), "and the tray goes with it");
    }

    /// A menu whose second row has a Split-style flyout; the first leaf row and
    /// the flyout's rows record what ran.
    fn menu_with_a_submenu(
        fired: Rc<RefCell<Vec<String>>>,
    ) -> (
        PopupMenu,
        Rc<RefCell<bool>>,
        Rc<RefCell<Option<usize>>>,
        Rc<RefCell<usize>>,
        Rc<std::cell::Cell<bool>>,
    ) {
        let open = Rc::new(RefCell::new(true));
        let submenu = Rc::new(RefCell::new(None));
        let highlight = Rc::new(RefCell::new(0));
        let keyboard = Rc::new(std::cell::Cell::new(false));
        let run = |label: &'static str, fired: Rc<RefCell<Vec<String>>>| {
            PopupMenuItem::new(label).with_on_select(move || {
                fired.borrow_mut().push(label.to_string());
            })
        };
        let items = vec![
            PopupMenuItem::new("One"),
            PopupMenuItem::new("Split").with_children(vec![
                run("Split right", Rc::clone(&fired)),
                run("Split down", Rc::clone(&fired)),
            ]),
        ];
        let menu = PopupMenu::new(trigger(), items)
            .with_open(Rc::clone(&open))
            .with_submenu_state(
                Rc::clone(&submenu),
                Rc::clone(&highlight),
                Rc::clone(&keyboard),
            );
        (menu, open, submenu, highlight, keyboard)
    }

    #[test]
    fn hovering_a_submenu_row_opens_its_flyout_and_a_row_click_runs_it() {
        let fired = Rc::new(RefCell::new(Vec::new()));
        let (mut menu, open, submenu, _highlight, _keyboard) =
            menu_with_a_submenu(Rc::clone(&fired));
        let app = AppContext::default();
        let at = vec2f(0.0, 0.0);
        lay_out_open(&mut menu, &app, 600.0, at);
        assert!(menu.tray.is_none(), "no flyout before the pointer");
        hover_item(&mut menu, 1, &app, 600.0, at);
        assert_eq!(*submenu.borrow(), Some(1), "hover opens the flyout");
        let tray = menu.tray_bounds().expect("the flyout has bounds");

        let mut ctx = EventContext::default();
        let pos = vec2f(tray.min_x() + 8.0, tray.min_y() + 8.0);
        let down = DispatchedEvent::MouseDown {
            position: pos,
            button: 0,
        };
        let up = DispatchedEvent::MouseUp {
            position: pos,
            button: 0,
        };
        let _ = menu.dispatch_event(&down, &mut ctx, &app);
        let _ = menu.dispatch_event(&up, &mut ctx, &app);
        assert_eq!(
            *fired.borrow(),
            vec!["Split right".to_string()],
            "the flyout row ran its real action"
        );
        assert!(!*open.borrow(), "selecting a flyout row closes the menu");
    }

    #[test]
    fn keyboard_right_opens_the_flyout_and_escape_closes_it_first() {
        let fired = Rc::new(RefCell::new(Vec::new()));
        let (mut menu, open, submenu, highlight, _keyboard) =
            menu_with_a_submenu(Rc::clone(&fired));
        let app = AppContext::default();
        let at = vec2f(0.0, 0.0);
        lay_out_open(&mut menu, &app, 600.0, at);
        *menu.highlight_index.borrow_mut() = Some(1);

        let mut ctx = EventContext::default();
        let mut press = |menu: &mut PopupMenu, key: &str| {
            let _ = menu.dispatch_event(
                &DispatchedEvent::KeyDown {
                    key: key.to_string(),
                    modifiers: Default::default(),
                },
                &mut ctx,
                &app,
            );
        };
        press(&mut menu, "ArrowRight");
        assert_eq!(*submenu.borrow(), Some(1), "Right opens the flyout");
        assert!(*open.borrow(), "the parent menu stays open");
        // Down moves inside; Enter runs the second row.
        press(&mut menu, "ArrowDown");
        assert_eq!(*highlight.borrow(), 1);
        press(&mut menu, "Enter");
        assert_eq!(*fired.borrow(), vec!["Split down".to_string()]);
        assert!(!*open.borrow());

        // Escape closes the flyout first, then the menu.
        let fired = Rc::new(RefCell::new(Vec::new()));
        let (mut menu, open, submenu, _highlight, _keyboard) = menu_with_a_submenu(fired);
        lay_out_open(&mut menu, &app, 600.0, at);
        *menu.highlight_index.borrow_mut() = Some(1);
        press(&mut menu, "ArrowRight");
        assert_eq!(*submenu.borrow(), Some(1));
        press(&mut menu, "Escape");
        assert_eq!(*submenu.borrow(), None, "Escape closes the flyout");
        assert!(*open.borrow(), "the first Escape leaves the menu open");
        press(&mut menu, "Escape");
        assert!(!*open.borrow(), "the second Escape closes the menu");
    }

    #[test]
    fn a_submenu_flyout_flips_left_when_it_would_leave_the_window() {
        let app = AppContext::default();
        let width = 420.0;
        let fired = Rc::new(RefCell::new(Vec::new()));
        let (mut menu, _open, _submenu, _highlight, _keyboard) = menu_with_a_submenu(fired);
        // A trailing menu at the right edge: its flyout cannot fit rightwards.
        let mut menu = menu.with_position(PopupMenuPosition::BelowEnd);
        let at = vec2f(width - 30.0, 0.0);
        lay_out_open(&mut menu, &app, width, at);
        hover_item(&mut menu, 1, &app, width, at);
        let tray = menu.tray_bounds().expect("the flyout");
        let panel_right = menu.origin.expect("origin").x()
            + menu.panel_origin.x
            + menu.panel_size.expect("panel").x;
        assert!(
            tray.max_x() <= panel_right + 1.0,
            "the flyout flipped to the left of the parent panel: {tray:?} vs {panel_right}"
        );
        let panel = menu.panel_bounds().expect("the parent panel");
        assert!(
            (tray.max_x() - panel.min_x()).abs() < 0.01,
            "the flipped flyout still shares the parent's edge: tray {tray:?}, panel {panel:?}"
        );
    }

    /// The flyout's casing touches the parent panel's casing: no gutter for the
    /// pointer to fall through, and no visible seam.
    #[test]
    fn a_submenu_flyout_shares_the_parent_panels_edge() {
        let fired = Rc::new(RefCell::new(Vec::new()));
        let (mut menu, _open, submenu, _highlight, _keyboard) =
            menu_with_a_submenu(Rc::clone(&fired));
        let app = AppContext::default();
        let at = vec2f(0.0, 0.0);
        lay_out_open(&mut menu, &app, 900.0, at);
        hover_item(&mut menu, 1, &app, 900.0, at);
        assert_eq!(*submenu.borrow(), Some(1), "the flyout is open");
        let panel = menu.panel_bounds().expect("the parent panel");
        let tray = menu.tray_bounds().expect("the flyout");
        assert!(
            (tray.min_x() - panel.max_x()).abs() < 0.01,
            "the flyout opens flush against the parent's right edge: tray {tray:?}, panel {panel:?}"
        );
    }

    /// The pointer can leave the parent row, cross the parent casing's own
    /// padding and enter the flyout without the grace timer closing it; once
    /// inside it stays past the grace window.
    #[test]
    fn the_pointer_can_cross_from_a_parent_row_into_its_flyout() {
        let fired = Rc::new(RefCell::new(Vec::new()));
        let (mut menu, _open, submenu, _highlight, _keyboard) =
            menu_with_a_submenu(Rc::clone(&fired));
        let app = AppContext::default();
        let at = vec2f(0.0, 0.0);
        lay_out_open(&mut menu, &app, 900.0, at);
        hover_item(&mut menu, 1, &app, 900.0, at);
        assert_eq!(*submenu.borrow(), Some(1));

        let row = menu.row_bounds(1, &app).expect("the parent row");
        let tray = menu.tray_bounds().expect("the flyout");
        let crossing = vec2f(
            (row.max_x() + tray.min_x()) / 2.0,
            row.min_y() + row.height() / 2.0,
        );
        move_pointer(&mut menu, crossing, &app, 900.0, at);
        assert_eq!(
            *submenu.borrow(),
            Some(1),
            "the flyout survives the pointer crossing its shared edge"
        );
        assert!(menu.tray.is_some(), "and is still drawn");

        let inside = vec2f(tray.min_x() + 8.0, tray.min_y() + 8.0);
        move_pointer(&mut menu, inside, &app, 900.0, at);
        std::thread::sleep(SUBMENU_GRACE * 2);
        move_pointer(&mut menu, inside, &app, 900.0, at);
        assert_eq!(
            *submenu.borrow(),
            Some(1),
            "once the pointer is inside, the flyout stays up past the grace window"
        );
    }

    /// Moving onto a different parent row keeps the current flyout through the
    /// grace window (no flicker), then swaps to the new row's flyout.
    #[test]
    fn another_parent_row_replaces_the_flyout_after_the_grace_delay() {
        let app = AppContext::default();
        let open = Rc::new(RefCell::new(true));
        let submenu = Rc::new(RefCell::new(None));
        let highlight = Rc::new(RefCell::new(0));
        let keyboard = Rc::new(Cell::new(false));
        let items = vec![
            PopupMenuItem::new("Edit").with_children(vec![PopupMenuItem::new("Edit one")]),
            PopupMenuItem::new("Split").with_children(vec![PopupMenuItem::new("Split right")]),
        ];
        let mut menu = PopupMenu::new(trigger(), items)
            .with_open(open)
            .with_submenu_state(
                Rc::clone(&submenu),
                Rc::clone(&highlight),
                Rc::clone(&keyboard),
            );
        let at = vec2f(0.0, 0.0);
        lay_out_open(&mut menu, &app, 600.0, at);
        hover_item(&mut menu, 1, &app, 600.0, at);
        assert_eq!(*submenu.borrow(), Some(1));

        let first = menu.row_bounds(0, &app).expect("the first parent row");
        let on_first = vec2f(first.min_x() + 8.0, first.min_y() + first.height() / 2.0);
        move_pointer(&mut menu, on_first, &app, 600.0, at);
        assert_eq!(
            *submenu.borrow(),
            Some(1),
            "the old flyout stays through the grace delay"
        );

        std::thread::sleep(SUBMENU_GRACE * 2);
        move_pointer(&mut menu, on_first, &app, 600.0, at);
        assert_eq!(
            *submenu.borrow(),
            Some(0),
            "after the grace delay the new parent's flyout replaces the old one"
        );
    }

    /// Leaving both menus starts the same grace timer; after it, the flyout
    /// closes. A click outside both while it is open dismisses the menu at once.
    #[test]
    fn leaving_both_menus_closes_the_flyout_after_the_grace_delay() {
        let fired = Rc::new(RefCell::new(Vec::new()));
        let (mut menu, open, submenu, _highlight, _keyboard) =
            menu_with_a_submenu(Rc::clone(&fired));
        let app = AppContext::default();
        let at = vec2f(0.0, 0.0);
        lay_out_open(&mut menu, &app, 600.0, at);
        hover_item(&mut menu, 1, &app, 600.0, at);
        assert_eq!(*submenu.borrow(), Some(1));

        let outside = vec2f(5.0, 380.0);
        move_pointer(&mut menu, outside, &app, 600.0, at);
        assert_eq!(
            *submenu.borrow(),
            Some(1),
            "leaving both menus does not close the flyout on the first frame"
        );
        std::thread::sleep(SUBMENU_GRACE * 2);
        move_pointer(&mut menu, outside, &app, 600.0, at);
        assert_eq!(
            *submenu.borrow(),
            None,
            "the flyout closes once the grace window has passed"
        );
        assert!(*open.borrow(), "the parent menu is still open");

        // An outside click dismisses the menu (and its flyout) immediately.
        hover_item(&mut menu, 1, &app, 600.0, at);
        assert_eq!(*submenu.borrow(), Some(1));
        click_at(&mut menu, 5.0, 380.0, &app);
        assert!(!*open.borrow(), "an outside click closes the parent menu");
    }

    #[test]
    fn a_tray_click_fires_its_own_button_and_keeps_the_menu_open() {
        let clicked = Rc::new(RefCell::new(usize::MAX));
        let (mut menu, open) = menu_with_a_tray(Rc::clone(&clicked));
        let app = AppContext::default();
        let at = vec2f(0.0, 0.0);
        lay_out_open(&mut menu, &app, 600.0, at);
        hover_item(&mut menu, 1, &app, 600.0, at);

        // Press on the tray's button, rebuild the tree the way a redraw does
        // (the pointer is still on the tray, which is what keeps it in the tree)
        // and release on it.
        let mut ctx = EventContext::default();
        let mut press_and_release = |menu: &mut PopupMenu| {
            let tray = menu.tray_bounds().expect("the tray has bounds");
            let pos = vec2f(tray.min_x() + 8.0, tray.min_y() + 8.0);
            let down = DispatchedEvent::MouseDown {
                position: pos,
                button: 0,
            };
            let up = DispatchedEvent::MouseUp {
                position: pos,
                button: 0,
            };
            let _ = menu.dispatch_event(&down, &mut ctx, &app);
            let _ = menu.dispatch_event(&up, &mut ctx, &app);
        };
        press_and_release(&mut menu);
        assert_eq!(*clicked.borrow(), 1, "the tray's own button took the click");
        assert!(*open.borrow(), "a click on the tray keeps the menu open");

        // The rows still select, and selecting one still closes the menu.
        let row = menu.row_bounds(0, &app).expect("row zero");
        click(&mut menu, row.min_x() + 4.0, row.min_y() + 4.0, &app);
        assert_eq!(
            *clicked.borrow(),
            1,
            "a click on the row is not the tray's button"
        );
        assert!(!*open.borrow(), "selecting a row closes the menu");
    }

    #[test]
    fn a_tray_that_would_leave_the_window_renders_to_the_left() {
        let app = AppContext::default();
        let width = 600.0;
        // A trailing menu at the window's right edge (the topbar's "▾" control):
        // its panel opens leftwards from the trigger, so a tray to the panel's
        // right would leave the window.
        let at = vec2f(width - 40.0, 0.0);
        let open = Rc::new(RefCell::new(true));
        let items = vec![PopupMenuItem::new("One"), PopupMenuItem::new("Two")];
        let mut menu = PopupMenu::new(trigger(), items)
            .with_open(open)
            .with_position(PopupMenuPosition::BelowEnd)
            .with_hover_tray(180.0, move |index, _app| {
                (index == 1).then(|| Button::new(Text::new("Make default").finish()).finish())
            });
        lay_out_open(&mut menu, &app, width, at);
        hover_item(&mut menu, 1, &app, width, at);

        let tray = menu.tray_bounds().expect("the tray has bounds");
        let panel = menu.panel_bounds().expect("the panel has bounds");
        assert!(
            tray.max_x() <= panel.min_x(),
            "the tray renders left of the panel when it does not fit on the right: \
             tray {}..{}, panel starts at {}",
            tray.min_x(),
            tray.max_x(),
            panel.min_x()
        );
        assert!(
            tray.min_x() >= 0.0 && tray.max_x() <= width,
            "and stays inside the window: {}..{}",
            tray.min_x(),
            tray.max_x()
        );
    }

    #[test]
    fn the_tray_survives_the_per_frame_rebuild_through_the_shared_hover_cell() {
        // The app builds a new element tree every frame, so the row under the
        // pointer cannot live in the menu element: it is an app-owned cell,
        // written at paint and read by the next frame's layout.
        let hover: Rc<RefCell<Option<usize>>> = Rc::new(RefCell::new(None));
        let app = AppContext::default();
        let build = |hover: &Rc<RefCell<Option<usize>>>| {
            PopupMenu::new(
                trigger(),
                vec![PopupMenuItem::new("One"), PopupMenuItem::new("Two")],
            )
            .with_open(Rc::new(RefCell::new(true)))
            .with_hover_index(Rc::clone(hover))
            .with_hover_tray(180.0, |index, _app| {
                (index == 1).then(|| Button::new(Text::new("Make default").finish()).finish())
            })
        };

        // This frame: the pointer is over the second row, which painting records.
        let mut frame = build(&hover);
        lay_out_open(&mut frame, &app, 600.0, vec2f(0.0, 0.0));
        let row = frame.row_bounds(1, &app).expect("row one");
        let mut paint_ctx = PaintContext::default();
        paint_ctx.cursor_position = vec2f(row.min_x() + 4.0, row.min_y() + 4.0);
        paint_ctx.cursor_inside = true;
        frame.paint(vec2f(0.0, 0.0), &mut paint_ctx, &app);
        assert_eq!(
            *hover.borrow(),
            Some(1),
            "the frame records the hovered row"
        );
        drop(frame);

        // The next frame is a brand-new menu; the shared cell carries the hover.
        let mut next_frame = build(&hover);
        next_frame.layout(
            SizeConstraint::loose(vec2f(600.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        assert!(
            next_frame.tray.is_some(),
            "the rebuilt menu still draws the tray for the row under the pointer"
        );
    }

    /// The height of a tray capped at [`MENU_MAX_VISIBLE_ROWS`] rows.
    fn cap_height() -> f32 {
        let rows = MENU_MAX_VISIBLE_ROWS as f32;
        rows * POPUP_ITEM_HEIGHT + (rows - 1.0) * POPUP_ITEM_SPACING
    }

    /// A capped tray of `count` directory rows, the way the rich input's
    /// working-directory menu asks for one. `highlighted` is the row the app
    /// marks as the one the keyboard is on.
    fn directory_menu(count: usize, highlighted: Option<usize>, scroll: &PanelScroll) -> PopupMenu {
        let items = (0..count)
            .map(|i| {
                let item = PopupMenuItem::new(format!("dir-{i:02}"));
                if highlighted == Some(i) {
                    item.selected()
                } else {
                    item
                }
            })
            .collect();
        let mut menu = PopupMenu::new(trigger(), items)
            .with_open(Rc::new(RefCell::new(true)))
            .with_max_visible_rows(MENU_MAX_VISIBLE_ROWS)
            .with_panel_scroll(scroll.clone());
        if let Some(index) = highlighted {
            menu = menu.with_highlight_index(Rc::new(RefCell::new(Some(index))));
        }
        menu
    }

    /// A directory with more entries than the cap draws a window of the cap's
    /// height, clutched to its rows, instead of a panel taller than the pane.
    #[test]
    fn a_directory_with_more_rows_than_the_cap_draws_a_window_of_the_cap() {
        use crate::render::RenderCommand;
        use crate::test_util::render_element;

        let app = AppContext::default();
        let size = vec2f(600.0, 700.0);
        let mut menu = directory_menu(20, Some(0), &PanelScroll::new());
        let _ = menu.layout(
            SizeConstraint::loose(size),
            &mut LayoutContext::default(),
            &app,
        );
        menu.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);

        let panel = menu.panel_size.expect("the panel is built");
        let expected = cap_height() + POPUP_PANEL_PADDING * 2.0;
        assert!(
            (panel.y - expected).abs() < 0.01,
            "twenty rows are drawn in an eight-row window: panel {} px, expected {expected}",
            panel.y
        );
        let shown: Vec<usize> = (0..20)
            .filter(|i| menu.row_bounds(*i, &app).is_some())
            .collect();
        assert_eq!(
            shown,
            (0..MENU_MAX_VISIBLE_ROWS).collect::<Vec<usize>>(),
            "only the rows inside the window have bounds"
        );

        let mut element = directory_menu(20, Some(0), &PanelScroll::new()).finish();
        let commands = render_element(&mut element, size, &app);
        assert!(
            commands
                .iter()
                .any(|c| matches!(c, RenderCommand::ClipRect { .. })),
            "and the window clips the rows it cannot show: {commands:?}"
        );
    }

    /// A wheel over the tray moves its rows, and the offset is the app's cell,
    /// so the next frame's rebuild does not throw it away.
    #[test]
    fn a_wheel_over_the_tray_scrolls_its_rows() {
        let app = AppContext::default();
        let size = vec2f(600.0, 700.0);
        let scroll = PanelScroll::new();
        let state = scroll.state();
        let mut menu = directory_menu(20, Some(0), &scroll);
        let _ = menu.layout(
            SizeConstraint::loose(size),
            &mut LayoutContext::default(),
            &app,
        );

        // A wheel carries no position to hit-test with, so the region that was
        // under the pointer at the last paint takes it: paint with the pointer
        // over the panel's rows.
        menu.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);
        let panel = menu.panel_bounds().expect("the panel has bounds");
        let mut paint_ctx = PaintContext::default();
        paint_ctx.cursor_position = vec2f(panel.min_x() + 10.0, panel.min_y() + 10.0);
        paint_ctx.cursor_inside = true;
        menu.paint(vec2f(0.0, 0.0), &mut paint_ctx, &app);

        let row = menu
            .row_bounds(3, &app)
            .expect("row three is in the window");
        let mut ctx = EventContext::default();
        assert!(
            menu.dispatch_event(&DispatchedEvent::scroll(vec2f(0.0, -40.0)), &mut ctx, &app),
            "the tray takes the wheel over its rows"
        );
        assert_eq!(
            state.borrow().offset(),
            40.0,
            "the content moved up by 40 px"
        );

        // The rows are drawn shifted by the offset they moved, and the ones
        // that left the window are no longer in it.
        menu.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);
        let moved = menu
            .row_bounds(3, &app)
            .expect("row three is still in the window");
        assert!(
            (row.min_y() - moved.min_y() - 40.0).abs() < 0.01,
            "the rows shifted by the offset: {} -> {}",
            row.min_y(),
            moved.min_y()
        );
        assert!(
            menu.row_bounds(0, &app).is_none(),
            "and the first row scrolled out of the window"
        );

        // The app rebuilds the tree every frame, and the highlighted row has not
        // moved, so the wheel's offset is kept rather than scrolled back.
        let mut next_frame = directory_menu(20, Some(0), &scroll);
        let _ = next_frame.layout(
            SizeConstraint::loose(size),
            &mut LayoutContext::default(),
            &app,
        );
        assert_eq!(
            state.borrow().offset(),
            40.0,
            "the next frame keeps the wheel's offset"
        );
    }

    /// The keyboard half: a highlight moved below the window is brought into it,
    /// and moving it back up brings the earlier row back.
    #[test]
    fn moving_the_highlight_below_the_window_brings_it_into_view() {
        let app = AppContext::default();
        let size = vec2f(600.0, 700.0);
        let scroll = PanelScroll::new();
        let state = scroll.state();
        let mut menu = directory_menu(20, Some(0), &scroll);
        let _ = menu.layout(
            SizeConstraint::loose(size),
            &mut LayoutContext::default(),
            &app,
        );
        assert_eq!(
            state.borrow().offset(),
            0.0,
            "the first row opens at the top"
        );

        // The app moves its highlight down the list and rebuilds the tree, the
        // way a host that answered ArrowDown does.
        let mut menu = directory_menu(20, Some(15), &scroll);
        let _ = menu.layout(
            SizeConstraint::loose(size),
            &mut LayoutContext::default(),
            &app,
        );
        let (offset, viewport) = {
            let state = state.borrow();
            (state.offset(), state.viewport())
        };
        assert_eq!(viewport, cap_height(), "the window is the cap's height");
        let top = 15.0 * (POPUP_ITEM_HEIGHT + POPUP_ITEM_SPACING);
        assert!(offset > 0.0, "the window moved down to reach the row");
        assert!(
            offset <= top && offset + viewport >= top + POPUP_ITEM_HEIGHT,
            "and holds the whole highlighted row: offset {offset}, window {viewport}, row at {top}"
        );

        // Moving back up brings the earlier row into the window again.
        let mut menu = directory_menu(20, Some(2), &scroll);
        let _ = menu.layout(
            SizeConstraint::loose(size),
            &mut LayoutContext::default(),
            &app,
        );
        let (offset, viewport) = {
            let state = state.borrow();
            (state.offset(), state.viewport())
        };
        let top = 2.0 * (POPUP_ITEM_HEIGHT + POPUP_ITEM_SPACING);
        assert!(
            offset <= top && offset + viewport >= top + POPUP_ITEM_HEIGHT,
            "row two is inside the window: offset {offset}, window {viewport}"
        );
    }

    /// Send one key to a laid-out menu; the app supplies the default (no)
    /// modifiers.
    fn press(menu: &mut PopupMenu, key: &str, app: &AppContext) -> bool {
        let mut ctx = EventContext::default();
        menu.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: key.to_string(),
                modifiers: Default::default(),
            },
            &mut ctx,
            app,
        )
    }

    /// An open menu highlights nothing; the first Down starts on the first
    /// enabled row, and the keys move that highlight through enabled rows only.
    #[test]
    fn arrow_keys_move_the_highlight_through_enabled_rows() {
        let highlight: Rc<RefCell<Option<usize>>> = Rc::new(RefCell::new(None));
        let items = vec![
            PopupMenuItem::new("One"),
            PopupMenuItem::new("Two").disabled(),
            PopupMenuItem::new("Three").selected(),
        ];
        let mut menu = PopupMenu::new(trigger(), items)
            .with_open(Rc::new(RefCell::new(true)))
            .with_highlight_index(Rc::clone(&highlight));
        let app = AppContext::default();
        lay_out_open(&mut menu, &app, 600.0, vec2f(0.0, 0.0));

        assert_eq!(
            *highlight.borrow(),
            None,
            "an open menu starts with no highlighted row"
        );

        assert!(press(&mut menu, "ArrowDown", &app));
        assert_eq!(
            *highlight.borrow(),
            Some(0),
            "the first Down starts on the first enabled row"
        );
        assert!(press(&mut menu, "ArrowUp", &app));
        assert_eq!(
            *highlight.borrow(),
            Some(2),
            "Up wraps back over the disabled row"
        );
    }

    /// Enter selects the highlighted row and closes the menu; a rebuild after
    /// the close resets the app's highlight to `None`.
    #[test]
    fn enter_selects_the_highlighted_row_and_closes_the_menu() {
        let highlight: Rc<RefCell<Option<usize>>> = Rc::new(RefCell::new(None));
        let open = Rc::new(RefCell::new(true));
        let picked = Rc::new(RefCell::new(None));
        let click = Rc::clone(&picked);
        let items = vec![PopupMenuItem::new("One"), PopupMenuItem::new("Two")];
        let mut menu = PopupMenu::new(trigger(), items)
            .with_open(Rc::clone(&open))
            .with_highlight_index(Rc::clone(&highlight))
            .with_on_select(move |index| *click.borrow_mut() = Some(index));
        let app = AppContext::default();
        lay_out_open(&mut menu, &app, 600.0, vec2f(0.0, 0.0));

        assert!(press(&mut menu, "ArrowDown", &app));
        assert_eq!(*highlight.borrow(), Some(0), "the first Down starts at row zero");
        assert!(press(&mut menu, "ArrowDown", &app));
        assert_eq!(*highlight.borrow(), Some(1));
        assert!(press(&mut menu, "Enter", &app));
        assert_eq!(*picked.borrow(), Some(1), "Enter takes the highlighted row");
        assert!(!*open.borrow(), "and closes the menu");

        let _ = menu.layout(
            SizeConstraint::loose(vec2f(600.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        assert_eq!(
            *highlight.borrow(),
            None,
            "the closed menu resets the shared highlight"
        );
    }

    /// Escape closes through `on_close`, and Enter on a disabled row selects
    /// nothing.
    #[test]
    fn escape_closes_through_on_close_and_disabled_rows_are_not_selected() {
        let highlight: Rc<RefCell<Option<usize>>> = Rc::new(RefCell::new(None));
        let open = Rc::new(RefCell::new(true));
        let closed = Rc::new(RefCell::new(false));
        let on_close = Rc::clone(&closed);
        let picked = Rc::new(RefCell::new(None));
        let click = Rc::clone(&picked);
        let items = vec![
            PopupMenuItem::new("One").disabled(),
            PopupMenuItem::new("Two"),
        ];
        let mut menu = PopupMenu::new(trigger(), items)
            .with_open(Rc::clone(&open))
            .with_highlight_index(Rc::clone(&highlight))
            .with_on_select(move |index| *click.borrow_mut() = Some(index))
            .with_on_close(move || *on_close.borrow_mut() = true);
        let app = AppContext::default();
        lay_out_open(&mut menu, &app, 600.0, vec2f(0.0, 0.0));

        // No row is highlighted on open; Enter with nothing highlighted
        // neither selects nor closes.
        assert_eq!(*highlight.borrow(), None);
        assert!(press(&mut menu, "Enter", &app));
        assert_eq!(*picked.borrow(), None);
        assert!(*open.borrow());

        assert!(press(&mut menu, "Escape", &app));
        assert!(!*open.borrow(), "Escape closes the menu");
        assert!(*closed.borrow(), "and reports the close through on_close");
    }

    /// A closed menu consumes no keys, so the surface behind it keeps them.
    #[test]
    fn a_closed_menu_consumes_no_keys() {
        let highlight: Rc<RefCell<Option<usize>>> = Rc::new(RefCell::new(Some(1)));
        let closed = Rc::new(RefCell::new(false));
        let on_close = Rc::clone(&closed);
        let items = vec![PopupMenuItem::new("One"), PopupMenuItem::new("Two")];
        let mut menu = PopupMenu::new(trigger(), items)
            .with_open(Rc::new(RefCell::new(false)))
            .with_highlight_index(Rc::clone(&highlight))
            .with_on_close(move || *on_close.borrow_mut() = true);
        let app = AppContext::default();
        lay_out_open(&mut menu, &app, 600.0, vec2f(0.0, 0.0));

        for key in ["ArrowDown", "ArrowUp", "Enter", "Escape"] {
            assert!(
                !press(&mut menu, key, &app),
                "{key} is not the closed menu's to take"
            );
        }
        assert!(!*closed.borrow());
        assert_eq!(
            *highlight.borrow(),
            None,
            "a closed menu holds no highlight"
        );
    }

    /// The panel is a casing: its rows sit one padding inside it, they are
    /// rounded by their own (smaller) radius, and the selected row carries the
    /// trailing check. The environment menu's second line is drawn under the
    /// label.
    #[test]
    fn the_panel_is_a_casing_around_rounded_rows() {
        let items = vec![
            PopupMenuItem::new("This Computer").selected(),
            PopupMenuItem::new("Remote")
                .with_icon("cloud")
                .with_description("Clones this repo in a cloud environment…"),
        ];
        let mut menu = PopupMenu::new(trigger(), items).with_open(Rc::new(RefCell::new(true)));
        let app = AppContext::default();
        let at = vec2f(30.0, 40.0);
        lay_out_open(&mut menu, &app, 600.0, at);

        let panel = menu.panel_bounds().expect("the panel has bounds");
        let row = menu.row_bounds(0, &app).expect("the first row");
        assert!(
            (row.min_x() - panel.min_x() - POPUP_PANEL_PADDING).abs() < 0.01,
            "the row is inset by the casing padding ({row:?} in {panel:?})"
        );
        assert!(
            (panel.max_x() - row.max_x() - POPUP_PANEL_PADDING).abs() < 0.01,
            "on both sides ({row:?} in {panel:?})"
        );

        let mut element = menu.finish();
        let commands = render_element(&mut element, vec2f(600.0, 400.0), &app);
        // The casing is the 12pt panel and the rows are 6pt controls inside it.
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::StrokeRect { corner_radius, .. }
                    if (*corner_radius - POPUP_PANEL_RADIUS).abs() < 0.01
            )),
            "the panel is drawn at the menu casing radius: {commands:?}"
        );
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { name, size, .. } if name == "check" && (*size - 14.0).abs() < 0.01
            )),
            "the selected row is stamped with the trailing check: {commands:?}"
        );
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawText { text, font_size, .. }
                    if text.starts_with("Clones this repo")
                        && text.ends_with('…')
                        && (*font_size - POPUP_ITEM_DESCRIPTION_SIZE).abs() < 0.01
            )),
            "the description line is one ellipsized line under the label: {commands:?}"
        );
    }
    #[test]
    fn reserved_icon_slot_keeps_iconless_labels_aligned_across_selected_disabled_and_hover() {
        let items = vec![
            PopupMenuItem::new("Iconed").with_icon("cloud"),
            PopupMenuItem::new("Iconless").with_icon_slot(),
            PopupMenuItem::new("Selected empty")
                .with_icon_slot()
                .selected(),
            PopupMenuItem::new("Disabled empty")
                .with_icon_slot()
                .disabled(),
        ];
        let mut menu =
            PopupMenu::new(trigger(), items).with_open(Rc::new(RefCell::new(true)));
        let app = AppContext::default();
        let at = vec2f(30.0, 40.0);
        lay_out_open(&mut menu, &app, 600.0, at);
        let row = menu.row_bounds(1, &app).expect("the iconless row bounds");
        let mut element = menu.finish();
        let commands = render_element(&mut element, vec2f(600.0, 400.0), &app);
        let x = |label: &str| -> f32 {
            commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if text == label => {
                        Some(origin.x)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("row {label:?} paints: {commands:?}"))
        };
        let iconed = x("Iconed");
        for label in ["Iconless", "Selected empty", "Disabled empty"] {
            assert!(
                (x(label) - iconed).abs() < 0.01,
                "iconless row {label:?} aligns with the iconed row"
            );
        }
        assert!(
            !commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { name, .. } if name == "plug"
            )),
            "reserved slot draws no fallback glyph"
        );

        // Hovering the iconless row does not change its label pen.
        let hover = vec2f(row.min_x() + 20.0, row.min_y() + 8.0);
        let mut hovered = PopupMenu::new(
            trigger(),
            vec![
                PopupMenuItem::new("Iconed").with_icon("cloud"),
                PopupMenuItem::new("Iconless").with_icon_slot(),
            ],
        )
        .with_open(Rc::new(RefCell::new(true)));
        lay_out_open(&mut hovered, &app, 600.0, at);
        move_pointer(&mut hovered, hover, &app, 600.0, at);
        let mut element = hovered.finish();
        let hovered_commands = render_element(&mut element, vec2f(600.0, 400.0), &app);
        let hovered_x = hovered_commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "Iconless" => {
                    Some(origin.x)
                }
                _ => None,
            })
            .expect("the hovered iconless row paints");
        assert!(
            (hovered_x - iconed).abs() < 0.01,
            "hover keeps the reserved icon slot"
        );
    }

    /// The selected label's ink is the menu's own choice: the shared casing keeps
    /// `Accent` (so the composer menus are untouched), while a menu that asks for
    /// another token draws the selected label in it — the Workspaces view options
    /// pass `Focus`, the web's accent cyan, so the current choice is as bright as
    /// its neighbours. The trailing check stays the primary text ink either way.
    #[test]
    fn the_selected_label_ink_follows_the_menus_choice() {
        let app = AppContext::default();
        let selected_ink = |selected_color: Option<ColorToken>| {
            let items = vec![
                PopupMenuItem::new("Folder").selected(),
                PopupMenuItem::new("Flat list"),
            ];
            let mut menu = PopupMenu::new(trigger(), items).with_open(Rc::new(RefCell::new(true)));
            if let Some(token) = selected_color {
                menu = menu.with_selected_color(token);
            }
            lay_out_open(&mut menu, &app, 600.0, vec2f(30.0, 40.0));
            let mut element = menu.finish();
            let commands = render_element(&mut element, vec2f(600.0, 400.0), &app);
            let ink = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, color, .. } if text == "Folder" => Some(*color),
                    _ => None,
                })
                .expect("the selected label is drawn");
            let check_ink = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawIcon { name, color, .. } if name == "check" => Some(*color),
                    _ => None,
                })
                .expect("the selected row is stamped with the trailing check");
            assert_eq!(
                check_ink,
                app.theme.color(ColorToken::Text),
                "the trailing check keeps the primary text ink"
            );
            ink
        };

        assert_eq!(
            selected_ink(None),
            app.theme.color(ColorToken::Accent),
            "the shared casing's selected label keeps its Accent ink"
        );
        assert_eq!(
            selected_ink(Some(ColorToken::Focus)),
            app.theme.color(ColorToken::Focus),
            "a menu that asks for Focus draws the selected label in it"
        );
        assert_ne!(
            app.theme.color(ColorToken::Focus),
            app.theme.color(ColorToken::Accent),
            "the two tokens are different inks, so the assertion above means something"
        );
    }

    /// A pane separator: a row of the second group (the branch menu's "Work in a
    /// New Worktree") opens under a full-width 1px `Border` rule, and the row
    /// geometry follows the separator so hit-testing and hover stay on the rows.
    #[test]
    fn a_pane_separator_divides_two_groups_of_rows() {
        let app = AppContext::default();
        let items = vec![
            PopupMenuItem::new("main").selected(),
            PopupMenuItem::new("feature/checkout-flow"),
            PopupMenuItem::new("Work in a New Worktree")
                .with_icon("branch")
                .with_description("Keeps your checkout untouched")
                .with_separator_before(),
        ];
        let open = Rc::new(RefCell::new(true));
        let mut menu = PopupMenu::new(trigger(), items).with_open(open);
        let (width, at) = (600.0, vec2f(20.0, 30.0));
        lay_out_open(&mut menu, &app, width, at);

        let border = app.theme.color(ColorToken::Border);
        let mut element = menu.finish();
        let commands = render_element(&mut element, vec2f(width, 400.0), &app);
        let rules: Vec<crate::geometry::RectF> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. }
                    if *color == border && (rect.height() - 1.0).abs() < 0.5 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .collect();
        assert_eq!(rules.len(), 1, "one separator rule in the panel: {rules:?}");
        let rule = rules[0];
        assert!(
            rule.min_y() > 30.0 + POPUP_PANEL_PADDING + POPUP_ITEM_HEIGHT + POPUP_ITEM_SPACING,
            "the rule sits between the two groups: {rule:?}"
        );

        // The third row's bounds are its own: below the rule and taller than the
        // plain rows because it carries a description.
        let mut menu = PopupMenu::new(
            trigger(),
            vec![
                PopupMenuItem::new("main").selected(),
                PopupMenuItem::new("feature/checkout-flow"),
                PopupMenuItem::new("Work in a New Worktree")
                    .with_description("Keeps your checkout untouched")
                    .with_separator_before(),
            ],
        )
        .with_open(Rc::new(RefCell::new(true)));
        lay_out_open(&mut menu, &app, width, at);
        let first = menu.row_bounds(0, &app).expect("the first row");
        let plain = first.height();
        let third = menu.row_bounds(2, &app).expect("the described row");
        assert!(
            third.min_y() > first.max_y() + plain,
            "the described row starts under the separator and the row before it: \
         first {first:?}, third {third:?}"
        );
        assert!(
            third.height() > plain,
            "the described row is taller than a plain row: {third:?}"
        );
    }

    // ---- the window's shared open-menu state ------------------------------

    #[test]
    fn opening_a_menu_claims_the_shared_state_and_closes_the_previous_menu() {
        let app = AppContext::default();
        let mut first =
            PopupMenu::new(trigger(), vec![PopupMenuItem::new("A")]).with_menu_id("test.first");
        let mut second =
            PopupMenu::new(trigger(), vec![PopupMenuItem::new("B")]).with_menu_id("test.second");

        frame(&mut first, &app, None);
        frame(&mut second, &app, None);
        click_at(&mut first, 10.0, 16.0, &app);
        assert!(first.is_open());
        assert_eq!(app.open_menus.id(), Some("test.first"));

        click_at(&mut second, 10.0, 16.0, &app);
        assert!(second.is_open(), "the second menu opened");
        assert!(!first.is_open(), "opening another menu closed the first");
        assert_eq!(app.open_menus.id(), Some("test.second"));
    }

    #[test]
    fn hovering_the_open_panel_hovers_the_panel_not_the_element_behind_it() {
        let app = AppContext::default();
        let mut menu = PopupMenu::new(trigger(), vec![PopupMenuItem::new("Row one")])
            .with_menu_id("test.hover")
            .with_position(PopupMenuPosition::Above);
        // Open through the trigger, then paint the opened panel so the registry
        // learns the rectangle it owns.
        frame(&mut menu, &app, None);
        click_at(&mut menu, 10.0, 16.0, &app);
        let panel = {
            menu.layout(
                SizeConstraint::loose(vec2f(400.0, 400.0)),
                &mut LayoutContext::default(),
                &app,
            );
            menu.panel_bounds().expect("the panel was laid out")
        };
        // A point inside the panel's first row (the panel's own padding is 6).
        let point = vec2f(panel.min_x() + 8.0, panel.min_y() + 12.0);
        frame(&mut menu, &app, Some(point));
        assert_eq!(
            *menu.hover_index.borrow(),
            Some(0),
            "the menu's own row hovers under the pointer"
        );

        // Next frame: the registry owns the pointer on that surface. A row
        // painted behind it must not read as hovered.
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
            "the row behind the open menu must not hover while the pointer is on the menu"
        );

        // Outside the panel, the same row hovers normally: the menu does not
        // shadow the whole window, only its own surface.
        let mut outside = PaintContext::new(Renderer::new());
        outside.cursor_position = vec2f(350.0, 350.0);
        outside.cursor_inside = true;
        outside.open_menu_surfaces = app.open_menus.surfaces();
        behind.paint(vec2f(340.0, 340.0), &mut outside, &app);
        assert_eq!(
            *hover_cell.borrow(),
            Some("behind".to_string()),
            "hover outside the open menu still works"
        );
    }

    #[test]
    fn a_press_outside_closes_the_menu_and_clears_the_shared_state() {
        let app = AppContext::default();
        let mut menu = PopupMenu::new(trigger(), vec![PopupMenuItem::new("Row one")])
            .with_menu_id("test.dismiss");
        frame(&mut menu, &app, None);
        click_at(&mut menu, 10.0, 16.0, &app);
        frame(&mut menu, &app, None);
        assert_eq!(app.open_menus.id(), Some("test.dismiss"));

        // A press well outside the trigger and the panel.
        click_at(&mut menu, 300.0, 300.0, &app);
        assert!(!menu.is_open(), "an outside press closed the menu");
        frame(&mut menu, &app, None);
        assert!(!app.open_menus.is_open(), "the shared state let go of it");
    }

    #[test]
    fn escape_closes_the_menu_and_clears_the_shared_state() {
        let app = AppContext::default();
        let mut menu = PopupMenu::new(trigger(), vec![PopupMenuItem::new("Row one")])
            .with_menu_id("test.escape");
        frame(&mut menu, &app, None);
        click_at(&mut menu, 10.0, 16.0, &app);
        frame(&mut menu, &app, None);
        assert_eq!(app.open_menus.id(), Some("test.escape"));

        let mut ctx = EventContext::default();
        menu.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "Escape".to_string(),
                modifiers: Default::default(),
            },
            &mut ctx,
            &app,
        );
        assert!(!menu.is_open(), "Escape closed the menu");
        frame(&mut menu, &app, None);
        assert!(!app.open_menus.is_open(), "the shared state let go of it");
    }

    /// 887/891: a menu opened by a control at the window's bottom-right corner
    /// flips above the trigger and left of its leading edge, and the whole
    /// casing stays inside the window in both themes.
    #[test]
    fn a_menu_near_the_bottom_right_flips_above_and_left_in_both_themes() {
        for theme in [crate::theme::Theme::dark(), crate::theme::Theme::light()] {
            let app = AppContext {
                theme,
                ..AppContext::default()
            };
            app.set_window_size(vec2f(800.0, 600.0));
            let mut menu = PopupMenu::new(
                trigger(),
                vec![
                    PopupMenuItem::new("Uncommitted").with_icon("git-branch"),
                    PopupMenuItem::new("Branch").with_description("Changes on this branch"),
                ],
            )
            .with_open(Rc::new(RefCell::new(true)))
            .with_position(PopupMenuPosition::Below);
            // The trigger is the window's bottom-right control.
            menu.layout(
                SizeConstraint::loose(vec2f(800.0, 600.0)),
                &mut LayoutContext::default(),
                &app,
            );
            menu.paint(vec2f(740.0, 540.0), &mut PaintContext::default(), &app);

            let panel = menu.panel_bounds().expect("the open panel has bounds");
            let trigger_top = 540.0;
            assert!(
                panel.max_y() <= trigger_top - POPUP_GAP + 0.01,
                "the panel opened above the trigger: {panel:?}"
            );
            assert!(
                panel.max_x() <= 800.0 - popover::EDGE_MARGIN + 0.01,
                "the panel stayed inside the window's trailing edge: {panel:?}"
            );
            assert!(
                panel.min_x() >= popover::EDGE_MARGIN - 0.01,
                "and inside its leading edge: {panel:?}"
            );
            assert_eq!(
                panel.width(),
                menu.panel_size.expect("measured").x,
                "it is drawn whole, not cropped"
            );
        }
    }

    /// 888: an open menu re-measures and re-places when the window shrinks:
    /// the panel narrows to the new width, its body windows shorter, and it
    /// still sits wholly inside the new window.
    #[test]
    fn an_open_menu_re_measures_and_fits_after_a_window_resize() {
        let app = AppContext::default();
        app.set_window_size(vec2f(1000.0, 800.0));
        let items = (0..18)
            .map(|index| PopupMenuItem::new(format!("A menu row with a long label {index}")))
            .collect();
        let scroll = PanelScroll::new();
        let mut menu = PopupMenu::new(trigger(), items)
            .with_open(Rc::new(RefCell::new(true)))
            .with_panel_scroll(scroll.clone())
            .with_position(PopupMenuPosition::AboveEnd);
        menu.layout(
            SizeConstraint::loose(vec2f(1000.0, 800.0)),
            &mut LayoutContext::default(),
            &app,
        );
        menu.paint(vec2f(940.0, 740.0), &mut PaintContext::default(), &app);
        let wide = menu.panel_bounds().expect("panel");
        assert!(wide.max_x() <= 1000.0 - popover::EDGE_MARGIN + 0.01);
        assert!(wide.max_y() <= 740.0 - POPUP_GAP + 0.01);

        // The same open menu, next frame in a much smaller window at a new
        // trigger position. The panel is rebuilt against the new caps.
        app.set_window_size(vec2f(520.0, 360.0));
        menu.layout(
            SizeConstraint::loose(vec2f(520.0, 360.0)),
            &mut LayoutContext::default(),
            &app,
        );
        menu.paint(vec2f(460.0, 300.0), &mut PaintContext::default(), &app);
        let narrow = menu.panel_bounds().expect("panel after resize");
        assert!(
            narrow.width() <= 520.0 - popover::EDGE_MARGIN * 2.0 + 0.01,
            "the width adapted to the smaller window: {narrow:?}"
        );
        assert!(
            narrow.height() <= 360.0 - popover::EDGE_MARGIN * 2.0 + 0.01,
            "the height adapted and its rows scroll: {narrow:?}"
        );
        assert!(narrow.min_x() >= popover::EDGE_MARGIN - 0.01);
        assert!(narrow.min_y() >= popover::EDGE_MARGIN - 0.01);
        assert!(narrow.max_x() <= 520.0 - popover::EDGE_MARGIN + 0.01);
        assert!(narrow.max_y() <= 360.0 - popover::EDGE_MARGIN + 0.01);
        assert!(
            scroll.state().borrow().viewport() > 0.0,
            "the rebuilt body still has a scrolling viewport"
        );
    }

    /// A footer row is not lost when a resize retires and rebuilds the panel:
    /// the shared footer is laid out into the new casing on the same frame.
    #[test]
    fn a_footer_row_survives_a_panel_rebuild_on_resize() {
        let app = AppContext::default();
        app.set_window_size(vec2f(800.0, 600.0));
        let mut menu = PopupMenu::new(
            trigger(),
            vec![PopupMenuItem::new("One"), PopupMenuItem::new("Two")],
        )
        .with_open(Rc::new(RefCell::new(true)))
        .with_footer_row(Text::new("Footer").finish());
        let mut element = menu.finish();
        let has_footer = |commands: &[RenderCommand]| {
            commands
                .iter()
                .any(|command| matches!(command, RenderCommand::DrawText { text, .. } if text == "Footer"))
        };
        let wide = render_element(&mut element, vec2f(800.0, 600.0), &app);
        assert!(has_footer(&wide), "the footer is drawn in the wide frame");

        app.set_window_size(vec2f(520.0, 360.0));
        let narrow = render_element(&mut element, vec2f(520.0, 360.0), &app);
        assert!(
            has_footer(&narrow),
            "the footer survives the resize rebuild: {narrow:?}"
        );
    }

    /// 889/890: End walks the highlight to the last row of a long list and the
    /// panel scrolls it into view; Home brings the first row back; the wheel
    /// keeps its own offset until the highlight moves again.
    #[test]
    fn home_and_end_keep_a_long_lists_highlight_visible() {
        let app = AppContext::default();
        let size = vec2f(600.0, 700.0);
        let scroll = PanelScroll::new();
        let state = scroll.state();
        let mut menu = directory_menu(20, Some(0), &scroll);
        lay_out_open(&mut menu, &app, size.x, vec2f(0.0, 0.0));

        assert!(press(&mut menu, "End", &app));
        lay_out_open(&mut menu, &app, size.x, vec2f(0.0, 0.0));
        assert_eq!(*menu.highlight_index.borrow(), Some(19));
        let last = menu.row_bounds(19, &app).expect("the last row is in view");
        let panel = menu.panel_bounds().expect("panel");
        assert!(
            last.min_y() >= panel.min_y() && last.max_y() <= panel.max_y(),
            "End scrolled the last row into the panel: {last:?} in {panel:?}"
        );
        assert!(state.borrow().offset() > 0.0);

        assert!(press(&mut menu, "Home", &app));
        lay_out_open(&mut menu, &app, size.x, vec2f(0.0, 0.0));
        assert_eq!(*menu.highlight_index.borrow(), Some(0));
        let first = menu.row_bounds(0, &app).expect("the first row is in view");
        let panel = menu.panel_bounds().expect("panel");
        assert!(
            first.min_y() >= panel.min_y() && first.max_y() <= panel.max_y(),
            "Home scrolled the first row back into the panel: {first:?} in {panel:?}"
        );

        // The wheel still scrolls independently, and moving the highlight after
        // it reveals the new row without snapping back to row zero.
        let mut ctx = EventContext::default();
        let panel = menu.panel_bounds().expect("panel");
        let mut paint_ctx = PaintContext::default();
        paint_ctx.cursor_position = vec2f(panel.min_x() + 8.0, panel.min_y() + 8.0);
        paint_ctx.cursor_inside = true;
        menu.paint(vec2f(0.0, 0.0), &mut paint_ctx, &app);
        assert!(menu.dispatch_event(&DispatchedEvent::scroll(vec2f(0.0, -48.0)), &mut ctx, &app));
        assert!(state.borrow().offset() > 0.0);
        assert!(press(&mut menu, "ArrowDown", &app));
        lay_out_open(&mut menu, &app, size.x, vec2f(0.0, 0.0));
        assert_eq!(*menu.highlight_index.borrow(), Some(1));
        assert!(menu.row_bounds(1, &app).is_some());
    }

    #[test]
    fn an_open_menu_is_only_closed_by_a_click_inside_that_never_reaches_the_row_behind() {
        // A press on the panel is the menu's: it must not dismiss the menu, and
        // the shared state must keep it while a frame paints it.
        let app = AppContext::default();
        let picked = Rc::new(RefCell::new(None));
        let picked_clone = Rc::clone(&picked);
        let mut menu = PopupMenu::new(trigger(), vec![PopupMenuItem::new("Row one")])
            .with_menu_id("test.inside")
            .with_on_select(move |index| *picked_clone.borrow_mut() = Some(index));
        frame(&mut menu, &app, None);
        click_at(&mut menu, 10.0, 16.0, &app);
        let panel = {
            menu.layout(
                SizeConstraint::loose(vec2f(400.0, 400.0)),
                &mut LayoutContext::default(),
                &app,
            );
            menu.panel_bounds().expect("the panel was laid out")
        };
        frame(&mut menu, &app, None);
        assert_eq!(app.open_menus.id(), Some("test.inside"));

        let inside = vec2f(panel.min_x() + 8.0, panel.min_y() + 12.0);
        click_at(&mut menu, inside.x, inside.y, &app);
        assert_eq!(*picked.borrow(), Some(0), "the menu ran the row's action");
        assert!(!menu.is_open(), "choosing a row closes the menu");
    }

    /// A long menu with no explicit row cap still takes only the window's
    /// shared share: the casing stays below its trigger, and the list scrolls
    /// so the last row is reachable (the first is then scrolled out, not
    /// clipped by the casing).
    #[test]
    fn a_tall_menu_takes_a_window_share_and_scrolls_to_its_last_row() {
        let app = AppContext::default();
        app.set_window_size(vec2f(800.0, 600.0));
        let items = (0..30)
            .map(|index| PopupMenuItem::new(format!("row-{index:02}")))
            .collect();
        let menu_id = "test.popovermax.tall";
        let mut menu = PopupMenu::new(trigger(), items)
            .with_open(Rc::new(RefCell::new(true)))
            .with_menu_id(menu_id)
            .with_position(PopupMenuPosition::Above);
        let at = vec2f(200.0, 560.0);
        lay_out_open(&mut menu, &app, 800.0, at);

        let panel = menu.panel_bounds().expect("the menu is open");
        assert!(
            panel.height() <= popover::max_height(600.0) + 0.01,
            "the panel takes at most the window share: {panel:?}"
        );
        assert!(
            panel.max_y() <= at.y - POPUP_GAP + 0.01,
            "the panel opens above its trigger, never over it: {panel:?}"
        );
        assert!(panel.min_y() >= popover::EDGE_MARGIN - 0.01);
        assert!(
            menu.row_bounds(0, &app).is_some(),
            "the first row is reachable at the top"
        );
        assert!(
            menu.row_bounds(29, &app).is_none(),
            "the last row is below the viewport before scrolling"
        );

        menu.scroll().state().borrow_mut().scroll_by(10_000.0);
        lay_out_open(&mut menu, &app, 800.0, at);
        assert!(
            menu.row_bounds(29, &app).is_some(),
            "scrolling reaches the last row"
        );
        assert!(
            menu.row_bounds(0, &app).is_none(),
            "and windows the first one out instead of clipping it"
        );
    }

    /// A short menu is unchanged by the sharing rule: it is exactly its rows
    /// plus the casing, not a full-height empty panel.
    #[test]
    fn a_short_menu_still_sizes_to_its_rows() {
        let app = AppContext::default();
        app.set_window_size(vec2f(800.0, 600.0));
        let items = (0..4)
            .map(|index| PopupMenuItem::new(format!("row-{index}")))
            .collect();
        let mut menu = PopupMenu::new(trigger(), items)
            .with_open(Rc::new(RefCell::new(true)))
            .with_menu_id("test.popovermax.short");
        lay_out_open(&mut menu, &app, 800.0, vec2f(200.0, 200.0));
        let panel = menu.panel_bounds().expect("the menu is open");
        let rows = 4.0 * POPUP_ITEM_HEIGHT + 3.0 * POPUP_ITEM_SPACING;
        assert!(
            (panel.height() - (rows + POPUP_PANEL_PADDING * 2.0)).abs() < 0.01,
            "a short menu keeps its natural height: {panel:?}"
        );
    }

    /// The title and the footer are pinned: scrolling the rows away does not
    /// move either, and the panel cap covers all three parts.
    #[test]
    fn a_capped_menu_keeps_its_title_and_footer_pinned() {
        let app = AppContext::default();
        app.set_window_size(vec2f(800.0, 400.0));
        let items = (0..30)
            .map(|index| PopupMenuItem::new(format!("row-{index:02}")))
            .collect();
        let mut menu = PopupMenu::new(trigger(), items)
            .with_open(Rc::new(RefCell::new(true)))
            .with_menu_id("test.popovermax.pinned")
            .with_position(PopupMenuPosition::Above)
            .with_title("Choose a directory")
            .with_footer_row(Text::new("Footer action").finish());
        let at = vec2f(200.0, 360.0);
        lay_out_open(&mut menu, &app, 800.0, at);
        menu.scroll().state().borrow_mut().scroll_by(10_000.0);
        menu.layout(
            SizeConstraint::loose(vec2f(800.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let panel = menu.panel_bounds().expect("the menu is open");
        assert!(
            panel.min_y() >= popover::EDGE_MARGIN - 0.01
                && panel.max_y() <= 400.0 - popover::EDGE_MARGIN + 0.01,
            "the pinned rows and the body all fit inside the window: {panel:?}"
        );
        let mut ctx = PaintContext::new(Renderer::new());
        menu.paint(at, &mut ctx, &app);
        let commands = ctx
            .renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default();
        let at_text = |needle: &str| {
            commands.iter().find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == needle => Some(*origin),
                _ => None,
            })
        };
        let title = at_text("Choose a directory").expect("the title is drawn");
        let footer = at_text("Footer action").expect("the footer is drawn");
        assert!(
            title.y >= panel.min_y() && title.y <= panel.max_y(),
            "the pinned title stays inside the casing: {title:?} in {panel:?}"
        );
        assert!(
            footer.y >= panel.min_y() && footer.y <= panel.max_y(),
            "the pinned footer stays inside the casing: {footer:?} in {panel:?}"
        );
        assert!(
            footer.y > title.y,
            "the footer stays below the title and outside the scroll body"
        );
    }

    /// A flyout taller than the panel it hangs from scrolls its own rows while
    /// keeping its search header pinned.
    #[test]
    fn an_overflowing_submenu_scrolls_its_rows_and_reveals_the_keyboard_row() {
        let app = AppContext::default();
        app.set_window_size(vec2f(800.0, 400.0));
        let open = Rc::new(RefCell::new(true));
        let submenu = Rc::new(RefCell::new(None));
        let highlight = Rc::new(RefCell::new(0));
        let keyboard = Rc::new(Cell::new(false));
        let children = (0..24)
            .map(|index| PopupMenuItem::new(format!("host-{index:02}")))
            .collect();
        let items = vec![
            PopupMenuItem::new("One"),
            PopupMenuItem::new("Environment").with_children(children),
        ];
        let mut menu = PopupMenu::new(trigger(), items)
            .with_open(open)
            .with_menu_id("test.popovermax.submenu")
            .with_submenu_state(
                Rc::clone(&submenu),
                Rc::clone(&highlight),
                Rc::clone(&keyboard),
            );
        let at = vec2f(100.0, 40.0);
        lay_out_open(&mut menu, &app, 800.0, at);
        hover_item(&mut menu, 1, &app, 800.0, at);
        assert_eq!(*submenu.borrow(), Some(1));
        assert!(
            menu.submenu_scroll.is_some(),
            "the 24-row flyout is taller than its budget and scrolls"
        );
        *highlight.borrow_mut() = 23;
        menu.layout(
            SizeConstraint::loose(vec2f(800.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let scroll = menu.submenu_scroll.clone().expect("a scrollable flyout");
        assert!(
            scroll.state().borrow().offset() > 0.0,
            "the keyboard row at the end moved the flyout's offset"
        );
    }
}

#[cfg(test)]
mod diff_item_tests {
    use super::*;
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    /// A changed-file selector row keeps the selected check even though it
    /// carries trailing counts, and the counts omit a zero side.
    #[test]
    fn a_selected_diff_item_keeps_its_check_and_skips_zero_counts() {
        let app = AppContext::default();
        let items = vec![
            PopupMenuItem::new("src/panes.rs")
                .with_diff(18, 4)
                .selected(),
            PopupMenuItem::new("src/new.rs").with_diff(12, 0),
            PopupMenuItem::new("src/old.rs").with_diff(0, 9),
        ];
        let trigger = Container::new(Text::new("files").finish()).finish();
        let menu = PopupMenu::new(trigger, items)
            .with_open(Rc::new(RefCell::new(true)))
            .with_max_width(360.0);
        let mut element: Box<dyn Element> = menu.finish();
        let commands = render_element(&mut element, vec2f(600.0, 400.0), &app);

        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { name, .. } if name == "check"
            )),
            "the selected file row is stamped with a check: {commands:?}"
        );
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        for needle in ["+18", "-4", "+12", "-9"] {
            assert!(
                texts.iter().any(|text| *text == needle),
                "{needle:?}: {texts:?}"
            );
        }
        assert!(!texts.iter().any(|text| *text == "+0"), "{texts:?}");
        assert!(!texts.iter().any(|text| *text == "-0"), "{texts:?}");
    }
}

#[cfg(test)]
mod composer_menu_tests {
    use super::*;
    use crate::elements::{Empty, EventContext};
    use crate::render::{RenderCommand, Renderer};
    use crate::test_util::render_element;

    fn trigger() -> Box<dyn Element> {
        Empty::new().with_size(vec2f(120.0, 24.0)).finish()
    }

    fn frame(menu: &mut PopupMenu, app: &AppContext) {
        menu.layout(
            SizeConstraint::loose(vec2f(400.0, 500.0)),
            &mut LayoutContext::default(),
            app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        menu.paint(vec2f(0.0, 0.0), &mut ctx, app);
    }

    fn press(menu: &mut PopupMenu, key: &str, app: &AppContext) -> bool {
        let mut ctx = EventContext::default();
        menu.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: key.to_string(),
                modifiers: crate::event::ModifiersState::default(),
            },
            &mut ctx,
            app,
        )
    }

    /// The composer's scale: 14/12 type, a `Surface` casing, a `SurfaceRaised`
    /// hover band at radius 8, and a section heading that the keyboard skips.
    #[test]
    fn the_composer_style_draws_14_12_rows_and_skips_a_header() {
        let app = AppContext::default();
        let style = PopupMenuStyle::popover();
        let items = vec![
            PopupMenuItem::new("Recent").as_header(),
            PopupMenuItem::new("worker2")
                .with_icon("history")
                .with_description("Runs on this machine"),
        ];
        let highlight: Rc<RefCell<Option<usize>>> = Rc::new(RefCell::new(None));
        let mut menu = PopupMenu::new(trigger(), items)
            .with_open(Rc::new(RefCell::new(true)))
            .with_highlight_index(Rc::clone(&highlight))
            .with_style(style);
        frame(&mut menu, &app);
        // Opening highlights nothing: the heading is not hovered, and neither
        // is the first selectable row until a key moves there.
        assert_eq!(*highlight.borrow(), None);

        let commands = render_element(&mut (menu.finish()), vec2f(400.0, 500.0), &app);
        let label = commands.iter().find_map(|command| match command {
            RenderCommand::DrawText {
                text, font_size, ..
            } if text == "worker2" => Some(*font_size),
            _ => None,
        });
        assert_eq!(label, Some(14.0), "the row label is 14pt: {commands:?}");
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawText { text, font_size, .. }
                    if text == "Runs on this machine" && (*font_size - 12.0).abs() < 0.01
            )),
            "the description is 12pt: {commands:?}"
        );
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { corner_radius, .. }
                    if (*corner_radius - 12.0).abs() < 0.01
            )),
            "the panel keeps its 12pt casing: {commands:?}"
        );
    }

    /// A search field on a submenu parent consumes typing into the app-owned
    /// query and Backspace edits it, while Enter still runs the highlighted
    /// host row.
    #[test]
    fn a_submenu_search_edits_the_shared_query_and_enter_runs_a_row() {
        let app = AppContext::default();
        let query = Rc::new(RefCell::new(String::new()));
        let caret = Rc::new(RefCell::new(0));
        let picked = Rc::new(RefCell::new(None));
        let picked_row = Rc::clone(&picked);
        let search = PopupMenuSearch::new(Rc::clone(&query), Rc::clone(&caret), "Search Hosts…");
        let ssh = PopupMenuItem::new("SSH Host")
            .with_children(vec![
                PopupMenuItem::new("Recent").as_header(),
                PopupMenuItem::new("worker2")
                    .with_icon("history")
                    .with_on_select(move || *picked_row.borrow_mut() = Some("worker2")),
            ])
            .with_search(search);
        let mut menu = PopupMenu::new(trigger(), vec![ssh]).with_open(Rc::new(RefCell::new(true)));
        frame(&mut menu, &app);
        // Opening highlights nothing: Down lands on the SSH Host row, then
        // Enter opens its flyout.
        assert!(press(&mut menu, "ArrowDown", &app));
        assert!(press(&mut menu, "Enter", &app), "Enter opens the flyout");
        for ch in ["w", "o", "r"] {
            assert!(press(&mut menu, ch, &app), "{ch:?} goes into the search");
        }
        assert_eq!(*query.borrow(), "wor");
        assert!(press(&mut menu, "Backspace", &app));
        assert_eq!(*query.borrow(), "wo");
        assert!(press(&mut menu, "Enter", &app));
        assert_eq!(*picked.borrow(), Some("worker2"));
        assert!(!menu.is_open(), "choosing a host closes the menu");
    }

    /// A header row is not selectable: Enter on it does nothing, and an open
    /// menu's initial highlight skips it for the first real action.
    #[test]
    fn a_header_row_takes_no_hover_or_selection() {
        let app = AppContext::default();
        let picked = Rc::new(RefCell::new(None));
        let pick = Rc::clone(&picked);
        let items = vec![
            PopupMenuItem::new("fsd-carla")
                .with_icon("folder")
                .as_header(),
            PopupMenuItem::new("main").selected(),
        ];
        let mut menu = PopupMenu::new(trigger(), items)
            .with_open(Rc::new(RefCell::new(true)))
            .with_on_select(move |index| *pick.borrow_mut() = Some(index));
        frame(&mut menu, &app);
        // Nothing is highlighted on open; the first Down skips the heading and
        // lands on the selected branch.
        assert!(press(&mut menu, "Enter", &app));
        assert_eq!(*picked.borrow(), None);
        assert!(press(&mut menu, "ArrowDown", &app));
        assert!(press(&mut menu, "Enter", &app));
        assert_eq!(*picked.borrow(), Some(1));
    }
}
