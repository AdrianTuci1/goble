//! The window's single top row and the right Overview panel.
//!
//! The general topbar is retired: traffic lights, navigation, the conversation
//! name and the panel actions live on one continuous partitioned strip above
//! the bordered content. The strip owns the top edge for both the sidebar and
//! the panes; the sidebar and the panel header start below it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use goble_ui::color::ColorU;
use goble_ui::elements::conversation_list_item::{
    truncate_with_ellipsis, SIDEBAR_LABEL_GAP, SIDEBAR_LEADING_SLOT_H, SIDEBAR_LEADING_SLOT_W,
    SIDEBAR_MUTED_LINE, SIDEBAR_MUTED_SIZE, SIDEBAR_PAINT_INSET, SIDEBAR_ROW_GAP,
    SIDEBAR_ROW_HEIGHT, SIDEBAR_ROW_PADDING_END, SIDEBAR_ROW_PADDING_START, SIDEBAR_ROW_RADIUS,
    SIDEBAR_TITLE_LINE, SIDEBAR_TITLE_SIZE, SIDEBAR_TRAILING_GAP,
};
use goble_ui::elements::interactive::contains;
use goble_ui::elements::{
    popover, AppContext, Axis, Border, Clipped, ConstrainedBox, Container, CrossAxisAlignment,
    Divider, EdgeInsets, Element, Empty, EventContext, Expanded, Fill, Flex, HoverRow, Icon,
    KeyHandler, LayoutContext, MainAxisAlignment, MainAxisSize, MenuId, MenuPointer, Padding,
    PaintContext, Point, PopupMenu, PopupMenuItem, PopupMenuPosition, ScrollState, Scrollable,
    SearchInput, SizeConstraint, Spacer, Stack, StatusMark, StatusMarkKind, Text, TextInput,
    Tooltip, TooltipPosition, TopbarButton,
};
use goble_ui::event::{DispatchedEvent, BUTTON_PRIMARY};
use goble_ui::geometry::{rectf, vec2f, PointF, RectF, Size2F, Vector2F};
use goble_ui::platform::text_atlas::{advance_width, FontWeight};
use goble_ui::theme::{ColorToken, FontFamily};

use crate::state::{SideTabAction, SideTabKind};
use crate::ui::browser::browser_tab_label;
use crate::ui::{DiffPanelAction, PaneKind, SideChatAction, UiActions, UiSnapshot};

#[path = "../side_tabs.rs"]
mod side_tabs;
pub use side_tabs::build_side_tab_chip_preview;
#[doc(hidden)]
pub use side_tabs::{
    TAB_CHIP_HEIGHT, TAB_CLOSE_RADIAL, TAB_CLOSE_SIZE, TAB_FONT_SIZE, TAB_GAP, TAB_ICON_SIZE,
    TAB_MAX_WIDTH, TAB_PADDING_X, TAB_PADDING_Y, TAB_STRIP_SPACING,
};

mod controls;
mod helpers;
mod pills;
mod topbar;

use helpers::{
    muted_line, overview_card_meta, overview_icon_card, overview_icon_card_with_leading,
    overview_section_block, overview_section_see_all, panel_row, section_header,
    side_body_with_rail, task_output_view,
};
#[doc(hidden)]
pub use helpers::{preview_reset_task_detail_scroll, preview_scroll_task_detail_to};
use pills::side_tab_topbar;
use topbar::button_small;

#[cfg(test)]
mod tests;

pub(crate) use controls::TopLayer;
#[allow(unused_imports)]
pub(crate) use helpers::overview_card_row;
pub(crate) use pills::side_tab_topbar_frame;
pub use pills::{TAB_STRIP_FADE_WIDTH, TAB_STRIP_GAP, TAB_STRIP_TRAILING_GAP};
pub use topbar::build_chrome_row;
#[cfg(not(target_os = "macos"))]
mod titlebar;
#[cfg(not(target_os = "macos"))]
pub use titlebar::build_title_bar;
#[cfg(not(target_os = "macos"))]
#[doc(hidden)]
pub use titlebar::preview_reset_window_control_focus;
#[cfg(not(target_os = "macos"))]
#[doc(hidden)]
pub use titlebar::{
    WINDOW_CONTROL_BUTTON_HEIGHT, WINDOW_CONTROL_BUTTON_WIDTH, WINDOW_CONTROL_COUNT,
};

/// The height of the custom Linux/Windows title-bar row above the general
/// chrome row. macOS keeps its transparent native titlebar and draws no extra
/// row, so the offset is zero there.
#[cfg(target_os = "macos")]
pub const TITLE_BAR_HEIGHT: f32 = 0.0;
#[cfg(not(target_os = "macos"))]
pub const TITLE_BAR_HEIGHT: f32 = 32.0;

/// The strip's height: the one row the window's general chrome occupies.
pub const CHROME_HEIGHT: f32 = 44.0;

/// The total height of the app-owned top chrome block: the custom title-bar
/// row (Linux/Windows only, zero on macOS) plus the general chrome row below
/// it. Body surfaces, top insets and popover fallbacks start below this.
pub const TOP_CHROME_HEIGHT: f32 = TITLE_BAR_HEIGHT + CHROME_HEIGHT;
/// The height every side-panel tab's content topbar keeps under the general
/// chrome row: Side Question, Terminal and Files draw it through
/// [`side_tab_topbar`], and Review draws its richer row at the same height.
/// One constant means a tab switch never moves the divider or the content
/// below it.
pub const SIDE_TAB_TOPBAR_HEIGHT: f32 = 36.0;
/// The quiet band above the strip's content. The Surface covers the whole 42 pt,
/// so the padding reads as one continuous material, not as a second bar.
pub const CHROME_TOP_PADDING: f32 = 4.0;
/// The strip's content band, below [`CHROME_TOP_PADDING`]. The section rules
/// span exactly this height, so every section bottom ends where the content
/// sheet begins.
const CHROME_CONTENT_HEIGHT: f32 = CHROME_HEIGHT - CHROME_TOP_PADDING;
/// The right Overview dock's default width.
pub const OVERVIEW_WIDTH: f32 = 320.0;

/// A top-row control's glyph. 15.5 pt reads clearly inside the strip without
/// filling its hit box edge to edge.
pub const CONTROL_ICON_SIZE: f32 = 14.0;
/// The nav arrows keep the previous optical size (everything else shrank 10%).
const ARROW_ICON_SIZE: f32 = 15.5;
/// More and Overview are 15% below the previous 15.5 px glyph.
const SMALL_ICON_SIZE: f32 = 13.2;
/// A top-row control's square hit box. The 30 pt box is the compact end of the
/// 29–30 pt range and still lets the four leading controls share the 200 pt
/// sidebar section.
pub const CONTROL_BUTTON_SIZE: f32 = 30.0;
/// The gap between two strip controls. It is deliberately tight: DSH's leading
/// control cluster reads as one group rather than four separate buttons.
pub const CONTROL_SPACING: f32 = 2.0;
/// The vertical padding that centers a 30 pt control row inside the 40 pt
/// content band.
const SECTION_VERTICAL_PADDING: f32 = (CHROME_HEIGHT - CONTROL_BUTTON_SIZE) / 2.0;
/// A section's top inset: the quiet band above the content plus the padding that
/// centers its controls in the rest of the band. The traffic lights are the one
/// exception: they center on the full bar instead (see [`traffic_lights`]).
const SECTION_TOP_PADDING: f32 = (CHROME_HEIGHT - CONTROL_BUTTON_SIZE) / 2.0;
/// A section rule's width: one physical pixel, painted as a filled Empty.
pub const SEPARATOR_WIDTH: f32 = 1.0;
/// The main section's leading padding: the title starts where the pane area's
/// own left edge does, not at the rule.
const MAIN_SECTION_LEFT_PADDING: f32 = CONTROL_SPACING;
/// The main section's trailing padding, before the More control.
pub const MAIN_SECTION_RIGHT_PADDING: f32 = 12.0;
/// The lateral inset shared by the general side-panel tab topbar and every
/// tab's own content topbar. The owner's latest correction: the general bar
/// came in from 12 pt and the content rows came out from their old 8/0 pt, so
/// both now read the same left and right margin (and each row is symmetric).
pub const SIDE_SECTION_PADDING: f32 = 10.0;
/// The content topbar's own lateral inset, aliased to the general section's so
/// the two rows can never drift apart again.
pub const SIDE_TAB_TOPBAR_PADDING: f32 = SIDE_SECTION_PADDING;
/// The general side-panel section's leading edge sits this far right of the
/// shared boundary: the split's 9 pt topbar hit band overlaps the panel by 4.
/// The preview guide uses it to measure the general bar's leading inset.
const TOPBAR_SPLIT_HIT: f32 = 9.0;
pub const SIDE_SECTION_LEFT_OFFSET: f32 = TOPBAR_SPLIT_HIT - 4.0;

// The Overview popover is the reference surface every other popover follows;
// its dimensions come from the shared scale rather than local numbers.
/// The popover's label in the window's shared open-menu state: it takes part in
/// the one-menu-at-a-time rule and the root's outside-press/Escape dismissal.
const OVERVIEW_MENU_ID: MenuId = "chrome.overview";
/// The `collapsed_sections` keys the three collapsible Overview groups use.
/// They live in app state (the same cell the sidebar groups use), so a fold
/// survives the per-frame rebuild and a closed/reopened popover.
const OVERVIEW_TASKS_KEY: &str = "chrome.overview.background-tasks";
const OVERVIEW_SUBAGENTS_KEY: &str = "chrome.overview.subagents";
const OVERVIEW_WORKFLOWS_KEY: &str = "chrome.overview.workflows";
const OVERVIEW_ARTIFACTS_KEY: &str = "chrome.overview.artifacts";
const OVERVIEW_SIDE_QUESTIONS_KEY: &str = "chrome.overview.side-questions";
/// 640: the `overview_expanded_sections` keys the launcher's "See all" toggles
/// use. The launcher shows the last four rows of a section until its key is
/// here, then every row; the fold is app-owned, so it survives the rebuild.
const OVERVIEW_SIDE_QUESTIONS_SEE_ALL: &str = "side-questions";
const OVERVIEW_TASKS_SEE_ALL: &str = "background-tasks";
const OVERVIEW_ARTIFACTS_SEE_ALL: &str = "artifacts";

/// 1424: the two keyboard-focus ids the Overview's Tab cycle uses. The root
/// view owns the Tab/Enter handling because the rows are mouse elements; the
/// builder reads the same ids to paint the focus ring.
pub(crate) const OVERVIEW_SEE_ALL_FOCUS_PREFIX: &str = "overview:see-all:";
pub(crate) const OVERVIEW_SECTION_BACK_FOCUS: &str = "overview:section-back";

/// 1424: the focus id of a section's "See all" control.
pub(crate) fn overview_see_all_focus_key(section: &str) -> String {
    format!("{OVERVIEW_SEE_ALL_FOCUS_PREFIX}{section}")
}

/// The Overview launcher's header and list geometry, kept in one place so the
/// design sheet quotes the same values the builder uses.
pub const OVERVIEW_MAX_WIDTH: f32 = 530.0;
pub const OVERVIEW_HEADER_PADDING: f32 = 20.0;
pub const OVERVIEW_HEADER_BOTTOM: f32 = 8.0;
pub const OVERVIEW_LIST_BOTTOM: f32 = 12.0;

thread_local! {
    // Session-only element state the snapshot has no field for: the tab
    // strip's horizontal scroll offset and the Overview popover's keyboard
    // highlight. The tree is rebuilt every frame, so a value held in the
    // element would reset each frame; a `UiActions`/snapshot field would be
    // the durable home, but that is outside this file's scope. These cells
    // live for the process's UI thread, so they persist for the session (and
    // are deliberately not saved to disk).
    static SIDE_TAB_SCROLL: Rc<RefCell<ScrollState>> =
        Rc::new(RefCell::new(ScrollState::default()));
    static OVERVIEW_SCROLL: Rc<RefCell<ScrollState>> =
        Rc::new(RefCell::new(ScrollState::default()));
    static OVERVIEW_HIGHLIGHT: Cell<Option<usize>> = Cell::new(None);
    /// The row the Overview's scroll offset was last moved to reveal. Only a
    /// change of keyboard row moves the viewport, so a wheel scroll away from
    /// the highlighted row is not undone on the next frame.
    static OVERVIEW_REVEALED: Cell<Option<usize>> = Cell::new(None);
    /// Whether the previous frame had the Overview open, so the open edge can
    /// start at the top with no keyboard row instead of inheriting the last
    /// visit's scroll.
    static OVERVIEW_WAS_OPEN: Cell<bool> = const { Cell::new(false) };
    static SIDE_TAB_REVEAL: Cell<Option<(usize, usize)>> = Cell::new(None);
}

fn side_tab_scroll() -> Rc<RefCell<ScrollState>> {
    SIDE_TAB_SCROLL.with(Rc::clone)
}

/// Reset the session-only tab-strip offset. Preview and test scenes share the
/// process-wide strip state, so a scene that starts at the strip's end must be
/// able to put it back at the start before its own measuring frame.
#[doc(hidden)]
pub fn preview_reset_side_tab_scroll() {
    side_tab_scroll().borrow_mut().reset();
    SIDE_TAB_REVEAL.with(|last| last.set(None));
}

/// Move the real tab-strip offset to `fraction` of its measured scroll range.
/// Previews use it after the measuring frame to render the overflowed strip
/// scrolled to its end; the paint code reads the same state a wheel would move.
#[doc(hidden)]
pub fn preview_scroll_side_tabs_to(fraction: f32) {
    let scroll = side_tab_scroll();
    let mut state = scroll.borrow_mut();
    let max = state.max_offset();
    state.scroll_by(max * fraction.clamp(0.0, 1.0));
}

fn overview_scroll() -> Rc<RefCell<ScrollState>> {
    OVERVIEW_SCROLL.with(Rc::clone)
}

/// The More menu's open submenu row and the row the keyboard is on inside it:
/// session-only state, like the menu's own open flag, so it survives the
/// per-frame element rebuild.
fn more_submenu_state() -> (
    Rc<RefCell<Option<usize>>>,
    Rc<RefCell<usize>>,
    Rc<std::cell::Cell<bool>>,
) {
    thread_local! {
        static MORE_SUBMENU: Rc<RefCell<Option<usize>>> = Rc::new(RefCell::new(None));
        static MORE_SUBMENU_HIGHLIGHT: Rc<RefCell<usize>> = Rc::new(RefCell::new(0));
        static MORE_SUBMENU_KEYBOARD: Rc<std::cell::Cell<bool>> =
            Rc::new(std::cell::Cell::new(false));
    }
    (
        MORE_SUBMENU.with(Rc::clone),
        MORE_SUBMENU_HIGHLIGHT.with(Rc::clone),
        MORE_SUBMENU_KEYBOARD.with(Rc::clone),
    )
}

/// The side panel's kebab menu open flag. The panel is rebuilt every frame, so
/// the flag lives with the other session-only strip state.
pub fn set_overview_customize_menu_open(open: bool) {
    *side_panel_menu_open().borrow_mut() = open;
}

fn side_panel_menu_open() -> Rc<RefCell<bool>> {
    thread_local! {
        static SIDE_PANEL_MENU_OPEN: Rc<RefCell<bool>> =
            Rc::new(RefCell::new(false));
    }
    SIDE_PANEL_MENU_OPEN.with(Rc::clone)
}

/// The room the real macOS traffic lights take at the strip's leading edge.
/// The OS draws them over this strip, so the whole band stays clear of the
/// sidebar toggle and navigation. On Linux/Windows there are no OS traffic
/// lights and no decorative stand-ins: the general chrome row starts with the
/// sidebar toggle after only a small leading inset.
#[cfg(target_os = "macos")]
const TRAFFIC_INSET: f32 = 78.0;
#[cfg(target_os = "macos")]
const TRAFFIC_LIGHT_SIZE: f32 = 12.0;
#[cfg(target_os = "macos")]
const TRAFFIC_LIGHT_GAP: f32 = 8.0;

/// The right Overview panel: real Review/Files/Terminal actions, the live
/// sub-agent and background-task lists, maximize and collapse controls.
pub fn build_side_panel(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    let active = state.active_pane_id;
    let kind = state
        .side_tabs
        .get(state.active_side_tab)
        .copied()
        .unwrap_or(SideTabKind::Overview);
    // The panel's window controls (maximize, toggle) live at the far right of
    // the topbar's panel-2 section, so the body starts directly on the tab's
    // surface: no second header row repeating the controls.

    // Every tab draws a real surface. Overview keeps the original
    // search/actions/subagent/task body; the Agent tab is a conversation agent
    // of its own (the reserved side pane id, never the active pane's chat);
    // Terminal and Files mount the real pane views rather than a static
    // overview.
    let add_open = *state.side_tab_add_menu_open.borrow();
    // The panel's starting surface is Overview itself — the launcher with its
    // search input — never a separate static "Start" list.
    let start_surface = add_open || state.side_tabs.is_empty();
    // 1289: the file surface (its tab and the tree beside the code) sits on
    // the app's own `Bg` material, not the side panel's `ContentBg` and not
    // the tree's old `Surface`. The viewer and the tree are one continuous
    // page, so they use the same background.
    let file_surface = !start_surface
        && matches!(
            kind,
            SideTabKind::FileTab
                | SideTabKind::Files
                | SideTabKind::ImagePreview(_)
                | SideTabKind::VideoPreview(_)
        );
    let panel_bg = if file_surface {
        ColorToken::Bg
    } else {
        ColorToken::ContentBg
    };
    let content: Box<dyn Element> = if start_surface {
        build_overview_content(app, state, actions)
    } else {
        match kind {
            SideTabKind::Browser => crate::ui::browser::build_browser_tab(app, state),
            SideTabKind::FileTab => match state.side_file_tab.as_ref() {
                Some(path) => Expanded::new(super::side_file::build_side_file_surface(
                    app,
                    state,
                    actions,
                    crate::state::SIDE_FILE_PANE_ID,
                    path,
                ))
                .finish(),
                None => side_tabs::no_file_message(app),
            },
            SideTabKind::ImagePreview(id) => crate::ui::preview::build_preview_surface(
                app,
                state,
                actions,
                crate::state::PreviewKind::Image,
                id,
            )
            .map(|surface| Expanded::new(surface).finish())
            .unwrap_or_else(|| side_tabs::no_file_message(app)),
            SideTabKind::VideoPreview(id) => crate::ui::preview::build_preview_surface(
                app,
                state,
                actions,
                crate::state::PreviewKind::Video,
                id,
            )
            .map(|surface| Expanded::new(surface).finish())
            .unwrap_or_else(|| side_tabs::no_file_message(app)),
            SideTabKind::Overview | SideTabKind::NewTab => {
                build_overview_content(app, state, actions)
            }
            SideTabKind::Agent => {
                // The side composer routes to the side conversation's own session.
                // The pane target is the reserved id, so the active pane's draft and
                // transcript are untouched; activating the reserved id would be
                // meaningless (it is not a leaf), so the side chat's submit/focus
                // paths are wired to no-op activation and side actions instead.
                let mut side_actions = actions.clone();
                let on_side = actions.on_side_chat.clone();
                let on_side_change = on_side.clone();
                side_actions.on_composer_change = Rc::new(RefCell::new(move |value: String| {
                    (on_side_change.borrow_mut())(SideChatAction::Draft(value))
                }));
                let on_side_send = on_side.clone();
                side_actions.on_send_message = Rc::new(RefCell::new(move |text: String| {
                    (on_side_send.borrow_mut())(SideChatAction::Send(text))
                }));
                let on_side_enter = on_side.clone();
                side_actions.on_cmd_enter = Rc::new(RefCell::new(move |text: String| {
                    (on_side_enter.borrow_mut())(SideChatAction::Send(text))
                }));
                let on_side_attach = on_side.clone();
                side_actions.on_attach = Rc::new(RefCell::new(move || {
                    (on_side_attach.borrow_mut())(SideChatAction::Attach)
                }));
                let on_side_image = on_side.clone();
                side_actions.on_image = Rc::new(RefCell::new(move || {
                    (on_side_image.borrow_mut())(SideChatAction::Image)
                }));
                let on_side_remove = on_side.clone();
                side_actions.on_remove_composer_attachment =
                    Rc::new(RefCell::new(move |index: usize| {
                        (on_side_remove.borrow_mut())(SideChatAction::RemoveAttachment(index));
                    }));
                let on_side_focus = on_side;
                side_actions.on_composer_focus_change =
                    Rc::new(RefCell::new(move |focused: bool| {
                        (on_side_focus.borrow_mut())(SideChatAction::Focus(focused))
                    }));
                // Focusing or submitting in the side chat must not move the pane
                // tree's active pane to the reserved id.
                side_actions.on_pane_activate = Rc::new(RefCell::new(|_pane: u64| {}));
                crate::ui::chat::build_agent_chat(
                    app,
                    state,
                    &side_actions,
                    crate::state::SIDE_AGENT_PANE_ID,
                    true,
                    false,
                    None,
                )
            }
            SideTabKind::SubAgent => {
                // The child's own conversation, in its own panel tab: the same
                // renderer as the pane takeover, but read-only (the child's
                // takeover keeps the reply input) and with its own transcript
                // scroll. The active pane's live records feed any nested child
                // rows; the mounted child supplies its own scroll.
                match state.side_sub_agent_view.as_ref() {
                    Some(child) => {
                        let session = state
                            .pane_chat
                            .get(&state.active_pane_id)
                            .cloned()
                            .unwrap_or_else(|| {
                                crate::ui::chat::pane_session_snapshot(state, state.active_pane_id)
                            });
                        crate::ui::chat::build_sub_agent_child_view(
                            app,
                            state,
                            actions,
                            crate::state::SIDE_SUB_AGENT_PANE_ID,
                            true,
                            &session,
                            child,
                            false,
                        )
                    }
                    None => side_tabs::no_file_message(app),
                }
            }
            SideTabKind::Terminal => {
                // IC: the tab mounts the one terminal it is attached to, not
                // whichever pane happens to be active. The attachment is
                // chosen once from an existing session (see
                // `ensure_side_terminal`), so focusing Terminal repeatedly
                // keeps drawing the same shell.
                let pane_id = state.side_terminal_pane;
                let cwd = state
                    .pane_chat
                    .get(&pane_id)
                    .map(|pane| pane.composer_path.clone())
                    .filter(|cwd| !cwd.trim().is_empty())
                    .or_else(|| {
                        state
                            .pane_chat
                            .get(&active)
                            .map(|pane| pane.composer_path.clone())
                            .filter(|cwd| !cwd.trim().is_empty())
                    })
                    .unwrap_or_else(|| state.composer_path.clone());
                let grid = crate::ui::terminal::build_terminal_dock(
                    app, state, actions, pane_id, cwd, true,
                );
                if state.side_rail_open {
                    side_body_with_rail(app, state, actions, grid)
                } else {
                    grid
                }
            }
            SideTabKind::Files => {
                // Y: the tab shows the file a click named (SIDE_FILE_PANE_ID), or
                // the file the active pane already shows. It never retargets the
                // main pane just to read a file.
                let (pane_id, path) = if let Some(path) = state.side_file.clone() {
                    (crate::state::SIDE_FILE_PANE_ID, Some(path))
                } else {
                    let path = state
                        .spaces
                        .get(state.active_space)
                        .and_then(|space| space.leaf_kind(active))
                        .and_then(|kind| match kind {
                            PaneKind::File { path } => Some(path.clone()),
                            _ => None,
                        });
                    (active, path)
                };
                match (state.pane_files.contains_key(&pane_id), path) {
                    // 848: every file opened in the panel is the tree beside
                    // the viewer, in this one tab under this one topbar.
                    (true, Some(path)) => super::side_file::build_side_file_surface(
                        app, state, actions, pane_id, &path,
                    ),
                    _ => side_tabs::no_file_message(app),
                }
            }
            SideTabKind::TaskOutput => {
                let output = task_output_view(app, state);
                if state.side_rail_open {
                    side_body_with_rail(app, state, actions, output)
                } else {
                    output
                }
            }
            SideTabKind::Review => {
                crate::ui::diff_panel::build_review_tab(app, state, actions, active)
            }
        }
    };
    // AF: every tab except Review (which already owns its row) gets its own
    // 1 pt-separated topbar inside the panel content.
    let content: Box<dyn Element> = if kind == SideTabKind::Review
        || kind == SideTabKind::Browser
        || kind == SideTabKind::Overview
        || start_surface
    {
        content
    } else {
        let topbar = side_tab_topbar(app, state, actions, kind);
        // The Agent tab shares the main chat's own pane frame: the outer
        // area gauge plus the pane card's gutter, and nothing more. The
        // old `+ 8` was an Agent-only inner inset, which pushed its
        // composer up and in from the lane the main composer uses: the
        // two inputs no longer met on the same bottom or side edges.
        let inner_pad = match kind {
            SideTabKind::Terminal => EdgeInsets::new(0.0, 0.0, 0.0, 0.0),
            // The Agent tab is the main chat surface in the panel: the
            // pane content is flush to the panel edges, exactly like a
            // main pane, so its composer shares the main composer's
            // baseline. No second inner frame.
            SideTabKind::Agent | SideTabKind::SubAgent => EdgeInsets::new(0.0, 0.0, 0.0, 0.0),
            // The file tab owns its own 6 px markdown inset and a flush
            // tree column; the tab wrapper must not add a second frame.
            SideTabKind::FileTab | SideTabKind::ImagePreview(_) | SideTabKind::VideoPreview(_) => {
                EdgeInsets::new(0.0, 0.0, 0.0, 0.0)
            }
            // IZ2: the task detail's command header and its one-pixel rule span
            // the panel content edge to edge, so the generic content inset is
            // not added around it.
            SideTabKind::TaskOutput => EdgeInsets::new(0.0, 0.0, 0.0, 0.0),
            _ => EdgeInsets::uniform(
                crate::ui::panes::PANE_AREA_INSET + crate::ui::panes::PANE_INSET + 8.0,
            ),
        };
        let mut column = Flex::column()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_child(topbar)
            .with_child(Divider::horizontal().finish());
        column = column.with_child(
            Expanded::new(Container::new(content).with_padding(inner_pad).finish()).finish(),
        );
        column.finish()
    };
    // A horizontal swipe on the content steps the strip; vertical travel goes
    // to the mounted surface unchanged.
    // Tab switching is a mouse gesture: the content no longer eats horizontal
    // trackpad travel and steps the strip behind the user's back.
    let content = content;

    let body = Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(Expanded::new(content).finish())
        .finish();
    // The side panel uses the main panel's own `Bg` material — flat, with no
    // card casing, border or radius — so the two panels read as one surface at
    // the shared boundary. The sheet's `Surface` frame stays around the panel
    // on its top, right and bottom edges, exactly the frame the main pane card
    // keeps, and the content gets the same 8 pt inset. The left edge has no
    // frame: the `Bg` runs to the boundary so no gap or line separates it from
    // the main card (which crosses under it by the canceled gutter).
    let inset = crate::ui::panes::PANE_AREA_INSET + crate::ui::panes::PANE_INSET;
    let body = Container::new(body)
        .with_background(Fill::Solid(app.theme.color(panel_bg)))
        .finish();
    // The side panel is its own black surface (agent, terminal, files and
    // review tabs all sit on `Bg`), so it reads apart from the grey sidebar and
    // topbar material. The file tab is explicitly `Bg` (1289); every other
    // surface keeps the panel's `ContentBg`.
    Container::new(body)
        .with_background(Fill::Solid(app.theme.color(panel_bg)))
        .finish()
}

/// The Overview tab's original body: search over conversations, commands and
/// files, the active pane's real actions, then its sub-agents and background
/// tasks. Scrolled by its own viewport inside the panel.
fn build_overview_content(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    // 1424: "See all" opens the section's own full page; Back returns to the
    // launcher with its folded last-four lists intact.
    if let Some(key) = state.overview_section_page.as_deref() {
        return build_overview_section_page(app, state, actions, key);
    }
    let pane = state.pane_chat.get(&state.active_pane_id);
    let on_search_change = actions.on_global_search_change.clone();
    let on_search_focus = actions.on_global_search_focus_change.clone();
    let search = SearchInput::new()
        .with_value(state.global_search_query.clone())
        .with_focused(state.global_search_focused)
        .with_caret(state.global_search_caret.clone())
        .with_placeholder("Search or enter a URL")
        .with_text_size(13.0)
        .with_extra_height(0.0)
        .with_corner_radius(22.0)
        .with_background(ColorToken::ContentBg)
        .with_on_change(move |value| (on_search_change.borrow_mut())(value))
        .with_on_focus_change(move |focused| (on_search_focus.borrow_mut())(focused))
        .finish();
    // The reference keeps one kebab at the search row's trailing edge: the
    // side panel's own actions (maximize/restore, close), painted above the
    // panel content through the window's last layer.
    // 908: the search row's trailing control is the section checklist, not
    // the panel kebab. Its rows toggle live and stay open so several sections
    // can be changed in one visit.
    const SECTION_TITLES: [&str; 10] = [
        "Pull Requests",
        "Subagents",
        "Side Questions",
        "Background Tasks",
        "Goals",
        "Documents",
        "Artifacts",
        "Links",
        "Modified Files",
        "Uploads",
    ];
    let hidden = &state.overview_hidden_sections;
    let items: Vec<PopupMenuItem> = SECTION_TITLES
        .iter()
        .map(|title| {
            let checked = !hidden.iter().any(|hidden| hidden == title);
            let item = PopupMenuItem::new((*title).to_string());
            if checked {
                item.with_shortcut("✓")
            } else {
                item
            }
        })
        .collect();
    let on_toggle_section = actions.on_toggle_overview_section.clone();
    let customize = PopupMenu::new(button_small(app, "sliders", "Customize Sections"), items)
        .with_title("Customize Sections")
        .with_keep_open()
        .with_open(side_panel_menu_open())
        .with_menu_id("chrome.overview-sections")
        .with_position(PopupMenuPosition::BelowEnd)
        .with_max_height(popover::max_height(state.window_size.y))
        .with_on_select(move |index| {
            if let Some(title) = SECTION_TITLES.get(index) {
                (on_toggle_section.borrow_mut())((*title).to_string());
            }
        })
        .finish();
    let search_row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(6.0)
        .with_child(Expanded::new(search).finish())
        .with_child(TopLayer::new(customize).finish())
        .finish();
    let mut results = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(1.0);
    let query = state.global_search_query.trim();
    if !query.is_empty() {
        if query.starts_with("http://") || query.starts_with("https://") {
            results = results.with_child(muted_line(app, "Browser is not available in this build"));
        } else {
            let lower = query.to_lowercase();
            let mut found = false;
            let conversations: Vec<_> = state
                .conversations
                .iter()
                .filter(|entry| entry.name.to_lowercase().contains(&lower))
                .take(6)
                .collect();
            if !conversations.is_empty() {
                found = true;
                results =
                    results.with_child(section_header(app, "Conversations", conversations.len()));
                let select = actions.on_select_conversation.clone();
                for entry in conversations {
                    let id = entry.id.clone();
                    let select = select.clone();
                    results = results.with_child(
                        HoverRow::new(
                            Text::new(entry.name.clone())
                                .with_font_size(SIDEBAR_TITLE_SIZE)
                                .with_line_height(SIDEBAR_TITLE_LINE / SIDEBAR_TITLE_SIZE)
                                .with_theme_color(ColorToken::Text, app)
                                .with_max_lines(1)
                                .finish(),
                        )
                        .with_padding(EdgeInsets::new(3.0, 4.0, 3.0, 4.0))
                        .with_corner_radius(6.0)
                        .with_on_click(move || (select.borrow_mut())(id.clone()))
                        .finish(),
                    );
                }
            }
            // 910/911: section groups only; the old Commands/Actions list is
            // gone. Typing a section's own name keeps its heading.
            let side_title = "Side Questions";
            let side_section_match = side_title.to_lowercase().contains(&lower);
            if state.overview_section_enabled(side_title) {
                let questions: Vec<_> = state
                    .side_questions
                    .iter()
                    .filter(|question| {
                        side_section_match || question.title.to_lowercase().contains(&lower)
                    })
                    .take(6)
                    .collect();
                if !questions.is_empty() {
                    found = true;
                    results = results.with_child(section_header(app, side_title, questions.len()));
                    let on_side = actions.on_side_tab.clone();
                    for question in questions {
                        let title = question.title.clone();
                        let on_side = on_side.clone();
                        results = results.with_child(
                            HoverRow::new(
                                Flex::row()
                                    .with_main_axis_size(MainAxisSize::Max)
                                    .with_cross_axis_alignment(CrossAxisAlignment::Center)
                                    .with_spacing(8.0)
                                    .with_child(
                                        Icon::new("side-question")
                                            .with_size(13.0)
                                            .with_theme_color(ColorToken::Muted, app)
                                            .finish(),
                                    )
                                    .with_child(
                                        Expanded::new(
                                            Text::new(title)
                                                .with_font_size(SIDEBAR_TITLE_SIZE)
                                                .with_line_height(
                                                    SIDEBAR_TITLE_LINE / SIDEBAR_TITLE_SIZE,
                                                )
                                                .with_theme_color(ColorToken::Text, app)
                                                .with_max_lines(1)
                                                .finish(),
                                        )
                                        .finish(),
                                    )
                                    .finish(),
                            )
                            .with_padding(EdgeInsets::new(3.0, 4.0, 3.0, 4.0))
                            .with_corner_radius(6.0)
                            .with_on_click(move || {
                                (on_side.borrow_mut())(SideTabAction::Add(SideTabKind::Agent))
                            })
                            .finish(),
                        );
                    }
                }
            }
            let files: Vec<_> = state
                .global_search_rows
                .iter()
                .filter(|row| {
                    row.name.is_empty()
                        || row.name.to_lowercase().contains(&lower)
                        || row.text.to_lowercase().contains(&lower)
                })
                .take(12)
                .collect();
            let document_title = "Documents";
            let document_match = document_title.to_lowercase().contains(&lower);
            let files: Vec<_> = if state.overview_section_enabled(document_title) {
                state
                    .global_search_rows
                    .iter()
                    .filter(|row| {
                        document_match
                            || row.name.is_empty()
                            || row.name.to_lowercase().contains(&lower)
                            || row.text.to_lowercase().contains(&lower)
                    })
                    .take(12)
                    .collect()
            } else {
                Vec::new()
            };
            if !files.is_empty() {
                found = true;
                results = results.with_child(section_header(app, document_title, files.len()));
                let open = actions.on_explorer_file_click.clone();
                for row in files {
                    let label = if row.name.is_empty() {
                        row.text.clone()
                    } else {
                        row.name.clone()
                    };
                    let path = row.path.clone();
                    let open = open.clone();
                    let secondary = row.path.clone();
                    results = results.with_child(
                        HoverRow::new(
                            // 1689-1692: a search result is one line, like a
                            // sidebar row. The name keeps its intrinsic width
                            // and the real path run takes the rest, so it
                            // clips on the RIGHT at the row's trailing edge
                            // instead of wrapping under the name. The path is
                            // an expanded child, not a whole-row clip: the
                            // leading icon, the name and any trailing meta
                            // each keep their own room.
                            Flex::row()
                                .with_main_axis_size(MainAxisSize::Max)
                                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                                .with_spacing(8.0)
                                .with_child(
                                    Icon::new("file")
                                        .with_size(13.0)
                                        .with_theme_color(ColorToken::Muted, app)
                                        .finish(),
                                )
                                .with_child(
                                    Text::new(label)
                                        .with_font_size(SIDEBAR_TITLE_SIZE)
                                        .with_line_height(SIDEBAR_TITLE_LINE / SIDEBAR_TITLE_SIZE)
                                        .with_theme_color(ColorToken::Text, app)
                                        .with_max_lines(1)
                                        .finish(),
                                )
                                .with_child(
                                    Expanded::new(crate::ui::path_text::right_clipped(
                                        secondary,
                                        SIDEBAR_MUTED_SIZE,
                                        SIDEBAR_MUTED_LINE / SIDEBAR_MUTED_SIZE,
                                        ColorToken::Muted,
                                        app,
                                    ))
                                    .finish(),
                                )
                                .finish(),
                        )
                        .with_padding(EdgeInsets::new(3.0, 4.0, 3.0, 4.0))
                        .with_corner_radius(6.0)
                        .with_on_click(move || (open.borrow_mut())(path.clone()))
                        .finish(),
                    );
                }
            }
            if !found {
                results = results.with_child(muted_line(
                    app,
                    if state.global_search_searched {
                        "No matches"
                    } else {
                        "Searching…"
                    },
                ));
            }
        }
    }

    let on_diff = actions.on_diff_panel.clone();
    let on_spotlight = actions.on_spotlight.clone();
    let on_explorer = actions.on_select_sidebar_view.clone();
    // Terminal and Side Question open as panel-2 tabs from this launcher (the
    // Overview icon is the way to add a surface without the strip's `+`).
    let on_side_tab = actions.on_side_tab.clone();
    let on_plugins = actions.on_plugins.clone();
    let active = state.active_pane_id;
    let mut rows = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(4.0);
    for (icon, label, action, trailing) in [
        ("review-file", "Review", 0u8, None),
        ("file", "Open File", 1, None),
        ("terminal-square", "Terminal", 2, None),
        ("environment-cloud", "Browser", 3, None),
        ("side-question", "Side Question", 4, None),
        ("plug", "Plugins", 5, Some("chevron-right")),
    ] {
        let disabled = false;
        let row = if disabled {
            HoverRow::new(panel_row(app, icon, label, true, trailing))
                .with_padding(EdgeInsets::new(6.0, 4.0, 6.0, 4.0))
                .with_corner_radius(CONTROL_BUTTON_SIZE / 2.0)
                .finish()
        } else {
            let on_diff = on_diff.clone();
            let on_spotlight = on_spotlight.clone();
            let on_side_tab = on_side_tab.clone();
            let on_plugins = on_plugins.clone();
            HoverRow::new(panel_row(app, icon, label, false, trailing))
                .with_padding(EdgeInsets::new(6.0, 4.0, 6.0, 4.0))
                .with_corner_radius(CONTROL_BUTTON_SIZE / 2.0)
                .with_on_click(move || match action {
                    0 => (on_diff.borrow_mut())(active, DiffPanelAction::Open(None)),
                    1 => {
                        // Open the general search already scoped to Files.
                        (on_spotlight.borrow_mut())(crate::ui::spotlight::SpotlightAction::Open);
                        (on_spotlight.borrow_mut())(crate::ui::spotlight::SpotlightAction::Scope(
                            crate::ui::spotlight::SpotlightScope::Files,
                        ));
                    }
                    2 => (on_side_tab.borrow_mut())(SideTabAction::Add(SideTabKind::Terminal)),
                    3 => (on_side_tab.borrow_mut())(SideTabAction::Add(SideTabKind::Browser)),
                    4 => (on_side_tab.borrow_mut())(SideTabAction::Add(SideTabKind::Agent)),
                    5 => (on_plugins.borrow_mut())(),
                    _ => {}
                })
                .finish()
        };
        rows = rows.with_child(row);
    }

    let on_toggle_section = actions.on_toggle_section.clone();
    let mut sections = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(popover::ROW_SPACING);

    // HM: the same five live sections, built by the same component as the
    // Overview popover, in the same order and on the same row rhythm. A
    // section with nothing to show is never built, so neither its rule nor
    // its title is drawn, and folding one surface folds the other.
    if !state.workflows.is_empty() {
        let mut rows: Vec<Box<dyn Element>> = Vec::new();
        for workflow in &state.workflows {
            let on_workflows = actions.on_workflows.clone();
            rows.push(overview_icon_card(
                app,
                "workflow",
                workflow.name.clone(),
                None,
                false,
                move || (on_workflows.borrow_mut())(),
            ));
        }
        let (block, _) = overview_section_block(
            app,
            state,
            "Workflows",
            state.workflows.len(),
            OVERVIEW_WORKFLOWS_KEY,
            Rc::clone(&on_toggle_section),
            rows,
            None,
        );
        sections = sections.with_child(block);
    }

    let mut subagents: Vec<_> = pane
        .map(|pane| pane.sub_agents.values().cloned().collect())
        .unwrap_or_default();
    subagents.sort_by(|left, right| {
        left.description
            .cmp(&right.description)
            .then_with(|| left.child_id.cmp(&right.child_id))
    });
    if !subagents.is_empty() {
        let total = subagents.len();
        let mut rows: Vec<Box<dyn Element>> = Vec::new();
        for row in &subagents {
            let open = actions.on_open_sub_agent.clone();
            let active = state.active_pane_id;
            let child = row.child_id.clone();
            let title = if row.description.trim().is_empty() {
                row.subagent_type.clone()
            } else {
                row.description.clone()
            };
            rows.push(overview_icon_card_with_leading(
                app,
                goble_ui::elements::SubAgentStatusCircle::new(row.status)
                    .with_phase(state.work_dock_phase)
                    .finish(),
                title,
                None,
                false,
                move || (open.borrow_mut())(active, child.clone()),
            ));
        }
        let (block, _) = overview_section_block(
            app,
            state,
            "Subagents",
            total,
            OVERVIEW_SUBAGENTS_KEY,
            Rc::clone(&on_toggle_section),
            rows,
            None,
        );
        sections = sections.with_child(block);
    }

    // The conversation's real Markdown documents. A zero-item section is
    // hidden entirely (909), and Customize Sections can switch it off.
    let total = state.artifacts.len();
    if state.overview_section_enabled("Artifacts") && total > 0 {
        let mut rows: Vec<Box<dyn Element>> = Vec::new();
        for artifact in state.artifacts.iter().take(4.min(total)) {
            let on_open = actions.on_open_artifact.clone();
            let path = artifact.path.clone();
            rows.push(overview_icon_card(
                app,
                "file",
                artifact.title.clone(),
                None,
                false,
                move || (on_open.borrow_mut())(path.clone()),
            ));
        }
        let see_all = (total > 4).then(|| {
            overview_section_see_all(
                app,
                state,
                OVERVIEW_ARTIFACTS_SEE_ALL,
                actions.on_open_overview_section_page.clone(),
            )
        });
        let (block, _) = overview_section_block(
            app,
            state,
            "Artifacts",
            total,
            OVERVIEW_ARTIFACTS_KEY,
            Rc::clone(&on_toggle_section),
            rows,
            see_all,
        );
        sections = sections.with_child(block);
    }

    // 639/640/1423: the side-panel Agent conversation's real questions. The
    // section draws the sidebar conversation card's anatomy (same row height,
    // radius, padding and type), keeps the last four, and its "See all" opens
    // the section's full, scrollable page.
    if state.overview_section_enabled("Side Questions") && !state.side_questions.is_empty() {
        let total = state.side_questions.len();
        let first = if total <= 4 { 0 } else { total - 4 };
        let mut rows: Vec<Box<dyn Element>> = Vec::new();
        for question in &state.side_questions[first..] {
            let on_side_tab = on_side_tab.clone();
            let meta = question.active.then(|| "Open".to_string());
            rows.push(overview_icon_card(
                app,
                "side-question",
                question.title.clone(),
                meta,
                question.active,
                move || (on_side_tab.borrow_mut())(SideTabAction::Add(SideTabKind::Agent)),
            ));
        }
        let see_all = (total > 4).then(|| {
            overview_section_see_all(
                app,
                state,
                OVERVIEW_SIDE_QUESTIONS_SEE_ALL,
                actions.on_open_overview_section_page.clone(),
            )
        });
        let (block, _) = overview_section_block(
            app,
            state,
            "Side Questions",
            total,
            OVERVIEW_SIDE_QUESTIONS_KEY,
            Rc::clone(&on_toggle_section),
            rows,
            see_all,
        );
        sections = sections.with_child(block);
    }

    // 639/1423: the active pane's background tasks — the live run plus the
    // finished history the rail keeps — on the same card anatomy and with a
    // "See all" that opens every task in the section page. The leading mark is
    // the shared status mark: a running terminal or the distinct finished
    // terminal; a non-zero exit is still finished.
    let tasks: Vec<_> = state
        .pane_background_tasks
        .get(&active)
        .cloned()
        .unwrap_or_default();
    if state.overview_section_enabled("Background Tasks") && !tasks.is_empty() {
        let total = tasks.len();
        let first = if total <= 4 { 0 } else { total - 4 };
        let mut rows: Vec<Box<dyn Element>> = Vec::new();
        for task in &tasks[first..] {
            let label = if task.description.trim().is_empty() {
                "Background task"
            } else {
                task.description.as_str()
            };
            let on_side_tab = on_side_tab.clone();
            let task_id = task.id.clone();
            let mark = StatusMark::new(StatusMarkKind::for_terminal(
                task.is_running(),
                task.status == goble_core::harness::ToolCallStatus::Error,
            ));
            rows.push(overview_icon_card_with_leading(
                app,
                mark.finish(),
                label.to_string(),
                None,
                false,
                move || (on_side_tab.borrow_mut())(SideTabAction::OpenTaskOutput(task_id.clone())),
            ));
        }
        let see_all = (total > 4).then(|| {
            overview_section_see_all(
                app,
                state,
                OVERVIEW_TASKS_SEE_ALL,
                actions.on_open_overview_section_page.clone(),
            )
        });
        let (block, _) = overview_section_block(
            app,
            state,
            "Background Tasks",
            total,
            OVERVIEW_TASKS_KEY,
            Rc::clone(&on_toggle_section),
            rows,
            see_all,
        );
        sections = sections.with_child(block);
    }

    // HO: the owner does not want the side-panel search header pinned. The
    // search row, actions and sections are one scrolling column, so the wheel
    // moves the header with the list. (The Overview popover keeps its own
    // pinned title; this is the side-panel launcher only.)
    let list = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(10.0)
        .with_child(results.finish())
        .with_child(rows.finish())
        .with_child(sections.finish())
        .finish();
    // The reference launcher is a content column, not full-bleed: cap and
    // inset it while keeping the search field and kebab inside the same column.
    // A narrow, centred launcher column (the reference is ~380 px), not a
    // full-panel stretch.
    let header = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::Center)
        .with_child(
            ConstrainedBox::new(
                Container::new(search_row)
                    .with_padding(EdgeInsets::new(
                        OVERVIEW_HEADER_PADDING,
                        OVERVIEW_HEADER_PADDING,
                        OVERVIEW_HEADER_PADDING,
                        OVERVIEW_HEADER_BOTTOM,
                    ))
                    .finish(),
            )
            .with_max_width(OVERVIEW_MAX_WIDTH)
            .finish(),
        )
        .finish();
    let list = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::Center)
        .with_child(
            ConstrainedBox::new(
                Container::new(list)
                    .with_padding(EdgeInsets::new(
                        OVERVIEW_HEADER_PADDING,
                        0.0,
                        OVERVIEW_HEADER_PADDING,
                        OVERVIEW_LIST_BOTTOM,
                    ))
                    .finish(),
            )
            .with_max_width(OVERVIEW_MAX_WIDTH)
            .finish(),
        )
        .finish();
    let content = Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(header)
        .with_child(list)
        .finish();
    let scroll = Scrollable::new(content, goble_ui::elements::Axis::Vertical)
        .with_state(state.overview_scroll.clone())
        .finish();
    Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(Expanded::new(scroll).finish())
        .finish()
}

/// 1424: one section's full list/page. The header (Back + title + count) is
/// pinned; every item scrolls under it, on the same conversation-card anatomy
/// the launcher's folded rows use. An empty section still states so honestly.
fn build_overview_section_page(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
    key: &str,
) -> Box<dyn Element> {
    let mut rows: Vec<Box<dyn Element>> = Vec::new();
    let mut empty = None;
    let (title, count) = match key {
        OVERVIEW_SIDE_QUESTIONS_SEE_ALL => {
            let on_side = actions.on_side_tab.clone();
            for question in &state.side_questions {
                let on_side = on_side.clone();
                rows.push(overview_icon_card(
                    app,
                    "side-question",
                    question.title.clone(),
                    question.active.then(|| "Open".to_string()),
                    question.active,
                    move || (on_side.borrow_mut())(SideTabAction::Add(SideTabKind::Agent)),
                ));
            }
            if rows.is_empty() {
                empty = Some("No side questions");
            }
            ("Side Questions", state.side_questions.len())
        }
        OVERVIEW_TASKS_SEE_ALL => {
            let tasks: Vec<_> = state
                .pane_background_tasks
                .get(&state.active_pane_id)
                .cloned()
                .unwrap_or_default();
            let on_side = actions.on_side_tab.clone();
            for task in &tasks {
                let label = if task.description.trim().is_empty() {
                    "Background task".to_string()
                } else {
                    task.description.clone()
                };
                let on_side = on_side.clone();
                let task_id = task.id.clone();
                let mark = StatusMark::new(StatusMarkKind::for_terminal(
                    task.is_running(),
                    task.status == goble_core::harness::ToolCallStatus::Error,
                ));
                rows.push(overview_icon_card_with_leading(
                    app,
                    mark.finish(),
                    label,
                    None,
                    false,
                    move || (on_side.borrow_mut())(SideTabAction::OpenTaskOutput(task_id.clone())),
                ));
            }
            if rows.is_empty() {
                empty = Some("No background tasks");
            }
            ("Background Tasks", tasks.len())
        }
        OVERVIEW_ARTIFACTS_SEE_ALL => {
            let on_open = actions.on_open_artifact.clone();
            for artifact in &state.artifacts {
                let on_open = on_open.clone();
                let path = artifact.path.clone();
                rows.push(overview_icon_card(
                    app,
                    "file",
                    artifact.title.clone(),
                    None,
                    false,
                    move || (on_open.borrow_mut())(path.clone()),
                ));
            }
            if rows.is_empty() {
                empty = Some("No artifacts");
            }
            ("Artifacts", state.artifacts.len())
        }
        _ => {
            empty = Some("Nothing here yet");
            ("Section", 0)
        }
    };

    let on_close = actions.on_close_overview_section_page.clone();
    let back_focus =
        state.overview_focus_key.borrow().as_deref() == Some(OVERVIEW_SECTION_BACK_FOCUS);
    let back = HoverRow::new(
        Flex::row()
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(SIDEBAR_LABEL_GAP)
            .with_child(
                Icon::new("arrow-left")
                    .with_size(14.0)
                    .with_theme_color(ColorToken::Text, app)
                    .finish(),
            )
            .with_child(
                Text::new("Back")
                    .with_font_size(SIDEBAR_TITLE_SIZE)
                    .with_line_height(SIDEBAR_TITLE_LINE / SIDEBAR_TITLE_SIZE)
                    .with_theme_color(ColorToken::Text, app)
                    .finish(),
            )
            .finish(),
    )
    .with_padding(EdgeInsets::new(8.0, 4.0, 10.0, 4.0))
    .with_corner_radius(SIDEBAR_ROW_RADIUS)
    .with_selected(back_focus)
    .with_on_click(move || (on_close.borrow_mut())())
    .finish();
    let header = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(SIDEBAR_TRAILING_GAP)
        .with_child(back)
        .with_child(
            Text::new(title)
                .with_font_size(SIDEBAR_TITLE_SIZE)
                .with_line_height(SIDEBAR_TITLE_LINE / SIDEBAR_TITLE_SIZE)
                .with_theme_color(ColorToken::Text, app)
                .with_max_lines(1)
                .finish(),
        )
        .with_child(overview_card_meta(app, count.to_string()))
        .with_child(Spacer::new().finish())
        .finish();
    let mut list = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(SIDEBAR_ROW_GAP);
    for row in rows {
        list = list.with_child(row);
    }
    if let Some(empty) = empty {
        list = list.with_child(
            Container::new(muted_line(app, empty))
                .with_padding(EdgeInsets::new(12.0, 8.0, 12.0, 8.0))
                .finish(),
        );
    }
    let list = Scrollable::new(list.finish(), Axis::Vertical)
        .with_state(state.overview_scroll.clone())
        .finish();
    Container::new(
        Flex::column()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(10.0)
            .with_child(header)
            .with_child(Expanded::new(list).finish())
            .finish(),
    )
    .with_padding(EdgeInsets::new(
        OVERVIEW_HEADER_PADDING,
        OVERVIEW_HEADER_PADDING,
        OVERVIEW_HEADER_PADDING,
        OVERVIEW_LIST_BOTTOM,
    ))
    .finish()
}

/// Reset every session-only menu/popover cell this module keeps on the UI
/// thread. The cells are shared by any app tree mounted on the thread, so
/// previews and tests reset them between scenes/tests; the running app keeps
/// one tree and does not call this.
#[cfg(test)]
pub(crate) fn reset_menu_session_state() {
    SIDE_TAB_SCROLL.with(|scroll| scroll.borrow_mut().reset());
    OVERVIEW_SCROLL.with(|scroll| scroll.borrow_mut().reset());
    OVERVIEW_HIGHLIGHT.with(|highlight| highlight.set(None));
    OVERVIEW_REVEALED.with(|revealed| revealed.set(None));
    OVERVIEW_WAS_OPEN.with(|open| open.set(false));
    SIDE_TAB_REVEAL.with(|reveal| reveal.set(None));
    let (submenu, highlight, keyboard) = more_submenu_state();
    *submenu.borrow_mut() = None;
    *highlight.borrow_mut() = 0;
    keyboard.set(false);
    *side_panel_menu_open().borrow_mut() = false;
    helpers::reset_menu_session_state();
    controls::reset_menu_session_state();
    #[cfg(not(target_os = "macos"))]
    titlebar::reset_menu_session_state();
}
