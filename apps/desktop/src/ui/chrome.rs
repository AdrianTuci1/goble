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
    SIDEBAR_PAINT_INSET, SIDEBAR_ROW_GAP, SIDEBAR_ROW_HEIGHT, SIDEBAR_ROW_PADDING_END,
    SIDEBAR_ROW_PADDING_START, SIDEBAR_ROW_RADIUS, SIDEBAR_TIME_SIZE, SIDEBAR_TITLE_LINE,
    SIDEBAR_TITLE_SIZE, SIDEBAR_TRAILING_GAP,
};
use goble_ui::elements::interactive::contains;
use goble_ui::elements::{
    popover, AppContext, Axis, Border, Clipped, ConstrainedBox, Container, CrossAxisAlignment,
    Divider, EdgeInsets, Element, Empty, EventContext, Expanded, Fill, Flex, HoverRow, Icon,
    KeyHandler, LayoutContext, MainAxisAlignment, MainAxisSize, MenuId, MenuPointer, Padding,
    PaintContext, Point, PopupMenu, PopupMenuItem, PopupMenuPosition, ScrollState, Scrollable,
    SearchInput, SizeConstraint, Spacer, Stack, Text, TextInput, Tooltip, TooltipPosition,
    TopbarButton,
};
use goble_ui::event::{DispatchedEvent, BUTTON_PRIMARY};
use goble_ui::geometry::{rectf, vec2f, PointF, RectF, Size2F, Vector2F};
use goble_ui::platform::text_atlas::{advance_width, FontWeight};
use goble_ui::theme::{ColorToken, FontFamily};

use crate::state::{SideTabAction, SideTabKind};
use crate::ui::browser::browser_tab_label;
use crate::ui::{DiffPanelAction, PaneKind, SideChatAction, SidebarView, UiActions, UiSnapshot};

#[path = "side_tabs.rs"]
mod side_tabs;
pub use side_tabs::build_side_tab_chip_preview;
#[doc(hidden)]
pub use side_tabs::{
    TAB_CLOSE_FADE, TAB_CLOSE_SIZE, TAB_FONT_SIZE, TAB_GAP, TAB_ICON_SIZE, TAB_PADDING_X,
    TAB_PADDING_Y, TAB_STRIP_SPACING,
};

/// The strip's height: the one row the window's chrome occupies.
pub const CHROME_HEIGHT: f32 = 44.0;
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
const MAIN_SECTION_RIGHT_PADDING: f32 = 12.0;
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

/// The room the window controls take at the strip's leading edge. On macOS the
/// OS draws the real traffic lights over this strip, so the whole band stays
/// clear of the sidebar toggle and navigation. Elsewhere the strip is compact
/// and the preview dots follow this edge inset; the dots' own width is part of
/// the reserved region either way, so the toggle always starts after it.
#[cfg(target_os = "macos")]
const TRAFFIC_INSET: f32 = 78.0;
#[cfg(not(target_os = "macos"))]
const TRAFFIC_INSET: f32 = 20.0;

/// The preview traffic lights: three 12 pt dots with 8 pt gaps (52 pt total).
/// macOS keeps the same clear spacing inside [`TRAFFIC_INSET`] for the
/// OS-drawn lights.
const TRAFFIC_LIGHT_SIZE: f32 = 12.0;
const TRAFFIC_LIGHT_GAP: f32 = 8.0;
const TRAFFIC_LIGHTS_WIDTH: f32 = TRAFFIC_LIGHT_SIZE * 3.0 + TRAFFIC_LIGHT_GAP * 2.0;

fn glyph(app: &AppContext, name: &'static str) -> Box<dyn Element> {
    // The topbar's own controls read in primary ink: the More dots, Overview
    // and the other bar glyphs are white, not muted.
    Icon::new(name)
        .with_size(CONTROL_ICON_SIZE)
        .with_theme_color(ColorToken::Text, app)
        .finish()
}

fn button(app: &AppContext, name: &'static str, tip: &'static str) -> Box<dyn Element> {
    Tooltip::new(
        TopbarButton::new(glyph(app, name))
            .with_size(CONTROL_BUTTON_SIZE)
            .with_corner_radius(CONTROL_BUTTON_SIZE / 2.0)
            .finish(),
        tip,
    )
    .with_position(TooltipPosition::Below)
    .finish()
}

fn button_small(app: &AppContext, name: &'static str, tip: &'static str) -> Box<dyn Element> {
    Tooltip::new(
        TopbarButton::new(
            Icon::new(name)
                .with_size(SMALL_ICON_SIZE)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        )
        .with_size(CONTROL_BUTTON_SIZE)
        .with_corner_radius(CONTROL_BUTTON_SIZE / 2.0)
        .finish(),
        tip,
    )
    .with_position(TooltipPosition::Below)
    .finish()
}

fn button_click<F: FnMut() + 'static>(
    app: &AppContext,
    name: &'static str,
    tip: &'static str,
    action: F,
) -> Box<dyn Element> {
    Tooltip::new(
        TopbarButton::new(glyph(app, name))
            .with_size(CONTROL_BUTTON_SIZE)
            .with_corner_radius(CONTROL_BUTTON_SIZE / 2.0)
            .with_on_click(action)
            .finish(),
        tip,
    )
    .with_position(TooltipPosition::Below)
    .finish()
}

/// The single top row, partitioned left to right: the sidebar section (lights,
/// sidebar toggle and navigation), the main section (the active conversation
/// name, More and the side-panel toggle), and — while the side panel is open —
/// the side-panel section (its tab chips, add-tab and window controls).
pub fn build_chrome_row(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    // The body's first column is the sidebar when it is shown; the strip's first
    // section takes exactly that width so the rule falls on the same boundary.
    // With the sidebar retracted the section shrinks to its controls, and the
    // main section starts immediately after them.
    let sidebar_shown = state.responsive.sidebar_shown(state.sidebar_visible);
    let sidebar_width = if sidebar_shown {
        state.sidebar_width
    } else {
        sidebar_controls_width()
    };

    // `traffic_lights` owns the whole leading band (the reserved inset plus the
    // lights' width), so the sidebar toggle and every nav control after it start
    // past the lights instead of underneath them. The nav controls live in their
    // own top-padded group: they center in the content band, while the lights
    // center on the full bar.
    let mut controls = Flex::row()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(CONTROL_SPACING);
    let on_sidebar = actions.on_toggle_sidebar.clone();
    let sidebar_open = state.sidebar_visible;
    // Q: DSH's panel-left artwork, lit while the sidebar is open and muted
    // while closed (the same glyph carries both states).
    let sidebar_button = Tooltip::new(
        TopbarButton::new(
            Icon::new(if sidebar_open {
                "panel-left-filled"
            } else {
                "panel-left-outline"
            })
            .with_size(CONTROL_ICON_SIZE)
            .with_theme_color(ColorToken::Text, app)
            .finish(),
        )
        .with_size(CONTROL_BUTTON_SIZE)
        .with_corner_radius(CONTROL_BUTTON_SIZE / 2.0)
        .with_on_click(move || (on_sidebar.borrow_mut())())
        .finish(),
        if sidebar_open {
            "Hide sidebar"
        } else {
            "Show sidebar"
        },
    )
    .with_position(TooltipPosition::Below)
    .finish();
    controls = controls.with_child(sidebar_button);
    // 772: per-window conversation/view history.
    let back = actions.on_nav_back.clone();
    let back_glyph = Icon::new("arrow-left")
        .with_size(ARROW_ICON_SIZE)
        .with_theme_color(
            if state.can_nav_back {
                ColorToken::Text
            } else {
                ColorToken::Muted
            },
            app,
        )
        .finish();
    controls = controls.with_child(
        Tooltip::new(
            TopbarButton::new(back_glyph)
                .with_size(CONTROL_BUTTON_SIZE)
                .with_corner_radius(CONTROL_BUTTON_SIZE / 2.0)
                .with_disabled(!state.can_nav_back)
                .with_on_click(move || (back.borrow_mut())())
                .finish(),
            "Back",
        )
        .with_position(TooltipPosition::Below)
        .finish(),
    );
    let forward = actions.on_nav_forward.clone();
    let forward_glyph = Icon::new("arrow-right")
        .with_size(ARROW_ICON_SIZE)
        .with_theme_color(
            if state.can_nav_forward {
                ColorToken::Text
            } else {
                ColorToken::Muted
            },
            app,
        )
        .finish();
    controls = controls.with_child(
        Tooltip::new(
            TopbarButton::new(forward_glyph)
                .with_size(CONTROL_BUTTON_SIZE)
                .with_corner_radius(CONTROL_BUTTON_SIZE / 2.0)
                .with_disabled(!state.can_nav_forward)
                .with_on_click(move || (forward.borrow_mut())())
                .finish(),
            "Forward",
        )
        .with_position(TooltipPosition::Below)
        .finish(),
    );
    let on_search = actions.on_spotlight.clone();
    controls = controls.with_child(
        Tooltip::new(
            TopbarButton::new(glyph(app, "search"))
                .with_size(CONTROL_BUTTON_SIZE)
                .with_corner_radius(CONTROL_BUTTON_SIZE / 2.0)
                .with_on_click(move || {
                    (on_search.borrow_mut())(crate::ui::spotlight::SpotlightAction::Open)
                })
                .finish(),
            "Search",
        )
        .with_position(TooltipPosition::Below)
        .finish(),
    );
    let controls = Container::new(controls.finish())
        .with_padding(EdgeInsets::new(
            0.0,
            SECTION_TOP_PADDING,
            0.0,
            SECTION_VERTICAL_PADDING,
        ))
        .finish();
    let leading = ConstrainedBox::new(
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(CONTROL_SPACING)
            .with_child(traffic_lights(app))
            .with_child(controls)
            .finish(),
    )
    .with_width(sidebar_width)
    .finish();

    // The main section names the active conversation in a rounded pill (V).
    // Clicking it turns the same pill into an inline editor; the modal rename
    // surface is suppressed for this inline mode.
    let selected_id = state.selected_id.clone();
    let inline_rename = state
        .sidebar_rename
        .as_ref()
        .filter(|rename| rename.inline && Some(&rename.id) == selected_id.as_ref());
    let title: Box<dyn Element> = if let Some(rename) = inline_rename {
        let on_change = actions.on_session_rename_draft.clone();
        let on_submit = actions.on_session_rename_commit.clone();
        let on_cancel = actions.on_session_rename_cancel.clone();
        let on_blur = actions.on_session_rename_commit.clone();
        let on_caret = actions.on_session_rename_caret.clone();
        // Editing keeps the title's exact footprint: no input frame, surface
        // or border — the bare text line is drawn in place, with only the
        // caret appearing to show that it is editable.
        let input = TextInput::new()
            .with_value(rename.draft.clone())
            .with_placeholder("Conversation name")
            .with_focused(rename.focused)
            .with_select_all(rename.select_all)
            .with_plain(true)
            // Fill exactly the narrowed editor box, but keep the value on one
            // natural-width line inside it: the line scrolls/clips rather
            // than wrapping to a second row or painting under More.
            .with_full_width(true)
            .with_line_scroll(true)
            .with_caret(rename.caret)
            .with_scroll(rename.scroll)
            .with_font_size(14.5)
            .with_font_weight(FontWeight::Regular)
            .with_on_change(move |value| (on_change.borrow_mut())(value))
            .with_on_caret_change(move |caret, scroll, select_all| {
                (on_caret.borrow_mut())(caret, scroll, select_all)
            })
            .with_on_submit(move || (on_submit.borrow_mut())())
            .with_on_focus_change(move |focused| {
                if !focused {
                    (on_blur.borrow_mut())();
                }
            })
            .finish();
        // Exactly the resting pill's box: same 10 pt side padding, same 26 pt
        // height, no vertical padding of its own, so the text does not move or
        // resize when editing starts.
        let editor = Container::new(input)
            .with_padding(EdgeInsets::new(10.0, 1.5, 10.0, 0.0))
            .finish();
        let panel_open_now = state.right_sidebar_open || state.side_panel_fraction > 0.0001;
        let controls = if !state.active_conversation_empty {
            2 + usize::from(!panel_open_now)
        } else {
            0
        };
        let update_w = if state.update.available.is_some() || state.update.ready_version.is_some() {
            110.0
        } else {
            0.0
        };
        let reserved = controls as f32 * CONTROL_BUTTON_SIZE
            + (controls as f32 + 1.0) * CONTROL_SPACING
            + update_w
            + 12.0;
        // The editor uses the SAME narrowed box and the SAME visible width as
        // the resting pill: the truncated label plus its 10 pt insets. At a
        // narrow width it must not jump to a wide minimum.
        let known_width = state.window_size.x > 0.0;
        let box_max = if known_width {
            (state.window_size.x - sidebar_width - reserved).max(40.0)
        } else {
            10_000.0
        };
        let max_chars = if known_width {
            (box_max / 8.5).floor() as usize
        } else {
            64
        };
        let shown = if max_chars < 4 {
            String::new()
        } else {
            truncate_label(&rename.draft, max_chars)
        };
        let natural_width = if shown.is_empty() {
            20.0
        } else {
            advance_width(&shown, 14.5, FontWeight::Regular, FontFamily::System, false) + 20.0
        };
        let editor_width = natural_width.min(box_max);
        let editor = ConstrainedBox::new(editor)
            .with_width(editor_width)
            .with_height(26.0)
            .finish();
        let key = actions.on_session_rename_commit.clone();
        let cancel = actions.on_session_rename_cancel.clone();
        KeyHandler::new(editor, move |pressed, modifiers| {
            if modifiers.command || modifiers.ctrl || modifiers.alt {
                return false;
            }
            match pressed {
                "Enter" => {
                    (key.borrow_mut())();
                    true
                }
                "Escape" => {
                    (cancel.borrow_mut())();
                    true
                }
                _ => false,
            }
        })
        .finish()
    } else {
        let name = active_conversation_name(state);
        let on_start = actions.on_inline_title_rename.clone();
        let id = selected_id.clone().unwrap_or_default();
        // The title gets only the width the trailing controls leave it; it
        // truncates (and then disappears) before it could run under them.
        let panel_open_now = state.right_sidebar_open || state.side_panel_fraction > 0.0001;
        let mut controls = if !state.active_conversation_empty {
            2 + usize::from(!panel_open_now)
        } else {
            0
        };
        let update_w = if state.update.available.is_some() || state.update.ready_version.is_some() {
            110.0
        } else {
            0.0
        };
        // Only the controls' own boxes plus the normal control gap and one
        // margin: the title may run right up to the row, like the icons do.
        let reserved = controls as f32 * CONTROL_BUTTON_SIZE
            + (controls as f32 + 1.0) * CONTROL_SPACING
            + update_w
            + 12.0;
        let known_width = state.window_size.x > 0.0;
        let box_max = if known_width {
            (state.window_size.x - sidebar_width - reserved).max(40.0)
        } else {
            10_000.0
        };
        let max_chars = if known_width {
            (box_max / 8.5).floor() as usize
        } else {
            64
        };
        let label_text = if max_chars < 4 {
            String::new()
        } else {
            truncate_label(&name, max_chars)
        };
        // The same measured visible width the inline editor uses, so entering
        // edit mode does not move the text or resize the box.
        let pill_width = if label_text.is_empty() {
            20.0
        } else {
            advance_width(
                &label_text,
                14.5,
                FontWeight::Regular,
                FontFamily::System,
                false,
            ) + 20.0
        }
        .min(box_max);
        let label: Box<dyn Element> = if label_text.is_empty() {
            Empty::new().finish()
        } else {
            Clipped::new(
                Text::new(label_text)
                    .with_font_size(14.5)
                    .with_weight(FontWeight::Regular)
                    .with_theme_color(ColorToken::Text, app)
                    .with_max_lines(1)
                    .finish(),
            )
            .finish()
        };
        // No chip at rest: the title is plain text and the rounded band only
        // appears under the pointer (where the tooltip names the action).
        let pill = HoverRow::new(label)
            .with_fill_width()
            .with_hover_token(ColorToken::Selected)
            // Same total vertical padding: the text sits 3px higher inside the
            // pill without changing the pill's box.
            // The pill stretches to the More chip; the text keeps the same
            // small inset on both sides.
            .with_padding(EdgeInsets::new(10.0, 5.0, 10.0, 7.0))
            .with_corner_radius(6.0)
            .with_on_click(move || (on_start.borrow_mut())(id.clone()))
            .finish();
        // No Tooltip wrapper here: a tooltip lays its child out at its natural
        // width, which would stop the pill short of the More chip. The whole
        // stretched pill remains the click target.
        // Natural width, capped at the space the trailing controls leave: on a
        // narrow window the pill shrinks (and its label clips) instead of
        // running under the buttons.
        let pill = ConstrainedBox::new(pill)
            .with_width(pill_width)
            .with_height(26.0)
            .finish();
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_child(pill)
            .finish()
    };
    let on_rename = actions.on_inline_title_rename.clone();
    let on_archive = actions.on_archive_conversation.clone();
    let on_copy = actions.on_copy_conversation_id.clone();
    let on_pin = actions.on_toggle_star.clone();
    let on_split_right = actions.on_split_right.clone();
    let on_split_down = actions.on_split_down.clone();
    let on_close = actions.on_close_pane.clone();
    let on_create = actions.on_create_submit.clone();
    let selected = state.selected_id.clone().unwrap_or_default();
    let pinned = state
        .conversations
        .iter()
        .find(|entry| entry.id == selected)
        .is_some_and(|entry| entry.starred);
    let pin_label = if pinned { "Unpin" } else { "Pin" };
    let id = selected.clone();
    let close_id = selected.clone();
    // The top level keeps only leaf actions and the two rows that open
    // flyouts; their options live in the flyout, not inline (DSH's behaviour).
    let entry = state
        .conversations
        .iter()
        .find(|entry| entry.id == selected)
        .cloned();
    let conversation_name = entry
        .as_ref()
        .map(|entry| entry.name.clone())
        .unwrap_or_default();
    let project_name = entry
        .as_ref()
        .map(|entry| {
            if !entry.folder.trim().is_empty() {
                entry.folder.clone()
            } else {
                std::path::Path::new(&entry.directory)
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_default()
            }
        })
        .unwrap_or_default();
    let copy_value = actions.on_copy_menu_value.clone();
    let copy_split_right = on_split_right.clone();
    let copy_split_down = on_split_down.clone();
    let copy_create = on_create.clone();
    let copy_name_action = copy_value.clone();
    let copy_id_action = copy_value.clone();
    let copy_project_action = copy_value;
    let name_for_copy = conversation_name.clone();
    let id_for_copy = selected.clone();
    let project_for_copy = project_name.clone();
    let split_children = vec![
        PopupMenuItem::new("Split right")
            .with_shortcut("⌘ Space")
            .with_on_select(move || (copy_split_right.borrow_mut())()),
        PopupMenuItem::new("Split down")
            .with_shortcut("⌘ ⇧ D")
            .with_on_select(move || (copy_split_down.borrow_mut())()),
        PopupMenuItem::new("Replace with new").with_on_select(move || (copy_create.borrow_mut())()),
    ];
    let mut name_item = PopupMenuItem::new("Conversation name").with_on_select(move || {
        (copy_name_action.borrow_mut())("Conversation name".to_string(), name_for_copy.clone())
    });
    if conversation_name.trim().is_empty() {
        name_item = name_item.disabled();
    }
    let id_available = !id_for_copy.trim().is_empty();
    let mut id_item = PopupMenuItem::new("Conversation id").with_on_select(move || {
        (copy_id_action.borrow_mut())("Conversation id".to_string(), id_for_copy.clone())
    });
    if !id_available {
        id_item = id_item.disabled();
    }
    let mut project_item = PopupMenuItem::new("Project name").with_on_select(move || {
        (copy_project_action.borrow_mut())("Project name".to_string(), project_for_copy.clone())
    });
    if project_name.trim().is_empty() {
        project_item = project_item.disabled();
    }
    let copy_children = vec![name_item, id_item, project_item];
    let more_items = vec![
        PopupMenuItem::new("Rename")
            .with_icon("pencil")
            .with_shortcut("⌘ R"),
        PopupMenuItem::new(pin_label).with_icon("pin"),
        PopupMenuItem::new("Archive")
            .with_icon("archive-arrow-down")
            .with_shortcut("⌘ ⇧ A"),
        PopupMenuItem::new("Split")
            .with_icon("square-split-horizontal")
            .with_children(split_children)
            .with_separator_before(),
        PopupMenuItem::new("Copy")
            .with_icon("files")
            .with_children(copy_children),
        PopupMenuItem::new("Close pane").with_separator_before(),
    ];
    let (submenu_index, submenu_highlight, submenu_keyboard) = more_submenu_state();
    let more = PopupMenu::new(button(app, "ellipsis-vertical", "More"), more_items)
        .with_open(state.chrome_more_open.clone())
        .with_position(PopupMenuPosition::BelowEnd)
        .with_max_height(popover::max_height(state.window_size.y))
        .with_window_width(state.window_size.x)
        .with_submenu_state(submenu_index, submenu_highlight, submenu_keyboard)
        .with_on_select(move |index| match index {
            0 => (on_rename.borrow_mut())(id.clone()),
            1 => (on_pin.borrow_mut())(id.clone()),
            2 => (on_archive.borrow_mut())(close_id.clone()),
            3 => (on_close.borrow_mut())(),
            _ => {}
        })
        .finish();
    // The panel must not be covered by the panes painted after the chrome.
    let mut more = Some(TopLayer::new(more).finish());
    // The panel section stays while the width transition is still landing, so
    // an opening/closing panel does not pop its own topbar before the sheet
    // has finished travelling.
    let panel_open = state.right_sidebar_open || state.side_panel_fraction > 0.0001;
    let panel_maximized = state.right_sidebar_open && state.side_panel_maximized;

    // Panel 1's trailing controls are the More menu and the Overview popover
    // only. Maximize/collapse and the side-panel toggle moved into panel 2's
    // section below (the panel's own section owns its window controls).
    let overview_anchor = Rc::new(RefCell::new(None::<RectF>));
    let overview_open = state.chrome_overview_open.clone();
    let overview_active = *overview_open.borrow();
    let toggle_overview = overview_open.clone();
    let overview_button = Tooltip::new(
        TopbarButton::new(
            Icon::new("overview")
                .with_size(SMALL_ICON_SIZE)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        )
        .with_size(CONTROL_BUTTON_SIZE)
        .with_corner_radius(CONTROL_BUTTON_SIZE / 2.0)
        .with_active(overview_active)
        .with_on_click(move || {
            let mut open = toggle_overview.borrow_mut();
            *open = !*open;
        })
        .finish(),
        "Overview",
    )
    .with_position(TooltipPosition::Below)
    .finish();
    let overview_button = AnchorProbe::new(overview_button, overview_anchor.clone()).finish();

    // Panel 1 always keeps its trailing controls — the 3-dot More menu and the
    // Overview launcher — whether the side panel is open or not: the agent's
    // own topbar must never lose them.
    let mut main_section = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(CONTROL_SPACING)
        .with_child(
            Expanded::new(
                Flex::row()
                    .with_cross_axis_alignment(CrossAxisAlignment::Center)
                    .with_child(title)
                    .finish(),
            )
            .finish(),
        );
    // The update offer sits first in the trailing group, before More/Overview:
    // a compact accent pill with equal space above and below its label, shown
    // only when an update is actually available.
    if state.update.available.is_some() || state.update.ready_version.is_some() {
        let dispatch = actions.settings.dispatch.clone();
        let label = Flex::row()
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(6.0)
            .with_child(
                Text::new("Update now")
                    .with_font_size(12.0)
                    .with_weight(FontWeight::Medium)
                    .with_theme_color(ColorToken::Text, app)
                    .finish(),
            )
            .with_child(
                Icon::new("download")
                    .with_size(14.0)
                    .with_theme_color(ColorToken::Text, app)
                    .finish(),
            )
            .finish();
        // The live accent (a custom one from Settings, else the preset's own
        // accent), not the neutral UI token.
        let accent = app.theme.custom_accent.unwrap_or_else(|| {
            // Appearance's default Accent channel is #2f71e3; the neutral
            // built-in accent is not what the page shows for an unset accent.
            let base = app.theme.accent.color();
            if base == goble_ui::ColorU::hex(0x9a9a9a) {
                goble_ui::ColorU::hex(0x2f71e3)
            } else {
                base
            }
        });
        let pill = Container::new(label)
            .with_background(Fill::Solid(accent))
            .with_corner_radius(12.0)
            .with_padding(EdgeInsets::new(10.0, 3.0, 10.0, 3.0))
            .finish();
        let hover = accent.mix(&app.theme.color(ColorToken::Text), 0.18);
        let update = HoverRow::new(pill)
            .with_padding(EdgeInsets::default())
            .with_corner_radius(12.0)
            .with_hover_color(hover)
            .with_on_click(move || {
                (dispatch.borrow_mut())(crate::ui::settings::state::SettingsAction::InstallUpdate)
            })
            .finish();
        main_section = main_section.with_child(update);
    }
    // Panel 1's trailing controls are always its own two icons — the More menu
    // and the Overview launcher — whether the side panel is open or closed.
    // An empty conversation is the welcome surface: it carries no More,
    // Overview or panel launchers in the general topbar.
    if !state.active_conversation_empty {
        main_section = main_section
            .with_child(more.take().expect("the More menu"))
            .with_child(overview_button);
    }
    // Panel 1 keeps the control that OPENS the side panel: with the panel
    // closed nothing in the strip could bring it back (the close control lives
    // in panel 2's section, which is only built while the panel is open).
    if !panel_open && !state.active_conversation_empty {
        let on_open = actions.on_toggle_right_sidebar.clone();
        let open_button = Tooltip::new(
            TopbarButton::new(
                Icon::new("panel-right-outline")
                    .with_size(CONTROL_ICON_SIZE)
                    .with_theme_color(ColorToken::Text, app)
                    .finish(),
            )
            .with_size(CONTROL_BUTTON_SIZE)
            .with_corner_radius(CONTROL_BUTTON_SIZE / 2.0)
            .with_on_click(move || (on_open.borrow_mut())())
            .finish(),
            "Open side panel",
        )
        .with_position(TooltipPosition::Below)
        .finish();
        main_section = main_section.with_child(open_button);
    }
    let main_section = main_section.finish();
    let main_section = Container::new(main_section)
        .with_padding(EdgeInsets::new(
            MAIN_SECTION_LEFT_PADDING,
            SECTION_TOP_PADDING,
            MAIN_SECTION_RIGHT_PADDING,
            SECTION_VERTICAL_PADDING,
        ))
        .finish();

    // The title starts at its panel's own left edge: the separator that
    // used to sit between the sidebar section and the main section is gone.
    let mut strip = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(leading);
    // No rule between the sidebar and the conversation title (owner): the
    // sheet and the title's own gap do the separating.
    let _ = sidebar_shown;
    // 771: Automations/Customizations only hide the CONTENT topbar. The
    // sidebar column's own strip (traffic lights, nav, search) stays.
    if state.automations_open || state.customizations_open {
        // 771: only the sidebar-width strip is chrome. The rest of the row is
        // the page's own background, so the content reads as owning the area.
        let sidebar_bar = ConstrainedBox::new(
            Container::new(strip.finish())
                .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
                .finish(),
        )
        .with_width(sidebar_width)
        .finish();
        let row = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_child(sidebar_bar)
            .with_child(
                Expanded::new(
                    // The band stays the general topbar's Surface; only the
                    // title and its trailing controls are absent.
                    Container::new(Empty::new().finish())
                        .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
                        .finish(),
                )
                .finish(),
            )
            .finish();
        let row = Container::new(row)
            .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
            .with_border(Border::bottom(1.0).with_border_color(app.theme.color(ColorToken::Border)))
            .finish();
        return ConstrainedBox::new(row).with_height(CHROME_HEIGHT).finish();
    }
    if panel_open {
        let maximized = panel_maximized;
        // The chip strip and its `+` are one measured row: the `+` sits
        // immediately after the last chip and travels/scrolls with it, so it is
        // never pinned over the window controls. Only the maximize/toggle
        // controls stay at the far right. With no open tab the section shows
        // nothing but those controls: Overview is the panel-1 launcher, not a
        // chip.
        let has_tabs = state
            .side_tabs
            .iter()
            .any(|kind| !matches!(*kind, SideTabKind::Overview | SideTabKind::NewTab));
        let tab_strip: Box<dyn Element> = if has_tabs {
            // A plain scrollable row of chips: every chip keeps its own press
            // handling (select / close), so a mouse click reaches it directly.
            // Drag-reorder and the measured auto-scroll scroller are disabled
            // until that path stops stealing the clicks.
            // No scroll container between the pointer and the chips: the row
            // is laid out directly in the bar so the chips own every press.
            TabStripScroller::new(app, state, actions).finish()
        } else {
            // With no open tab the panel shows the Overview menu in its body;
            // the "+" is not part of the bar in that state.
            Empty::new().finish()
        };
        let on_close = actions.on_toggle_right_sidebar.clone();
        // The general topbar keeps only the chips plus maximize and the
        // side-panel toggle; the review's own icons live in the review row.
        let on_max = actions.on_toggle_side_panel_maximized.clone();
        let max_button = Tooltip::new(
            TopbarButton::new(
                Icon::new(if maximized {
                    "fullscreen-exit"
                } else {
                    "fullscreen-enter"
                })
                .with_size(CONTROL_ICON_SIZE)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
            )
            .with_size(CONTROL_BUTTON_SIZE)
            .with_corner_radius(CONTROL_BUTTON_SIZE / 2.0)
            .with_on_click(move || (on_max.borrow_mut())())
            .finish(),
            if maximized {
                "Restore side panel"
            } else {
                "Maximize side panel"
            },
        )
        .with_position(TooltipPosition::Below)
        .finish();
        let close_button = Tooltip::new(
            TopbarButton::new(
                Icon::new("panel-right-filled")
                    .with_size(CONTROL_ICON_SIZE)
                    .with_theme_color(ColorToken::Text, app)
                    .finish(),
            )
            .with_size(CONTROL_BUTTON_SIZE)
            .with_corner_radius(CONTROL_BUTTON_SIZE / 2.0)
            .with_on_click(move || (on_close.borrow_mut())())
            .finish(),
            "Toggle side panel",
        )
        .with_position(TooltipPosition::Below)
        .finish();
        // The window controls are one trailing group. The tab strip's
        // section ends on the group's leading edge, so when the chips
        // overflow the `+` measures its exact 30 pt gap from that edge.
        let trailing_group = Flex::row()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(CONTROL_SPACING)
            .with_child(max_button)
            .with_child(close_button)
            .finish();
        let side_section = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(0.0)
            .with_child(Expanded::new(tab_strip).finish())
            .with_child(trailing_group)
            .finish();
        let side_section = Container::new(side_section)
            .with_padding(EdgeInsets::new(
                SIDE_SECTION_PADDING,
                SECTION_TOP_PADDING,
                SIDE_SECTION_PADDING,
                SECTION_VERTICAL_PADDING,
            ))
            .finish();
        // The strip's panel-2 section must start on the body's own split
        // boundary, so the topbar rule and the panel hairline are the same
        // vertical line. Mirror the body's geometry exactly: the sheet keeps
        // `WORKSPACE_MARGIN` inside the shell (sidebar or window edge), the pane
        // area cancels its right inset by `PANE_INSET + 1`, and the split takes
        // its ratio of that area.
        let window_width = state.window_size.x;
        let body_sidebar_width = if sidebar_shown {
            state.sidebar_width
        } else {
            0.0
        };
        let content_width = (window_width - body_sidebar_width - SEPARATOR_WIDTH).max(0.0);
        // The sheet is flush to the topbar and the sidebar and keeps
        // `WORKSPACE_MARGIN` on its right, so the panel section's boundary
        // follows the sheet, not the window edge. The width still animates
        // with the body's own `side_panel_fraction`; the three-section
        // segmentation itself is unchanged.
        let sheet_width = (content_width - crate::ui::shell::WORKSPACE_MARGIN).max(0.0);
        let side_width = if maximized {
            sheet_width
        } else {
            sheet_width
                * crate::ui::build::resolved_side_split_ratio(state.side_split_ratio, sheet_width)
                * state.side_panel_fraction.clamp(0.0, 1.0)
        };
        let boundary_x = body_sidebar_width + SEPARATOR_WIDTH + (sheet_width - side_width);
        let side_section_width = if maximized {
            content_width
        } else {
            (window_width - boundary_x - SIDE_SECTION_LEFT_OFFSET).max(0.0)
        };
        // The first frame (and a headless test) can build before the window
        // measures itself: fall back to the flexible section until the width is
        // known, so the chips are never laid out at zero width.
        let side_section = if window_width > 0.0 {
            ConstrainedBox::new(side_section)
                .with_width(side_section_width)
                .finish()
        } else {
            Expanded::new(side_section).finish()
        };
        if maximized {
            // 282: panel 2 owns the whole content column; the sidebar column
            // and its rule stay in place and the panel-1 title is not drawn.
            strip = strip.with_child(side_section);
        } else {
            strip = strip.with_child(Expanded::new(main_section).finish());
            // The panel-1/panel-2 rule is also the split's drag handle: the
            // same resize the body's hairline performs, in the topbar.
            strip = strip
                .with_child(split_separator(app, state, actions, sheet_width))
                .with_child(side_section);
        }
    } else {
        strip = strip.with_child(Expanded::new(main_section).finish());
    }
    // The strip is the full bar height; each section carries the 2 pt quiet band
    // as its own top inset, so its controls center in the 40 pt content band.
    // The traffic lights span the full bar and center on its middle line.
    let strip = ConstrainedBox::new(strip.finish())
        .with_height(CHROME_HEIGHT)
        .finish();
    let row = Container::new(strip)
        .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
        .finish();

    // The Overview panel is a real anchored popover, not a menu bolted onto the
    // button: the button records its rect and the popover lays itself below it.
    // It is queued into the window's last-painted hover layer, so it paints
    // above the body, the sidebar and the side panel rather than being covered
    // by the next sibling.
    let close_overview: Rc<RefCell<dyn FnMut()>> = {
        let open = state.chrome_overview_open.clone();
        Rc::new(RefCell::new(move || *open.borrow_mut() = false))
    };
    let (popover_content, popover_actions) =
        build_overview_popover_content(app, state, actions, close_overview.clone());
    let popover = OverviewPopover::new(
        state.chrome_overview_open.clone(),
        overview_anchor,
        popover_content,
        popover_actions,
        close_overview,
    )
    .finish();
    Stack::new()
        .with_children(vec![TopbarDragSurface::new(row).finish()])
        .with_overlay(popover, vec2f(0.0, 0.0))
        .finish()
}

fn traffic_lights(app: &AppContext) -> Box<dyn Element> {
    let mut row = Flex::row()
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(TRAFFIC_LIGHT_GAP);
    // A zero-width sizer fixes the row's height at the dot size on macOS, where
    // no preview dots are drawn, so the band is always CHROME_HEIGHT tall.
    if cfg!(target_os = "macos") {
        row = row.with_child(
            Empty::new()
                .with_size(vec2f(0.0, TRAFFIC_LIGHT_SIZE))
                .finish(),
        );
    }
    if !cfg!(target_os = "macos") {
        for color in ["#ff5f57", "#febc2e", "#28c840"] {
            row = row.with_child(
                Container::new(
                    Empty::new()
                        .with_size(vec2f(TRAFFIC_LIGHT_SIZE, TRAFFIC_LIGHT_SIZE))
                        .finish(),
                )
                .with_background(Fill::Solid(ColorU::hex(
                    u32::from_str_radix(color.trim_start_matches('#'), 16).unwrap_or(0),
                )))
                .with_corner_radius(TRAFFIC_LIGHT_SIZE / 2.0)
                .finish(),
            );
        }
    }
    let _ = app;
    // The reserved band is this element's own width, so the sidebar toggle and
    // navigation that follow it in the leading flex are always laid out past
    // the lights. macOS keeps the whole inset clear for the OS-drawn lights;
    // elsewhere the preview dots sit after the (smaller) edge inset.
    //
    // The vertical padding makes this band exactly CHROME_HEIGHT tall, so the
    // leading flex centers the 12 pt dots on the full bar's middle line rather
    // than pinning them to the top or to the controls' content band.
    let vertical = (CHROME_HEIGHT - TRAFFIC_LIGHT_SIZE) / 2.0;
    ConstrainedBox::new(
        Container::new(row.finish())
            .with_padding(EdgeInsets::new(TRAFFIC_INSET, vertical, 0.0, vertical))
            .finish(),
    )
    .with_width(TRAFFIC_INSET + traffic_preview_width())
    .finish()
}

/// The preview dots' width on platforms where the app draws them. macOS keeps
/// the same space inside [`TRAFFIC_INSET`] for the OS-drawn lights, so it adds
/// nothing after the inset.
fn traffic_preview_width() -> f32 {
    if cfg!(target_os = "macos") {
        0.0
    } else {
        TRAFFIC_LIGHTS_WIDTH
    }
}

/// The width the leading section needs when the sidebar is hidden: the reserved
/// traffic band, the four controls, and the gaps between all five children.
fn sidebar_controls_width() -> f32 {
    TRAFFIC_INSET + traffic_preview_width() + CONTROL_SPACING * 4.0 + CONTROL_BUTTON_SIZE * 4.0
}

/// The bar's empty surface starts the native window drag. Interactive children
/// get the press first; only an unconsumed press moves the window, so the split
/// handle and every control keep their gesture.
struct TopbarDragSurface {
    child: Box<dyn Element>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl TopbarDragSurface {
    fn new(child: Box<dyn Element>) -> Self {
        Self {
            child,
            size: None,
            origin: None,
        }
    }
    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for TopbarDragSurface {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = self.child.layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }
    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        self.child.paint(origin, ctx, app);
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
        if let DispatchedEvent::MouseDown { position, button } = event {
            if *button == BUTTON_PRIMARY {
                if let (Some(size), Some(origin)) = (self.size, self.origin) {
                    let inside = position.x >= origin.x()
                        && position.x <= origin.x() + size.x
                        && position.y >= origin.y()
                        && position.y <= origin.y() + size.y;
                    if inside {
                        let consumed = self.child.dispatch_event(event, ctx, app);
                        if consumed {
                            return true;
                        }
                        app.window_control.start_window_drag();
                        return true;
                    }
                }
            }
        }
        self.child.dispatch_event(event, ctx, app)
    }
}

/// A 1 px section rule that is also the side split's drag handle: hovering it
/// shows the east-west resize cursor and dragging changes `side_split_ratio`,
/// exactly like the hairline in the body. The rule itself is a short, centred
/// line; the hit area is a few pixels wider so the handle is grabbable.
struct TopbarSplitSeparator {
    app_rule: goble_ui::ColorU,
    ratio: f32,
    span: f32,
    on_start: Rc<RefCell<dyn FnMut()>>,
    on_move: Rc<RefCell<dyn FnMut(f32)>>,
    on_end: Rc<RefCell<dyn FnMut()>>,
    dragging: bool,
    start_x: f32,
    start_ratio: f32,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

const TOPBAR_SPLIT_HIT: f32 = 9.0;

fn split_separator(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
    span: f32,
) -> Box<dyn Element> {
    Box::new(TopbarSplitSeparator {
        app_rule: app.theme.color(ColorToken::Border),
        ratio: state.side_split_ratio,
        span: span.max(1.0),
        on_start: actions.on_side_split_drag_start.clone(),
        on_move: actions.on_side_split_drag_move.clone(),
        on_end: actions.on_side_split_drag_end.clone(),
        dragging: false,
        start_x: 0.0,
        start_ratio: state.side_split_ratio,
        size: None,
        origin: None,
    })
}

impl Element for TopbarSplitSeparator {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        let size = vec2f(
            TOPBAR_SPLIT_HIT.min(constraint.max.x.max(0.0)),
            CHROME_HEIGHT.min(constraint.max.y.max(0.0)),
        );
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size else { return };
        let bounds = rectf(origin.x, origin.y, size.x, size.y);
        let hovered = ctx.hovered(bounds);
        if hovered || self.dragging {
            app.window_control
                .set_cursor(goble_ui::platform::window::CursorKind::EwResize);
        }
        if let Some(renderer) = ctx.renderer.as_mut() {
            let inset = 7.0;
            let height = (CHROME_CONTENT_HEIGHT - inset * 2.0).max(1.0);
            let top = origin.y + (CHROME_HEIGHT - height) / 2.0;
            renderer.fill_rounded_rect(
                rectf(
                    origin.x + (size.x - SEPARATOR_WIDTH) / 2.0,
                    top,
                    SEPARATOR_WIDTH,
                    height,
                ),
                self.app_rule,
                0.0,
            );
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
        _ctx: &mut EventContext,
        app: &AppContext,
    ) -> bool {
        let (Some(size), Some(origin)) = (self.size, self.origin) else {
            return false;
        };
        let bounds = rectf(origin.x(), origin.y(), size.x, size.y);
        let inside = |x: f32, y: f32| {
            x >= bounds.min_x() && x <= bounds.max_x() && y >= bounds.min_y() && y <= bounds.max_y()
        };
        match event {
            DispatchedEvent::MouseDown { position, button } if *button == BUTTON_PRIMARY => {
                if inside(position.x, position.y) {
                    self.dragging = true;
                    self.start_x = position.x;
                    self.start_ratio = self.ratio;
                    (self.on_start.borrow_mut())();
                    return true;
                }
            }
            DispatchedEvent::MouseMove { position }
                if app.pointer_down.get()
                    && (position.x - origin.x()).abs() <= 32.0
                    && position.y >= origin.y()
                    && position.y <= origin.y() + CHROME_HEIGHT =>
            {
                // The tree is rebuilt every frame, so the drag is derived from
                // the global pointer state and the live boundary, not from a
                // field that a repaint would reset.
                let ratio = (self.ratio + (origin.x() - position.x) / self.span).clamp(0.25, 0.75);
                self.ratio = ratio;
                self.dragging = true;
                (self.on_move.borrow_mut())(ratio);
                return true;
            }
            DispatchedEvent::MouseUp { button, .. }
                if *button == BUTTON_PRIMARY && self.dragging =>
            {
                self.dragging = false;
                (self.on_end.borrow_mut())();
                return true;
            }
            _ => {}
        }
        false
    }
}

/// A nav control whose action is not available yet: the muted glyph reads as
/// disabled, while the tooltip still names the eventual control.
fn disabled_button(app: &AppContext, name: &'static str, tip: &'static str) -> Box<dyn Element> {
    Tooltip::new(
        TopbarButton::new(
            Icon::new(name)
                .with_size(CONTROL_ICON_SIZE)
                .with_theme_color(ColorToken::Border, app)
                .finish(),
        )
        .with_size(CONTROL_BUTTON_SIZE)
        .with_corner_radius(CONTROL_BUTTON_SIZE / 2.0)
        .finish(),
        tip,
    )
    .with_position(TooltipPosition::Below)
    .finish()
}

/// The active conversation's display name, or the fresh-pane placeholder. The
/// strip shows only this run; the folder crumb is deliberately gone.
fn active_conversation_name(state: &UiSnapshot) -> String {
    let id = state.selected_id.as_deref();
    id.and_then(|id| state.conversations.iter().find(|entry| entry.id == id))
        .map(|entry| entry.name.clone())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "New Agent".to_string())
}

/// 284: the "+" control opens the in-panel Add-tab surface, not a popup.
fn side_tab_add_menu(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    let on_add = actions.on_side_tab.clone();
    let toggle = move || {
        (on_add.borrow_mut())(SideTabAction::Add(SideTabKind::NewTab));
    };
    // 376: the "+" is active while the New tab chip is the current tab.
    let active = state.side_tabs.get(state.active_side_tab) == Some(&SideTabKind::NewTab);
    let button = Tooltip::new(
        TopbarButton::new(
            Icon::new("plus")
                .with_size(14.0)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        )
        .with_size(28.0)
        .with_corner_radius(7.0)
        .with_active(active)
        .with_on_click(toggle)
        .finish(),
        "Add tab",
    )
    .with_position(TooltipPosition::Below)
    .finish();
    button
}

/// Fit a label into a one-line chip without inventing different text: take a
/// prefix and an ellipsis when the run would be too long.
fn truncate_label(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut truncated: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    truncated.push('…');
    truncated
}

/// The chip strip's width measurements, used to reveal the tab the state says
/// is selected. These mirror `side_tabs.rs`'s chip geometry: the strip measures
/// each chip at its natural label width, then clips and offsets the whole row.
pub const TAB_STRIP_GAP: f32 = 4.0;
/// The chip row's height: the strip centres it on the bar's middle line.
const TAB_STRIP_CHIP_HEIGHT: f32 = 30.0;

/// The panel-2 tab strip: the measured chip row inside a clipped, horizontally
/// scrollable viewport. It reveals the selected chip when the selection or the
/// viewport changes, so choosing an off-screen tab still shows its chip; a
/// wheel after that moves the offset freely (the reveal does not re-run until
/// the selection changes again).
struct TabStripScroller {
    scrollable: Scrollable,
    add: Box<dyn Element>,
    widths: Vec<f32>,
    active: usize,
    tabs: usize,
    scroll: Rc<RefCell<ScrollState>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
    scroll_size: Vector2F,
    overflow: bool,
    pointer: Option<Vector2F>,
}

/// The gap between the chips' viewport and the fixed `+` control while the
/// chips still fit.
const TAB_STRIP_ADD_GAP: f32 = 4.0;
/// 1288: when the chips overflow, the `+` keeps EXACTLY this distance from the
/// trailing window-control group (maximize + toggle). The strip's own trailing
/// edge is the group's leading edge, so the `+` is placed 30 pt in from it.
pub const TAB_STRIP_TRAILING_GAP: f32 = 30.0;
/// The width of the mask that dissolves the trailing, partially clipped chip
/// into the bar. It is clipped to the chips' own viewport, so it can never
/// paint over the fixed `+` or the window controls to its right.
pub const TAB_STRIP_FADE_WIDTH: f32 = 24.0;

impl TabStripScroller {
    fn new(app: &AppContext, state: &UiSnapshot, actions: &UiActions) -> Self {
        let mut widths = Vec::new();
        let mut active = 0;
        for (index, kind) in state.side_tabs.iter().enumerate() {
            if matches!(*kind, SideTabKind::Overview | SideTabKind::NewTab) {
                continue;
            }
            if index == state.active_side_tab {
                active = widths.len();
            }
            let label_text: String = if *kind == SideTabKind::FileTab {
                state
                    .side_file_tab
                    .as_deref()
                    .map(|path| path.rsplit('/').next().unwrap_or(path).to_string())
                    .unwrap_or_else(|| "File".to_string())
            } else if *kind == SideTabKind::Browser {
                browser_tab_label(state)
            } else if let Some(id) = kind.preview_id() {
                // The chip draws the file name, so the measuring pass must use
                // the same name; `Image`/`Video` would under-measure the chip
                // and clip the trailing characters.
                state
                    .preview_tabs
                    .iter()
                    .find(|tab| tab.id == id)
                    .map(|tab| tab.path.rsplit('/').next().unwrap_or(&tab.path).to_string())
                    .unwrap_or_else(|| kind.title().to_string())
            } else {
                kind.title().to_string()
            };
            let label = advance_width(
                &label_text,
                12.5,
                FontWeight::Medium,
                FontFamily::System,
                false,
            );
            // The same function the chip element lays itself out with: the
            // close x overlays the label and adds no width, so the measuring
            // pass and the painted chip cannot drift apart.
            widths.push(side_tabs::chip_natural_width(label));
        }
        let tabs = widths.len();
        let scroll = side_tab_scroll();
        // Only the chips live inside the clipped, scrollable viewport. The `+`
        // is a sibling OUTSIDE it: while there is room it sits immediately
        // after the last chip; when the row overflows it stops exactly 30 pt
        // before the window controls and the chips clip/scroll behind it.
        let scrollable = Scrollable::new(
            side_tabs::build_tab_strip(app, state, actions),
            Axis::Horizontal,
        )
        .with_state(Rc::clone(&scroll));
        let add = side_tab_add_menu(app, state, actions);
        Self {
            scrollable,
            add,
            widths,
            active,
            tabs,
            scroll,
            size: None,
            origin: None,
            scroll_size: Vector2F::zero(),
            overflow: false,
            pointer: None,
        }
    }

    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }

    /// The natural width of the chip row, gaps included.
    fn chips_width(&self) -> f32 {
        if self.tabs == 0 {
            0.0
        } else {
            self.widths.iter().sum::<f32>() + TAB_STRIP_GAP * (self.tabs - 1) as f32
        }
    }

    fn reveal_selected(&self, viewport: f32) {
        if viewport <= 0.0 || self.widths.is_empty() {
            return;
        }
        // The viewport is measured in subpixel layout units and can differ by
        // a fraction between two frames with identical content (the text
        // atlas rounds advances). Quantise it, so a manual horizontal scroll
        // is not mistaken for a selection change and snapped back to the
        // selected chip every frame.
        // Only a selection change re-reveals. A viewport that settles a few
        // points after the first frame (or a live resize) must not snap a
        // manual horizontal scroll back to the selected chip.
        let key = (self.active, self.tabs);
        let already = SIDE_TAB_REVEAL.with(|last| last.get() == Some(key));
        if already {
            return;
        }
        SIDE_TAB_REVEAL.with(|last| last.set(Some(key)));

        let mut state = self.scroll.borrow_mut();
        let current = state.offset();
        let max = state.max_offset();
        let start =
            self.widths.iter().take(self.active).sum::<f32>() + TAB_STRIP_GAP * self.active as f32;
        let end = start + self.widths.get(self.active).copied().unwrap_or(0.0);
        let target = if start < current {
            start
        } else if end > current + viewport {
            end - viewport
        } else {
            current
        }
        .clamp(0.0, max);
        if (target - current).abs() > 0.5 {
            state.scroll_by(target - current);
        }
    }

    /// The trailing mask, in window coordinates, while chips remain clipped
    /// past the viewport's right edge. It is derived from the measured chip row
    /// and the real scroll offset: no overflow (the row fits) and the end of
    /// the row (nothing left to scroll to) both return `None`, so the fade is
    /// never permanent. It spans the chips' own clipped viewport only, never
    /// the fixed `+` or the window controls.
    fn trailing_fade_rect(&self, origin: Vector2F, chips_y: f32) -> Option<RectF> {
        if !self.overflow || self.scroll_size.x <= 0.0 {
            return None;
        }
        let offset = self.scroll.borrow().painted_offset();
        let max = self.scroll.borrow().max_offset();
        if max - offset <= 0.5 {
            return None;
        }
        let width = TAB_STRIP_FADE_WIDTH.min(self.scroll_size.x);
        Some(rectf(
            origin.x + self.scroll_size.x - width,
            chips_y,
            width,
            self.scroll_size.y,
        ))
    }

    fn pointer_inside(&self, position: Vector2F) -> bool {
        let Some(origin) = self.origin else {
            return false;
        };
        position.x >= origin.x()
            && position.x <= origin.x() + self.scroll_size.x
            && position.y >= origin.y()
            && position.y <= origin.y() + self.size.map(|size| size.y).unwrap_or(0.0)
    }
}

impl Element for TabStripScroller {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let add_size = self.add.layout(
            SizeConstraint::new(Vector2F::zero(), constraint.max),
            ctx,
            app,
        );
        let height = constraint.max.y.max(add_size.y);
        // Chips centre on the bar's own middle line: the scroll viewport is the
        // chip row's height, not the full strip.
        let chips_height = TAB_STRIP_CHIP_HEIGHT.min(height);
        let available = constraint.max.x.max(0.0);
        let trailing_room = add_size.x + TAB_STRIP_ADD_GAP + TAB_STRIP_TRAILING_GAP;
        let trailing = if available >= trailing_room {
            TAB_STRIP_TRAILING_GAP
        } else {
            0.0
        };
        let viewport_limit = (available - add_size.x - TAB_STRIP_ADD_GAP - trailing).max(0.0);
        let natural = self.chips_width();
        self.overflow = natural > viewport_limit + 0.5;
        let viewport_width = natural.min(viewport_limit);
        self.scroll_size = self.scrollable.layout(
            SizeConstraint::new(
                vec2f(viewport_width, chips_height),
                vec2f(viewport_width, chips_height),
            ),
            ctx,
            app,
        );
        self.reveal_selected(self.scroll_size.x);
        // While the chips fit, the row ends immediately after the `+`; when
        // they overflow it takes the whole section so the `+` can stop 30 pt
        // short of the trailing controls.
        let width = if self.overflow {
            available
        } else {
            (self.scroll_size.x + TAB_STRIP_ADD_GAP + add_size.x).min(available)
        };
        let size = vec2f(width, height);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let size = self.size.unwrap_or(Vector2F::zero());
        let chips_y = origin.y + ((size.y - self.scroll_size.y) / 2.0).max(0.0);
        self.scrollable.paint(vec2f(origin.x, chips_y), ctx, app);
        // The chips are clipped by the viewport, so the trailing one would end
        // in a sharp cut. Paint the bar's own material over the last band of
        // the viewport, ramping to opaque at its edge: the chip's fill and label
        // dissolve into the bar instead. It is painted after the clipped row
        // and before the `+`, and its rect stops at the viewport edge, so the
        // add control and the window controls are untouched.
        if let Some(fade) = self.trailing_fade_rect(vec2f(origin.x, origin.y), chips_y) {
            if let Some(renderer) = ctx.renderer.as_mut() {
                renderer.fill_rect_fade_left(fade, app.theme.color(ColorToken::Surface), 0.0);
            }
        }
        let add_size = self.add.size().unwrap_or(Vector2F::zero());
        let add_x = if self.overflow {
            (origin.x + size.x - TAB_STRIP_TRAILING_GAP - add_size.x).max(origin.x)
        } else {
            origin.x + self.scroll_size.x + TAB_STRIP_ADD_GAP
        };
        self.add.paint(
            vec2f(add_x, origin.y + (size.y - add_size.y) / 2.0),
            ctx,
            app,
        );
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
        if let DispatchedEvent::MouseMove { position } = event {
            self.pointer = Some(*position);
        }
        // A press outside the clipped viewport belongs to the `+`, never to a
        // chip the strip has scrolled out of sight.
        let pointer_inside = match event {
            DispatchedEvent::MouseDown { position, .. }
            | DispatchedEvent::MouseUp { position, .. } => self.pointer_inside(*position),
            _ => self
                .pointer
                .map(|position| self.pointer_inside(position))
                .unwrap_or(false),
        };
        if pointer_inside
            || !matches!(event, DispatchedEvent::Scroll { .. })
                && !matches!(
                    event,
                    DispatchedEvent::MouseDown { .. } | DispatchedEvent::MouseUp { .. }
                )
        {
            if self.scrollable.dispatch_event(event, ctx, app) {
                return true;
            }
        }
        self.add.dispatch_event(event, ctx, app)
    }
}

/// Records the rect the Overview trigger painted at. The popover is anchored
/// to the control that opens it, and the control paints before the popover in
/// the same frame.
struct AnchorProbe {
    child: Box<dyn Element>,
    rect: Rc<RefCell<Option<RectF>>>,
}

impl AnchorProbe {
    fn new(child: Box<dyn Element>, rect: Rc<RefCell<Option<RectF>>>) -> Self {
        Self { child, rect }
    }
}

impl Element for AnchorProbe {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        self.child.layout(constraint, ctx, app)
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        let size = self.child.size().unwrap_or(Vector2F::zero());
        *self.rect.borrow_mut() = Some(RectF::new(
            PointF::new(origin.x, origin.y),
            Size2F::new(size.x, size.y),
        ));
        self.child.paint(origin, ctx, app);
    }

    fn size(&self) -> Option<Vector2F> {
        self.child.size()
    }

    fn origin(&self) -> Option<Point> {
        self.child.origin()
    }

    fn dispatch_event(
        &mut self,
        event: &DispatchedEvent,
        ctx: &mut EventContext,
        app: &AppContext,
    ) -> bool {
        self.child.dispatch_event(event, ctx, app)
    }
}

/// One row of the Overview popover that the keyboard can land on.
struct OverviewAction {
    run: Rc<RefCell<dyn FnMut()>>,
    /// A section fold stays open; an action row closes the popover after it
    /// runs, the way choosing a menu item does.
    closes: bool,
}

/// The Overview popover's anchored panel.
///
/// The panel is queued into `AppContext::hover_chips`, the window's last paint,
/// so it is drawn above the shell body rather than under the next sibling. The
/// element itself has the panel's laid-out size so `bounds()` is the panel's
/// rect, but `Stack` overlays do not grow the strip.
struct OverviewPopover {
    open: Rc<RefCell<bool>>,
    anchor: Rc<RefCell<Option<RectF>>>,
    content: Rc<RefCell<Box<dyn Element>>>,
    actions: Vec<OverviewAction>,
    on_close: Rc<RefCell<dyn FnMut()>>,
    window: Option<Vector2F>,
    pointer_inside: bool,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl OverviewPopover {
    fn new(
        open: Rc<RefCell<bool>>,
        anchor: Rc<RefCell<Option<RectF>>>,
        content: Rc<RefCell<Box<dyn Element>>>,
        actions: Vec<OverviewAction>,
        on_close: Rc<RefCell<dyn FnMut()>>,
    ) -> Self {
        Self {
            open,
            anchor,
            content,
            actions,
            on_close,
            window: None,
            pointer_inside: false,
            size: None,
            origin: None,
        }
    }

    fn width(&self) -> f32 {
        match self.window {
            Some(window) => popover::width((window.x - popover::EDGE_MARGIN * 2.0).max(0.0)),
            None => popover::WIDTH,
        }
    }

    fn cap(&self) -> Option<f32> {
        self.window.map(|window| popover::max_height(window.y))
    }

    /// Below the trigger and trailing-aligned with it, then clamped inside the
    /// window's edges. `None` for the window (an offline tree laid out loose)
    /// means there is no edge to clamp against.
    fn place(&self, size: Vector2F) -> Vector2F {
        let anchor = *self.anchor.borrow();
        let Some(window) = self.window else {
            return match anchor {
                Some(anchor) => vec2f(anchor.max_x() - size.x, anchor.max_y() + popover::GAP),
                None => vec2f(0.0, CHROME_HEIGHT + popover::GAP),
            };
        };
        let (x, y) = match anchor {
            Some(anchor) => (anchor.max_x() - size.x, anchor.max_y() + popover::GAP),
            None => (
                window.x - size.x - popover::EDGE_MARGIN,
                CHROME_HEIGHT + popover::GAP,
            ),
        };
        vec2f(
            x.min(window.x - size.x - popover::EDGE_MARGIN)
                .max(popover::EDGE_MARGIN),
            y.min(window.y - size.y - popover::EDGE_MARGIN)
                .max(popover::EDGE_MARGIN),
        )
    }

    fn close(&self) {
        (self.on_close.borrow_mut())();
        OVERVIEW_HIGHLIGHT.with(|highlight| highlight.set(None));
        overview_scroll().borrow_mut().reset();
    }

    fn handle_key(&mut self, event: &DispatchedEvent) -> bool {
        if !*self.open.borrow() {
            return false;
        }
        let DispatchedEvent::KeyDown { key, modifiers } = event else {
            return false;
        };
        // A chorded key belongs to the workspace behind the popover; only the
        // popover's own navigation keys are taken.
        if modifiers.command || modifiers.ctrl || modifiers.alt {
            return false;
        }
        match key.as_str() {
            "Escape" => {
                self.close();
                true
            }
            "ArrowDown" | "ArrowUp" => {
                let len = self.actions.len();
                if len == 0 {
                    return true;
                }
                let down = key == "ArrowDown";
                let next = match OVERVIEW_HIGHLIGHT.with(Cell::get) {
                    Some(current) => {
                        let current = current.min(len - 1) as isize;
                        let delta = if down { 1 } else { -1 };
                        (current + delta).rem_euclid(len as isize) as usize
                    }
                    // No row is highlighted on open: the first Down starts at
                    // the top, the first Up at the bottom.
                    None if down => 0,
                    None => len - 1,
                };
                OVERVIEW_HIGHLIGHT.with(|highlight| highlight.set(Some(next)));
                true
            }
            "Enter" => {
                let len = self.actions.len();
                if len == 0 {
                    return true;
                }
                // Opening the popover highlights nothing; Enter before the
                // pointer or a key highlights a row does nothing.
                let Some(index) = OVERVIEW_HIGHLIGHT.with(Cell::get) else {
                    return true;
                };
                let action = &self.actions[index.min(len - 1)];
                (action.run.borrow_mut())();
                if action.closes {
                    self.close();
                }
                true
            }
            _ => false,
        }
    }
}

impl Element for OverviewPopover {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        self.window = constraint.max.x.is_finite().then_some(constraint.max);
        if !*self.open.borrow() {
            self.pointer_inside = false;
            OVERVIEW_HIGHLIGHT.with(|highlight| highlight.set(None));
            overview_scroll().borrow_mut().reset();
            self.size = None;
            return Vector2F::zero();
        }
        let width = self.width();
        let cap = self
            .cap()
            .filter(|cap| cap.is_finite())
            .unwrap_or(f32::INFINITY);
        let size = self.content.borrow_mut().layout(
            SizeConstraint::new(vec2f(width, 0.0), vec2f(width, cap)),
            ctx,
            app,
        );
        self.size = Some(size);
        size
    }

    fn paint(&mut self, _origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        if !*self.open.borrow() {
            self.size = None;
            return;
        }
        let Some(size) = self.size else {
            return;
        };
        let at = self.place(size);
        self.origin = Some(Point::from_vec2f(at, Default::default()));
        let panel = RectF::new(PointF::new(at.x, at.y), Size2F::new(size.x, size.y));
        self.pointer_inside = ctx.cursor_inside && contains(panel, ctx.cursor_position);
        // The popover is one of the window's menus: it claims the shared open
        // state, so opening another menu closes it and an outside press or
        // Escape is handled by the root before the tree.
        if app.open_menus.id() != Some(OVERVIEW_MENU_ID) {
            app.open_menus.open(OVERVIEW_MENU_ID, self.on_close.clone());
        }
        app.open_menus.report(
            OVERVIEW_MENU_ID,
            self.on_close.clone(),
            vec![panel],
            MenuPointer::Paint,
        );
        if let Some(anchor) = *self.anchor.borrow() {
            app.open_menus.report_anchor(OVERVIEW_MENU_ID, anchor);
        }
        // The layer paints it last, after the whole shell; the owner keeps the
        // handle for layout and events.
        app.hover_chips
            .borrow_mut()
            .push_shared(at, Rc::clone(&self.content));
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
        if !*self.open.borrow() {
            return false;
        }
        if matches!(event, DispatchedEvent::KeyDown { .. }) {
            return self.handle_key(event);
        }
        // Wheel events carry no position: only the panel under the pointer
        // receives them, so a wheel over the workspace keeps going to the
        // workspace.
        if let DispatchedEvent::Scroll { .. } = event {
            if !self.pointer_inside {
                return false;
            }
            return self.content.borrow_mut().dispatch_event(event, ctx, app);
        }
        let Some(position) = event_position(event) else {
            return false;
        };
        let Some(panel) = self.bounds() else {
            return false;
        };
        if contains(panel, position) {
            let consumed = self.content.borrow_mut().dispatch_event(event, ctx, app);
            return consumed
                || matches!(
                    event,
                    DispatchedEvent::MouseDown { .. } | DispatchedEvent::MouseUp { .. }
                );
        }
        // The trigger owns its own press: it toggles the popover through the
        // button instead of being swallowed here.
        if self
            .anchor
            .borrow()
            .is_some_and(|anchor| contains(anchor, position))
        {
            return false;
        }
        if matches!(
            event,
            DispatchedEvent::MouseDown {
                button: BUTTON_PRIMARY,
                ..
            }
        ) {
            self.close();
        }
        false
    }
}

/// Paints its child in the window's last-painted layer.
///
/// The topbar is painted before the body, so a `PopupMenu` mounted in the
/// chrome would have its panel covered by the panes and the side panel (the
/// owner reported the More and `+` menus opening behind them in the real app;
/// the previews only looked right because they reordered the command list).
/// The trigger still lays out in the chrome, while the child paints through
/// `AppContext::hover_chips` — the same layer the Overview popover uses — so
/// the panel is above every pane, panel and overlay while it stays in the tree
/// for hit-testing and keyboard routing.
pub(crate) struct TopLayer {
    inner: Rc<RefCell<Box<dyn Element>>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl TopLayer {
    pub(crate) fn new(inner: Box<dyn Element>) -> Self {
        Self {
            inner: Rc::new(RefCell::new(inner)),
            size: None,
            origin: None,
        }
    }
}

impl Element for TopLayer {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = self.inner.borrow_mut().layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, _ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        app.hover_chips
            .borrow_mut()
            .push_shared(origin, Rc::clone(&self.inner));
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    fn wants_animation(&self) -> bool {
        self.inner.borrow().wants_animation()
    }

    fn dispatch_event(
        &mut self,
        event: &DispatchedEvent,
        ctx: &mut EventContext,
        app: &AppContext,
    ) -> bool {
        self.inner.borrow_mut().dispatch_event(event, ctx, app)
    }
}

/// The pointer position a mouse event carries, if any.
fn event_position(event: &DispatchedEvent) -> Option<Vector2F> {
    match event {
        DispatchedEvent::MouseDown { position, .. }
        | DispatchedEvent::MouseUp { position, .. }
        | DispatchedEvent::MouseMove { position } => Some(*position),
        _ => None,
    }
}

fn section_collapsed(state: &UiSnapshot, key: &str) -> bool {
    state
        .collapsed_sections
        .iter()
        .any(|section| section == key)
}

fn overview_popover_header(
    app: &AppContext,
    on_close: Rc<RefCell<dyn FnMut()>>,
) -> Box<dyn Element> {
    let close = TopbarButton::new(
        Icon::new("x-close")
            .with_size(popover::CLOSE_ICON_SIZE)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_size(popover::CLOSE_BOX_SIZE)
    .with_corner_radius(popover::ROW_RADIUS)
    .with_on_click(move || (on_close.borrow_mut())())
    .finish();
    Container::new(
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(8.0)
            .with_child(
                // HK: the launcher's title is the sidebar's section/project
                // title, not the old small popover caption: 14 pt on the 20 pt
                // line, regular weight, in normal ink.
                Text::new("Overview")
                    .with_font_size(SIDEBAR_TITLE_SIZE)
                    .with_line_height(SIDEBAR_TITLE_LINE / SIDEBAR_TITLE_SIZE)
                    .with_theme_color(ColorToken::Text, app)
                    .with_max_lines(1)
                    .finish(),
            )
            .with_child(Spacer::new().finish())
            .with_child(close)
            .finish(),
    )
    .with_padding(EdgeInsets::new(2.0, 0.0, 2.0, 6.0))
    .finish()
}

/// HK: the hairline that introduces each Overview section. Every section
/// (Workflows, Subagents, Artifacts, Side Questions, Background Tasks) is
/// preceded by one; a section with no content is never built, so its rule is
/// never drawn.
fn overview_section_rule() -> Box<dyn Element> {
    Padding::new(
        Divider::horizontal().finish(),
        EdgeInsets::new(0.0, 6.0, 0.0, 4.0),
    )
    .finish()
}

/// A label that is muted at rest and normal ink while its own text is under
/// the pointer. It paints no fill or chip: the rule is per title, and the
/// pointer changes the ink only.
struct HoverInk {
    normal: Box<dyn Element>,
    ink: Box<dyn Element>,
    padding: EdgeInsets,
    on_click: Option<Rc<RefCell<dyn FnMut()>>>,
    pressed: bool,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl HoverInk {
    fn new(normal: Box<dyn Element>, ink: Box<dyn Element>) -> Self {
        Self {
            normal,
            ink,
            padding: EdgeInsets::uniform(0.0),
            on_click: None,
            pressed: false,
            size: None,
            origin: None,
        }
    }

    fn with_padding(mut self, padding: EdgeInsets) -> Self {
        self.padding = padding;
        self
    }

    fn with_on_click(mut self, on_click: impl FnMut() + 'static) -> Self {
        self.on_click = Some(Rc::new(RefCell::new(on_click)));
        self
    }

    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for HoverInk {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let inner = SizeConstraint::new(
            Vector2F::zero(),
            vec2f(
                (constraint.max.x - self.padding.left - self.padding.right).max(0.0),
                (constraint.max.y - self.padding.top - self.padding.bottom).max(0.0),
            ),
        );
        let normal = self.normal.layout(inner, ctx, app);
        let ink = self.ink.layout(inner, ctx, app);
        let size = vec2f(
            normal.x.max(ink.x) + self.padding.left + self.padding.right,
            normal.y.max(ink.y) + self.padding.top + self.padding.bottom,
        );
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let hovered = self
            .bounds()
            .is_some_and(|bounds| ctx.cursor_inside && ctx.hovered(bounds));
        let at = vec2f(origin.x + self.padding.left, origin.y + self.padding.top);
        if hovered {
            self.ink.paint(at, ctx, app);
        } else {
            self.normal.paint(at, ctx, app);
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
        _ctx: &mut EventContext,
        _app: &AppContext,
    ) -> bool {
        let Some(bounds) = self.bounds() else {
            return false;
        };
        match event {
            DispatchedEvent::MouseDown {
                position,
                button: BUTTON_PRIMARY,
            } if contains(bounds, *position) => {
                self.pressed = true;
                true
            }
            DispatchedEvent::MouseUp {
                position,
                button: BUTTON_PRIMARY,
            } if self.pressed => {
                self.pressed = false;
                if contains(bounds, *position) {
                    if let Some(on_click) = &self.on_click {
                        (on_click.borrow_mut())();
                    }
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }
}

/// HK: one section title. The chevron and label are the hover target; the
/// count to its right stays muted and is not part of the title's ink swap.
fn overview_section_header(
    app: &AppContext,
    label: &str,
    count: usize,
    collapsed: bool,
    key: &'static str,
    on_toggle: Rc<RefCell<dyn FnMut(String)>>,
) -> (Box<dyn Element>, OverviewAction) {
    let run: Rc<RefCell<dyn FnMut()>> = {
        let on_toggle = Rc::clone(&on_toggle);
        let key = key.to_string();
        Rc::new(RefCell::new(move || (on_toggle.borrow_mut())(key.clone())))
    };
    let click_run = Rc::clone(&run);
    let chevron = if collapsed {
        "chevron-right"
    } else {
        "chevron-down"
    };
    let content = |color: ColorToken| -> Box<dyn Element> {
        Flex::row()
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(6.0)
            .with_child(
                Icon::new(chevron)
                    .with_size(popover::SECTION_ICON_SIZE)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_child(
                Text::new(label.to_string())
                    .with_font_size(popover::SECTION_SIZE)
                    .with_weight(FontWeight::Medium)
                    .with_theme_color(color, app)
                    .with_max_lines(1)
                    .finish(),
            )
            .finish()
    };
    let title = HoverInk::new(content(ColorToken::Muted), content(ColorToken::Text))
        .with_padding(EdgeInsets::new(8.0, 4.0, 4.0, 4.0))
        .with_on_click(move || (click_run.borrow_mut())())
        .finish();
    let header = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_child(title)
        .with_child(Spacer::new().finish())
        .with_child(
            Text::new(count.to_string())
                .with_font_size(popover::META_SIZE)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .finish();
    (header, OverviewAction { run, closes: false })
}

fn overview_action_card(
    app: &AppContext,
    icon: &'static str,
    label: &str,
    meta: Option<String>,
    selected: bool,
    run: Rc<RefCell<dyn FnMut()>>,
    closes: bool,
    on_close: Rc<RefCell<dyn FnMut()>>,
) -> (Box<dyn Element>, OverviewAction) {
    let click_run = Rc::clone(&run);
    let click_close = Rc::clone(&on_close);
    let row = overview_icon_card(app, icon, label.to_string(), meta, selected, move || {
        (click_run.borrow_mut())();
        if closes {
            (click_close.borrow_mut())();
        }
    });
    (row, OverviewAction { run, closes })
}

/// 640: the muted "See all"/"See less" control. At rest it is muted ink; under
/// the pointer the same text turns to the normal ink. It paints no background,
/// fill or chip — the reference's toggle is text alone — and the whole padded
/// line is its hit target.
struct OverviewSeeAll {
    muted: Box<dyn Element>,
    ink: Box<dyn Element>,
    padding: EdgeInsets,
    on_click: Rc<RefCell<dyn FnMut()>>,
    focused: bool,
    pressed: bool,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl OverviewSeeAll {
    fn new(app: &AppContext, on_click: impl FnMut() + 'static) -> Self {
        let muted = Text::new("See all")
            .with_font_size(popover::EMPTY_SIZE)
            .with_theme_color(ColorToken::Muted, app)
            .with_max_lines(1)
            .finish();
        let ink = Text::new("See all")
            .with_font_size(popover::EMPTY_SIZE)
            .with_theme_color(ColorToken::Text, app)
            .with_max_lines(1)
            .finish();
        Self {
            muted,
            ink,
            // The leading inset puts the label on the rows' text x, while the
            // space to its right and below keeps a comfortable target.
            padding: EdgeInsets::new(0.0, 4.0, popover::ROW_PADDING_X, 4.0),
            on_click: Rc::new(RefCell::new(on_click)),
            focused: false,
            pressed: false,
            size: None,
            origin: None,
        }
    }

    fn with_focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for OverviewSeeAll {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let inner = SizeConstraint::new(
            Vector2F::zero(),
            vec2f(
                (constraint.max.x - self.padding.left - self.padding.right).max(0.0),
                (constraint.max.y - self.padding.top - self.padding.bottom).max(0.0),
            ),
        );
        let muted = self.muted.layout(inner, ctx, app);
        let ink = self.ink.layout(inner, ctx, app);
        let size = vec2f(
            muted.x.max(ink.x) + self.padding.left + self.padding.right,
            muted.y.max(ink.y) + self.padding.top + self.padding.bottom,
        );
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let bounds = self.bounds();
        let hovered = bounds.is_some_and(|bounds| ctx.hovered(bounds));
        let at = vec2f(origin.x + self.padding.left, origin.y + self.padding.top);
        if hovered || self.focused {
            self.ink.paint(at, ctx, app);
        } else {
            self.muted.paint(at, ctx, app);
        }
        if self.focused {
            if let (Some(renderer), Some(bounds)) = (ctx.renderer.as_mut(), bounds) {
                renderer.stroke_rect(
                    rectf(
                        bounds.min_x() + 1.0,
                        bounds.min_y() + 1.0,
                        bounds.width() - 2.0,
                        bounds.height() - 2.0,
                    ),
                    app.theme.color(ColorToken::Focus),
                    2.0,
                    SIDEBAR_ROW_RADIUS,
                );
            }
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
        _ctx: &mut EventContext,
        _app: &AppContext,
    ) -> bool {
        let Some(bounds) = self.bounds() else {
            return false;
        };
        match event {
            DispatchedEvent::MouseDown {
                position,
                button: BUTTON_PRIMARY,
            } if contains(bounds, *position) => {
                self.pressed = true;
                true
            }
            DispatchedEvent::MouseUp {
                position,
                button: BUTTON_PRIMARY,
            } if self.pressed => {
                self.pressed = false;
                if contains(bounds, *position) {
                    (self.on_click.borrow_mut())();
                    true
                } else {
                    false
                }
            }
            // 1424: the root's Tab cycle focuses this control; Enter/Space is
            // its keyboard activation, matching the click.
            DispatchedEvent::KeyDown { key, .. }
                if self.focused && matches!(key.as_str(), "Enter" | " " | "Space") =>
            {
                (self.on_click.borrow_mut())();
                true
            }
            _ => false,
        }
    }
}

/// The Overview popover's body: the active pane's real Review/Files/Terminal
/// actions, then the live background-task and sub-agent rows and the registered
/// workflows. The last three groups fold through the same app-owned
/// `collapsed_sections` cell the sidebar uses.
fn build_overview_popover_content(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
    on_close: Rc<RefCell<dyn FnMut()>>,
) -> (Rc<RefCell<Box<dyn Element>>>, Vec<OverviewAction>) {
    let highlight = OVERVIEW_HIGHLIGHT.with(Cell::get);
    let active = state.active_pane_id;
    let mut flat: Vec<OverviewAction> = Vec::new();
    let mut body = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(popover::ROW_SPACING)
        .with_child(overview_popover_header(app, Rc::clone(&on_close)));

    let on_diff = actions.on_diff_panel.clone();
    let review = Rc::new(RefCell::new(move || {
        (on_diff.borrow_mut())(active, DiffPanelAction::Open(None))
    }));
    let (row, action) = overview_action_card(
        app,
        "review-file",
        "Review",
        None,
        Some(flat.len()) == highlight,
        review,
        true,
        Rc::clone(&on_close),
    );
    body = body.with_child(row);
    flat.push(action);

    let on_files_tab = actions.on_open_files_tab.clone();
    let files = Rc::new(RefCell::new(move || (on_files_tab.borrow_mut())()));
    let (row, action) = overview_action_card(
        app,
        "file",
        "Files",
        None,
        Some(flat.len()) == highlight,
        files,
        true,
        Rc::clone(&on_close),
    );
    body = body.with_child(row);
    flat.push(action);

    let on_terminal = actions.on_toggle_terminal_dock.clone();
    let terminal = Rc::new(RefCell::new(move || (on_terminal.borrow_mut())(active)));
    let (row, action) = overview_action_card(
        app,
        "terminal-square",
        "Terminal",
        None,
        Some(flat.len()) == highlight,
        terminal,
        true,
        Rc::clone(&on_close),
    );
    body = body.with_child(row);
    flat.push(action);

    let on_toggle_section = actions.on_toggle_section.clone();

    // HK: every section is built only when it has content, and each one opens
    // with the section rule. The order is the requested launch order:
    // Workflows, Subagents, Artifacts, Side Questions, Background Tasks.
    if !state.workflows.is_empty() {
        let collapsed = section_collapsed(state, OVERVIEW_WORKFLOWS_KEY);
        let mut rows = Vec::new();
        let mut row_actions = Vec::new();
        if !collapsed {
            for workflow in &state.workflows {
                let on_workflows = actions.on_workflows.clone();
                let run: Rc<RefCell<dyn FnMut()>> =
                    Rc::new(RefCell::new(move || (on_workflows.borrow_mut())()));
                let selected = Some(flat.len() + row_actions.len() + 1) == highlight;
                let (row, action) = overview_action_card(
                    app,
                    "workflow",
                    &workflow.name,
                    None,
                    selected,
                    run,
                    true,
                    Rc::clone(&on_close),
                );
                rows.push(row);
                row_actions.push(action);
            }
        }
        let (block, action) = overview_section_block(
            app,
            state,
            "Workflows",
            state.workflows.len(),
            OVERVIEW_WORKFLOWS_KEY,
            Rc::clone(&on_toggle_section),
            rows,
            None,
        );
        body = body.with_child(block);
        flat.push(action);
        flat.extend(row_actions);
    }

    let mut subagents: Vec<_> = state
        .pane_chat
        .get(&active)
        .map(|pane| pane.sub_agents.values().cloned().collect())
        .unwrap_or_default();
    subagents.sort_by(|left, right| {
        left.description
            .cmp(&right.description)
            .then_with(|| left.child_id.cmp(&right.child_id))
    });
    if state.overview_section_enabled("Subagents") && !subagents.is_empty() {
        let collapsed = section_collapsed(state, OVERVIEW_SUBAGENTS_KEY);
        let total = subagents.len();
        let mut rows = Vec::new();
        let mut row_actions = Vec::new();
        if !collapsed {
            for subagent in subagents {
                let label = if subagent.description.trim().is_empty() {
                    subagent.subagent_type.clone()
                } else {
                    subagent.description.clone()
                };
                let on_open = actions.on_open_sub_agent.clone();
                let child = subagent.child_id.clone();
                let run: Rc<RefCell<dyn FnMut()>> = Rc::new(RefCell::new(move || {
                    (on_open.borrow_mut())(active, child.clone())
                }));
                let selected = Some(flat.len() + row_actions.len() + 1) == highlight;
                let (row, action) = overview_action_card(
                    app,
                    "message-plus-square",
                    &label,
                    None,
                    selected,
                    run,
                    true,
                    Rc::clone(&on_close),
                );
                rows.push(row);
                row_actions.push(action);
            }
        }
        let (block, action) = overview_section_block(
            app,
            state,
            "Subagents",
            total,
            OVERVIEW_SUBAGENTS_KEY,
            Rc::clone(&on_toggle_section),
            rows,
            None,
        );
        body = body.with_child(block);
        flat.push(action);
        flat.extend(row_actions);
    }

    let artifacts = &state.artifacts;
    if state.overview_section_enabled("Artifacts") && !artifacts.is_empty() {
        let collapsed = section_collapsed(state, OVERVIEW_ARTIFACTS_KEY);
        let total = artifacts.len();
        let mut rows = Vec::new();
        let mut row_actions = Vec::new();
        if !collapsed {
            for artifact in artifacts.iter().take(4.min(total)) {
                let on_open = actions.on_open_artifact.clone();
                let path = artifact.path.clone();
                let meta = artifact
                    .plan
                    .as_ref()
                    .map(|plan| format!("{}/{}", plan.done_count(), plan.total()));
                let run: Rc<RefCell<dyn FnMut()>> =
                    Rc::new(RefCell::new(move || (on_open.borrow_mut())(path.clone())));
                let selected = Some(flat.len() + row_actions.len() + 1) == highlight;
                let (row, action) = overview_action_card(
                    app,
                    if artifact.plan.is_some() {
                        "flat-list"
                    } else {
                        "file"
                    },
                    &artifact.title,
                    meta,
                    selected,
                    run,
                    true,
                    Rc::clone(&on_close),
                );
                rows.push(row);
                row_actions.push(action);
            }
        }
        let see_all = (total > 4).then(|| {
            overview_section_see_all(
                app,
                state,
                OVERVIEW_ARTIFACTS_SEE_ALL,
                actions.on_open_overview_section_page.clone(),
            )
        });
        let (block, action) = overview_section_block(
            app,
            state,
            "Artifacts",
            total,
            OVERVIEW_ARTIFACTS_KEY,
            Rc::clone(&on_toggle_section),
            rows,
            see_all,
        );
        body = body.with_child(block);
        flat.push(action);
        flat.extend(row_actions);
    }

    if state.overview_section_enabled("Side Questions") && !state.side_questions.is_empty() {
        let collapsed = section_collapsed(state, OVERVIEW_SIDE_QUESTIONS_KEY);
        let total = state.side_questions.len();
        let first = if total <= 4 { 0 } else { total - 4 };
        let mut rows = Vec::new();
        let mut row_actions = Vec::new();
        if !collapsed {
            for question in &state.side_questions[first..] {
                let on_side_tab = actions.on_side_tab.clone();
                let meta = question.active.then(|| "Open".to_string());
                let run: Rc<RefCell<dyn FnMut()>> = Rc::new(RefCell::new(move || {
                    (on_side_tab.borrow_mut())(SideTabAction::Add(SideTabKind::Agent))
                }));
                let selected = Some(flat.len() + row_actions.len() + 1) == highlight;
                let (row, action) = overview_action_card(
                    app,
                    "side-question",
                    &question.title,
                    meta,
                    selected,
                    run,
                    true,
                    Rc::clone(&on_close),
                );
                rows.push(row);
                row_actions.push(action);
            }
        }
        let see_all = (total > 4).then(|| {
            overview_section_see_all(
                app,
                state,
                OVERVIEW_SIDE_QUESTIONS_SEE_ALL,
                actions.on_open_overview_section_page.clone(),
            )
        });
        let (block, action) = overview_section_block(
            app,
            state,
            "Side Questions",
            total,
            OVERVIEW_SIDE_QUESTIONS_KEY,
            Rc::clone(&on_toggle_section),
            rows,
            see_all,
        );
        body = body.with_child(block);
        flat.push(action);
        flat.extend(row_actions);
    }

    let tasks: Vec<_> = state
        .pane_live_work
        .get(&active)
        .map(|items| {
            items
                .iter()
                .filter(|item| item.kind == crate::state::PaneWorkKind::Task)
                .collect()
        })
        .unwrap_or_default();
    if state.overview_section_enabled("Background Tasks") && !tasks.is_empty() {
        let collapsed = section_collapsed(state, OVERVIEW_TASKS_KEY);
        let total = tasks.len();
        let first = if total <= 4 { 0 } else { total - 4 };
        let mut rows = Vec::new();
        let mut row_actions = Vec::new();
        if !collapsed {
            for task in &tasks[first..] {
                let text = task.description.to_ascii_lowercase();
                let icon = if text.contains("fail") || text.contains("error") {
                    "circle-x"
                } else if text.contains("elapsed") || text.contains("timed") {
                    "timer"
                } else {
                    "terminal-2"
                };
                let label = if task.description.trim().is_empty() {
                    "Background task"
                } else {
                    task.description.as_str()
                };
                let on_side_tab = actions.on_side_tab.clone();
                let run: Rc<RefCell<dyn FnMut()>> = Rc::new(RefCell::new(move || {
                    (on_side_tab.borrow_mut())(SideTabAction::Add(SideTabKind::TaskOutput))
                }));
                let selected = Some(flat.len() + row_actions.len() + 1) == highlight;
                let (row, action) = overview_action_card(
                    app,
                    icon,
                    label,
                    None,
                    selected,
                    run,
                    true,
                    Rc::clone(&on_close),
                );
                rows.push(row);
                row_actions.push(action);
            }
        }
        let see_all = (total > 4).then(|| {
            overview_section_see_all(
                app,
                state,
                OVERVIEW_TASKS_SEE_ALL,
                actions.on_open_overview_section_page.clone(),
            )
        });
        let (block, action) = overview_section_block(
            app,
            state,
            "Background Tasks",
            total,
            OVERVIEW_TASKS_KEY,
            Rc::clone(&on_toggle_section),
            rows,
            see_all,
        );
        body = body.with_child(block);
        flat.push(action);
        flat.extend(row_actions);
    }

    let scroll = Scrollable::new(body.finish(), Axis::Vertical)
        .with_state(overview_scroll())
        .with_fit_content(true)
        .finish();
    let panel = Container::new(scroll)
        .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
        .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
        .with_corner_radius(popover::RADIUS)
        .with_padding(EdgeInsets::uniform(popover::PADDING))
        .finish();
    (Rc::new(RefCell::new(panel)), flat)
}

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
            SideTabKind::Terminal => {
                let cwd = state
                    .pane_chat
                    .get(&active)
                    .map(|pane| pane.composer_path.clone())
                    .filter(|cwd| !cwd.trim().is_empty())
                    .unwrap_or_else(|| state.composer_path.clone());
                let grid = crate::ui::terminal::build_terminal_dock(
                    app, state, actions, active, cwd, true,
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
            SideTabKind::Agent => EdgeInsets::new(0.0, 0.0, 0.0, 0.0),
            // The file tab owns its own 6 px markdown inset and a flush
            // tree column; the tab wrapper must not add a second frame.
            SideTabKind::FileTab | SideTabKind::ImagePreview(_) | SideTabKind::VideoPreview(_) => {
                EdgeInsets::new(0.0, 0.0, 0.0, 0.0)
            }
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
                                .with_font_size(12.0)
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
                                                .with_font_size(12.0)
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
                                    Expanded::new(
                                        Flex::column()
                                            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
                                            .with_child(
                                                Text::new(label)
                                                    .with_font_size(12.0)
                                                    .with_theme_color(ColorToken::Text, app)
                                                    .with_max_lines(1)
                                                    .finish(),
                                            )
                                            .with_child(
                                                Text::new(secondary)
                                                    .with_font_size(10.5)
                                                    .with_theme_color(ColorToken::Muted, app)
                                                    .with_max_lines(1)
                                                    .finish(),
                                            )
                                            .finish(),
                                    )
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
            rows.push(overview_icon_card(
                app,
                "message-plus-square",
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
            let meta = artifact
                .plan
                .as_ref()
                .map(|plan| format!("{}/{}", plan.done_count(), plan.total()));
            rows.push(overview_icon_card(
                app,
                if artifact.plan.is_some() {
                    "flat-list"
                } else {
                    "file"
                },
                artifact.title.clone(),
                meta,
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

    // 639/1423: the active pane's actual running tasks, on the same card
    // anatomy and with a "See all" that opens every task in the section page.
    let tasks: Vec<_> = state
        .pane_live_work
        .get(&active)
        .map(|items| {
            items
                .iter()
                .filter(|item| item.kind == crate::state::PaneWorkKind::Task)
                .collect()
        })
        .unwrap_or_default();
    if state.overview_section_enabled("Background Tasks") && !tasks.is_empty() {
        let total = tasks.len();
        let first = if total <= 4 { 0 } else { total - 4 };
        let mut rows: Vec<Box<dyn Element>> = Vec::new();
        for task in &tasks[first..] {
            let text = task.description.to_ascii_lowercase();
            // 615: the running task uses the terminal-2 glyph with a blinking
            // cursor bar; a failed command uses circle-x; an elapsed/timed task
            // shows the timer glyph.
            let icon = if text.contains("fail") || text.contains("error") {
                "circle-x"
            } else if text.contains("elapsed") || text.contains("timed") {
                "timer"
            } else {
                "terminal-2"
            };
            let label = if task.description.trim().is_empty() {
                "Background task"
            } else {
                task.description.as_str()
            };
            let on_side_tab = on_side_tab.clone();
            rows.push(overview_icon_card(
                app,
                icon,
                label.to_string(),
                None,
                false,
                move || (on_side_tab.borrow_mut())(SideTabAction::Add(SideTabKind::TaskOutput)),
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

    // 641: the search field and kebab are the pinned header; everything below
    // them is the one scrolling list. The header keeps its top gap and its
    // small gap to the rows, and never travels with the wheel.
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
    let list = Scrollable::new(list, goble_ui::elements::Axis::Vertical)
        .with_state(state.overview_scroll.clone())
        .finish();
    Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(header)
        .with_child(Expanded::new(list).finish())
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
                .pane_live_work
                .get(&state.active_pane_id)
                .map(|items| {
                    items
                        .iter()
                        .filter(|item| item.kind == crate::state::PaneWorkKind::Task)
                        .collect()
                })
                .unwrap_or_default();
            let on_side = actions.on_side_tab.clone();
            for task in &tasks {
                let text = task.description.to_ascii_lowercase();
                let icon = if text.contains("fail") || text.contains("error") {
                    "circle-x"
                } else if text.contains("elapsed") || text.contains("timed") {
                    "timer"
                } else {
                    "terminal-2"
                };
                let on_side = on_side.clone();
                rows.push(overview_icon_card(
                    app,
                    icon,
                    task.description.clone(),
                    None,
                    false,
                    move || (on_side.borrow_mut())(SideTabAction::Add(SideTabKind::TaskOutput)),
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
                let meta = artifact
                    .plan
                    .as_ref()
                    .map(|plan| format!("{}/{}", plan.done_count(), plan.total()));
                rows.push(overview_icon_card(
                    app,
                    "file",
                    artifact.title.clone(),
                    meta,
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
                    .with_font_size(13.0)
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
                .with_weight(FontWeight::Medium)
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

/// Frame one side-tab topbar row at the shared height and centre it on the
/// row's cross axis. The row's own content height changes with its trailing
/// controls (the empty Side Question has none, Terminal and Files have a 26 pt
/// button); without this frame that difference showed as a different label
/// baseline and a different rule position on each tab.
pub(crate) fn side_tab_topbar_frame(row: Box<dyn Element>) -> Box<dyn Element> {
    ConstrainedBox::new(
        Flex::column()
            .with_main_axis_size(MainAxisSize::Max)
            .with_main_axis_alignment(goble_ui::elements::MainAxisAlignment::Center)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_child(row)
            .finish(),
    )
    .with_height(SIDE_TAB_TOPBAR_HEIGHT)
    .finish()
}

/// AF: the per-tab content topbar. The Review tab owns a richer one inside
/// `diff_panel`, so it is not wrapped here.
fn side_tab_topbar(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
    kind: SideTabKind,
) -> Box<dyn Element> {
    let on_side_tab = actions.on_side_tab.clone();
    let mut row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(2.0);
    let mut title: Option<Box<dyn Element>> = None;
    let (label, trailing): (String, Option<Box<dyn Element>>) = match kind {
        SideTabKind::Terminal => {
            let toggle = {
                let on_side_tab = on_side_tab.clone();
                move || (on_side_tab.borrow_mut())(SideTabAction::ToggleRail)
            };
            (
                "zsh".to_string(),
                Some(
                    Tooltip::new(
                        TopbarButton::new(
                            Icon::new("menu-01")
                                .with_size(14.0)
                                .with_theme_color(ColorToken::Muted, app)
                                .finish(),
                        )
                        .with_size(26.0)
                        .with_corner_radius(13.0)
                        .with_on_click(toggle)
                        .finish(),
                        "Toggle tasks",
                    )
                    .with_position(TooltipPosition::Below)
                    .finish(),
                ),
            )
        }
        SideTabKind::TaskOutput => {
            let text = task_output_text(state);
            let on_copy = actions.on_copy_terminal.clone();
            let copy = Tooltip::new(
                TopbarButton::new(
                    Icon::new("copy")
                        .with_size(14.0)
                        .with_theme_color(ColorToken::Muted, app)
                        .finish(),
                )
                .with_size(26.0)
                .with_corner_radius(6.0)
                .with_on_click(move || (on_copy.borrow_mut())(text.clone()))
                .finish(),
                "Copy output",
            )
            .with_position(TooltipPosition::Below)
            .finish();
            let toggle = {
                let on_side_tab = on_side_tab.clone();
                move || (on_side_tab.borrow_mut())(SideTabAction::ToggleRail)
            };
            let chevron = Tooltip::new(
                TopbarButton::new(
                    Icon::new(if state.side_rail_open {
                        "chevron-right"
                    } else {
                        "chevron-left"
                    })
                    .with_size(14.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
                )
                .with_size(26.0)
                .with_corner_radius(6.0)
                .with_on_click(toggle)
                .finish(),
                "Toggle tasks",
            )
            .with_position(TooltipPosition::Below)
            .finish();
            (
                "Background Task Output".to_string(),
                Some(
                    Flex::row()
                        .with_cross_axis_alignment(CrossAxisAlignment::Center)
                        .with_spacing(2.0)
                        .with_child(copy)
                        .with_child(chevron)
                        .finish(),
                ),
            )
        }
        SideTabKind::Agent => {
            // The owner's two side-question actions exist only once the
            // conversation has a turn: an empty side question pays no trailing
            // control and keeps the one-line topbar. Both buttons are ordinary
            // `TopbarButton`s, so their hover fill and their size are the same
            // as every other tab's trailing control, and the row's height does
            // not change when they appear.
            let trailing = (!state.side_questions.is_empty()).then(|| {
                let on_continue = on_side_tab.clone();
                let on_delete = on_side_tab.clone();
                let continue_button = Tooltip::new(
                    TopbarButton::new(
                        Icon::new("new-conversation")
                            .with_size(14.0)
                            .with_theme_color(ColorToken::Muted, app)
                            .finish(),
                    )
                    .with_size(26.0)
                    .with_corner_radius(7.0)
                    .with_on_click(move || {
                        (on_continue.borrow_mut())(SideTabAction::ContinueSideQuestion)
                    })
                    .finish(),
                    "Continue as a New Conversation",
                )
                .with_position(TooltipPosition::Below)
                .finish();
                let delete_button = Tooltip::new(
                    TopbarButton::new(
                        Icon::new("trash-02")
                            .with_size(14.0)
                            .with_theme_color(ColorToken::Muted, app)
                            .finish(),
                    )
                    .with_size(26.0)
                    .with_corner_radius(7.0)
                    .with_on_click(move || {
                        (on_delete.borrow_mut())(SideTabAction::DeleteSideQuestion)
                    })
                    .finish(),
                    "Delete side question",
                )
                .with_position(TooltipPosition::Below)
                .finish();
                Flex::row()
                    .with_cross_axis_alignment(CrossAxisAlignment::Center)
                    .with_spacing(2.0)
                    .with_child(continue_button)
                    .with_child(delete_button)
                    .finish()
            });
            ("New side question".to_string(), trailing)
        }
        SideTabKind::Files => {
            let label = state
                .side_file
                .clone()
                .or_else(|| {
                    state
                        .spaces
                        .get(state.active_space)
                        .and_then(|space| space.leaf_kind(state.active_pane_id))
                        .and_then(|kind| match kind {
                            PaneKind::File { path } => Some(path.clone()),
                            _ => None,
                        })
                })
                .unwrap_or_else(|| "Files".to_string());
            let on_open = actions.on_open_files_tab.clone();
            (
                label,
                Some(
                    Flex::row()
                        .with_cross_axis_alignment(CrossAxisAlignment::Center)
                        .with_spacing(2.0)
                        .with_child(side_file_tree_toggle(app, state, actions))
                        .with_child(
                            Tooltip::new(
                                TopbarButton::new(
                                    Icon::new("folder")
                                        .with_size(14.0)
                                        .with_theme_color(ColorToken::Muted, app)
                                        .finish(),
                                )
                                .with_size(26.0)
                                .with_corner_radius(6.0)
                                .with_on_click(move || (on_open.borrow_mut())())
                                .finish(),
                                "Browse files",
                            )
                            .with_position(TooltipPosition::Below)
                            .finish(),
                        )
                        .finish(),
                ),
            )
        }
        SideTabKind::ImagePreview(_) | SideTabKind::VideoPreview(_) => {
            let id = kind.preview_id().unwrap_or_default();
            let tab = state.preview_tabs.iter().find(|tab| tab.id == id);
            let path = tab.map(|tab| tab.path.clone()).unwrap_or_default();
            let label = if path.is_empty() {
                kind.title().to_string()
            } else {
                crate::state::display_path(&path)
            };
            title = tab.and_then(|tab| {
                (!path.is_empty()).then(|| {
                    let breadcrumbs =
                        super::file_breadcrumbs::build_file_breadcrumbs(app, state, actions, &path);
                    let on_menu = actions.on_file_menu.clone();
                    let menu_path = path.clone();
                    super::file_menu::context_click(
                        breadcrumbs,
                        Rc::new(RefCell::new(move |at| {
                            (on_menu.borrow_mut())(menu_path.clone(), menu_path.clone(), at);
                        })),
                    )
                })
            });
            let controls = tab.map(|tab| super::preview::build_preview_controls(app, actions, tab));
            (label, controls)
        }
        SideTabKind::Overview => ("Overview".to_string(), None),
        SideTabKind::NewTab => ("New tab".to_string(), None),
        SideTabKind::Browser => (super::browser::browser_tab_label(state), None),
        SideTabKind::FileTab => {
            let path = state.side_file_tab.clone().unwrap_or_default();
            let label = if path.is_empty() {
                "File".to_string()
            } else {
                crate::state::display_path(&path)
            };
            // 1318: the topbar title is the clickable path breadcrumb row, not
            // one truncated string.
            if !path.is_empty() {
                let breadcrumbs =
                    super::file_breadcrumbs::build_file_breadcrumbs(app, state, actions, &path);
                // 1359: the open file's topbar is one of its surfaces: a
                // secondary press on the path offers Copy file path and the
                // platform reveal.
                let on_menu = actions.on_file_menu.clone();
                let menu_path = path.clone();
                title = Some(super::file_menu::context_click(
                    breadcrumbs,
                    Rc::new(RefCell::new(move |at| {
                        (on_menu.borrow_mut())(menu_path.clone(), menu_path.clone(), at);
                    })),
                ));
            }
            let on_diff = actions.on_diff_panel.clone();
            let pane_id = state.active_pane_id;
            // 1299: the magnifier opens the Find band under this topbar. It is
            // a normal trailing control, so the row's height never changes.
            let on_find = actions.on_file_find.clone();
            let find = Tooltip::new(
                TopbarButton::new(
                    Icon::new("search")
                        .with_size(14.0)
                        .with_color(if state.file_find_open {
                            app.theme.color(ColorToken::Accent)
                        } else {
                            app.theme.color(ColorToken::Text)
                        })
                        .finish(),
                )
                .with_size(24.0)
                .with_corner_radius(6.0)
                .with_active(state.file_find_open)
                .with_on_click(move || {
                    (on_find.borrow_mut())(crate::ui::file_find::FileFindAction::Toggle)
                })
                .finish(),
                "Find in file",
            )
            .with_position(TooltipPosition::Below)
            .finish();
            // 1360: only a Markdown document gets the mode toggle. The glyph
            // names the mode the tab is in (code for source, eye for the
            // formatted preview) and the tooltip names what the press does, so
            // the control never asks the user to guess.
            let markdown = !path.is_empty() && crate::state::is_markdown_file(&path);
            let markdown_toggle = markdown.then(|| {
                let on_markdown = actions.on_toggle_markdown_preview.clone();
                Tooltip::new(
                    TopbarButton::new(
                        Icon::new(if state.side_file_formatted {
                            "eye"
                        } else {
                            "code"
                        })
                        .with_size(14.0)
                        .with_theme_color(ColorToken::Text, app)
                        .finish(),
                    )
                    .with_size(24.0)
                    .with_corner_radius(6.0)
                    .with_active(state.side_file_formatted)
                    .with_on_click(move || (on_markdown.borrow_mut())())
                    .finish(),
                    if state.side_file_formatted {
                        "Show source code"
                    } else {
                        "Show formatted preview"
                    },
                )
                .with_position(TooltipPosition::Below)
                .finish()
            });
            let kebab = TopbarButton::new(
                Icon::new("dots-vertical")
                    .with_size(14.0)
                    .with_theme_color(ColorToken::Text, app)
                    .finish(),
            )
            .with_size(24.0)
            .with_corner_radius(6.0)
            .finish();
            let diff = Tooltip::new(
                TopbarButton::new(
                    Icon::new("square-split-horizontal")
                        .with_size(14.0)
                        .with_theme_color(ColorToken::Text, app)
                        .finish(),
                )
                .with_size(24.0)
                .with_corner_radius(6.0)
                .with_on_click({
                    let on_diff = on_diff.clone();
                    move || (on_diff.borrow_mut())(pane_id, DiffPanelAction::Open(None))
                })
                .finish(),
                "Review changes",
            )
            .with_position(TooltipPosition::Below)
            .finish();
            let refresh_path = path.clone();
            let on_refresh = actions.on_explorer_file_click.clone();
            let refresh = Tooltip::new(
                TopbarButton::new(
                    Icon::new("refresh")
                        .with_size(14.0)
                        .with_theme_color(ColorToken::Text, app)
                        .finish(),
                )
                .with_size(24.0)
                .with_corner_radius(6.0)
                .with_on_click(move || (on_refresh.borrow_mut())(refresh_path.clone()))
                .finish(),
                "Reload file",
            )
            .with_position(TooltipPosition::Below)
            .finish();
            // 1319: the leftmost of the two panel toggles is gone. The one
            // remaining control toggles the file sidebar (the tab's tree) and
            // keeps the normal secondary icon ink, like the rest of the row.
            let on_tree = actions.on_toggle_side_file_tree.clone();
            // GP: one lucide `list` control toggles the file sidebar; its
            // 24 pt box, 14 pt glyph and active fill match the other File
            // topbar controls (find, markdown, diff, reload).
            let file_tree = Tooltip::new(
                TopbarButton::new(
                    Icon::new("list")
                        .with_size(14.0)
                        .with_theme_color(ColorToken::Text, app)
                        .finish(),
                )
                .with_size(24.0)
                .with_corner_radius(6.0)
                .with_active(state.side_file_tree_open)
                .with_on_click(move || (on_tree.borrow_mut())())
                .finish(),
                if state.side_file_tree_open {
                    "Hide file sidebar"
                } else {
                    "Show file sidebar"
                },
            )
            .with_position(TooltipPosition::Below)
            .finish();
            let mut controls = Flex::row()
                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                .with_spacing(2.0)
                .with_child(find);
            if let Some(toggle) = markdown_toggle {
                controls = controls.with_child(toggle);
            }
            let controls = controls
                .with_child(kebab)
                .with_child(diff)
                .with_child(refresh)
                .with_child(file_tree)
                .finish();
            (label, Some(controls))
        }
        SideTabKind::Review => ("Review".to_string(), None),
    };
    let title: Box<dyn Element> = title.unwrap_or_else(|| {
        Text::new(label)
            .with_font_size(12.5)
            .with_weight(FontWeight::Medium)
            .with_theme_color(ColorToken::Text, app)
            .with_max_lines(1)
            .finish()
    });
    row = row.with_child(Expanded::new(title).finish());
    if let Some(trailing) = trailing {
        row = row.with_child(trailing);
    }
    side_tab_topbar_frame(
        Container::new(row.finish())
            .with_padding(EdgeInsets::new(
                SIDE_TAB_TOPBAR_PADDING,
                2.0,
                SIDE_TAB_TOPBAR_PADDING,
                2.0,
            ))
            .finish(),
    )
}

/// 848: the file tab's tree control. One press folds the tree column away or
/// brings it back; the same state survives the frame rebuild.
fn side_file_tree_toggle(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    let toggle = actions.on_toggle_side_file_tree.clone();
    Tooltip::new(
        TopbarButton::new(
            Icon::new("list")
                .with_size(14.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .with_size(24.0)
        .with_corner_radius(6.0)
        .with_active(state.side_file_tree_open)
        .with_on_click(move || (toggle.borrow_mut())())
        .finish(),
        if state.side_file_tree_open {
            "Hide file tree"
        } else {
            "Show file tree"
        },
    )
    .with_position(TooltipPosition::Below)
    .finish()
}

fn task_output_text(state: &UiSnapshot) -> String {
    state
        .pane_live_work
        .get(&state.active_pane_id)
        .map(|items| {
            items
                .iter()
                .map(|item| item.description.clone())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

/// AF: the Task Output body as a monospace, line-numbered code view.
fn task_output_view(app: &AppContext, state: &UiSnapshot) -> Box<dyn Element> {
    let items = state
        .pane_live_work
        .get(&state.active_pane_id)
        .cloned()
        .unwrap_or_default();
    let mut column = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(2.0);
    if items.is_empty() {
        column = column.with_child(
            Text::new("No task output")
                .with_font_family(FontFamily::Mono)
                .with_font_size(12.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        );
    } else {
        for (index, item) in items.iter().enumerate() {
            column = column.with_child(
                Flex::row()
                    .with_main_axis_size(MainAxisSize::Max)
                    .with_cross_axis_alignment(CrossAxisAlignment::Center)
                    .with_spacing(10.0)
                    .with_child(
                        ConstrainedBox::new(
                            Text::new(format!("{}", index + 1))
                                .with_font_family(FontFamily::Mono)
                                .with_font_size(11.0)
                                .with_theme_color(ColorToken::Muted, app)
                                .finish(),
                        )
                        .with_width(28.0)
                        .finish(),
                    )
                    .with_child(
                        Expanded::new(
                            Text::new(item.description.clone())
                                .with_font_family(FontFamily::Mono)
                                .with_font_size(11.5)
                                .with_theme_color(ColorToken::Text, app)
                                .with_max_lines(1)
                                .finish(),
                        )
                        .finish(),
                    )
                    .finish(),
            );
        }
    }
    Scrollable::new(
        Container::new(column.finish())
            .with_padding(EdgeInsets::uniform(10.0))
            .finish(),
        Axis::Vertical,
    )
    .finish()
}

/// AF: Terminal / Task Output body with the shared Terminals + Background Tasks
/// rail on the right, separated by one full-height rule.
fn side_body_with_rail(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
    body: Box<dyn Element>,
) -> Box<dyn Element> {
    let rail = side_tasks_rail(app, state, actions);
    let rule = ConstrainedBox::new(
        Container::new(
            Flex::column()
                .with_main_axis_size(MainAxisSize::Max)
                .finish(),
        )
        .with_background(Fill::Solid(app.theme.color(ColorToken::Border)))
        .finish(),
    )
    .with_width(1.0)
    .finish();
    Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(Expanded::new(body).finish())
        .with_child(rule)
        .with_child(rail)
        .finish()
}

fn side_tasks_rail(app: &AppContext, state: &UiSnapshot, actions: &UiActions) -> Box<dyn Element> {
    let terminal_ids: Vec<u64> = {
        let sessions = state.terminal.borrow();
        let mut ids: Vec<u64> = sessions.sessions.keys().copied().collect();
        ids.sort_unstable();
        ids
    };
    let active_index = terminal_ids
        .iter()
        .position(|id| *id == state.active_pane_id)
        .unwrap_or(0);
    let previous = terminal_ids
        .get(
            active_index
                .wrapping_sub(1)
                .min(terminal_ids.len().saturating_sub(1)),
        )
        .copied();
    let next = terminal_ids
        .get((active_index + 1) % terminal_ids.len().max(1))
        .copied();
    let activate = actions.on_pane_activate.clone();
    let prev_button = TopbarButton::new(
        Icon::new("chevron-up")
            .with_size(12.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_size(20.0)
    .with_on_click(move || {
        if let Some(id) = previous {
            (activate.borrow_mut())(id);
        }
    })
    .finish();
    let activate_next = actions.on_pane_activate.clone();
    let next_button = TopbarButton::new(
        Icon::new("chevron-down")
            .with_size(12.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_size(20.0)
    .with_on_click(move || {
        if let Some(id) = next {
            (activate_next.borrow_mut())(id);
        }
    })
    .finish();
    let mut header = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_child(muted_line(app, "Terminals"))
        .with_child(Spacer::new().finish())
        .with_child(prev_button)
        .with_child(next_button)
        .finish();
    let mut column = Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(1.0)
        .with_child(header);
    for (index, id) in terminal_ids.iter().enumerate() {
        let title = state
            .pane_titles
            .get(id)
            .cloned()
            .unwrap_or_else(|| "Terminal".to_string());
        let on_activate = actions.on_pane_activate.clone();
        let activate_id = *id;
        let on_close = actions.on_close_pane.clone();
        let on_close_activate = actions.on_pane_activate.clone();
        let close = Tooltip::new(
            TopbarButton::new(
                Icon::new("x")
                    .with_size(10.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_size(18.0)
            .with_on_click(move || {
                (on_close_activate.borrow_mut())(activate_id);
                (on_close.borrow_mut())();
            })
            .finish(),
            "Close terminal",
        )
        .with_position(TooltipPosition::Below)
        .finish();
        let row = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_child(
                Expanded::new(
                    Text::new(title)
                        .with_font_family(FontFamily::Mono)
                        .with_font_size(12.0)
                        .with_theme_color(ColorToken::Text, app)
                        .with_max_lines(1)
                        .finish(),
                )
                .finish(),
            )
            .with_child(close)
            .finish();
        column = column.with_child(
            HoverRow::new(
                Container::new(row)
                    .with_padding(EdgeInsets::new(4.0, 8.0, 4.0, 4.0))
                    .finish(),
            )
            .with_selected(index == active_index && *id == state.active_pane_id)
            .with_on_click(move || (on_activate.borrow_mut())(activate_id))
            .finish(),
        );
    }
    let tasks = state
        .pane_live_work
        .get(&state.active_pane_id)
        .cloned()
        .unwrap_or_default();
    let artifact_total = state.artifacts.len();
    if !tasks.is_empty() || artifact_total > 0 {
        let mut body = Flex::column()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(SIDEBAR_ROW_GAP);
        // 359/1423: no tasks means no heading at all; when there are tasks the
        // rows are the same conversation-card anatomy the Overview uses.
        if !tasks.is_empty() {
            body = body.with_child(
                Container::new(muted_line(app, "Background Tasks"))
                    .with_padding(EdgeInsets::new(12.0, 8.0, 0.0, 2.0))
                    .finish(),
            );
            let on_side = actions.on_side_tab.clone();
            for task in &tasks {
                let icon = if task.description.contains("failed") {
                    "circle-x"
                } else if task.description.contains("finished") || task.description.contains("done")
                {
                    "check"
                } else {
                    "terminal-2"
                };
                let on_side = on_side.clone();
                body = body.with_child(overview_icon_card(
                    app,
                    icon,
                    task.description.clone(),
                    None,
                    false,
                    move || (on_side.borrow_mut())(SideTabAction::Add(SideTabKind::TaskOutput)),
                ));
            }
        } else {
            body = body.with_child(
                Container::new(muted_line(app, "No background tasks"))
                    .with_padding(EdgeInsets::new(12.0, 4.0, 8.0, 4.0))
                    .finish(),
            );
        }
        // The conversation's real Markdown documents, the rail's third section.
        // The same count and last-four rule the Overview applies; the rail only
        // shows it when there is at least one document.
        if artifact_total > 0 {
            body = body.with_child(
                Container::new(section_header(app, "Artifacts", artifact_total))
                    .with_padding(EdgeInsets::new(12.0, 8.0, 4.0, 2.0))
                    .finish(),
            );
            let on_open = actions.on_open_artifact.clone();
            for artifact in state.artifacts.iter().take(4.min(artifact_total)) {
                let on_open = on_open.clone();
                let path = artifact.path.clone();
                let meta = artifact
                    .plan
                    .as_ref()
                    .map(|plan| format!("{}/{}", plan.done_count(), plan.total()));
                body = body.with_child(overview_icon_card(
                    app,
                    if artifact.plan.is_some() {
                        "flat-list"
                    } else {
                        "file"
                    },
                    artifact.title.clone(),
                    meta,
                    false,
                    move || (on_open.borrow_mut())(path.clone()),
                ));
            }
            if artifact_total > 4 {
                let on_open_page = actions.on_open_overview_section_page.clone();
                let key = OVERVIEW_ARTIFACTS_SEE_ALL.to_string();
                body = body.with_child(
                    Padding::new(
                        OverviewSeeAll::new(app, move || (on_open_page.borrow_mut())(key.clone()))
                            .with_focused(
                                state.overview_focus_key.borrow().as_deref()
                                    == Some(
                                        overview_see_all_focus_key(OVERVIEW_ARTIFACTS_SEE_ALL)
                                            .as_str(),
                                    ),
                            )
                            .finish(),
                        EdgeInsets::new(
                            SIDEBAR_PAINT_INSET
                                + SIDEBAR_ROW_PADDING_START
                                + SIDEBAR_LEADING_SLOT_W
                                + SIDEBAR_LABEL_GAP,
                            0.0,
                            0.0,
                            0.0,
                        ),
                    )
                    .finish(),
                );
            }
        }
        column = column.with_child(body.finish());
    }
    let scroll = Scrollable::new(column.finish(), Axis::Vertical).finish();
    let rail = Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(Expanded::new(scroll).finish())
        .finish();
    ConstrainedBox::new(
        Container::new(rail)
            .with_border(Border::left(1.0).with_border_color(app.theme.color(ColorToken::Border)))
            .finish(),
    )
    .with_width(188.0)
    .finish()
}

fn panel_row(
    app: &AppContext,
    icon: &'static str,
    label: &str,
    disabled: bool,
    trailing: Option<&'static str>,
) -> Box<dyn Element> {
    let mut row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(10.0)
        .with_child(
            Icon::new(icon)
                .with_size(15.0)
                .with_theme_color(
                    if disabled {
                        ColorToken::Border
                    } else {
                        ColorToken::Muted
                    },
                    app,
                )
                .finish(),
        )
        .with_child(
            Text::new(label)
                .with_font_size(13.0)
                .with_theme_color(
                    if disabled {
                        ColorToken::Muted
                    } else {
                        ColorToken::Text
                    },
                    app,
                )
                .finish(),
        )
        .with_child(Spacer::new().finish());
    if let Some(trailing) = trailing {
        row = row.with_child(
            Icon::new(trailing)
                .with_size(14.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        );
    }
    row.finish()
}

/// 1423: one card row inside an Overview section, on exactly the anatomy of a
/// sidebar conversation card: a 32 pt row, the card inset 3 pt from the row box
/// with a 12 pt radius, 9/8 pt inner padding, the 20 pt title line and the
/// sidebar's own Hover/Selected tokens. It has no geometry of its own.
pub(crate) fn overview_card_row(
    content: Box<dyn Element>,
    selected: bool,
    on_click: impl FnMut() + 'static,
) -> Box<dyn Element> {
    let vertical = (SIDEBAR_ROW_HEIGHT - SIDEBAR_LEADING_SLOT_H) / 2.0;
    Padding::new(
        HoverRow::new(content)
            .with_padding(EdgeInsets::new(
                SIDEBAR_ROW_PADDING_START,
                vertical,
                SIDEBAR_ROW_PADDING_END,
                vertical,
            ))
            .with_corner_radius(SIDEBAR_ROW_RADIUS)
            .with_fill_width()
            .with_selected(selected)
            .with_on_click(on_click)
            .finish(),
        EdgeInsets::new(SIDEBAR_PAINT_INSET, 0.0, SIDEBAR_PAINT_INSET, 0.0),
    )
    .finish()
}

/// HK: a card title on the conversation card's 14 pt/20 pt line. The label is
/// cut with an ellipsis at the width the card leaves it, so a very long
/// artifact/question/task name never wraps, never pushes the row taller and
/// never reaches the trailing meta or the chevron.
struct OverviewCardLabel {
    text: String,
    child: Option<Box<dyn Element>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl OverviewCardLabel {
    fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            child: None,
            size: None,
            origin: None,
        }
    }
}

impl Element for OverviewCardLabel {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let label = truncate_with_ellipsis(
            &self.text,
            SIDEBAR_TITLE_SIZE,
            SIDEBAR_TITLE_LINE,
            constraint.max.x,
        );
        let mut child = Text::new(label)
            .with_font_size(SIDEBAR_TITLE_SIZE)
            .with_line_height(SIDEBAR_TITLE_LINE / SIDEBAR_TITLE_SIZE)
            .with_theme_color(ColorToken::Text, app)
            .with_max_lines(1)
            .finish();
        let size = child.layout(constraint, ctx, app);
        self.child = Some(child);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        if let Some(child) = self.child.as_mut() {
            child.paint(origin, ctx, app);
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

/// 1423: the text hierarchy every section card shares with a conversation
/// card: a 14 pt/20 pt title and an optional 10 pt/16 pt trailing meta.
fn overview_card_title(_app: &AppContext, text: String) -> Box<dyn Element> {
    Expanded::new(OverviewCardLabel::new(text).finish()).finish()
}

fn overview_card_meta(app: &AppContext, text: String) -> Box<dyn Element> {
    Text::new(text)
        .with_font_size(SIDEBAR_TIME_SIZE)
        .with_line_height(16.0 / SIDEBAR_TIME_SIZE)
        .with_theme_color(ColorToken::Muted, app)
        .with_max_lines(1)
        .finish()
}

/// 1423: the three section-card anatomies, all routed through
/// [`overview_card_row`] so the eyebrow/icon/title/meta columns line up with
/// the sidebar's leading slot and label grid.
fn overview_icon_card(
    app: &AppContext,
    icon: &'static str,
    title: String,
    meta: Option<String>,
    selected: bool,
    on_click: impl FnMut() + 'static,
) -> Box<dyn Element> {
    let mut row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(SIDEBAR_LABEL_GAP)
        .with_child(
            Icon::new(icon)
                .with_size(SIDEBAR_LEADING_SLOT_W)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .with_child(overview_card_title(app, title));
    if let Some(meta) = meta {
        row = row.with_child(overview_card_meta(app, meta));
    }
    overview_card_row(row.finish(), selected, on_click)
}

/// 1423/HM: one live Overview section, built by BOTH the popover and the right
/// side panel. The block is the same component at either width: the section's
/// horizontal rule, its muted-until-hovered title and count, then the
/// sidebar-card rows and the optional "See all" on the popover's own 2 pt grid.
/// A section with no content is never built, so an empty section draws neither
/// rule, title nor rows. The fold lives in the shared `collapsed_sections`
/// cell, so a section folded in one surface is folded in the other.
fn overview_section_block(
    app: &AppContext,
    state: &UiSnapshot,
    label: &str,
    count: usize,
    collapse_key: &'static str,
    on_toggle: Rc<RefCell<dyn FnMut(String)>>,
    rows: Vec<Box<dyn Element>>,
    see_all: Option<Box<dyn Element>>,
) -> (Box<dyn Element>, OverviewAction) {
    let collapsed = section_collapsed(state, collapse_key);
    let (header, action) =
        overview_section_header(app, label, count, collapsed, collapse_key, on_toggle);
    let mut block = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(popover::ROW_SPACING)
        .with_child(overview_section_rule())
        .with_child(header);
    if !collapsed {
        for row in rows {
            block = block.with_child(row);
        }
        if let Some(see_all) = see_all {
            block = block.with_child(see_all);
        }
    }
    (block.finish(), action)
}

fn overview_section_see_all(
    app: &AppContext,
    state: &UiSnapshot,
    section: &str,
    on_open: Rc<RefCell<dyn FnMut(String)>>,
) -> Box<dyn Element> {
    let key = section.to_string();
    let focus_key = overview_see_all_focus_key(section);
    let focused = state.overview_focus_key.borrow().as_deref() == Some(focus_key.as_str());
    Padding::new(
        OverviewSeeAll::new(app, move || (on_open.borrow_mut())(key.clone()))
            .with_focused(focused)
            .finish(),
        EdgeInsets::new(
            SIDEBAR_PAINT_INSET
                + SIDEBAR_ROW_PADDING_START
                + SIDEBAR_LEADING_SLOT_W
                + SIDEBAR_LABEL_GAP,
            0.0,
            0.0,
            0.0,
        ),
    )
    .finish()
}

/// HK: a section heading is muted at rest and normal ink only while its own
/// title is under the pointer. The count to its right is a separate cell, so
/// hovering it never recolours the title, and no heading paints a band.
fn section_header(app: &AppContext, label: &str, count: usize) -> Box<dyn Element> {
    let title = |color: ColorToken| -> Box<dyn Element> {
        Text::new(label.to_string())
            .with_font_size(11.0)
            .with_theme_color(color, app)
            .finish()
    };
    Flex::row()
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(6.0)
        .with_child(
            HoverInk::new(title(ColorToken::Muted), title(ColorToken::Text))
                .with_padding(EdgeInsets::new(0.0, 2.0, 0.0, 2.0))
                .finish(),
        )
        .with_child(
            Container::new(
                Text::new(count.to_string())
                    .with_font_size(10.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
            .with_corner_radius(9.0)
            .with_padding(EdgeInsets::new(2.0, 6.0, 2.0, 6.0))
            .finish(),
        )
        .finish()
}

fn muted_line(app: &AppContext, text: &str) -> Box<dyn Element> {
    Text::new(text)
        .with_font_size(12.0)
        .with_theme_color(ColorToken::Muted, app)
        .finish()
}
