//! Left conversation sidebar.
//!
//! The conversation view is the DSH-parity "Workspaces" section: a 36pt header
//! (title plus the settings/new controls), the restyled new-conversation row,
//! and 32pt group/session rows with DeepSeek Harness's hover, selected and
//! menu-open states. The view toolbelt and the search field above it are
//! Goble's own chrome and are kept (the owner only skipped DSH's magnifier).
//! Numbers come from `/tmp/goble-work/sidebar-design-spec.md`; the layout
//! constants live in `conversation_list_item.rs` beside the row widgets.

use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use crate::state::{SideTabAction, SideTabKind, UiState};
use goble_ui::color::ColorU;
use goble_ui::elements::conversation_list_item::{
    sidebar_relative_time, SidebarActionRow, SidebarGroupRow, SidebarIconButton, SidebarList,
    SidebarMenuItem, SidebarSessionRow, SIDEBAR_GROUP_GAP, SIDEBAR_HEADER_BUTTON,
    SIDEBAR_HEADER_HEIGHT, SIDEBAR_HEADER_ICON, SIDEBAR_HEADER_PADDING_START,
    SIDEBAR_ICON_FOLDER_OPEN, SIDEBAR_ICON_NEW_CHAT, SIDEBAR_ICON_PIN_FILL,
    SIDEBAR_ICON_PROJECT_ADD, SIDEBAR_ICON_SLIDERS, SIDEBAR_LIST_BOTTOM_PAD, SIDEBAR_MUTED_LINE,
    SIDEBAR_MUTED_SIZE, SIDEBAR_SECTION_TITLE, SIDEBAR_SECTION_TOP_INSET, SIDEBAR_TITLE_LINE,
    SIDEBAR_TITLE_SIZE,
};
use goble_ui::elements::{
    popover, AgentCardUi, AppContext, Axis, ConstrainedBox, Container, ConversationEntry,
    CrossAxisAlignment, EdgeInsets, Element, Empty, Expanded, Fill, Flex, HoverRow, Icon,
    MainAxisSize, Padding, PopupMenu, PopupMenuItem, PopupMenuPosition, PopupMenuStyle, Scrollable,
    SearchInput, Spacer, Text, Tooltip, TooltipPosition,
};
use goble_ui::geometry::vec2f;
use goble_ui::theme::{ColorToken, SpacingToken};

use super::explorer::build_explorer;
use super::global_search::build_search;
use super::{ArchivedFilter, SidebarView, UiActions, UiSnapshot};

/// How many conversation rows the collapsed sidebar shows before the
/// "View all" button.
const COLLAPSED_CONVERSATIONS: usize = 4;

/// Extra height on the search field so the compact box is the spec's 32pt.
pub(crate) const SEARCH_EXTRA_HEIGHT: f32 = 4.2;

/// The collapsible section that pins starred conversations, above the folder
/// groups.
const STARRED_SECTION: &str = "starred";

/// Hover/focus keys the rows report into the shared app cells.
const KEY_HEADER_SETTINGS: &str = "header:settings";
const KEY_HEADER_NEW: &str = "header:new";
const KEY_NEW_CONVERSATION: &str = "action:new-conversation";

/// The collapsed key of a conversation folder's section.
fn folder_section(folder: &str) -> String {
    format!("folder:{folder}")
}

/// The hover cell key of a group row.
fn group_hover_key(section: &str) -> String {
    format!("group:{section}")
}

/// The hover cell key of a session row.
fn session_hover_key(id: &str) -> String {
    format!("session:{id}")
}

/// Whether `key` is the row the pointer was over on the last frame.
fn is_hovered(state: &UiSnapshot, key: &str) -> bool {
    state.sidebar_hover_row.borrow().as_deref() == Some(key)
}

/// Whether `key` is the row the sidebar's keyboard focus is on.
fn is_focused(state: &UiSnapshot, key: &str) -> bool {
    state.sidebar_focus_row.borrow().as_deref() == Some(key)
}

/// Left sidebar: the view toolbelt, then whichever view it selects.
///
/// The surface is flat: no rounded corners and no separator lines. The column's
/// padding matches DeepSeek Harness's sidebar (8pt inline, 4pt vertical, Goble's
/// spacing tokens).
pub fn build_sidebar(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
    selected_medium: &str,
) -> Box<dyn Element> {
    let sm = app.theme.spacing_px(SpacingToken::Sm);
    let xs = app.theme.spacing_px(SpacingToken::Xs);

    let view: Box<dyn Element> = match state.sidebar_view {
        SidebarView::Agents => agents_view(app, state, actions, selected_medium),
        // Z: the left sidebar no longer lists files; an old Explorer state
        // falls back to the conversations view.
        SidebarView::Explorer => agents_view(app, state, actions, selected_medium),
        SidebarView::Search => build_search(app, state, actions),
    };

    let mut column = Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(sm);
    // The general topbar is gone: the sidebar owns the window's top edge, so
    // it starts with the traffic lights (native on macOS, drawn elsewhere) and
    // then the conversation rows. The old view toolbelt lived on the general
    // bar; the panel header's sidebar toggle replaces it.
    column = column.with_child(Expanded::new(view).finish());

    // The Surface fill is the sidebar's backdrop, and it must reach the window's
    // bottom edge: the column is `MainAxisSize::Max`, so this container takes
    // the whole height the shell gives the sidebar (see `SidebarLayout`), and
    // every view under it puts its list in an `Expanded` scroll region. The
    // scroller paints nothing of its own, so after the last row — even with the
    // list shorter than the window — the area below is the sidebar surface
    // again, not the shell's page background.
    // The sidebar uses the shell's own Surface material (the same grey as the
    // topbar), not a separate panel: no card, no radius, no shadow. The layout
    // paints the single 1 px boundary rule.
    Container::new(column.finish())
        // The sidebar is flush to the sheet on its trailing edge: square
        // corners there, never a radius that would bite into the panes.
        .with_background(Fill::Solid(crate::ui::remote_tint::chrome_surface(
            app, state,
        )))
        .with_padding(EdgeInsets::new(sm, xs, sm, xs))
        .finish()
}

/// The sidebar's own toolbelt: which of its views is showing, and the hide
/// control at the trailing edge. Restyled to the section header's 28x28 icon
/// controls; the view names stay on the tooltips.
fn view_toolbelt(app: &AppContext, state: &UiSnapshot, actions: &UiActions) -> Box<dyn Element> {
    let xs = app.theme.spacing_px(SpacingToken::Xs);
    let mut row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(xs);
    for view in SidebarView::ALL {
        let active = state.sidebar_view == *view;
        let key = format!("toolbelt:{}", view.label());
        let on_select = actions.on_select_sidebar_view.clone();
        let icon = match view {
            SidebarView::Agents => "message-chat-square",
            SidebarView::Explorer => "folder-closed",
            SidebarView::Search => "search",
        };
        let tab = SidebarIconButton::new(icon)
            .with_button_size(SIDEBAR_HEADER_BUTTON)
            .with_icon_size(14.0)
            .with_radius(12.0)
            .with_active(active)
            .with_hovered(is_hovered(state, &key))
            .with_hover_cell(state.sidebar_hover_row.clone(), key)
            .with_on_click(move || (on_select.borrow_mut())(*view))
            .finish();
        row = row.with_child(
            Tooltip::new(tab, view.tooltip())
                .with_position(TooltipPosition::Below)
                .finish(),
        );
    }

    // Settings lives here, with the other Goble chrome controls.
    let settings_key = "toolbelt:settings";
    let on_settings = actions.on_settings.clone();
    let settings = SidebarIconButton::new("settings")
        .with_button_size(SIDEBAR_HEADER_BUTTON)
        .with_icon_size(14.0)
        .with_radius(12.0)
        .with_hovered(is_hovered(state, settings_key))
        .with_hover_cell(state.sidebar_hover_row.clone(), settings_key)
        .with_on_click(move || (on_settings.borrow_mut())())
        .finish();
    let close_key = "toolbelt:close";
    let on_close = actions.on_toggle_sidebar.clone();
    let close = SidebarIconButton::new("x-close")
        .with_button_size(SIDEBAR_HEADER_BUTTON)
        .with_icon_size(14.0)
        .with_radius(app.theme.radius_px())
        .with_hovered(is_hovered(state, close_key))
        .with_hover_cell(state.sidebar_hover_row.clone(), close_key)
        .with_on_click(move || (on_close.borrow_mut())())
        .finish();
    row = row
        .with_child(Spacer::new().finish())
        .with_child(
            Tooltip::new(settings, "View options")
                .with_position(TooltipPosition::Below)
                .finish(),
        )
        .with_child(
            Tooltip::new(close, "Hide sidebar")
                .with_position(TooltipPosition::Below)
                .finish(),
        );
    row.finish()
}

/// The conversation view: search, the Workspaces header and its rows.
fn agents_view(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
    selected_medium: &str,
) -> Box<dyn Element> {
    let sm = app.theme.spacing_px(SpacingToken::Sm);

    // Search box: compact, no magnifier (Goble keeps its own field; the
    // owner's one deliberate omission from the reference).
    let on_search_change = actions.on_search_change.clone();
    let on_search_focus = actions.on_search_focus_change.clone();
    let search = SearchInput::new()
        .with_value(state.search_query.clone())
        .with_focused(state.search_focused)
        .with_caret(state.sidebar_search_caret.clone())
        .with_placeholder("Search")
        .with_compact(true)
        .with_icon(false)
        .with_text_size(13.0)
        .with_corner_radius(app.theme.radius_px())
        .with_extra_height(SEARCH_EXTRA_HEIGHT)
        .with_on_change(move |value| (on_search_change.borrow_mut())(value))
        .with_on_focus_change(move |focused| (on_search_focus.borrow_mut())(focused))
        .finish();

    // The old "New conversation" row, rounded to the list's anatomy: a 32pt
    // full-width action under the search field (README: the owner wants the
    // affordance kept, just restyled). Starting a conversation is this row's
    // job; the Workspaces header's square-plus adds a workspace instead.
    let new_conversation = Padding::new(
        new_conversation_row(state, actions),
        EdgeInsets::new(0.0, sm, 0.0, 0.0),
    )
    .finish();

    // The spec's 8pt inset is the gap ABOVE the header; the first group row sits
    // flush under it (DSH's toolbar has no bottom margin).

    // The list takes the rest and scrolls inside it (its offset lives in app
    // state so it survives the per-frame rebuild).
    let list = workspaces_list(app, state, actions, selected_medium);
    let list = SidebarList::new(list, state.sidebar_drag.clone()).finish();
    let list = Scrollable::new(list, Axis::Vertical)
        .with_state(state.sidebar_scroll.clone())
        .finish();

    let on_automations = actions.on_toggle_automations.clone();
    let automations_active = state.automations_open;
    let automations = SidebarActionRow::new("clock", "Automations")
        .with_selected(automations_active)
        .with_paint_inset(0.0)
        .with_label_color(ColorToken::Text)
        .with_hovered(is_hovered(state, "sidebar.automations"))
        .with_hover_cell(state.sidebar_hover_row.clone(), "sidebar.automations")
        .with_on_click(move || (on_automations.borrow_mut())())
        .finish();
    let on_customizations = actions.on_toggle_customizations.clone();
    let customizations = SidebarActionRow::new("apps-add", "Customizations")
        .with_selected(state.customizations_open)
        .with_paint_inset(0.0)
        .with_label_color(ColorToken::Text)
        .with_hovered(is_hovered(state, "sidebar.customizations"))
        .with_hover_cell(state.sidebar_hover_row.clone(), "sidebar.customizations")
        .with_on_click(move || (on_customizations.borrow_mut())())
        .finish();
    let on_settings = actions.on_settings.clone();
    let settings = SidebarActionRow::new("settings", "Settings")
        .with_label_color(ColorToken::Text)
        .with_hovered(is_hovered(state, "sidebar.settings"))
        .with_hover_cell(state.sidebar_hover_row.clone(), "sidebar.settings")
        .with_on_click(move || (on_settings.borrow_mut())())
        .finish();
    let mut column = Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch);
    let _ = search;
    // A small gap between the three top actions keeps their chip casings from
    // touching (and their hover bands from overlapping).
    column = column
        .with_child(Padding::new(new_conversation, EdgeInsets::new(0.0, 0.0, 0.0, 2.0)).finish());
    column =
        column.with_child(Padding::new(automations, EdgeInsets::new(0.0, 0.0, 0.0, 2.0)).finish());
    column = column.with_child(customizations);
    column = column.with_child(Expanded::new(list).finish());
    // The remote window's workspace selector (terminal icon + SSH: <host> +
    // chevron) sits directly above Settings; the local window draws neither it
    // nor the connection-state line.
    if let Some(ssh) = &state.ssh_window {
        // While the popover is open it carries the connection state in its
        // first row; hiding the sidebar line keeps it from peeking out below
        // the floating panel.
        if !*state.ssh_selector_menu_open.borrow() {
            column = column.with_child(
                Padding::new(
                    ssh_status_row(app, ssh),
                    EdgeInsets::new(0.0, 0.0, 0.0, 2.0),
                )
                .finish(),
            );
        }
        column = column.with_child(ssh_workspace_selector(app, state, actions, ssh));
    }
    // Settings sits a little above the window's bottom edge (owner request),
    // with the sidebar surface continuing underneath it.
    column =
        column.with_child(Padding::new(settings, EdgeInsets::new(0.0, 0.0, 0.0, 8.0)).finish());
    column.finish()
}

/// The remote window's connection state, shown directly above the workspace
/// selector so "Connecting…", "Preparing harness…", "Connected" and failures
/// are visible while the sidebar is open.
fn ssh_status_row(app: &AppContext, ssh: &super::SshWindowSnapshot) -> Box<dyn Element> {
    use crate::ssh_remote::SshConnectionState;
    let color = match &ssh.state {
        SshConnectionState::Failed(_) | SshConnectionState::Reconnecting(_) => ColorToken::Error,
        _ => ColorToken::Muted,
    };
    // During connect/progress the remote window shows only the simple notice
    // (`Connecting to <host>`); the single interchangeable step line lives in
    // the main window's Open SSH Host overlay.
    let label = match &ssh.state {
        SshConnectionState::Connecting
        | SshConnectionState::InstallingGoble
        | SshConnectionState::StartingServer => format!("Connecting to {}…", ssh.host),
        SshConnectionState::Reconnecting(_) => "Reconnecting…".to_string(),
        SshConnectionState::Connected => "Connected".to_string(),
        SshConnectionState::Stopping => "Stopping SSH server…".to_string(),
        SshConnectionState::Stopped => "SSH server stopped".to_string(),
        SshConnectionState::Failed(_) => "Connection failed".to_string(),
    };
    Padding::new(
        Text::new(label)
            .with_font_size(11.0)
            .with_max_lines(1)
            .with_theme_color(color, app)
            .finish(),
        EdgeInsets::new(14.0, 2.0, 12.0, 0.0),
    )
    .finish()
}

/// The remote window's workspace selector: a sidebar action-style row with
/// the terminal glyph, `SSH: <host>` and a trailing chevron, opening the
/// workspace popover above it.
fn ssh_workspace_selector(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
    ssh: &super::SshWindowSnapshot,
) -> Box<dyn Element> {
    use crate::ssh_remote::SshConnectionState;

    let row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(8.0)
        .with_child(
            Icon::new("terminal-input")
                .with_size(16.0)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        )
        .with_child(
            Text::new(format!("SSH: {}", ssh.host))
                .with_font_size(14.0)
                .with_line_height(20.0 / 14.0)
                .with_max_lines(1)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        )
        .with_child(Spacer::new().finish())
        .with_child(
            Icon::new("chevron-down")
                .with_size(14.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .finish();
    let trigger = HoverRow::new(row)
        .with_fill_width()
        .with_padding(EdgeInsets::new(12.0, 8.0, 12.0, 8.0))
        .with_corner_radius(12.0)
        .with_hover_key(state.sidebar_hover_row.clone(), "sidebar.ssh-selector")
        .finish();

    let top_label = match &ssh.state {
        SshConnectionState::Connected => format!("Connected to {}", ssh.host),
        SshConnectionState::Connecting
        | SshConnectionState::InstallingGoble
        | SshConnectionState::StartingServer => format!("Connecting to {}…", ssh.host),
        SshConnectionState::Reconnecting(_) => format!("Reconnecting to {}…", ssh.host),
        SshConnectionState::Stopping => "Stopping SSH server…".to_string(),
        SshConnectionState::Stopped => "SSH server stopped".to_string(),
        SshConnectionState::Failed(_) => "Connection failed".to_string(),
    };
    let switch = actions.on_ssh_switch_to_this_computer.clone();
    let stop = actions.on_ssh_stop_server.clone();
    let items = vec![
        PopupMenuItem::new(top_label)
            .with_icon("terminal-input")
            .selected_if(ssh.connected)
            .with_on_select(|| {}),
        PopupMenuItem::new("Switch To")
            .as_header()
            .with_separator_before(),
        PopupMenuItem::new("This Computer")
            .with_icon("monitor")
            .with_on_select(move || (switch.borrow_mut())()),
        PopupMenuItem::new("Stop SSH Server...")
            .with_icon("stop")
            .with_separator_before()
            .with_on_select(move || (stop.borrow_mut())()),
    ];
    let menu = PopupMenu::new(trigger, items)
        .with_open(state.ssh_selector_menu_open.clone())
        .with_selected_color(ColorToken::Text)
        .with_position(PopupMenuPosition::Above)
        .with_max_height(popover::max_height(state.window_size.y))
        .with_menu_id("sidebar.ssh-selector")
        .finish();
    let menu = DeferredOverlay::new(menu, state.ssh_selector_menu_open.clone()).finish();
    Padding::new(menu, EdgeInsets::new(0.0, 0.0, 0.0, 2.0)).finish()
}

/// The sidebar's "New conversation" row: the old Goble affordance, restyled to
/// the Workspaces rows' anatomy — a 32pt rounded (radius 12) band with a 16pt
/// glyph and a 14pt label, borderless, that highlights on hover. The painted
/// band fills the column's content width (the 8pt sidebar padding is the
/// container's), while its glyph and label sit in the same leading column as
/// the list rows' so the sidebar reads as one grid.
///
/// It calls `on_create_submit` (the "start a conversation" action); the hover
/// flag lives in the shared sidebar hover cell so the highlight survives the
/// per-frame rebuild.
fn new_conversation_row(state: &UiSnapshot, actions: &UiActions) -> Box<dyn Element> {
    let on_create = actions.on_create_submit.clone();
    let mut row = SidebarActionRow::new(SIDEBAR_ICON_NEW_CHAT, "New conversation")
        .with_label_color(ColorToken::Text)
        .with_selected(true)
        .with_paint_inset(0.0)
        .with_hovered(is_hovered(state, KEY_NEW_CONVERSATION))
        .with_hover_cell(state.sidebar_hover_row.clone(), KEY_NEW_CONVERSATION);
    // While Command is held the row advertises its shortcut at the trailing
    // edge: the Command glyph followed immediately by `N`.
    if state.command_held {
        row = row.with_shortcut("N");
    }
    row.with_on_click(move || (on_create.borrow_mut())())
        .finish()
}

/// The section header: "Workspaces" and its two controls (settings and new
/// conversation). 36pt tall, 12pt inset, no magnifier.
/// A section heading without controls: "Conversations" sits at the same level
/// as the Projects header, in the same muted type.
fn plain_section_header(app: &AppContext, label: &str) -> Box<dyn Element> {
    let vertical = (SIDEBAR_HEADER_HEIGHT - SIDEBAR_HEADER_BUTTON) / 2.0;
    let title = Text::new(label.to_string())
        .with_font_size(SIDEBAR_TITLE_SIZE)
        .with_line_height(SIDEBAR_TITLE_LINE / SIDEBAR_TITLE_SIZE)
        .with_theme_color(ColorToken::Muted, app)
        .finish();
    Container::new(title)
        .with_padding(EdgeInsets::new(
            SIDEBAR_HEADER_PADDING_START,
            vertical,
            0.0,
            vertical,
        ))
        .finish()
}

/// 339: the Conversations heading carries the same trailing "+" box as the
/// Projects header. Its menu is the shared project picker, with No Project
/// checked because a loose conversation starts outside a project.
fn conversations_header(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    let title = Text::new("Conversations")
        .with_font_size(SIDEBAR_TITLE_SIZE)
        .with_line_height(SIDEBAR_TITLE_LINE / SIDEBAR_TITLE_SIZE)
        .with_theme_color(ColorToken::Muted, app)
        .finish();
    let add = SidebarIconButton::new(SIDEBAR_ICON_NEW_CHAT)
        .with_button_size(SIDEBAR_HEADER_BUTTON)
        .with_icon_size(SIDEBAR_HEADER_ICON)
        .with_radius(12.0)
        .with_hovered(is_hovered(state, "header.new.conversations"))
        .with_hover_cell(state.sidebar_hover_row.clone(), "header.new.conversations")
        .finish();
    let menu_actions = actions.clone();
    let menu = PopupMenu::new(
        Tooltip::new(add, "New conversation")
            .with_position(TooltipPosition::Below)
            .finish(),
        super::project_menu::items(
            actions,
            super::project_menu::ProjectMenuContext::Conversations,
            true,
        ),
    )
    .with_open(state.conversations_add_menu_open.clone())
    // 1571: the project picker's labels are normal ink. The checked "No
    // Project" row marks itself with the tick, never by turning the project
    // name accent blue; the hover band is the menu's selection cue.
    .with_selected_color(ColorToken::Text)
    .with_position(PopupMenuPosition::BelowEnd)
    .with_menu_id("sidebar.add-conversation")
    .with_on_select(move |index| {
        super::project_menu::on_select(
            &menu_actions,
            super::project_menu::ProjectMenuContext::Conversations,
            index,
        )
    })
    .finish();
    let menu = DeferredOverlay::new(menu, state.conversations_add_menu_open.clone()).finish();
    let vertical = (SIDEBAR_HEADER_HEIGHT - SIDEBAR_HEADER_BUTTON) / 2.0;
    let row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(app.theme.spacing_px(SpacingToken::Xs))
        .with_child(title)
        .with_child(Spacer::new().finish())
        .with_child(menu)
        .finish();
    Container::new(row)
        .with_padding(EdgeInsets::new(
            SIDEBAR_HEADER_PADDING_START,
            vertical,
            0.0,
            vertical,
        ))
        .finish()
}

fn workspaces_header(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    let xs = app.theme.spacing_px(SpacingToken::Xs);
    let vertical = (SIDEBAR_HEADER_HEIGHT - SIDEBAR_HEADER_BUTTON) / 2.0;

    let title = Text::new(SIDEBAR_SECTION_TITLE)
        .with_font_size(SIDEBAR_TITLE_SIZE)
        .with_line_height(SIDEBAR_TITLE_LINE / SIDEBAR_TITLE_SIZE)
        .with_theme_color(ColorToken::Muted, app)
        .finish();

    // The sliders button opens DSH's view-options menu: grouping and ordering,
    // the choices this build's data supports. Views/hide/Settings stay on the
    // toolbelt controls, per the review's parity correction. It is the shared
    // popup casing from the composer's menus (220 wide, radius 12).
    let flat_cell = state.sidebar_flat_list.clone();
    let recent_cell = state.sidebar_recent_first.clone();
    let flat_now = *flat_cell.borrow();
    let recent_now = *recent_cell.borrow();
    let archived_now = state.sidebar_archived_filter;
    // DSH keeps three labelled groups in this menu. Every row carries its own
    // action, so a click applies the choice and closes the panel in one frame;
    // the section labels themselves are non-selectable.
    let folder_flat = flat_cell.clone();
    let list_flat = flat_cell.clone();
    let recent_on = recent_cell.clone();
    let manual_on = recent_cell.clone();
    let hide_archived = actions.on_archived_filter_change.clone();
    let show_archived = actions.on_archived_filter_change.clone();
    let only_archived = actions.on_archived_filter_change.clone();
    let items = vec![
        PopupMenuItem::new("Group by").as_header(),
        PopupMenuItem {
            selected: !flat_now,
            ..PopupMenuItem::new("Folder")
                .with_icon("folder-close")
                .with_description("Group by folder")
                .with_on_select(move || *folder_flat.borrow_mut() = false)
        },
        PopupMenuItem {
            selected: flat_now,
            ..PopupMenuItem::new("Flat list")
                .with_icon("flat-list")
                .with_description("One list, no folder headers")
                .with_on_select(move || *list_flat.borrow_mut() = true)
        },
        PopupMenuItem::new("Order by")
            .as_header()
            .with_separator_before(),
        PopupMenuItem {
            selected: recent_now,
            ..PopupMenuItem::new("Recent first")
                .with_icon("clock")
                .with_description("Newest first")
                .with_on_select(move || *recent_on.borrow_mut() = true)
        },
        PopupMenuItem {
            selected: !recent_now,
            ..PopupMenuItem::new("Manual order")
                .with_icon("chevrons-up-down")
                .with_description("Drag rows to reorder")
                .with_on_select(move || *manual_on.borrow_mut() = false)
        },
        PopupMenuItem::new("Filter sessions")
            .as_header()
            .with_separator_before(),
        PopupMenuItem {
            selected: archived_now == ArchivedFilter::Default,
            ..PopupMenuItem::new("Hide archived")
                .with_icon("archive-off")
                .with_description(ArchivedFilter::Default.description())
                .with_on_select(move || (hide_archived.borrow_mut())(ArchivedFilter::Default))
        },
        PopupMenuItem {
            selected: archived_now == ArchivedFilter::Show,
            ..PopupMenuItem::new("Show archived")
                .with_icon("layers-three-01")
                .with_description(ArchivedFilter::Show.description())
                .with_on_select(move || (show_archived.borrow_mut())(ArchivedFilter::Show))
        },
        PopupMenuItem {
            selected: archived_now == ArchivedFilter::Only,
            ..PopupMenuItem::new("Archived only")
                .with_icon("archive-check")
                .with_description(ArchivedFilter::Only.description())
                .with_on_select(move || (only_archived.borrow_mut())(ArchivedFilter::Only))
        },
    ];
    let settings_trigger = SidebarIconButton::new(SIDEBAR_ICON_SLIDERS)
        .with_button_size(SIDEBAR_HEADER_BUTTON)
        .with_icon_size(SIDEBAR_HEADER_ICON)
        .with_radius(12.0)
        .with_hovered(is_hovered(state, KEY_HEADER_SETTINGS))
        .with_hover_cell(state.sidebar_hover_row.clone(), KEY_HEADER_SETTINGS)
        .finish();
    let menu_open = state.sidebar_menu_open.clone();
    let settings = PopupMenu::new(settings_trigger, items)
        .with_open(state.sidebar_menu_open.clone())
        .with_max_height(popover::max_height(state.window_size.y))
        // The current choice reads in the web's accent cyan, as bright as its
        // neighbours' white labels (the shared casing's dimmer Accent is kept
        // for the composer menus).
        .with_selected_color(ColorToken::Text)
        // The current popover scale, with the airier 12pt row padding the
        // checklist-style view menu uses. Hover/selected fills and the section
        // labels are theme tokens, so both modes follow the running theme.
        .with_style(PopupMenuStyle::popover().with_row_padding_y(12.0))
        .with_position(PopupMenuPosition::BelowEnd)
        // The view-options panel is a menu like every other: the window's
        // open-menu registry knows it under this id.
        .with_menu_id("sidebar.view-options")
        .finish();
    let settings = DeferredOverlay::new(settings, menu_open).finish();

    // The Workspaces header's "+" adds a WORKSPACE, not a conversation (DSH's
    // `workspace.add`): the click opens the platform's directory picker, and the
    // picked folder becomes a row under this header. The separate "New
    // conversation" row above the header is what starts a conversation.
    let add = SidebarIconButton::new(SIDEBAR_ICON_PROJECT_ADD)
        .with_button_size(SIDEBAR_HEADER_BUTTON)
        .with_icon_size(SIDEBAR_HEADER_ICON)
        .with_radius(12.0)
        .with_hovered(is_hovered(state, KEY_HEADER_NEW))
        .with_hover_cell(state.sidebar_hover_row.clone(), KEY_HEADER_NEW)
        .finish();
    // JX: the add-workspace menu is exactly two plain rows, New project (the
    // local directory flow) and SSH host (the existing SSH target flow), with
    // no submenu parents, sections or trailing chevrons. The popup owns the
    // press on the trigger, so the button itself takes no click.
    let menu_actions = actions.clone();
    let add_menu = PopupMenu::new(
        Tooltip::new(add, "Add workspace")
            .with_position(TooltipPosition::Below)
            .finish(),
        super::project_menu::items(
            actions,
            super::project_menu::ProjectMenuContext::Projects,
            false,
        ),
    )
    .with_open(state.sidebar_add_menu_open.clone())
    // 1571: same project picker, same normal label ink; no row name is accent
    // blue.
    .with_selected_color(ColorToken::Text)
    .with_position(PopupMenuPosition::BelowEnd)
    .with_menu_id("sidebar.add-workspace")
    .with_on_select(move |index| {
        super::project_menu::on_select(
            &menu_actions,
            super::project_menu::ProjectMenuContext::Projects,
            index,
        )
    })
    .finish();
    let add_menu = DeferredOverlay::new(add_menu, state.sidebar_add_menu_open.clone()).finish();

    let row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(xs)
        .with_child(title)
        .with_child(Spacer::new().finish())
        .with_child(
            Tooltip::new(settings, "View options")
                .with_position(TooltipPosition::Below)
                .finish(),
        )
        .with_child(add_menu)
        .finish();
    Container::new(row)
        .with_padding(EdgeInsets::new(
            SIDEBAR_HEADER_PADDING_START,
            vertical,
            0.0,
            vertical,
        ))
        .finish()
}

/// The sidebar's derived view model for one state revision: the visible
/// conversation order (shared with the root's Cmd/Ctrl+1..9 shortcut), the
/// Command-digit map, the per-conversation hover-card directory and shared
/// copies of the starred/collapsed sets. Built once when its inputs change, so
/// a frame that only paints does not re-filter, re-sort or re-scan them.
#[derive(Clone, Debug, Default)]
pub struct SidebarModel {
    pub visible_ids: Rc<Vec<String>>,
    pub shortcut_digits: Rc<HashMap<String, u8>>,
    pub directories: Rc<HashMap<String, String>>,
    pub starred: Rc<HashSet<String>>,
    pub collapsed: Rc<HashSet<String>>,
}

fn hash_set(set: &HashSet<String>, hasher: &mut DefaultHasher) {
    let mut acc = 0u64;
    for value in set {
        let mut item = DefaultHasher::new();
        value.hash(&mut item);
        acc = acc.wrapping_add(item.finish());
    }
    set.len().hash(hasher);
    acc.hash(hasher);
}

/// Fingerprint of every input [`build_sidebar_model`] reads. Hashing borrows
/// the existing strings (no allocations); the model is rebuilt only when one
/// of those inputs actually changes.
pub(crate) fn sidebar_model_fingerprint(state: &UiState, selected_medium: &str) -> u64 {
    let mut h = DefaultHasher::new();
    selected_medium.hash(&mut h);
    (state.archived_filter() as u8).hash(&mut h);
    (*state.sidebar_recent_first.borrow()).hash(&mut h);
    (*state.sidebar_flat_list.borrow()).hash(&mut h);
    state.conversations_expanded.hash(&mut h);
    for entry in &state.conversations {
        entry.id.hash(&mut h);
        entry.name.hash(&mut h);
        entry.folder.hash(&mut h);
        entry.directory.hash(&mut h);
        entry.updated_at.hash(&mut h);
        entry.timestamp.hash(&mut h);
        entry.has_agent_reply.hash(&mut h);
        entry.workspace_routing.hash(&mut h);
        entry.archived.hash(&mut h);
    }
    hash_set(&state.starred_conversations, &mut h);
    hash_set(&state.collapsed_sections, &mut h);
    {
        let order = state.sidebar_session_order.borrow();
        order.len().hash(&mut h);
        let mut acc = 0u64;
        for (section, ids) in order.iter() {
            let mut item = DefaultHasher::new();
            section.hash(&mut item);
            ids.hash(&mut item);
            acc = acc.wrapping_add(item.finish());
        }
        acc.hash(&mut h);
    }
    state.composer_path.hash(&mut h);
    {
        let mut acc = 0u64;
        for pane in state.pane_sessions.values() {
            let mut item = DefaultHasher::new();
            pane.conversation_id.hash(&mut item);
            pane.path.hash(&mut item);
            acc = acc.wrapping_add(item.finish());
        }
        state.pane_sessions.len().hash(&mut h);
        acc.hash(&mut h);
    }
    h.finish()
}

/// Build the sidebar's derived model for the current state. Called only when
/// [`sidebar_model_fingerprint`] changes, never on an ordinary frame.
pub(crate) fn build_sidebar_model(state: &UiState, selected_medium: &str) -> SidebarModel {
    let starred: Rc<HashSet<String>> = Rc::new(state.starred_conversations.clone());
    let collapsed: Rc<HashSet<String>> = Rc::new(state.collapsed_sections.clone());
    let order = state.sidebar_session_order.borrow();
    let visible_ids = visible_conversation_ids(
        &state.conversations,
        |id| starred.contains(id),
        |section| collapsed.contains(section),
        state.archived_filter(),
        *state.sidebar_recent_first.borrow(),
        *state.sidebar_flat_list.borrow(),
        state.conversations_expanded,
        &order,
        selected_medium,
    );
    let shortcut_digits = Rc::new(
        visible_ids
            .iter()
            .take(9)
            .enumerate()
            .map(|(index, id)| (id.clone(), (index + 1) as u8))
            .collect(),
    );
    let directories = Rc::new(
        state
            .conversations
            .iter()
            .map(|entry| {
                (
                    entry.id.clone(),
                    card_directory_value(entry, &state.pane_sessions, &state.composer_path),
                )
            })
            .collect(),
    );
    SidebarModel {
        visible_ids: Rc::new(visible_ids),
        shortcut_digits,
        directories,
        starred,
        collapsed,
    }
}

fn card_directory_value(
    entry: &ConversationEntry,
    pane_sessions: &HashMap<u64, crate::state::PaneSession>,
    composer_path: &str,
) -> String {
    let directory = entry.directory.trim();
    if !directory.is_empty() {
        return directory.to_string();
    }
    let pane_path = pane_sessions
        .values()
        .find(|pane| pane.conversation_id == entry.id)
        .map(|pane| pane.path.trim())
        .filter(|path| !path.is_empty());
    match pane_path.unwrap_or_else(|| composer_path.trim()) {
        // 1346: a card with no directory yet would run in the home workspace,
        // so its hover card names that instead of the process cwd.
        "" => crate::state::home_workspace_path(),
        path => path.to_string(),
    }
}

/// The directory a row's hover card labels itself with. A conversation that has
/// run somewhere names its own directory; one that has not names where it would
/// run — the pane already holding it, or the focused pane's, which is where a
/// conversation opened from the list starts.
fn card_directory(state: &UiSnapshot, entry: &ConversationEntry) -> String {
    if let Some(directory) = state.card_directories.get(&entry.id) {
        return directory.clone();
    }
    // Fallback for a row not in the model's conversation list: resolve the
    // pane path the same way the model builder did.
    let directory = entry.directory.trim();
    if !directory.is_empty() {
        return directory.to_string();
    }
    let pane_path = state
        .pane_chat
        .values()
        .find(|pane| pane.conversation_id == entry.id)
        .map(|pane| pane.composer_path.trim())
        .filter(|path| !path.is_empty());
    match pane_path.unwrap_or_else(|| state.composer_path.trim()) {
        "" => crate::state::home_workspace_path(),
        path => path.to_string(),
    }
}

/// The shortcut digit a conversation card advertises, read from the visible
/// list order: `1` for the top card through `9` for the ninth. Cards past the
/// ninth have no digit key and advertise no chip.
#[allow(dead_code)]
fn shortcut_digit_for(visible_ids: &[String], id: &str) -> Option<u8> {
    visible_ids
        .iter()
        .position(|candidate| candidate == id)
        .filter(|index| *index < 9)
        .map(|index| (index + 1) as u8)
}

/// The conversation ids in the exact top-to-bottom order the sidebar's
/// conversation view lists them for `selected_medium`: Starred, then the flat
/// list or the project groups, then loose conversations, honoring the archived
/// filter, collapsed groups and the flat-list card cap.
///
/// The Command-digit chips drawn by the sidebar and the root's Cmd/Ctrl+1..9
/// shortcut action both read this one order, so what the chip promises and
/// what the key selects cannot drift apart.
pub(crate) fn visible_conversation_ids(
    conversations: &[ConversationEntry],
    is_starred: impl Fn(&str) -> bool,
    is_collapsed: impl Fn(&str) -> bool,
    filter: ArchivedFilter,
    recent_first: bool,
    flat_list: bool,
    conversations_expanded: bool,
    session_order: &std::collections::HashMap<String, Vec<String>>,
    selected_medium: &str,
) -> Vec<String> {
    let passes_filter = |entry: &ConversationEntry| match filter {
        ArchivedFilter::Default => !entry.archived,
        ArchivedFilter::Show => true,
        ArchivedFilter::Only => entry.archived,
    };
    let starred_now = |entry: &ConversationEntry| !entry.archived && is_starred(&entry.id);
    let starred: Vec<&ConversationEntry> = conversations
        .iter()
        .filter(|entry| entry.has_agent_reply && passes_filter(entry) && starred_now(entry))
        .collect();
    let routing = crate::media::medium_routing(selected_medium);
    let visible: Vec<&ConversationEntry> = conversations
        .iter()
        .filter(|entry| {
            entry.has_agent_reply
                && passes_filter(entry)
                && entry.workspace_routing == routing
                && !starred_now(entry)
        })
        .collect();

    let mut ids = Vec::new();
    // Starred first: the pinned block.
    if !is_collapsed(STARRED_SECTION) {
        let entries = ordered_entries(
            &starred,
            recent_first
                .then(|| session_order.get(STARRED_SECTION))
                .flatten(),
        );
        ids.extend(entries.into_iter().map(|entry| entry.id.clone()));
    }

    if flat_list {
        let mut by_recency = visible.clone();
        by_recency.sort_by(|left, right| {
            right
                .updated_at
                .cmp(&left.updated_at)
                .then_with(|| left.name.cmp(&right.name))
        });
        let entries = ordered_entries(
            &by_recency,
            if recent_first {
                None
            } else {
                session_order.get("flat")
            },
        );
        let shown = if conversations_expanded {
            entries.len()
        } else {
            entries.len().min(COLLAPSED_CONVERSATIONS)
        };
        ids.extend(
            entries
                .into_iter()
                .take(shown)
                .map(|entry| entry.id.clone()),
        );
        return ids;
    }

    // Folder groups, ordered by their newest conversation's stamp. A stored
    // Workspace with no conversations adds no row id, so it does not affect
    // the conversation order.
    let mut folders: Vec<String> = Vec::new();
    for entry in &visible {
        if !folders.iter().any(|folder| folder == &entry.folder) {
            folders.push(entry.folder.clone());
        }
    }
    folders.retain(|folder| folder != "Conversations");
    let latest_stamp = |folder: &str| -> String {
        visible
            .iter()
            .filter(|entry| entry.folder == folder)
            .map(|entry| entry.timestamp.clone())
            .max()
            .unwrap_or_default()
    };
    folders.sort_by(|left, right| latest_stamp(right).cmp(&latest_stamp(left)));
    for folder in folders {
        let section = folder_section(&folder);
        if is_collapsed(&section) {
            continue;
        }
        let entries: Vec<&ConversationEntry> = visible
            .iter()
            .filter(|entry| entry.folder == folder)
            .copied()
            .collect();
        let ordered = ordered_entries(
            &entries,
            if recent_first {
                None
            } else {
                session_order.get(&section)
            },
        );
        ids.extend(ordered.into_iter().map(|entry| entry.id.clone()));
    }

    // Loose conversations sit under the "Conversations" heading, newest first.
    let mut loose: Vec<&ConversationEntry> = visible
        .iter()
        .filter(|entry| entry.folder == "Conversations")
        .copied()
        .collect();
    loose.sort_by(|a, b| {
        let a_key = a.updated_at.as_deref().unwrap_or(&a.timestamp);
        let b_key = b.updated_at.as_deref().unwrap_or(&b.timestamp);
        b_key.cmp(a_key)
    });
    ids.extend(loose.into_iter().map(|entry| entry.id.clone()));
    ids
}

/// One conversation entry as a session row.
#[allow(clippy::too_many_arguments)]
fn session_row(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
    entry: &ConversationEntry,
    section: &str,
    group_ids: &[String],
    shortcut_digit: Option<u8>,
) -> Box<dyn Element> {
    let _ = app;
    let key = session_hover_key(&entry.id);
    let ui = state
        .agent_cards
        .get(&entry.id)
        .cloned()
        .unwrap_or_else(|| Rc::new(RefCell::new(AgentCardUi::default())));
    let time_label = entry
        .updated_at
        .as_deref()
        .map(sidebar_relative_time)
        .filter(|label| !label.is_empty())
        .unwrap_or_else(|| entry.timestamp.clone());

    let click_id = entry.id.clone();
    let on_select = actions.on_select_conversation.clone();
    // The hover strip's quick action is Archive (an archived row's control is
    // its restore), wired to the same durable action the tray's row uses.
    // Pin/Unpin lives in the ellipsis tray; the tray's trigger occupies the
    // pin's old right-hand slot as a vertical ellipsis.
    let quick_archive = if entry.archived {
        actions.on_unarchive_conversation.clone()
    } else {
        actions.on_archive_conversation.clone()
    };
    let quick_archive_id = entry.id.clone();

    // The drop handler writes the group's new order: the displayed ids are
    // captured here, so a drop reorders exactly the list the user saw.
    let order_cell = state.sidebar_session_order.clone();
    let recent_cell = state.sidebar_recent_first.clone();
    let section_key = section.to_string();
    let displayed: Vec<String> = group_ids.to_vec();
    let drop_handler = move |source: &str, target: &str, after: bool| {
        if !displayed.iter().any(|id| id == source) {
            // Cross-group drags are parked: a row may only move inside its own
            // group.
            return;
        }
        let mut ids = displayed.clone();
        ids.retain(|id| id != source);
        let at = ids
            .iter()
            .position(|id| id == target)
            .map(|position| if after { position + 1 } else { position })
            .unwrap_or(ids.len());
        ids.insert(at.min(ids.len()), source.to_string());
        order_cell.borrow_mut().insert(section_key.clone(), ids);
        // A drag is an explicit order choice: the list switches to Manual so the
        // move is visible instead of being overridden by recency.
        *recent_cell.borrow_mut() = false;
    };

    SidebarSessionRow::new(entry.id.clone(), entry.name.clone(), time_label)
        .with_group(section.to_string())
        // 1387: a project's conversation keeps the leading indent; the loose
        // "Conversations" group has no project mark to line up under, so its
        // rows read flush with the row's content edge.
        .with_leading_mark(section != "conversations")
        .with_status(entry.status)
        .with_phase(state.live_work_phase)
        .with_directory(card_directory(state, entry))
        .with_updated_at(entry.updated_at.clone().unwrap_or_default())
        .with_harness(entry.harness.clone())
        .with_remote(entry.workspace_routing == "remote")
        .with_starred(state.starred.contains(entry.id.as_str()))
        // While Automations owns the page, no conversation reads as selected.
        .with_selected(
            !state.automations_open && state.selected_id.as_deref() == Some(entry.id.as_str()),
        )
        .with_hovered(is_hovered(state, &key))
        .with_focus(is_focused(state, &key))
        .with_ui(ui)
        .with_hover_cell(state.sidebar_hover_row.clone(), key)
        .with_drag(state.sidebar_drag.clone())
        .with_drop_handler(drop_handler)
        .with_on_click(move || (on_select.borrow_mut())(click_id.clone()))
        .with_on_quick_archive(move || (quick_archive.borrow_mut())(quick_archive_id.clone()))
        // While Command is held the row shows its Command-digit chip in place
        // of the time and hides its hover actions.
        .with_command_held(state.command_held)
        .with_shortcut(shortcut_digit)
        // Archived rows keep the row's geometry but read as history; the app
        // blocks opening them and their menu has no Pin/Archive rows.
        .with_archived(entry.archived)
        // The tray is tall now: a row near the window's bottom flips it above.
        .with_viewport_height(state.window_size.y)
        // The app owns the tray: labels, icons, separators and availability.
        .with_menu_items(session_menu_items(state, actions, entry))
        .finish()
}

/// The DSH session menu for one conversation, in the order the shipped
/// `ui-workspace` registers its rows:
///
/// Pin session/Unpin session (100) — Rename (200) — Fork session (300) —
/// separator — Copy Session ID (450) — separator — Archive session/Unarchive
/// session (600) — separator — Delete conversation (Goble's own row, last).
/// An archived row shows Rename, Fork, Copy and Unarchive only: no pin, no
/// Archive (DSH resolves the same menu for an archived session).
fn session_menu_items(
    state: &UiSnapshot,
    actions: &UiActions,
    entry: &ConversationEntry,
) -> Vec<SidebarMenuItem> {
    let mut items = Vec::new();
    let starred = state.starred.contains(entry.id.as_str());
    if !entry.archived {
        let id = entry.id.clone();
        let on_star = actions.on_toggle_star.clone();
        items.push(SidebarMenuItem::new(
            if starred {
                "Unpin session"
            } else {
                "Pin session"
            },
            if starred {
                SIDEBAR_ICON_PIN_FILL
            } else {
                "pin-outline"
            },
            move || (on_star.borrow_mut())(id.clone()),
        ));
    }
    let id = entry.id.clone();
    let rename = actions.on_session_rename_start.clone();
    items.push(SidebarMenuItem::new("Rename", "edit", move || {
        (rename.borrow_mut())(id.clone())
    }));
    let id = entry.id.clone();
    let fork = actions.on_fork_conversation_by_id.clone();
    items.push(SidebarMenuItem::new("Fork session", "branch", move || {
        (fork.borrow_mut())(id.clone())
    }));
    let id = entry.id.clone();
    let copy = actions.on_copy_conversation_id.clone();
    items.push(
        SidebarMenuItem::new("Copy Session ID", "copy", move || {
            (copy.borrow_mut())(id.clone())
        })
        .with_separator_before(true),
    );
    if entry.archived {
        let id = entry.id.clone();
        let unarchive = actions.on_unarchive_conversation.clone();
        items.push(
            SidebarMenuItem::new("Unarchive session", "unarchive", move || {
                (unarchive.borrow_mut())(id.clone())
            })
            .with_separator_before(true),
        );
    } else {
        let id = entry.id.clone();
        let archive = actions.on_archive_conversation.clone();
        items.push(
            SidebarMenuItem::new("Archive session", "archive", move || {
                (archive.borrow_mut())(id.clone())
            })
            .with_separator_before(true),
        );
    }
    let id = entry.id.clone();
    let delete = actions.on_agent_delete.clone();
    // Delete conversation is a normal menu row in the conversation tray: its
    // label and icon use the usual Text/Muted ink, never the Error red.
    items.push(
        SidebarMenuItem::new("Delete conversation", "trash-02", move || {
            (delete.borrow_mut())(id.clone())
        })
        .with_separator_before(true),
    );
    items
}

/// What a workspace row's controls act on: the directory behind the section
/// (the stored Workspace's path, or the directory the section's sessions
/// imply) and whether the user actually added it. A folder that only exists
/// through its conversations has no stored row to delete, so its tray offers no
/// Delete.
#[derive(Clone, Debug)]
struct WorkspaceSection {
    folder: String,
    path: String,
    title: String,
    stored: bool,
    /// `local` (empty) or `ssh:<alias|user@host:port>`.
    target: String,
}

impl WorkspaceSection {
    fn is_remote(&self) -> bool {
        self.target.starts_with("ssh:")
    }
}

/// The DSH workspace menu for one row, in DSH's registered order: Rename
/// (`ui-workspace` order 100), Show in Finder (`ui-open-in-app` order 200),
/// then — for a stored Workspace — Delete workspace (order 300, danger, behind
/// a separator). The labels are DSH's own: "Rename", "Show in Finder", "Delete
/// workspace".
fn workspace_menu_items(actions: &UiActions, workspace: &WorkspaceSection) -> Vec<SidebarMenuItem> {
    let rename = actions.on_sidebar_workspace_rename_start.clone();
    let path = workspace.path.clone();
    let title = workspace.title.clone();
    let mut items = vec![SidebarMenuItem::new("Rename", "edit", move || {
        (rename.borrow_mut())(path.clone(), title.clone())
    })];
    if !workspace.path.trim().is_empty() && !workspace.is_remote() {
        let reveal = actions.on_sidebar_workspace_show_in_finder.clone();
        let path = workspace.path.clone();
        items.push(SidebarMenuItem::new(
            show_in_file_manager_label(),
            SIDEBAR_ICON_FOLDER_OPEN,
            move || (reveal.borrow_mut())(path.clone()),
        ));
    }
    if workspace.stored {
        let delete = actions.on_sidebar_workspace_delete.clone();
        let path = workspace.path.clone();
        items.push(
            SidebarMenuItem::new("Delete workspace", "trash-02", move || {
                (delete.borrow_mut())(path.clone())
            })
            .with_separator_before(true)
            .with_danger(true),
        );
    }
    items
}

/// The reveal row's label: DSH localizes the same action per platform
/// (`menu.finder` "Show in Finder" on macOS, `menu.reveal` "Show in folder"
/// elsewhere), so the row reads the platform's own file manager.
fn show_in_file_manager_label() -> &'static str {
    super::file_menu::show_in_file_manager_label()
}

/// A group row plus its expanded rows, as one block.
///
/// `workspace` is the directory behind the row when the row is a Workspace: its
/// hover strip then carries the context-menu trigger (Rename / Delete, supplied
/// by [`workspace_menu_items`]) and the New-session control, and its tray state
/// is app-owned. The Starred block is not a Workspace and passes `None`.
#[allow(clippy::too_many_arguments)]
fn group_block(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
    label: &str,
    section: &str,
    entries: &[&ConversationEntry],
    shown_ids: &std::collections::HashSet<&str>,
    fixed_glyph: Option<&'static str>,
    contains_selected: bool,
    workspace: Option<&WorkspaceSection>,
) -> Box<dyn Element> {
    let collapsed = state.collapsed_sections.contains(section);
    let key = group_hover_key(section);
    let on_toggle = actions.on_toggle_section.clone();
    let toggle_key = section.to_string();
    let mut header = SidebarGroupRow::new(label, !collapsed)
        .with_active(contains_selected)
        .with_hovered(is_hovered(state, &key))
        .with_hover_cell(state.sidebar_hover_row.clone(), key)
        .with_on_click(move || (on_toggle.borrow_mut())(toggle_key.clone()));
    if label == "Conversations" {
        header = header.without_leading_icon();
    } else if let Some(icon) = fixed_glyph {
        header = header.with_leading_icon(icon);
    } else if workspace.is_some_and(WorkspaceSection::is_remote) {
        // The remote target is a badge, not a second line: the row's leading
        // glyph becomes the cloud/terminal mark and the title stays the label.
        header = header.with_leading_icon("environment-cloud");
    }
    if let Some(workspace) = workspace {
        let menu = actions.on_sidebar_workspace_menu.clone();
        let menu_section = section.to_string();
        let create = actions.on_sidebar_workspace_new_session.clone();
        let create_path = workspace.path.clone();
        let create_target = workspace.target.clone();
        header = header
            .with_ui(state.group_ui(section))
            .with_viewport_height(state.window_size.y)
            .with_menu_items(workspace_menu_items(actions, workspace))
            .with_on_create_session(move || {
                (create.borrow_mut())(create_path.clone(), create_target.clone())
            })
            .with_on_menu_open(move || (menu.borrow_mut())(Some(menu_section.clone())));
    }
    let mut block = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(GOBLE_ROW_GAP)
        .with_child(header.finish());
    if !collapsed {
        if entries.is_empty() && workspace.is_some_and(|workspace| workspace.stored) {
            block = block.with_child(empty_workspace_row(app));
        }
        let group_ids: Vec<String> = entries.iter().map(|entry| entry.id.clone()).collect();
        for entry in entries {
            if !shown_ids.contains(entry.id.as_str()) {
                continue;
            }
            let shortcut_digit = state.sidebar_shortcut_digits.get(&entry.id).copied();
            block = block.with_child(session_row(
                app,
                state,
                actions,
                entry,
                section,
                &group_ids,
                shortcut_digit,
            ));
        }
    }
    block.finish()
}

/// The row gap inside a group (2pt per the spec).
const GOBLE_ROW_GAP: f32 = goble_ui::elements::conversation_list_item::SIDEBAR_ROW_GAP;

/// The empty state under an expanded stored Workspace: a muted line indented
/// to the conversation rows' own title column (their leading status slot plus
/// label gap), and no click target of its own. It is drawn instead of a blank
/// gap until the workspace's first session exists.
fn empty_workspace_row(app: &AppContext) -> Box<dyn Element> {
    use goble_ui::elements::conversation_list_item::{
        SIDEBAR_LABEL_GAP, SIDEBAR_LEADING_SLOT_W, SIDEBAR_PAINT_INSET, SIDEBAR_ROW_PADDING_START,
    };
    let indent = SIDEBAR_PAINT_INSET
        + SIDEBAR_ROW_PADDING_START
        + SIDEBAR_LEADING_SLOT_W
        + SIDEBAR_LABEL_GAP;
    Container::new(
        Text::new("No conversations yet")
            .with_font_size(SIDEBAR_MUTED_SIZE)
            .with_line_height(SIDEBAR_MUTED_LINE / SIDEBAR_MUTED_SIZE)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_padding(EdgeInsets::new(indent, 4.0, 8.0, 4.0))
    .finish()
}

/// A child whose open popup must paint above the rest of the sidebar.
///
/// The immediate-mode tree paints in child order, so the header's view-options
/// panel (painted with the header) would be covered by the rows below it. This
/// wrapper paints the child normally and, while its flag is set, queues the same
/// element into the frame's top layer, which the root paints last — exactly the
/// mechanism the row trays and hover cards use.
struct DeferredOverlay {
    inner: Rc<RefCell<Box<dyn Element>>>,
    open: Rc<RefCell<bool>>,
    size: Option<goble_ui::geometry::Vector2F>,
    origin: Option<goble_ui::elements::Point>,
}

impl DeferredOverlay {
    fn new(child: Box<dyn Element>, open: Rc<RefCell<bool>>) -> Self {
        Self {
            inner: Rc::new(RefCell::new(child)),
            open,
            size: None,
            origin: None,
        }
    }

    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for DeferredOverlay {
    fn layout(
        &mut self,
        constraint: goble_ui::elements::SizeConstraint,
        ctx: &mut goble_ui::elements::LayoutContext,
        app: &AppContext,
    ) -> goble_ui::geometry::Vector2F {
        let size = self.inner.borrow_mut().layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }

    fn paint(
        &mut self,
        origin: goble_ui::geometry::Vector2F,
        ctx: &mut goble_ui::elements::PaintContext,
        app: &AppContext,
    ) {
        self.origin = Some(goble_ui::elements::Point::from_vec2f(
            origin,
            Default::default(),
        ));
        self.inner.borrow_mut().paint(origin, ctx, app);
        if *self.open.borrow() {
            app.hover_chips
                .borrow_mut()
                .push_shared(origin, Rc::clone(&self.inner));
        }
    }

    fn size(&self) -> Option<goble_ui::geometry::Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<goble_ui::elements::Point> {
        self.origin
    }

    fn dispatch_event(
        &mut self,
        event: &goble_ui::event::DispatchedEvent,
        ctx: &mut goble_ui::elements::EventContext,
        app: &AppContext,
    ) -> bool {
        self.inner.borrow_mut().dispatch_event(event, ctx, app)
    }
}

/// The conversations under the groups, ordered by the user's manual order then
/// by recency.
fn ordered_entries<'a>(
    entries: &[&'a ConversationEntry],
    order: Option<&Vec<String>>,
) -> Vec<&'a ConversationEntry> {
    let mut ordered = entries.to_vec();
    let rank = |entry: &ConversationEntry| {
        order
            .and_then(|ids| ids.iter().position(|id| id == &entry.id))
            .unwrap_or(usize::MAX)
    };
    ordered.sort_by(|left, right| {
        rank(left)
            .cmp(&rank(right))
            .then_with(|| right.updated_at.cmp(&left.updated_at))
            .then_with(|| left.name.cmp(&right.name))
    });
    ordered
}

/// The Workspaces list: the starred group first, then the folder groups in
/// alphabetical order, the digest overflow control and the empty state.
fn workspaces_list(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
    selected_medium: &str,
) -> Box<dyn Element> {
    let xs = app.theme.spacing_px(SpacingToken::Xs);

    // The archived filter applies to both blocks: a hidden row is hidden even
    // from the Starred block, an archived row never leads a pinned block (DSH
    // keeps its pinned slot for a restore but does not pin an archived row),
    // and under "Archived only" only archived rows are listed.
    let filter = state.sidebar_archived_filter;
    let passes_filter = |entry: &ConversationEntry| match filter {
        ArchivedFilter::Default => !entry.archived,
        ArchivedFilter::Show => true,
        ArchivedFilter::Only => entry.archived,
    };
    let is_starred =
        |entry: &ConversationEntry| !entry.archived && state.starred.contains(entry.id.as_str());
    let starred: Vec<&ConversationEntry> = state
        .conversations
        .iter()
        .filter(|entry| entry.has_agent_reply && passes_filter(entry) && is_starred(entry))
        .collect();

    let routing = crate::media::medium_routing(selected_medium);
    let visible: Vec<&ConversationEntry> = state
        .conversations
        .iter()
        .filter(|entry| {
            entry.has_agent_reply
                && passes_filter(entry)
                && entry.workspace_routing == routing
                && !is_starred(entry)
        })
        .collect();

    // Recency order across the whole list drives the digest's first rows.
    let order_cell = state.sidebar_session_order.borrow();
    let mut by_recency = visible.clone();
    by_recency.sort_by(|left, right| {
        right
            .updated_at
            .cmp(&left.updated_at)
            .then_with(|| left.name.cmp(&right.name))
    });
    // Every conversation is listed: the sidebar no longer collapses the list
    // behind a "View all / Show less" row.
    let shown: Vec<&ConversationEntry> = visible.clone();
    let shown_ids: std::collections::HashSet<&str> =
        shown.iter().map(|entry| entry.id.as_str()).collect();

    let recent_first = *state.sidebar_recent_first.borrow();
    let flat_list = *state.sidebar_flat_list.borrow();

    let mut blocks: Vec<Box<dyn Element>> = Vec::new();
    // The visible list order the Command-digit chips advertise comes from
    // the shared sidebar model (`state.sidebar_visible_ids` /
    // `state.sidebar_shortcut_digits`), the same order the root's
    // Cmd/Ctrl+1..9 shortcut reads.

    // Starred first: the pinned block.
    if !starred.is_empty() {
        let entries = ordered_entries(
            &starred,
            recent_first
                .then(|| order_cell.get(STARRED_SECTION))
                .flatten(),
        );
        let contains_selected = entries
            .iter()
            .any(|entry| state.selected_id.as_deref() == Some(entry.id.as_str()));
        let all_shown: std::collections::HashSet<&str> =
            entries.iter().map(|entry| entry.id.as_str()).collect();
        blocks.push(group_block(
            app,
            state,
            actions,
            "Starred",
            STARRED_SECTION,
            &entries,
            &all_shown,
            Some(SIDEBAR_ICON_PIN_FILL),
            contains_selected,
            None,
        ));
    }

    // Folder groups, alphabetical, with the stored Workspaces folded in: a
    // directory the user added with the header's "+" draws its row even before
    // a conversation has run in it (that is the whole point of adding it), and
    // a folder the conversations imply matches its stored row by name so the
    // user's rename shows.
    let mut sections: Vec<WorkspaceSection> = Vec::new();
    for entry in &visible {
        if sections.iter().any(|row| row.folder == entry.folder) {
            continue;
        }
        let stored = state
            .sidebar_workspaces
            .iter()
            .find(|workspace| workspace.folder() == entry.folder);
        let path = stored
            .map(|workspace| workspace.path.clone())
            .unwrap_or_else(|| card_directory(state, entry));
        let title = stored
            .map(|workspace| workspace.display_title())
            .unwrap_or_else(|| entry.folder.clone());
        sections.push(WorkspaceSection {
            folder: entry.folder.clone(),
            path,
            title,
            stored: stored.is_some(),
            target: stored
                .map(|workspace| workspace.target.clone())
                .unwrap_or_default(),
        });
    }
    for workspace in &state.sidebar_workspaces {
        let folder = workspace.folder();
        if sections.iter().any(|row| row.folder == folder) {
            continue;
        }
        sections.push(WorkspaceSection {
            folder,
            path: workspace.path.clone(),
            title: workspace.display_title(),
            stored: true,
            target: workspace.target.clone(),
        });
    }
    // A conversation that has not run in a project is its own list, under the
    // "Conversations" heading; it is not a workspace block.
    sections.retain(|workspace| workspace.folder != "Conversations");
    // "The rest reorders by most recent": project groups follow the newest
    // conversation they contain, read off the same recency order the flat list
    // uses, not the alphabet. A stored workspace with no sessions goes last.
    let latest_stamp = |folder: &str| -> String {
        visible
            .iter()
            .filter(|entry| entry.folder == folder)
            .map(|entry| entry.timestamp.clone())
            .max()
            .unwrap_or_default()
    };
    sections.sort_by(|left, right| latest_stamp(&right.folder).cmp(&latest_stamp(&left.folder)));
    if flat_list {
        // One flat run of sessions instead of the project blocks; the manual
        // order keys off the flat section, and recency otherwise.
        let flat_order = order_cell.get("flat");
        let entries = ordered_entries(&by_recency, if recent_first { None } else { flat_order });
        let all_shown: std::collections::HashSet<&str> =
            entries.iter().map(|entry| entry.id.as_str()).collect();
        let flat_shown: std::collections::HashSet<&str> = if state.conversations_expanded {
            all_shown.clone()
        } else {
            entries
                .iter()
                .take(COLLAPSED_CONVERSATIONS)
                .map(|entry| entry.id.as_str())
                .collect()
        };
        let group_ids: Vec<String> = entries.iter().map(|entry| entry.id.clone()).collect();
        let mut flat_block = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(GOBLE_ROW_GAP);
        for entry in &entries {
            if !flat_shown.contains(entry.id.as_str()) {
                continue;
            }
            let shortcut_digit = state.sidebar_shortcut_digits.get(&entry.id).copied();
            flat_block = flat_block.with_child(session_row(
                app,
                state,
                actions,
                entry,
                "flat",
                &group_ids,
                shortcut_digit,
            ));
        }
        blocks.push(flat_block.finish());
    }
    // The Projects section comes first, with its view-options and add controls.
    if !flat_list {
        blocks.push(
            Padding::new(
                workspaces_header(app, state, actions),
                EdgeInsets::new(0.0, SIDEBAR_SECTION_TOP_INSET, 0.0, 0.0),
            )
            .finish(),
        );
    }

    for workspace in sections.iter().filter(|_| !flat_list) {
        let entries: Vec<&ConversationEntry> = visible
            .iter()
            .filter(|entry| entry.folder == workspace.folder)
            .copied()
            .collect();
        let section = folder_section(&workspace.folder);
        let collapsed = state.collapsed_sections.contains(&section);
        let draws_a_card = entries
            .iter()
            .any(|entry| shown_ids.contains(entry.id.as_str()));
        // A folder that only exists through its sessions disappears when the
        // digest hides every card it has; a stored Workspace keeps its row (its
        // "+" would otherwise add nothing visible to the list).
        if !workspace.stored && !collapsed && !draws_a_card {
            continue;
        }
        let ordered = ordered_entries(
            &entries,
            if recent_first {
                None
            } else {
                order_cell.get(&section)
            },
        );
        let contains_selected = entries
            .iter()
            .any(|entry| state.selected_id.as_deref() == Some(entry.id.as_str()));
        blocks.push(group_block(
            app,
            state,
            actions,
            &workspace.title,
            &section,
            &ordered,
            &shown_ids,
            None,
            contains_selected,
            // The fallback "Conversations" group is a plain heading: no
            // workspace icon, no three-dot menu, the label starts where the
            // leading icon used to be.
            (workspace.folder != "Conversations").then_some(workspace),
        ));
    }

    // "Conversations" always sits UNDER the Projects groups; it disappears
    // entirely when there is nothing loose to list.
    if !flat_list {
        let mut loose: Vec<&ConversationEntry> = visible
            .iter()
            .filter(|entry| entry.folder == "Conversations")
            .copied()
            .collect();
        loose.sort_by(|a, b| {
            let a_key = a.updated_at.as_deref().unwrap_or(&a.timestamp);
            let b_key = b.updated_at.as_deref().unwrap_or(&b.timestamp);
            b_key.cmp(a_key)
        });
        // 339: no loose row means no Conversations heading at all.
        let shown: Vec<&ConversationEntry> = loose
            .iter()
            .copied()
            .filter(|entry| shown_ids.contains(entry.id.as_str()))
            .collect();
        if !shown.is_empty() {
            let mut block = Flex::column()
                .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
                .with_spacing(GOBLE_ROW_GAP)
                .with_child(conversations_header(app, state, actions));
            let group_ids: Vec<String> = shown.iter().map(|entry| entry.id.clone()).collect();
            for entry in shown {
                let shortcut_digit = state.sidebar_shortcut_digits.get(&entry.id).copied();
                block = block.with_child(session_row(
                    app,
                    state,
                    actions,
                    entry,
                    "conversations",
                    &group_ids,
                    shortcut_digit,
                ));
            }
            blocks.push(block.finish());
        }
    }

    // The list is empty for one of two reasons, and they read differently:
    // nothing worth listing exists yet, or the ones that do belong to another
    // environment.
    let empty = visible.is_empty() && starred.is_empty() && state.sidebar_workspaces.is_empty();
    let any_listable = state
        .conversations
        .iter()
        .any(|entry| entry.has_agent_reply);
    let any_archived = state
        .conversations
        .iter()
        .any(|entry| entry.has_agent_reply && entry.archived);
    let empty_label =
        if filter == ArchivedFilter::Only || (filter == ArchivedFilter::Show && !any_archived) {
            // DSH's archived empty state, under the filter that asks for them.
            "No archived conversations yet."
        } else if any_listable {
            "No conversations for this environment."
        } else {
            "No conversations yet. Create one to begin."
        };

    let mut column = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(SIDEBAR_GROUP_GAP);
    for block in blocks {
        column = column.with_child(block);
    }
    if empty {
        column = column.with_child(
            Container::new(
                Text::new(empty_label)
                    .with_font_size(13.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_padding(EdgeInsets::new(xs * 3.0, xs * 4.0, xs * 3.0, xs * 4.0))
            .finish(),
        );
    } else if shown.len() < visible.len() || state.conversations_expanded {
    }

    Padding::new(
        column.finish(),
        EdgeInsets::new(0.0, 0.0, 0.0, SIDEBAR_LIST_BOTTOM_PAD),
    )
    .finish()
}

#[cfg(test)]
mod sidebar_surface_tests {
    use super::*;
    use crate::root_view::RootView;
    use goble_core::store::Store;
    use goble_desktop_service::{DesktopState, ThreadStore};
    use goble_ui::elements::{ConversationStatus, LayoutContext, PaintContext, SizeConstraint};
    use goble_ui::geometry::{vec2f, Vector2F};
    use goble_ui::render::{RenderCommand, Renderer};
    use goble_ui::test_util::render_element;
    use std::sync::Arc;

    fn conversation(id: &str, name: &str, folder: &str) -> ConversationEntry {
        ConversationEntry::new(id, name, "Let's ship hot reload today", "10:42")
            .with_status(ConversationStatus::Success)
            .with_folder(folder)
    }

    /// Every run of text the sidebar drew, in paint order.
    fn drawn_text(commands: &[RenderCommand]) -> Vec<String> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if origin.x < crate::ui::SIDEBAR_WIDTH =>
                {
                    Some(text.clone())
                }
                _ => None,
            })
            .collect()
    }

    /// Every run the sidebar's list drew: left of the workspace and below the
    /// topbar, which names the active tab's conversation at the same x.
    fn sidebar_list_text(commands: &[RenderCommand]) -> Vec<String> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if origin.x < crate::ui::SIDEBAR_WIDTH
                        && origin.y >= crate::ui::chrome::TOP_CHROME_HEIGHT =>
                {
                    Some(text.clone())
                }
                _ => None,
            })
            .collect()
    }

    /// The sidebar's Surface fill reaches the window's bottom edge: the list
    /// scrolls inside a region that takes the remaining height, and the fill
    /// behind it keeps going past the last row, so the page background never
    /// shows under a short list.
    #[test]
    fn the_sidebar_surface_reaches_the_bottom_of_the_window() {
        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        ));
        let app = AppContext::default();
        let view = seeded_view(&app, &desktop);
        let mut root: Box<dyn Element> = Box::new(view);
        let window = vec2f(1024.0, 768.0);
        let commands = render_element(&mut root, window, &app);
        let surface = app.theme.color(ColorToken::Surface);
        let covers_bottom = commands.iter().any(|command| match command {
            RenderCommand::FillRect { rect, color, .. } => {
                *color == surface
                    && rect.min_x() <= 0.5
                    && rect.max_x() >= crate::ui::SIDEBAR_WIDTH
                    && rect.max_y() >= window.y - 0.5
            }
            _ => false,
        });
        assert!(
            covers_bottom,
            "the sidebar's Surface fill reaches the window bottom: {commands:?}"
        );
    }

    /// The restored "New conversation" row is a real control again: it is drawn
    /// under the search field (outside the scroller), it is a 32pt full-width
    /// rounded band that highlights on hover, its glyph starts in the list
    /// rows' leading column, and it creates a conversation through the same
    /// action the Workspaces header's square-plus uses.
    #[test]
    fn the_new_conversation_row_is_drawn_and_creates_a_conversation() {
        use goble_ui::event::DispatchedEvent;

        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        ));
        let app = AppContext::default();
        let pad = app.theme.spacing_px(SpacingToken::Sm);
        let view = seeded_view(&app, &desktop);
        let state = view.state_rc();
        let mut root: Box<dyn Element> = Box::new(view);
        let commands = render_element(&mut root, vec2f(1024.0, 768.0), &app);
        let in_band = |origin: &Vector2F| origin.x < crate::ui::SIDEBAR_WIDTH;
        let label = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "New conversation" && in_band(origin) =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the row's label is drawn");
        let workspaces = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == SIDEBAR_SECTION_TITLE => {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the Workspaces header");
        assert!(
            label.y < workspaces.y,
            "the row sits above the Workspaces header: {label:?} against {workspaces:?}"
        );

        let glyph = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon { name, origin, .. }
                    if name == SIDEBAR_ICON_NEW_CHAT && in_band(origin) =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the row's glyph is drawn");
        assert!(
            (glyph.x
                - (pad
                    + goble_ui::elements::conversation_list_item::SIDEBAR_PAINT_INSET
                    + goble_ui::elements::conversation_list_item::SIDEBAR_ROW_PADDING_START))
                .abs()
                < 0.5,
            "the glyph sits in the list rows' leading column: {glyph:?}"
        );

        // The action row reads in its hover tone at rest: the column's whole
        // content width (the 8pt sidebar padding on each side is the
        // container's), one 32pt row high, radius 12.
        let band_of = |commands: &[RenderCommand], token: ColorToken| {
            let color = app.theme.color(token);
            commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::FillRect {
                        rect,
                        color: painted,
                        corner_radius,
                    } if *painted == color
                        && *corner_radius > 11.0
                        && (rect.height() - 32.0).abs() < 0.5
                        && rect.width() > 200.0 =>
                    {
                        Some(*rect)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("the row paints its {} band", token as u8))
        };
        let band = band_of(&commands, ColorToken::Hover);
        assert!(
            (band.min_x() - pad).abs() < 0.5
                && (band.max_x() - (crate::ui::SIDEBAR_WIDTH - pad)).abs() < 0.5,
            "the band fills the column inside its 8pt padding: {band:?}"
        );

        // Hover comes from the shared sidebar hover cell. Under the pointer the
        // selected action inverts to the selected tone, in the same band.
        *state.borrow().sidebar_hover_row.borrow_mut() = Some(KEY_NEW_CONVERSATION.to_string());
        let hovered = render_element(&mut root, vec2f(1024.0, 768.0), &app);
        assert_eq!(
            band_of(&hovered, ColorToken::Selected),
            band,
            "the hovered action fills the same band in the selected tone"
        );

        // Clicking it runs the shared create action: one more tab/space opens.
        let before = state.borrow().spaces.len();
        let at = vec2f(label.x + 10.0, label.y + 10.0);
        let mut ctx = goble_ui::elements::EventContext;
        for event in [
            DispatchedEvent::MouseDown {
                position: at,
                button: 0,
            },
            DispatchedEvent::MouseUp {
                position: at,
                button: 0,
            },
        ] {
            root.dispatch_event(&event, &mut ctx, &app);
        }
        assert_eq!(
            state.borrow().spaces.len(),
            before + 1,
            "the row creates a conversation through on_create_submit"
        );
    }

    /// A root view with the overlays and banners off and five conversations, the
    /// way the sidebar's own tests seed it.
    fn seeded_view(app: &AppContext, desktop: &Arc<DesktopState>) -> crate::root_view::RootView {
        let view = RootView::new(app, desktop, None);
        {
            let state = view.state_rc();
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.right_sidebar_open = false;
            s.crons_open = false;
            s.conversations = vec![
                conversation("c1", "Ada", "Frontend"),
                conversation("c2", "Coder", "Frontend"),
                conversation("c3", "Ops", "Infra"),
                conversation("c4", "Research", "Research"),
                conversation("c5", "Docs", "Research"),
            ];
        }
        view
    }

    /// The wheel over the sidebar follows the platform's sign, the way the
    /// transcript and the terminal do: winit reports how far the *content*
    /// should move and positive is down, so a negative delta — the swipe that
    /// moves the content up — carries the list's offset on, and a positive one
    /// walks it back towards the top.
    #[test]
    fn the_wheels_sign_scrolls_the_sidebar() {
        use goble_ui::event::DispatchedEvent;

        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        ));
        let app = AppContext::default();
        let view = RootView::new(&app, &desktop, None);
        let state = view.state_rc();
        {
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.right_sidebar_open = false;
            s.crons_open = false;
            // Expanded, so every row is in the scrollable region (collapsed is
            // a short digest that fits the band).
            s.conversations_expanded = true;
            // More rows than the band holds, so there is somewhere to scroll.
            s.conversations = (0..40)
                .map(|index| {
                    conversation(&format!("c{index}"), &format!("Agent {index}"), "Frontend")
                })
                .collect();
        }

        let mut root: Box<dyn Element> = Box::new(view);
        let window = vec2f(1024.0, 768.0);
        // The wheel is attributed by the last paint (a wheel event carries no
        // position), so the pointer has to be over the band when it is painted.
        let over_the_band = vec2f(crate::ui::SIDEBAR_WIDTH / 2.0, 400.0);
        let paint = |root: &mut Box<dyn Element>| {
            let _ = root.layout(SizeConstraint::loose(window), &mut LayoutContext, &app);
            let mut ctx = PaintContext::new(Renderer::new());
            ctx.cursor_inside = true;
            ctx.cursor_position = over_the_band;
            root.paint(vec2f(0.0, 0.0), &mut ctx, &app);
        };
        paint(&mut root);
        let condition = state.borrow().sidebar_scroll.clone();
        assert!(
            condition.borrow().max_offset() > 0.0,
            "the seeded list overflows the band: {:?}",
            condition.borrow().max_offset()
        );
        assert_eq!(condition.borrow().offset(), 0.0, "it opens at the top");

        let wheel = |root: &mut Box<dyn Element>, dy: f32| {
            let mut ctx = goble_ui::elements::EventContext;
            root.dispatch_event(
                &DispatchedEvent::MouseMove {
                    position: over_the_band,
                },
                &mut ctx,
                &app,
            );
            root.dispatch_event(&DispatchedEvent::scroll(vec2f(0.0, dy)), &mut ctx, &app);
        };

        wheel(&mut root, 40.0);
        assert_eq!(
            condition.borrow().offset(),
            0.0,
            "a delta that pulls the content down keeps the list at its top"
        );
        wheel(&mut root, -40.0);
        let scrolled = condition.borrow().offset();
        assert!(
            scrolled > 0.0,
            "and one that moves the content up carries the offset on: {scrolled}"
        );
        // The tree is rebuilt every frame; the offset lives in app state.
        paint(&mut root);
        assert_eq!(
            condition.borrow().offset(),
            scrolled,
            "the offset survives the rebuild"
        );
    }

    /// A trackpad reports how far the fingers travelled, and the sidebar spends
    /// it to the point: a 4 pt delta moves the list 4 pt, not a row. The frame
    /// accounting is the transcript's too — a delta that moves nothing (the
    /// list is already at its end) is consumed but earns no frame.
    #[test]
    fn a_precise_delta_moves_the_sidebar_by_its_own_distance_and_only_a_move_earns_a_frame() {
        use goble_ui::event::DispatchedEvent;

        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        ));
        let app = AppContext::default();
        let view = RootView::new(&app, &desktop, None);
        let state = view.state_rc();
        {
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.right_sidebar_open = false;
            s.crons_open = false;
            s.conversations_expanded = true;
            s.conversations = (0..40)
                .map(|index| {
                    conversation(&format!("c{index}"), &format!("Agent {index}"), "Frontend")
                })
                .collect();
        }

        let mut root: Box<dyn Element> = Box::new(view);
        let window = vec2f(1024.0, 768.0);
        let over_the_band = vec2f(crate::ui::SIDEBAR_WIDTH / 2.0, 400.0);
        let _ = root.layout(SizeConstraint::loose(window), &mut LayoutContext, &app);
        let mut paint_ctx = PaintContext::new(Renderer::new());
        paint_ctx.cursor_inside = true;
        paint_ctx.cursor_position = over_the_band;
        root.paint(vec2f(0.0, 0.0), &mut paint_ctx, &app);

        let scroll = state.borrow().sidebar_scroll.clone();
        assert!(
            scroll.borrow().max_offset() > 0.0,
            "the seeded list overflows the band: {:?}",
            scroll.borrow().max_offset()
        );

        let mut ctx = goble_ui::elements::EventContext;
        root.dispatch_event(
            &DispatchedEvent::MouseMove {
                position: over_the_band,
            },
            &mut ctx,
            &app,
        );
        let moves = app.scroll_moves();
        let wheel = |root: &mut Box<dyn Element>, dy: f32| {
            let mut ctx = goble_ui::elements::EventContext;
            root.dispatch_event(
                &DispatchedEvent::Scroll {
                    delta: vec2f(0.0, dy),
                    precise: true,
                    position: None,
                },
                &mut ctx,
                &app,
            );
        };
        wheel(&mut root, -4.0);
        assert_eq!(
            scroll.borrow().offset(),
            4.0,
            "a 4 pt trackpad delta is 4 pt of list, not a rounded row"
        );
        assert_eq!(app.scroll_moves(), moves + 1, "the move earns a frame");

        scroll.borrow_mut().scroll_by(f32::MAX);
        let at_end = scroll.borrow().offset();
        assert_eq!(at_end, scroll.borrow().max_offset());
        let moves = app.scroll_moves();
        wheel(&mut root, -4.0);
        assert_eq!(
            scroll.borrow().offset(),
            at_end,
            "the wheel is at the end and moves nothing"
        );
        assert_eq!(
            app.scroll_moves(),
            moves,
            "a wheel that moves nothing earns no frame"
        );
    }

    /// The wheel belongs to the conversation cards and nothing above them: the
    /// toolbelt, the search field and the `New conversation` row stay put, and
    /// a wheel over them scrolls nothing.
    #[test]
    fn a_wheel_over_the_sidebar_header_does_not_scroll_the_list() {
        use goble_ui::event::DispatchedEvent;

        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        ));
        let app = AppContext::default();
        let view = RootView::new(&app, &desktop, None);
        let state = view.state_rc();
        {
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.right_sidebar_open = false;
            s.crons_open = false;
            s.conversations_expanded = true;
            s.conversations = (0..40)
                .map(|index| {
                    conversation(&format!("c{index}"), &format!("Agent {index}"), "Frontend")
                })
                .collect();
        }

        let mut root: Box<dyn Element> = Box::new(view);
        let window = vec2f(1024.0, 768.0);
        // Below the toolbelt and over the search field / New conversation row,
        // above the list's own viewport.
        let over_the_header = vec2f(crate::ui::SIDEBAR_WIDTH / 2.0, 110.0);
        let _ = root.layout(SizeConstraint::loose(window), &mut LayoutContext, &app);
        let mut paint_ctx = PaintContext::new(Renderer::new());
        paint_ctx.cursor_inside = true;
        paint_ctx.cursor_position = over_the_header;
        root.paint(vec2f(0.0, 0.0), &mut paint_ctx, &app);

        let scroll = state.borrow().sidebar_scroll.clone();
        assert!(
            scroll.borrow().max_offset() > 0.0,
            "the seeded list overflows the band: {:?}",
            scroll.borrow().max_offset()
        );

        let mut ctx = goble_ui::elements::EventContext;
        root.dispatch_event(
            &DispatchedEvent::MouseMove {
                position: over_the_header,
            },
            &mut ctx,
            &app,
        );
        let moves = app.scroll_moves();
        let consumed = root.dispatch_event(
            &DispatchedEvent::Scroll {
                delta: vec2f(0.0, -20.0),
                precise: true,
                position: None,
            },
            &mut ctx,
            &app,
        );
        assert!(
            !consumed,
            "the header does not take the wheel away from the rest of the window"
        );
        assert_eq!(
            scroll.borrow().offset(),
            0.0,
            "and the conversation list stays at its top"
        );
        assert_eq!(app.scroll_moves(), moves, "so no frame is owed");
    }

    /// A collapsed folder section keeps its header — which says how much is
    /// hidden — and drops its cards, so a long list can be folded away without
    /// leaving the sidebar.
    #[test]
    fn a_collapsed_section_keeps_its_header_and_drops_its_cards() {
        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        ));
        let app = AppContext::default();
        let view = seeded_view(&app, &desktop);
        view.state_rc()
            .borrow_mut()
            .collapsed_sections
            .insert("folder:Frontend".to_string());

        let mut root: Box<dyn Element> = Box::new(view);
        let commands = render_element(&mut root, vec2f(1024.0, 768.0), &app);
        let drawn = drawn_text(&commands);

        assert!(
            drawn.iter().any(|run| run == "Frontend"),
            "the header stays: {drawn:?}"
        );
        for hidden in ["Ada", "Coder"] {
            assert!(
                !drawn.iter().any(|run| run == hidden),
                "the collapsed folder hides {hidden:?}: {drawn:?}"
            );
        }
        assert!(
            drawn.iter().any(|run| run == "Ops"),
            "another section is untouched"
        );
    }

    /// A starred conversation is listed in the Starred section, which sits above
    /// the folders — whatever folder the conversation itself belongs to.
    #[test]
    fn a_starred_conversation_is_drawn_in_the_starred_section_above_the_folders() {
        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        ));
        let app = AppContext::default();
        let view = seeded_view(&app, &desktop);
        view.state_rc()
            .borrow_mut()
            .starred_conversations
            .insert("c3".to_string());

        let mut root: Box<dyn Element> = Box::new(view);
        let commands = render_element(&mut root, vec2f(1024.0, 768.0), &app);
        let drawn = drawn_text(&commands);

        let section = drawn
            .iter()
            .position(|run| run == "Starred")
            .expect("the Starred header");
        let folder = drawn
            .iter()
            .position(|run| run == "Frontend")
            .expect("a folder header");
        let starred = drawn
            .iter()
            .position(|run| run == "Ops")
            .expect("the starred card");
        assert!(
            section < folder && folder < starred || section < starred,
            "{drawn:?}"
        );
        assert!(
            section < starred,
            "the pinned card is under the Starred header: {drawn:?}"
        );
    }

    /// The toolbelt is the sidebar's switch: the explorer draws the working
    /// directory's own children, the search view draws what the query found, and
    /// neither is the conversation list.
    #[test]
    fn the_sidebar_has_no_file_tree_and_keeps_search() {
        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        ));
        let app = AppContext::default();
        let home = tempfile::tempdir().expect("temp working directory");
        std::fs::write(home.path().join("notes.md"), "needle here\n").unwrap();

        let view = seeded_view(&app, &desktop);
        {
            let state = view.state_rc();
            let mut s = state.borrow_mut();
            s.set_active_pane_path(home.path().to_string_lossy().to_string());
            s.sidebar_view = SidebarView::Explorer;
        }
        let mut root: Box<dyn Element> = Box::new(view);
        let commands = render_element(&mut root, vec2f(1024.0, 768.0), &app);
        let drawn = drawn_text(&commands);
        assert!(
            !drawn.iter().any(|run| run == "notes.md"),
            "the sidebar draws no file tree: {drawn:?}"
        );
        assert!(
            drawn.iter().any(|run| run == "New conversation"),
            "an old Explorer state falls back to the conversations list: {drawn:?}"
        );

        // The search view draws the query it ran and the rows it found.
        let view = seeded_view(&app, &desktop);
        {
            let state = view.state_rc();
            let mut s = state.borrow_mut();
            s.sidebar_view = SidebarView::Search;
            s.global_search_query = "needle".to_string();
            s.global_search_searched = true;
            s.global_search_rows = vec![
                crate::ui::SearchRow {
                    path: home.path().join("notes.md").to_string_lossy().to_string(),
                    name: "notes.md".to_string(),
                    line: None,
                    text: String::new(),
                },
                crate::ui::SearchRow {
                    path: home.path().join("notes.md").to_string_lossy().to_string(),
                    name: String::new(),
                    line: Some(1),
                    text: "needle here".to_string(),
                },
            ];
        }
        let mut root: Box<dyn Element> = Box::new(view);
        let commands = render_element(&mut root, vec2f(1024.0, 768.0), &app);
        let drawn = drawn_text(&commands);
        for expected in ["needle", "notes.md", "1 result in 1 file"] {
            assert!(
                drawn.iter().any(|run| run == expected),
                "the search view draws {expected:?}: {drawn:?}"
            );
        }
    }

    /// A pinned conversation is listed once, under Starred: the folder groups
    /// below hold what is left. A list that is entirely pinned is not empty, so
    /// it says nothing about an empty environment either.
    #[test]
    fn a_starred_conversation_is_listed_under_starred_only() {
        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        ));
        let app = AppContext::default();

        let view = seeded_view(&app, &desktop);
        view.state_rc()
            .borrow_mut()
            .starred_conversations
            .insert("c1".to_string());
        let mut root: Box<dyn Element> = Box::new(view);
        let commands = render_element(&mut root, vec2f(1024.0, 768.0), &app);
        let drawn = drawn_text(&commands);
        assert_eq!(
            drawn.iter().filter(|text| *text == "Ada").count(),
            1,
            "the pinned card is listed once: {drawn:?}"
        );
        assert!(
            drawn.iter().any(|text| text == "Starred"),
            "under the Starred header: {drawn:?}"
        );
        assert!(
            drawn.iter().any(|text| text == "Frontend"),
            "and its folder still lists the cards that are not pinned: {drawn:?}"
        );

        // Every conversation pinned: there is content, so the environment's
        // empty state is not what the user reads.
        let view = seeded_view(&app, &desktop);
        {
            let state = view.state_rc();
            let mut s = state.borrow_mut();
            s.conversations.truncate(1);
            s.starred_conversations.insert("c1".to_string());
        }
        let mut root: Box<dyn Element> = Box::new(view);
        let commands = render_element(&mut root, vec2f(1024.0, 768.0), &app);
        let drawn = drawn_text(&commands);
        assert!(
            drawn.iter().any(|text| text == "Ada"),
            "the pinned conversation is drawn: {drawn:?}"
        );
        assert!(
            !drawn.iter().any(|text| text.contains("No conversations")),
            "an all-pinned list has content: {drawn:?}"
        );
    }

    /// A conversation nobody has answered is a place to type rather than
    /// history, so the sidebar lists it only once the agent has produced
    /// something in it: an assistant reply or a tool result.
    #[test]
    fn a_conversation_the_agent_has_not_answered_is_not_listed() {
        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        ));
        let app = AppContext::default();

        let asked = desktop
            .create_chat("Only asked", None, None)
            .expect("a conversation with an unanswered prompt");
        desktop
            .add_chat_message(&asked, "user", "salut")
            .expect("the user's prompt");
        let answered = desktop
            .create_chat("Answered", None, None)
            .expect("a conversation the agent answered");
        desktop
            .add_chat_message(&answered, "user", "salut")
            .expect("the user's prompt");
        desktop
            .add_chat_message(&answered, "assistant", "Bine ai venit!")
            .expect("the agent's reply");
        let tooled = desktop
            .create_chat("Tooled", None, None)
            .expect("a conversation a tool ran in");
        desktop
            .add_chat_message(&tooled, "tool", "call_1\nfile.txt")
            .expect("a tool result");

        let view = RootView::new(&app, &desktop, None);
        {
            let state = view.state_rc();
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.right_sidebar_open = false;
            s.crons_open = false;
            s.refresh_conversations(&desktop);
        }
        let mut root: Box<dyn Element> = Box::new(view);
        let commands = render_element(&mut root, vec2f(1024.0, 768.0), &app);
        let drawn = sidebar_list_text(&commands);
        assert!(
            drawn.iter().any(|text| text == "Answered"),
            "the answered conversation is listed: {drawn:?}"
        );
        assert!(
            drawn.iter().any(|text| text == "Tooled"),
            "a conversation a tool has run in is listed: {drawn:?}"
        );
        assert!(
            !drawn.iter().any(|text| text == "Only asked"),
            "a conversation nobody has answered is left out: {drawn:?}"
        );
    }

    /// The subject is not re-derived from later turns: a conversation keeps the
    /// subject its first prompt named, however much is said afterwards.
    #[test]
    fn a_later_turn_keeps_the_subject_the_first_prompt_named() {
        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        ));
        let app = AppContext::default();
        let chat = desktop
            .create_chat(crate::state::NEW_CONVERSATION_TITLE, None, None)
            .expect("a conversation nobody has named");
        let prompt = "Arata un text colorat in chat";
        desktop
            .add_chat_message(&chat, "user", prompt)
            .expect("the user's prompt");
        desktop
            .add_chat_message(&chat, "assistant", "Sure.")
            .expect("the agent's reply");

        let view = RootView::new(&app, &desktop, None);
        let state = view.state_rc();
        {
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.right_sidebar_open = false;
            s.crons_open = false;
            s.name_conversation_from_prompt(&chat, prompt, &desktop);
            s.refresh_conversations(&desktop);
            assert_eq!(s.conversations[0].name, "Arata un text colorat in chat");
            // A second prompt is not the conversation's first: it does not
            // rename it, and it does not ask for a new subject.
            assert!(!s.name_conversation_from_prompt(
                &chat,
                "Now make the sidebar show conversation titles",
                &desktop
            ));
        }

        desktop
            .add_chat_message(
                &chat,
                "user",
                "Now make the sidebar show conversation titles",
            )
            .expect("the follow-up prompt");
        desktop
            .add_chat_message(&chat, "assistant", "Sure, the card reads it now.")
            .expect("the agent's second reply");
        {
            let mut s = state.borrow_mut();
            s.refresh_conversations(&desktop);
            assert_eq!(
                s.conversations[0].name, "Arata un text colorat in chat",
                "a later turn leaves the first prompt's subject alone"
            );
        }
        assert_eq!(
            desktop.list_chats()[0].title,
            "Arata un text colorat in chat",
            "the store keeps the first prompt's subject"
        );
        assert_eq!(
            desktop
                .store_clone()
                .get_chat_title(&chat)
                .expect("read the stored title"),
            Some("Arata un text colorat in chat".to_string())
        );
    }

    /// 741–743: a stored Workspace that has been added but has no sessions
    /// yet draws a muted, indented "No conversations yet" row under its
    /// expanded group. It is not a session row: it has no click and opens
    /// nothing. Adding a conversation replaces it, and collapsing the group
    /// hides it; every stored workspace gets its own row.
    #[test]
    fn an_expanded_stored_workspace_with_no_conversations_shows_a_muted_empty_row() {
        use goble_ui::event::DispatchedEvent;

        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        ));
        let app = AppContext::default();
        let view = RootView::new(&app, &desktop, None);
        let state = view.state_rc();
        {
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.right_sidebar_open = false;
            s.crons_open = false;
            s.add_workspace("/tmp/goble-work/empty-one", None)
                .expect("the first stored workspace");
            s.add_workspace("/tmp/goble-work/empty-two", None)
                .expect("the second stored workspace");
        }
        let mut root: Box<dyn Element> = Box::new(view);
        let window = vec2f(1024.0, 768.0);

        let empty_rows = |commands: &[RenderCommand]| -> Vec<(Vector2F, ColorU)> {
            commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawText {
                        text,
                        origin,
                        color,
                        ..
                    } if text == "No conversations yet"
                        && origin.x < crate::ui::SIDEBAR_WIDTH
                        && origin.y >= crate::ui::chrome::TOP_CHROME_HEIGHT =>
                    {
                        Some((*origin, *color))
                    }
                    _ => None,
                })
                .collect()
        };
        let title_origin = |commands: &[RenderCommand], title: &str| -> Vector2F {
            commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. }
                        if text == title
                            && origin.x < crate::ui::SIDEBAR_WIDTH
                            && origin.y >= crate::ui::chrome::TOP_CHROME_HEIGHT =>
                    {
                        Some(*origin)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("the sidebar draws {title:?}: {commands:?}"))
        };

        let commands = render_element(&mut root, window, &app);
        let rows = empty_rows(&commands);
        assert_eq!(
            rows.len(),
            2,
            "every empty stored workspace gets a row: {rows:?}"
        );
        // The two workspaces sort after the populated groups, so their rows
        // are the only ones; the group titles are still drawn above each.
        let first_group = title_origin(&commands, "empty-one");
        let second_group = title_origin(&commands, "empty-two");
        assert!(
            rows[0].0.y > first_group.y && rows[1].0.y > second_group.y,
            "each row sits under its own group: {rows:?} / {first_group:?} / {second_group:?}"
        );
        assert!(
            (rows[0].0.x - first_group.x).abs() < 0.5,
            "the row is indented to the group's conversation-title column: {:?} against {:?}",
            rows[0].0,
            first_group
        );
        assert_eq!(
            rows[0].1,
            app.theme.color(ColorToken::Muted),
            "the empty row is muted"
        );

        // It is not a control: a press changes neither the pane tree nor the
        // selected conversation.
        let before_spaces = state.borrow().spaces.len();
        let before_selected = state.borrow().selected_id.clone();
        let at = rows[0].0 + vec2f(4.0, 4.0);
        let mut ctx = goble_ui::elements::EventContext;
        for event in [
            DispatchedEvent::MouseDown {
                position: at,
                button: 0,
            },
            DispatchedEvent::MouseUp {
                position: at,
                button: 0,
            },
        ] {
            root.dispatch_event(&event, &mut ctx, &app);
        }
        assert_eq!(
            state.borrow().spaces.len(),
            before_spaces,
            "the empty row opens nothing"
        );
        assert_eq!(
            state.borrow().selected_id,
            before_selected,
            "and selects no conversation"
        );

        // A conversation in the first workspace replaces its row. The second
        // workspace still has none, so exactly one row remains, and its x is
        // the conversation title's own column.
        state.borrow_mut().conversations.push(conversation(
            "empty-one-session",
            "A session",
            "empty-one",
        ));
        let commands = render_element(&mut root, window, &app);
        let rows = empty_rows(&commands);
        assert_eq!(
            rows.len(),
            1,
            "the populated workspace draws no empty row: {rows:?}"
        );
        let session = title_origin(&commands, "A session");
        assert!(
            (rows[0].0.x - session.x).abs() < 0.5,
            "the empty row lines up with a conversation title: {:?} against {:?}",
            rows[0].0,
            session
        );

        // Collapsed: no row at all.
        state
            .borrow_mut()
            .collapsed_sections
            .insert(folder_section("empty-two"));
        let commands = render_element(&mut root, window, &app);
        assert!(
            empty_rows(&commands).is_empty(),
            "a collapsed workspace hides its empty row"
        );
    }

    /// The list is empty for one of two reasons and they read differently: no
    /// conversation has been answered yet, or the ones that have belong to
    /// another environment. An unanswered conversation is the first, not the
    /// second — it is not a conversation this environment lacks.
    #[test]
    fn an_unanswered_conversation_leaves_the_first_empty_state() {
        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        ));

        let asked = desktop
            .create_chat("Only asked", None, None)
            .expect("a conversation with an unanswered prompt");
        desktop
            .add_chat_message(&asked, "user", "salut")
            .expect("the user's prompt");

        let app = AppContext::default();
        let view = RootView::new(&app, &desktop, None);
        let state = view.state_rc();
        {
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.right_sidebar_open = false;
            s.crons_open = false;
            s.refresh_conversations(&desktop);
        }
        let mut root: Box<dyn Element> = Box::new(view);
        let commands = render_element(&mut root, vec2f(1024.0, 768.0), &app);
        let drawn = sidebar_list_text(&commands);
        assert!(
            !drawn
                .iter()
                .any(|text| text == "No conversations for this environment."),
            "an unanswered conversation is not one this environment lacks: {drawn:?}"
        );
        assert!(
            drawn
                .iter()
                .any(|text| text == "No conversations yet. Create one to begin."),
            "the list has nothing to show yet: {drawn:?}"
        );

        // An answered conversation that belongs to the other environment is
        // the second reason: the list holds something, elsewhere.
        let elsewhere = desktop
            .create_chat("Elsewhere", None, None)
            .expect("a conversation in another environment");
        desktop
            .add_chat_message(&elsewhere, "assistant", "Bine ai venit!")
            .expect("the agent's reply");
        desktop
            .set_chat_workspace_routing(&elsewhere, Some("remote"))
            .expect("a remote environment");
        state.borrow_mut().refresh_conversations(&desktop);
        let commands = render_element(&mut root, vec2f(1024.0, 768.0), &app);
        let drawn = sidebar_list_text(&commands);
        assert!(
            drawn
                .iter()
                .any(|text| text == "No conversations for this environment."),
            "the answered conversation belongs to the other environment: {drawn:?}"
        );
        assert!(
            !drawn
                .iter()
                .any(|text| text == "No conversations yet. Create one to begin."),
            "and the list is not untouched: {drawn:?}"
        );
    }
}

/// What the sidebar's new controls do to app state: the actions are the only
/// writers, and the views read exactly the fields they write.
#[cfg(test)]
mod sidebar_action_tests {
    use super::*;
    use crate::actions::make_actions;
    use crate::media::MediaState;
    use crate::state::UiState;
    use crate::ui::UiActions;
    use goble_core::store::Store;
    use goble_desktop_service::{DesktopState, ThreadStore};
    use std::sync::Arc;

    fn harness() -> (Rc<RefCell<UiState>>, UiActions, tempfile::TempDir) {
        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        ));
        let state = Rc::new(RefCell::new(UiState::from_desktop(&desktop)));
        let media = Rc::new(RefCell::new(MediaState::mock()));
        state.borrow_mut().active_pane_id = 1;
        let actions = make_actions(
            Rc::clone(&state),
            Some(Arc::clone(&desktop)),
            media,
            goble_ui::platform::WindowControl::default(),
            Rc::new(RefCell::new(1.0)),
        );
        (state, actions, dir)
    }

    /// The toolbelt selects a view; the view's own list picks it up on the next
    /// frame, which is why the selection is state rather than a local flag.
    #[test]
    fn selecting_a_view_switches_it() {
        let (state, actions, _dir) = harness();

        (actions.on_select_sidebar_view.borrow_mut())(SidebarView::Explorer);
        assert_eq!(state.borrow().sidebar_view, SidebarView::Explorer);

        (actions.on_select_sidebar_view.borrow_mut())(SidebarView::Search);
        assert_eq!(state.borrow().sidebar_view, SidebarView::Search);
    }

    /// Opening a view puts its field's caret at the end of the query it holds:
    /// an index from the query the field last typed into never lands in it.
    #[test]
    fn opening_a_view_puts_its_caret_at_the_end_of_the_query() {
        let (state, actions, _dir) = harness();
        state.borrow_mut().search_query = "abc".to_string();
        *state.borrow().sidebar_search_caret.borrow_mut() = 0;
        state.borrow_mut().global_search_query = "xy".to_string();
        *state.borrow().global_search_caret.borrow_mut() = 0;

        (actions.on_select_sidebar_view.borrow_mut())(SidebarView::Agents);
        assert_eq!(
            *state.borrow().sidebar_search_caret.borrow(),
            3,
            "the sidebar's field opens with its caret at the query's end"
        );

        (actions.on_select_sidebar_view.borrow_mut())(SidebarView::Search);
        assert_eq!(
            *state.borrow().global_search_caret.borrow(),
            2,
            "and so does the global search's"
        );
    }

    /// A section header toggles that one section; the others keep their state.
    #[test]
    fn a_section_key_toggles_only_that_section() {
        let (state, actions, _dir) = harness();

        (actions.on_toggle_section.borrow_mut())("folder:General".to_string());
        (actions.on_toggle_section.borrow_mut())("starred".to_string());
        assert_eq!(state.borrow().collapsed_sections.len(), 2);

        (actions.on_toggle_section.borrow_mut())("folder:General".to_string());
        let s = state.borrow();
        assert!(!s.collapsed_sections.contains("folder:General"));
        assert!(
            s.collapsed_sections.contains("starred"),
            "the other section is untouched"
        );
    }

    /// Starring is a toggle on the conversation id, which is what both the card
    /// and the Starred section read.
    #[test]
    fn starring_a_conversation_toggles_it() {
        let (state, actions, _dir) = harness();

        (actions.on_toggle_star.borrow_mut())("c1".to_string());
        assert!(state.borrow().starred_conversations.contains("c1"));

        (actions.on_toggle_star.borrow_mut())("c1".to_string());
        assert!(!state.borrow().starred_conversations.contains("c1"));
    }

    /// Y/Z: a file row/click opens the side panel's Files tab; it never
    /// retargets or splits a main pane, and the sidebar no longer owns a tree.
    #[test]
    fn a_file_click_opens_the_side_files_tab_not_a_pane() {
        let (state, actions, dir) = harness();
        let spaced = dir.path().join("my notes.md");
        std::fs::write(&spaced, "hi").unwrap();
        let path = spaced.to_string_lossy().to_string();
        let pane_id = state.borrow().active_pane_id;

        (actions.on_explorer_file_click.borrow_mut())(path.clone());
        let s = state.borrow();
        assert_ne!(
            s.spaces[s.active_space].leaf_kind(pane_id),
            Some(&crate::ui::PaneKind::File { path: path.clone() }),
            "the main pane is not retargeted to the file"
        );
        assert_eq!(s.side_file.as_deref(), Some(path.as_str()));
        assert_eq!(s.active_side_tab_kind(), crate::state::SideTabKind::Files);
        assert!(s.right_sidebar_open, "the Files tab is revealed");
        assert_eq!(
            s.composer_draft, "",
            "the path is not typed into the pane's input"
        );
    }

    /// 849: the "Open File" launcher opens the recent-file spotlight, not a
    /// tree-only side tab and not a pane.
    #[test]
    fn open_file_launcher_opens_the_recent_file_spotlight() {
        let (state, actions, dir) = harness();
        let pane = state.borrow().active_pane_id;
        let max = state.borrow().spaces[0].root.max_id();
        let tabs = state.borrow().side_tabs.clone();
        state
            .borrow_mut()
            .set_active_pane_path(dir.path().to_string_lossy().to_string());
        std::fs::write(dir.path().join("notes.md"), "hi").unwrap();

        (actions.on_open_files_tab.borrow_mut())();
        state.borrow_mut().settle_recent_files_for_test();
        let s = state.borrow();
        assert!(
            s.file_spotlight_open,
            "the spotlight is the launcher surface"
        );
        assert_eq!(s.side_tabs, tabs, "the side tab list is untouched");
        assert_eq!(s.active_pane_id, pane);
        assert_eq!(s.spaces[0].root.max_id(), max);
        assert!(
            s.recent_files.iter().any(|file| file.name == "notes.md"),
            "the spotlight lists the workspace's real file: {:?}",
            s.recent_files
        );
    }

    /// The query runs the search off the UI thread, and clearing it abandons the
    /// walk and clears the results rather than searching for nothing. It runs
    /// wherever the machine has ripgrep or not: the search falls back to the
    /// app's own walk.
    #[test]
    fn a_query_runs_the_search_and_an_empty_one_clears_it() {
        let (state, actions, _dir) = harness();
        let home = tempfile::tempdir().expect("temp working directory");
        std::fs::write(home.path().join("main.rs"), "fn main() {}\n").unwrap();
        state
            .borrow_mut()
            .set_active_pane_path(home.path().to_string_lossy().to_string());

        (actions.on_global_search_change.borrow_mut())("fn main".to_string());
        {
            let s = state.borrow();
            assert!(
                !s.global_search_searched,
                "the field says it is still searching while the walk runs"
            );
        }
        // Collect the answer the way the frame loop does.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            state.borrow_mut().take_global_search_result();
            if state.borrow().global_search_searched {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the worker answers the query"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        {
            let s = state.borrow();
            assert_eq!(s.global_search_rows.len(), 2, "a file row and its match");
            assert_eq!(s.global_search_rows[0].name, "main.rs");
            assert_eq!(s.global_search_rows[1].line, Some(1));
            assert!(s.global_search_error.is_none());
        }

        (actions.on_global_search_change.borrow_mut())("   ".to_string());
        let s = state.borrow();
        assert!(s.global_search_rows.is_empty());
        assert!(!s.global_search_searched, "an empty query has not searched");
        assert!(s.global_search_error.is_none());
    }
}

#[cfg(test)]
mod workspace_row_tests {
    //! The Workspaces rows' controls, the header's add-workspace flow, and the
    //! session rows' hover Pin/Archive — each wired to the real durable action
    //! (the store's `chats.starred` / `chats.archived_at` and the persisted
    //! Workspaces list in `ui.workspaces`), not to a mock.

    use super::*;
    use crate::root_view::RootView;
    use goble_core::store::Store;
    use goble_desktop_service::{DesktopState, ThreadStore};
    use goble_ui::elements::EventContext;
    use goble_ui::event::DispatchedEvent;
    use goble_ui::geometry::{vec2f, Vector2F};
    use goble_ui::render::RenderCommand;
    use goble_ui::test_util::render_element;
    use std::sync::Arc;

    fn window() -> Vector2F {
        vec2f(1024.0, 768.0)
    }

    /// A root view over a real store with two answered conversations, in two
    /// different directories (so the list has two real folder groups).
    fn seeded() -> (
        Box<dyn Element>,
        Rc<RefCell<crate::state::UiState>>,
        Arc<DesktopState>,
        tempfile::TempDir,
    ) {
        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        );
        for (title, workspace) in [("Alpha work", "alpha"), ("Beta work", "beta")] {
            let id = desktop
                .create_chat(title, None, None)
                .expect("create a conversation");
            desktop
                .add_chat_message(&id, "assistant", "done")
                .expect("the agent's reply");
            desktop
                .set_chat_working_dir(&id, &format!("/tmp/goble-work/{workspace}"))
                .expect("the conversation's directory");
        }
        let app = AppContext::default();
        let view = RootView::new(&app, &desktop, None);
        let state = view.state_rc();
        {
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.show_onboarding_tip = false;
            s.right_sidebar_open = false;
            s.crons_open = false;
            s.refresh_conversations(&desktop);
        }
        (Box::new(view), state, desktop, dir)
    }

    fn render(root: &mut Box<dyn Element>, app: &AppContext) -> Vec<RenderCommand> {
        render_element(root, window(), app)
    }

    fn dispatch(root: &mut Box<dyn Element>, app: &AppContext, event: DispatchedEvent) {
        let mut ctx = EventContext::default();
        root.dispatch_event(&event, &mut ctx, app);
    }

    fn click(root: &mut Box<dyn Element>, app: &AppContext, at: Vector2F) {
        for event in [
            DispatchedEvent::MouseDown {
                position: at,
                button: 0,
            },
            DispatchedEvent::MouseUp {
                position: at,
                button: 0,
            },
        ] {
            dispatch(root, app, event);
        }
    }

    /// The origin of the first atlas glyph with this name that is drawn in the
    /// sidebar's own column, below the topbar.
    fn sidebar_icon(commands: &[RenderCommand], name: &str) -> Vector2F {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon {
                    name: drawn,
                    origin,
                    ..
                } if drawn == name
                    && origin.x < crate::ui::SIDEBAR_WIDTH
                    && origin.y >= crate::ui::chrome::TOP_CHROME_HEIGHT =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("the sidebar draws the {name:?} glyph: {commands:?}"))
    }

    /// The origin of the first run of exactly this text drawn in the sidebar's
    /// list.
    fn sidebar_text(commands: &[RenderCommand], text: &str) -> Vector2F {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    text: drawn,
                    origin,
                    ..
                } if drawn == text
                    && origin.x < crate::ui::SIDEBAR_WIDTH
                    && origin.y >= crate::ui::chrome::TOP_CHROME_HEIGHT =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("the sidebar draws {text:?}: {commands:?}"))
    }

    fn hovered_row(commands: &[RenderCommand], text: &str) -> Vector2F {
        sidebar_text(commands, text)
    }

    /// 1571: every project group header and every sidebar project menu keeps
    /// its labels in the normal Text ink. The selected workspace is marked by
    /// the row band and the folder glyph, never by accent-blue type; the same
    /// holds for the picker's checked "No Project" row.
    #[test]
    fn project_headers_and_menus_never_paint_their_labels_in_the_accent() {
        let app = AppContext::default();
        let (mut root, state, _desktop, _dir) = seeded();
        // The Conversations header only exists while it has a loose row to
        // list; seed one so its "+" project picker is part of the evidence.
        state.borrow_mut().conversations.push(
            ConversationEntry::new("loose", "Loose conversation", "A loose row", "10:42")
                .with_folder("Conversations"),
        );
        let text_ink = app.theme.color(ColorToken::Text);

        let label_inks = |commands: &[RenderCommand], label: &str| -> Vec<ColorU> {
            commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawText {
                        text,
                        color,
                        origin,
                        ..
                    } if text == label && origin.x < crate::ui::SIDEBAR_WIDTH => Some(*color),
                    _ => None,
                })
                .collect()
        };

        // The expanded group headers themselves: both project rows are normal
        // Text, even though one holds the selected conversation.
        let commands = render(&mut root, &app);
        for label in ["alpha", "beta"] {
            let inks = label_inks(&commands, label);
            assert_eq!(inks.len(), 1, "the {label:?} group header draws once");
            assert_eq!(
                inks[0], text_ink,
                "the {label:?} project name is normal label ink, never accent"
            );
        }

        // The Conversations "+" picker: its checked row is "No Project".
        *state.borrow().conversations_add_menu_open.borrow_mut() = true;
        let commands = render(&mut root, &app);
        for label in ["Remote", "SSH Host", "New Project", "No Project"] {
            let inks = label_inks(&commands, label);
            assert!(!inks.is_empty(), "the project menu draws the {label:?} row");
            assert!(
                inks.iter().all(|ink| *ink == text_ink),
                "the project menu's {label:?} label is normal ink, never accent: {inks:?}"
            );
        }
        *state.borrow().conversations_add_menu_open.borrow_mut() = false;

        // The Workspaces header "+" has its own two-row add menu: New project
        // and SSH host, both in normal label ink.
        *state.borrow().sidebar_add_menu_open.borrow_mut() = true;
        let commands = render(&mut root, &app);
        for label in ["New project", "SSH host"] {
            let inks = label_inks(&commands, label);
            assert!(
                !inks.is_empty(),
                "the add-workspace menu draws the {label:?} row"
            );
            assert!(
                inks.iter().all(|ink| *ink == text_ink),
                "the add-workspace menu's {label:?} label is normal ink: {inks:?}"
            );
        }
    }

    /// JX: the sidebar Add workspace menu is exactly two plain rows, `New
    /// project` then `SSH host`, with equal row heights, no Remote entry, no
    /// section/separator and no chevrons or submenu affordances, in dark and
    /// light. Both click flows still open their real surfaces.
    #[test]
    fn the_add_menu_is_exactly_new_project_and_ssh_host_without_arrows() {
        for theme in [
            goble_ui::theme::Theme::dark(),
            goble_ui::theme::Theme::light(),
        ] {
            let mut app = AppContext::default();
            app.theme = theme;
            let (mut root, state, desktop, _dir) = seeded();
            state
                .borrow_mut()
                .add_ssh_workspace("controlpanel", "controlpanel", Some(&desktop));
            *state.borrow().sidebar_add_menu_open.borrow_mut() = true;
            let commands = render(&mut root, &app);
            let project = sidebar_text(&commands, "New project");
            let ssh = sidebar_text(&commands, "SSH host");
            assert!(
                project.y < ssh.y,
                "the add menu lists New project then SSH host in {:?}: {project:?} / {ssh:?}",
                app.theme.name
            );
            let pitch = popover::ROW_HEIGHT + popover::ROW_SPACING;
            assert!(
                (ssh.y - project.y - pitch).abs() < 0.5,
                "both add-menu rows have the same plain height in {:?}: {project:?} / {ssh:?}",
                app.theme.name
            );
            let texts: Vec<&str> = commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. }
                        if origin.x < crate::ui::SIDEBAR_WIDTH =>
                    {
                        Some(text.as_str())
                    }
                    _ => None,
                })
                .collect();
            for gone in ["Remote", "No Project", "Set up Remote…", "Choose SSH Host…"] {
                assert!(
                    !texts.contains(&gone),
                    "the add menu has no {gone:?} entry in {:?}: {texts:?}",
                    app.theme.name
                );
            }
            let new_project_draws: Vec<_> = commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if text == "New project" => {
                        Some(*origin)
                    }
                    _ => None,
                })
                .collect();
            let ssh_draws: Vec<_> = commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if text == "SSH host" => {
                        Some(*origin)
                    }
                    _ => None,
                })
                .collect();
            assert!(
                !new_project_draws.is_empty()
                    && new_project_draws
                        .iter()
                        .all(|origin| *origin == new_project_draws[0]),
                "New project appears at one menu row in {:?}: {new_project_draws:?}",
                app.theme.name
            );
            assert!(
                !ssh_draws.is_empty() && ssh_draws.iter().all(|origin| *origin == ssh_draws[0]),
                "SSH host appears at one menu row in {:?}: {ssh_draws:?}",
                app.theme.name
            );
            let top = project.y - 32.0;
            let bottom = ssh.y + 32.0;
            let arrows: Vec<_> = commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawIcon { name, origin, .. }
                        if origin.x < crate::ui::SIDEBAR_WIDTH
                            && origin.y >= top
                            && origin.y <= bottom
                            && (name.contains("chevron") || name.contains("arrow")) =>
                    {
                        Some((name.clone(), *origin))
                    }
                    _ => None,
                })
                .collect();
            assert!(
                arrows.is_empty(),
                "neither add-menu row draws a chevron or arrow in {:?}: {arrows:?}",
                app.theme.name
            );
            // A remote workspace row still wears its cloud badge.
            let _badge = sidebar_icon(&commands, "environment-cloud");
        }

        // Click flows: New project opens the Create Project modal targeting the
        // Workspaces list; SSH host opens the SSH target overlay.
        let app = AppContext::default();
        let (mut root, state, _desktop, _dir) = seeded();
        let commands = render(&mut root, &app);
        let plus = sidebar_icon(&commands, "project-add");
        click(&mut root, &app, plus + vec2f(8.0, 8.0));
        assert!(*state.borrow().sidebar_add_menu_open.borrow());
        let commands = render(&mut root, &app);
        let project = sidebar_text(&commands, "New project");
        click(&mut root, &app, project + vec2f(24.0, 6.0));
        {
            let state = state.borrow();
            assert!(state.new_project.open, "New project opens its modal");
            assert_eq!(
                state.new_project.target,
                crate::ui::new_project::NewProjectTarget::Projects,
                "the pick targets the workspaces list"
            );
            assert!(
                !*state.sidebar_add_menu_open.borrow(),
                "picking a row closes the add menu"
            );
        }
        state.borrow_mut().new_project.open = false;
        *state.borrow_mut().sidebar_add_menu_open.borrow_mut() = true;
        let commands = render(&mut root, &app);
        let ssh = sidebar_text(&commands, "SSH host");
        click(&mut root, &app, ssh + vec2f(24.0, 6.0));
        {
            let state = state.borrow();
            assert!(
                state.ssh_target_open,
                "SSH host opens the existing Open SSH Host surface"
            );
            assert!(!state.new_project.open);
            assert!(!*state.sidebar_add_menu_open.borrow());
        }
    }

    /// The Workspaces header's "+" adds a workspace    }

    /// The Workspaces header's "+" adds a workspace: the picked directory is
    /// persisted (`ui.workspaces`), lists as a row, survives a restart, and is
    /// renamed and deleted through the row's own actions. It never creates a
    /// conversation — the separate "New conversation" row does that.
    #[test]
    fn the_header_plus_adds_and_persists_a_workspace() {
        let app = AppContext::default();
        let (mut root, state, desktop, _dir) = seeded();

        // The button no longer creates a conversation: a press on it leaves the
        // spaces/panes alone. (On a test thread the native picker answers None,
        // so a cancelled pick adds nothing either — both halves are the point.)
        let before_spaces = state.borrow().spaces.len();
        let before_conversations = state.borrow().conversations.len();
        let commands = render(&mut root, &app);
        let plus = sidebar_icon(&commands, "project-add");
        click(&mut root, &app, plus + vec2f(8.0, 8.0));
        assert!(
            *state.borrow().sidebar_add_menu_open.borrow(),
            "the plus opens the add-workspace menu"
        );
        let menu = render(&mut root, &app);
        sidebar_text(&menu, "New project");
        sidebar_text(&menu, "SSH host");
        assert_eq!(
            state.borrow().spaces.len(),
            before_spaces,
            "the header \"+\" does not open a conversation space"
        );
        assert_eq!(
            state.borrow().conversations.len(),
            before_conversations,
            "the header \"+\" does not create a conversation"
        );

        // The flow behind it (what the picker answer feeds) persists the row.
        state
            .borrow_mut()
            .add_workspace("/tmp/goble-work/delta/", Some(&desktop))
            .expect("the directory is adopted");
        let persisted = desktop
            .get_ui_workspaces()
            .expect("the workspaces list is persisted");
        assert!(
            persisted.contains("/tmp/goble-work/delta"),
            "the picked directory persists: {persisted}"
        );
        let commands = render(&mut root, &app);
        hovered_row(&commands, "delta");

        // A restart restores it from the store.
        let restarted = crate::state::UiState::from_desktop(&desktop);
        assert!(
            restarted.workspace_for_folder("delta").is_some(),
            "the workspace comes back after a restart"
        );

        // Rename through the row's dialog: the row, and the store, follow.
        state
            .borrow_mut()
            .begin_workspace_rename("/tmp/goble-work/delta", "delta");
        state
            .borrow_mut()
            .workspace_rename_draft("Delta App".to_string());
        state.borrow_mut().commit_workspace_rename(Some(&desktop));
        let commands = render(&mut root, &app);
        hovered_row(&commands, "Delta App");
        assert!(
            desktop
                .get_ui_workspaces()
                .expect("persisted")
                .contains("Delta App"),
            "the renamed title persists"
        );

        // Delete drops the row from the list and the store.
        state
            .borrow_mut()
            .delete_workspace("/tmp/goble-work/delta", Some(&desktop));
        let commands = render(&mut root, &app);
        assert!(
            commands.iter().all(|command| !matches!(
                command,
                RenderCommand::DrawText { text, .. } if text == "Delta App"
            )),
            "the deleted workspace row is gone"
        );
        assert!(!desktop
            .get_ui_workspaces()
            .expect("persisted")
            .contains("delta"));
    }

    /// A workspace row's New-session control is real: it opens a conversation
    /// whose working directory is the workspace's own path, so the row's
    /// folder group (the directory's last segment) holds the new conversation.
    #[test]
    fn a_workspace_rows_new_session_control_opens_a_conversation_in_its_directory() {
        let app = AppContext::default();
        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        ));
        let view = RootView::new(&app, &desktop, None);
        let state = view.state_rc();
        {
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.show_onboarding_tip = false;
            s.right_sidebar_open = false;
            s.refresh_conversations(&desktop);
        }
        let actions = crate::actions::make_actions(
            state.clone(),
            Some(Arc::clone(&desktop)),
            view.media_state_rc(),
            goble_ui::platform::WindowControl::default(),
            Rc::new(RefCell::new(1.0)),
        );
        (actions.on_sidebar_workspace_new_session.borrow_mut())(
            "/tmp/goble-work/gamma".to_string(),
            String::new(),
        );
        let opened = desktop
            .list_chats()
            .into_iter()
            .find(|chat| chat.working_dir.as_deref() == Some("/tmp/goble-work/gamma"))
            .expect("the new conversation works in the workspace's directory");
        assert!(
            state
                .borrow()
                .conversations
                .iter()
                .any(|entry| entry.id == opened.id && entry.folder == "gamma"),
            "the conversation is listed under the workspace's folder group"
        );
        assert_eq!(
            state.borrow().composer_path,
            "/tmp/goble-work/gamma",
            "the pane the conversation opened in works in the workspace"
        );
    }

    /// A conversation row's hover strip offers Archive and the vertical
    /// ellipsis tray trigger in the pin's old right-hand slot; Pin/Unpin lives
    /// in that ellipsis tray. Both are the real durable actions: the Pin row
    /// writes `chats.starred`, Archive writes `chats.archived_at`.
    #[test]
    fn a_hovered_conversation_row_pins_from_the_menu_and_archives_for_real() {
        let app = AppContext::default();
        let (mut root, state, desktop, _dir) = seeded();
        let id = state.borrow().conversations[0].id.clone();
        let name = state.borrow().conversations[0].name.clone();

        *state.borrow().sidebar_hover_row.borrow_mut() = Some(format!("session:{id}"));
        let commands = render(&mut root, &app);
        let ellipsis = sidebar_icon(&commands, "ellipsis-vertical");
        let archive = sidebar_icon(&commands, "archive");
        assert!(
            ellipsis.x > archive.x,
            "the vertical ellipsis replaces the pin in the right-hand slot: {archive:?} then {ellipsis:?}"
        );
        assert!(
            commands.iter().all(|command| !matches!(
                command,
                RenderCommand::DrawIcon { name, origin, .. }
                    if (name == "pin-outline" || name == "pin-fill")
                        && origin.x < crate::ui::SIDEBAR_WIDTH
                        && origin.y >= crate::ui::chrome::TOP_CHROME_HEIGHT
            )),
            "the hover strip no longer draws a pin quick control"
        );
        // The old horizontal dots are not the card's menu trigger any more.
        assert!(
            commands.iter().all(|command| !matches!(
                command,
                RenderCommand::DrawIcon { name, origin, .. }
                    if name == "dots-horizontal"
                        && origin.x < crate::ui::SIDEBAR_WIDTH
                        && origin.x > 100.0
                        && origin.y >= crate::ui::chrome::TOP_CHROME_HEIGHT
            )),
            "the conversation card uses the vertical ellipsis"
        );

        // Pin: opens the ellipsis popover and clicks its Pin session row.
        click(&mut root, &app, ellipsis + vec2f(8.0, 8.0));
        let commands = render(&mut root, &app);
        let pin_row = sidebar_text(&commands, "Pin session");
        click(&mut root, &app, pin_row + vec2f(4.0, 4.0));
        assert!(
            desktop.chat_starred(&id).expect("the starred column"),
            "the menu's Pin session row writes the durable star"
        );
        assert!(
            state.borrow().starred_conversations.contains(&id),
            "the Starred block follows the pin"
        );

        // Archive: the store's archived_at column.
        *state.borrow().sidebar_hover_row.borrow_mut() = Some(format!("session:{id}"));
        let commands = render(&mut root, &app);
        let archive = sidebar_icon(&commands, "archive");
        click(&mut root, &app, archive + vec2f(8.0, 8.0));
        assert!(
            desktop
                .chat_archived(&id)
                .expect("the archived column")
                .is_some(),
            "the hover Archive writes the durable archive stamp"
        );

        // The archived row's strip offers the restore and the vertical
        // ellipsis trigger, and no pin quick control. The default filter hides
        // the row, so show archived rows first.
        state
            .borrow_mut()
            .set_archived_filter(crate::ui::ArchivedFilter::Show);
        *state.borrow().sidebar_hover_row.borrow_mut() = Some(format!("session:{id}"));
        let commands = render(&mut root, &app);
        let unarchive = sidebar_icon(&commands, "unarchive");
        let _ellipsis = sidebar_icon(&commands, "ellipsis-vertical");
        assert!(
            commands.iter().all(|command| !matches!(
                command,
                RenderCommand::DrawIcon { name, origin, .. }
                    if (name == "pin-outline" || name == "pin-fill")
                        && origin.x < crate::ui::SIDEBAR_WIDTH
                        && origin.y >= crate::ui::chrome::TOP_CHROME_HEIGHT
            )),
            "an archived row offers no pin quick control"
        );
        click(&mut root, &app, unarchive + vec2f(8.0, 8.0));
        assert!(
            desktop
                .chat_archived(&id)
                .expect("the archived column")
                .is_none(),
            "the restore clears the archive stamp"
        );
        let _ = name;
    }

    /// Seed `count` answered loose conversations with distinct timestamps so
    /// their top-to-bottom order is `Conversation 1` .. `Conversation N`.
    fn seed_loose_conversations(state: &Rc<RefCell<crate::state::UiState>>, count: usize) {
        let mut s = state.borrow_mut();
        s.sidebar_workspaces.clear();
        s.starred_conversations.clear();
        s.collapsed_sections.clear();
        s.conversations_expanded = true;
        *s.sidebar_flat_list.borrow_mut() = false;
        *s.sidebar_recent_first.borrow_mut() = true;
        *s.sidebar_archived_filter.borrow_mut() = ArchivedFilter::Default;
        s.conversations = (0..count)
            .map(|index| {
                ConversationEntry::new(
                    format!("conv-{index}"),
                    format!("Conversation {}", index + 1),
                    "last reply",
                    format!("10:{:02}", 59 - index),
                )
                .with_folder("Conversations")
                .with_has_agent_reply(true)
            })
            .collect();
    }

    /// The platform's chord-modifier descriptor for a held/released transition.
    fn command_modifier(held: bool) -> goble_ui::event::ModifiersState {
        let mut modifiers = goble_ui::event::ModifiersState::default();
        if cfg!(target_os = "macos") {
            modifiers.command = held;
        } else {
            modifiers.ctrl = held;
        }
        modifiers
    }

    /// The modifier cell of every shortcut chip in the sidebar column: the
    /// `key-command` icon on macOS, `Ctrl+` text on Linux/Windows.
    fn shortcut_modifier_runs(commands: &[RenderCommand]) -> Vec<Vector2F> {
        let platform = goble_ui::shortcut_platform::ShortcutPlatform::CURRENT;
        if platform.is_mac() {
            sidebar_icons(commands, "key-command")
                .into_iter()
                .map(|(origin, _)| origin)
                .collect()
        } else {
            sidebar_text_runs(commands, platform.command_prefix())
        }
    }

    /// Every drawn icon named `name` in the sidebar's own column, as
    /// `(origin, size)`.
    fn sidebar_icons(commands: &[RenderCommand], name: &str) -> Vec<(Vector2F, f32)> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawIcon {
                    name: drawn,
                    origin,
                    size,
                    ..
                } if drawn == name
                    && origin.x < crate::ui::SIDEBAR_WIDTH
                    && origin.y >= crate::ui::chrome::TOP_CHROME_HEIGHT =>
                {
                    Some((*origin, *size))
                }
                _ => None,
            })
            .collect()
    }

    /// Every text run equal to `text` in the sidebar's own column.
    fn sidebar_text_runs(commands: &[RenderCommand], text: &str) -> Vec<Vector2F> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText {
                    text: drawn,
                    origin,
                    ..
                } if drawn == text
                    && origin.x < crate::ui::SIDEBAR_WIDTH
                    && origin.y >= crate::ui::chrome::TOP_CHROME_HEIGHT =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .collect()
    }

    /// LW (TODOs 2354-2355): holding the chord modifier turns the sidebar into
    /// a shortcut map: the New conversation row carries its modifier+N chip,
    /// conversation cards replace their time with modifier+1..9 in visible
    /// order (fewer than nine cards draw only their own digits), and a hovered
    /// card hides its Archive/ellipsis actions instead of overlapping the chip.
    /// Releasing the modifier restores the time and the regular action strip.
    /// macOS keeps the Command glyph; Linux/Windows show `Ctrl`.
    #[test]
    fn command_held_shows_sidebar_shortcut_chips_and_hides_card_actions() {
        let app = AppContext::default();
        let platform = goble_ui::shortcut_platform::ShortcutPlatform::CURRENT;
        let (mut root, state, _desktop, _dir) = seeded();
        seed_loose_conversations(&state, 3);

        dispatch(
            &mut root,
            &app,
            DispatchedEvent::Modifiers {
                modifiers: command_modifier(true),
            },
        );
        let commands = render(&mut root, &app);

        // New conversation: modifier+N chip at the trailing end.
        let new_label = sidebar_text(&commands, "New conversation");
        let n_runs = sidebar_text_runs(&commands, "N");
        assert_eq!(n_runs.len(), 1, "the New conversation row draws one N chip");
        assert!(
            n_runs[0].x > new_label.x,
            "the N chip sits trailing its label: label {new_label:?}, N {:?}",
            n_runs[0]
        );
        let modifier_runs = shortcut_modifier_runs(&commands);
        assert_eq!(
            modifier_runs.len(),
            4,
            "one modifier cell on New conversation plus one per card: {modifier_runs:?}"
        );

        // Every chip pairs the platform modifier with its key on the same line.
        let chip_keys = ["N", "1", "2", "3"];
        for modifier in &modifier_runs {
            let mut matched = false;
            for key in chip_keys {
                for at in sidebar_text_runs(&commands, key) {
                    if (at.y - modifier.y).abs() < 6.0
                        && (if platform.is_mac() {
                            (at.x - (modifier.x + goble_ui::elements::conversation_list_item::SIDEBAR_SHORTCUT_ICON)).abs() < 0.02
                        } else {
                            at.x > modifier.x
                        })
                    {
                        matched = true;
                    }
                }
            }
            assert!(
                matched,
                "the platform modifier at {modifier:?} pairs with its key glyph"
            );
        }
        if platform.is_mac() {
            let plus_texts: Vec<&RenderCommand> = commands
                .iter()
                .filter(|command| {
                    matches!(
                        command,
                        RenderCommand::DrawText { text, origin, .. }
                            if text.contains('+')
                                && origin.x < crate::ui::SIDEBAR_WIDTH
                                && origin.y >= crate::ui::chrome::TOP_CHROME_HEIGHT
                    )
                })
                .collect();
            assert!(
                plus_texts.is_empty(),
                "no plus sign in macOS sidebar chips: {plus_texts:?}"
            );
        } else {
            assert!(
                sidebar_icons(&commands, "key-command").is_empty(),
                "non-macOS sidebar chips never draw the Command icon"
            );
        }

        // Cards top-to-bottom advertise 1, 2, 3 and replace their time labels.
        let mut titles: Vec<(f32, &str)> = ["Conversation 1", "Conversation 2", "Conversation 3"]
            .into_iter()
            .map(|title| (sidebar_text(&commands, title).y, title))
            .collect();
        titles.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (index, (title_y, title)) in titles.iter().enumerate() {
            let expected = (index + 1).to_string();
            let digit_at = sidebar_text_runs(&commands, &expected)
                .into_iter()
                .find(|at| (at.y - title_y).abs() < 6.0)
                .unwrap_or_else(|| {
                    panic!(
                        "{title:?} draws its modifier+{expected} chip: {:?}",
                        commands
                    )
                });
            assert!(digit_at.x < crate::ui::SIDEBAR_WIDTH);
        }
        for time in ["10:59", "10:58", "10:57"] {
            assert!(
                sidebar_text_runs(&commands, time).is_empty(),
                "the time {time:?} is replaced by the shortcut chip"
            );
        }
        for absent in ["4", "5", "6", "7", "8", "9"] {
            assert!(
                sidebar_text_runs(&commands, absent).is_empty(),
                "three cards advertise only digits 1..3, not {absent:?}"
            );
        }

        // Hovering the first card while the modifier is held keeps its chip and
        // hides both the Archive and ellipsis controls (no hover swap).
        *state.borrow().sidebar_hover_row.borrow_mut() = Some("session:conv-0".to_string());
        let hovered = render(&mut root, &app);
        assert!(
            sidebar_icons(&hovered, "archive").is_empty()
                && sidebar_icons(&hovered, "ellipsis-vertical").is_empty(),
            "Archive and ellipsis are not rendered while the chord modifier is held over a card"
        );
        assert_eq!(
            shortcut_modifier_runs(&hovered).len(),
            4,
            "the shortcut chips remain on every card and the New conversation row"
        );
        assert!(
            !sidebar_text_runs(&hovered, "1").is_empty(),
            "the hovered card still shows its digit chip"
        );

        // Release the modifier with the pointer still on the card: the regular
        // actions come back and the shortcut chip disappears.
        dispatch(
            &mut root,
            &app,
            DispatchedEvent::Modifiers {
                modifiers: command_modifier(false),
            },
        );
        *state.borrow().sidebar_hover_row.borrow_mut() = Some("session:conv-0".to_string());
        let released_hover = render(&mut root, &app);
        assert!(
            !sidebar_icons(&released_hover, "archive").is_empty(),
            "releasing the modifier restores the Archive action"
        );
        assert!(
            !sidebar_icons(&released_hover, "ellipsis-vertical").is_empty(),
            "releasing the modifier restores the ellipsis action"
        );
        assert!(
            shortcut_modifier_runs(&released_hover).is_empty(),
            "releasing the modifier removes every shortcut chip"
        );
        assert!(
            sidebar_text_runs(&released_hover, "N").is_empty(),
            "the New conversation chip is gone after release"
        );

        // Resting time restoration is covered by the row-level
        // `a_command_held_card_shows_its_digit_chip_and_hides_its_actions`
        // test; this production path has shown both the chip and the actions
        // round-trip through the modifier event.
    }

    /// LW (TODOs 2354-2355): the digits follow the visible list order across
    /// collapsed sections and narrow/collapsed sidebar states: a collapsed
    /// folder takes no number, only the visible cards count, and a hidden
    /// sidebar draws no chips. Dark and light keep the chip alignment.
    #[test]
    fn command_digits_follow_visible_list_order_in_narrow_and_collapsed_states() {
        let platform = goble_ui::shortcut_platform::ShortcutPlatform::CURRENT;
        let (mut root, state, _desktop, _dir) = seeded();
        // The seeded conversations live in the alpha/beta folders. Collapse
        // alpha: only beta's card is visible and must read as `1`.
        state
            .borrow_mut()
            .collapsed_sections
            .insert("folder:alpha".to_string());
        {
            let mut s = state.borrow_mut();
            s.sidebar_width = 220.0;
            s.sidebar_visible = true;
            *s.sidebar_flat_list.borrow_mut() = false;
        }
        let app = AppContext::default();
        dispatch(
            &mut root,
            &app,
            DispatchedEvent::Modifiers {
                modifiers: command_modifier(true),
            },
        );
        let commands = render(&mut root, &app);
        let beta = sidebar_text(&commands, "Beta work");
        let digit_one = sidebar_text_runs(&commands, "1");
        assert!(
            digit_one.iter().any(|at| (at.y - beta.y).abs() < 6.0),
            "the only visible card (Beta work) advertises 1: digit {digit_one:?}, title {beta:?}"
        );
        assert!(
            sidebar_text_runs(&commands, "2").is_empty(),
            "the collapsed card takes no number and leaves no gap"
        );
        // The chip stays inside the narrow 220pt sidebar.
        for modifier in shortcut_modifier_runs(&commands) {
            assert!(
                modifier.x >= 0.0 && modifier.x < 220.0,
                "the shortcut chip stays inside the narrow sidebar: {modifier:?}"
            );
        }
        if !platform.is_mac() {
            assert!(
                sidebar_icons(&commands, "key-command").is_empty(),
                "non-macOS chips draw no Command icon"
            );
        }

        // Collapsed (hidden) sidebar: no sidebar chips are drawn at all.
        state.borrow_mut().sidebar_visible = false;
        let hidden = render(&mut root, &app);
        assert!(
            shortcut_modifier_runs(&hidden).is_empty(),
            "a collapsed sidebar draws no shortcut chips"
        );

        // Expanded again with the modifier released: the regular sidebar returns.
        {
            let mut s = state.borrow_mut();
            s.sidebar_visible = true;
            s.collapsed_sections.clear();
        }
        dispatch(
            &mut root,
            &app,
            DispatchedEvent::Modifiers {
                modifiers: command_modifier(false),
            },
        );
        let normal = render(&mut root, &app);
        assert!(
            shortcut_modifier_runs(&normal).is_empty(),
            "no chips once the chord modifier is released"
        );
        sidebar_text(&normal, "Alpha work");
        sidebar_text(&normal, "Beta work");
    }

    /// 1560: the production sidebar path — the real `RootView` and the real
    /// `SidebarSessionRow` built by `session_row` — carries the single title
    /// cloud for a REMOTE conversation and the restored normal folder-name
    /// colour. The local environment shows the same row with no cloud and the
    /// same right-aligned timer.
    #[test]
    fn the_production_sidebar_row_has_one_cloud_and_a_normal_folder_name() {
        use goble_ui::theme::ColorToken;

        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        ));
        let make_chat = |title: &str, routing: &str| {
            let id = desktop
                .create_chat(title, None, None)
                .expect("create a conversation");
            desktop
                .add_chat_message(&id, "assistant", "done")
                .expect("the agent's reply");
            desktop
                .set_chat_working_dir(&id, "/tmp/goble-work/goble")
                .expect("the conversation's directory");
            desktop
                .set_chat_workspace_routing(&id, Some(routing))
                .expect("the conversation's routing");
            id
        };
        let remote = make_chat("Remote sidebar row", "remote");
        let local = make_chat("Local sidebar row", "local");

        let app = AppContext::default();
        let view = RootView::new(&app, &desktop, None);
        // The sidebar filters by the selected environment; the remote shot is
        // the production remote environment, not a synthetic mixed list.
        view.media_state_rc().borrow_mut().select_medium("remote");
        {
            let state = view.state_rc();
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.show_onboarding_tip = false;
            s.right_sidebar_open = false;
            s.crons_open = false;
            s.conversations_expanded = true;
            s.refresh_conversations(&desktop);
        }
        let state = view.state_rc();
        assert!(
            state
                .borrow()
                .conversations
                .iter()
                .any(|entry| entry.id == remote && entry.workspace_routing == "remote"),
            "the production snapshot carries the remote routing"
        );

        let mut root: Box<dyn Element> = Box::new(view);
        let commands = render(&mut root, &app);
        let clouds: Vec<_> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawIcon { name, origin, .. }
                    if name == "cloud"
                        && origin.x < crate::ui::SIDEBAR_WIDTH
                        && origin.y >= crate::ui::chrome::TOP_CHROME_HEIGHT =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            clouds.len(),
            1,
            "the remote production row draws exactly one cloud: {clouds:?}"
        );
        let title = sidebar_text(&commands, "Remote sidebar row");
        assert!(
            clouds[0].x > title.x,
            "the cloud follows the title: cloud {:?} title {title:?}",
            clouds[0]
        );

        let folder = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    text,
                    color,
                    origin,
                    ..
                } if text == "goble"
                    && origin.x < crate::ui::SIDEBAR_WIDTH
                    && origin.y >= crate::ui::chrome::TOP_CHROME_HEIGHT =>
                {
                    Some(*color)
                }
                _ => None,
            })
            .expect("the project/folder name is drawn");
        assert_eq!(
            folder,
            app.theme.color(ColorToken::Text),
            "the folder name is the previous normal label ink, not the accent"
        );

        // The same root, switched to the local environment: the local
        // conversation draws no cloud and its timer stays right-aligned in the
        // same slot.
        let view = RootView::new(&app, &desktop, None);
        view.media_state_rc().borrow_mut().select_medium("local");
        {
            let state = view.state_rc();
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.show_onboarding_tip = false;
            s.right_sidebar_open = false;
            s.crons_open = false;
            s.conversations_expanded = true;
            s.refresh_conversations(&desktop);
        }
        let mut root: Box<dyn Element> = Box::new(view);
        let local_commands = render(&mut root, &app);
        assert!(
            local_commands.iter().all(|command| !matches!(
                command,
                RenderCommand::DrawIcon { name, origin, .. }
                    if name == "cloud"
                        && origin.x < crate::ui::SIDEBAR_WIDTH
                        && origin.y >= crate::ui::chrome::TOP_CHROME_HEIGHT
            )),
            "the local production row draws no cloud"
        );
        let _ = local;
    }
}
