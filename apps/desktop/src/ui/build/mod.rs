mod frame;
mod helpers;
mod modal;
mod overlays;
mod side_panel;

#[cfg(test)]
#[path = "../../../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::rc::Rc;

use goble_ui::elements::{
    AppContext, Container, CrossAxisAlignment, Divider, EdgeInsets, Element, Expanded, Fill, Flex,
    MainAxisSize, Padding, Stack,
};
use goble_ui::theme::ColorToken;
use goble_ui::{vec2f, Dialog, Sheet, DIALOG_DEFAULT_WIDTH, SHEET_DEFAULT_WIDTH};

use super::actions::{AiActions, MediaActions, ProjectsActions, UiActions};
use super::snapshot::{AiSnapshot, MediaSnapshot, ProjectsSnapshot, UiSnapshot};
use super::types::AppTab;
use super::{
    agent_dashboard, chat, chrome, connectors, crons, customizations, hosts, inbox, media,
    model_form, new_project, onboarding, panel_composer, panes, session_menu, settings, shell,
    shortcuts_help, sidebar, toast_stack, vault, CONNECTORS_WIDTH,
};

#[cfg(test)]
use goble_ui::elements::interactive::contains;
#[cfg(test)]
use goble_ui::elements::{LayoutContext, SizeConstraint};
#[cfg(test)]
use goble_ui::geometry::Vector2F;
#[cfg(test)]
use goble_ui::ColorU;

#[cfg(test)]
pub use self::helpers::{window_corner_radius, WINDOW_BORDER_WIDTH};
pub(crate) use self::modal::ModalHoverGate;
pub(crate) use self::overlays::build_window_border;
pub(crate) use self::side_panel::{resolved_side_split_ratio, SideSplitLayout};

/// The snapshots and callbacks one frame is built from.
pub struct BuildContext<'a> {
    pub app: &'a AppContext,
    pub state: &'a UiSnapshot,
    pub actions: &'a UiActions,
    pub ai: &'a AiSnapshot,
    pub ai_actions: &'a AiActions,
    pub projects: &'a ProjectsSnapshot,
    pub projects_actions: &'a ProjectsActions,
    pub media: &'a MediaSnapshot,
    pub media_actions: &'a MediaActions,
}

/// Build the complete app UI: topbar, sidebar, main content, and the
/// auxiliary sheets (crons, connectors, vault) stacked on top.
pub fn build_ui(context: &BuildContext<'_>) -> Box<dyn Element> {
    let BuildContext {
        app,
        state,
        actions,
        ai,
        ai_actions,
        projects: _,
        projects_actions: _,
        media,
        media_actions,
    } = *context;
    let sidebar = sidebar::build_sidebar(app, state, actions, &media.selected_medium);
    // The agent-management dashboard takes the panes' place beside the tools
    // sidebar: the sidebar and the toolbar stay around it, and the panel gets
    // the whole pane area.
    // The responsive layout's second step: below the secondary-panel
    // breakpoint (or when the panes cannot keep their minimum width), the
    // dashboard leaves the view and the active pane stays visible — the
    // DeepSeek Harness rule that the centre column never gives up its minimum.
    let dashboard_shown = state.agent_dashboard.open && !state.responsive.secondary_hidden;
    let side_panel_fraction = state.side_panel_fraction.clamp(0.0, 1.0);
    // A closing panel still owns its share until the animation lands: build the
    // split while the fraction is above zero, not only while the flag is open.
    let side_split = (state.right_sidebar_open || side_panel_fraction > 0.0001)
        && !state.side_panel_maximized
        && !state.responsive.secondary_hidden;
    let main: Box<dyn Element> = if dashboard_shown {
        agent_dashboard::build_agent_dashboard(app, state, actions)
    } else {
        let main = shell::build_main(context);
        if state.current_tab == AppTab::Chat {
            // The panel surface — the whole area the panes and panels are
            // rendered on — is the sidebar's own `Surface`, painted over the
            // pane area's WHOLE rectangle: the [`panes::PANE_AREA_INSET`] frame
            // itself (the 4 px between the chrome and the tab slots), the
            // gutters between and around the tab slots, and every edge. The
            // chrome above (the bar block) keeps the window's `Bg`; inside the
            // panel area only the pane cards are the darker material (see
            // `panes::pane_surface`). The inset must therefore be the GROUND of
            // the pane area painted `Surface`, not a margin left for the
            // window's `Bg` to show through: the padding is inside the surface
            // container, so no dark strip is left anywhere around the panes.
            // The tab slots tile the padded area, so every pane keeps its own
            // gutter geometry relative to its slot.
            // The panes sit FLUSH against the sheet on the left, top and
            // bottom (and against the side panel on the right): the negative
            // outer inset cancels the pane card's own `PANE_INSET` gutter on
            // every sheet edge, so only the gutters BETWEEN panes remain. The
            // sheet clips the overflow to its rounded rectangle (see
            // `shell::surface`), so the leading/top edges never paint over the
            // sidebar or topbar and the corners follow the sheet's radius.
            let panels = Padding::new(main, EdgeInsets::uniform(-panes::PANE_INSET)).finish();
            Container::new(panels)
                // The gutters between panes (and the split-down gap) are the
                // secondary panel tone, not the panes' content colour.
                .with_background(Fill::Solid(
                    app.theme
                        .secondary
                        .unwrap_or_else(|| app.theme.color(ColorToken::Surface)),
                ))
                .finish()
        } else {
            // Every other page is not a panel surface: it takes the whole main
            // area, the way it always has.
            main
        }
    };
    // The pane area takes the main column; its slots are inset from the chrome
    // by `panes::PANE_AREA_INSET`, and the surface paints that inset frame too
    // (see above). The content lane is PER PANE: each
    // chat pane's content column is centred inside the pane's own width by the
    // `ContentLane` the view mounts (`ChatView::with_content_lane`), with its
    // per-pane width preference, while the pane's own header spans the full
    // pane. The app topbar and the sidebar stay full width, and the dashboard
    // and the non-chat pages take the whole main area (they are not
    // conversation content, so they are not a panel surface).
    // The responsive layout's first step: below the breakpoint (measured from
    // the pane tree's own minimum plus the sidebar) the sidebar auto-collapses,
    // and the panes take the whole window. A manual re-expand below the
    // breakpoint keeps the sidebar on (a later step then narrows the panes).
    // The Overview side panel shares the content area with the main panel as
    // two cards sized from `state.side_split_ratio` of the width the sidebar
    // leaves (default 0.5, the equal split), not two fixed `Expanded` halves.
    // The split clamps the ratio to 0.25..=0.75 and keeps 320 pt on each card
    // when the content area allows it. The row has no spacing and no outer
    // padding or casing of its own — the two cards' own bordered, rounded
    // casings meet on the shared boundary with no gutter between them, and the
    // resize band there paints nothing.
    // While the panel is open the pane area's right inset is canceled (see
    // above), so the main card's right border is on that same boundary: the
    // frame shows one shared line, not a main line, a gutter, and a panel line.
    // Maximized, the side panel is the only content card. Below the secondary
    // breakpoint the panel leaves the view (the responsive layout's narrow
    // step) and the main card takes the whole content width. The row itself
    // only arranges the cards; each branch below owns its casing, so the side
    // panel's border is not nested inside the main panel's.
    // The chat workspace is ONE raised sheet: the main panel and the side
    // panel live inside the same rounded surface, separated by a square,
    // borderless boundary, with a 5 pt free margin of the shell's `Bg` around
    // the whole sheet. The two panels paint the same flat `Surface` (see
    // `chrome::build_side_panel`), so the sheet reads as one material. Pages
    // that are not the chat workspace keep the older single-card casing.
    // 832: one fraction drives both the sidebar column width and the sheet's
    // left inset, so the collapse moves the content smoothly into the 6 px
    // inset instead of jumping.
    let sidebar_fraction = if !state.responsive.sidebar_collapsed
        && (state.sidebar_visible || state.sidebar_fraction > 0.0)
    {
        state.sidebar_fraction
    } else {
        0.0
    };
    let sidebar_shown = sidebar_fraction > 0.001;
    let sidebar_left_inset = crate::ui::shell::WORKSPACE_MARGIN * (1.0 - sidebar_fraction);
    // A remote window still preparing/installing/starting (or failed with a
    // Retry offer) shows the SSH connect surface in the main pane while the
    // sidebar keeps its selector/status row visible.
    let main: Box<dyn Element> = match crate::ui::ssh_connect::build_ssh_connect_surface(
        app, state, actions,
    ) {
        Some(surface) => surface,
        None => main,
    };
    let panel_surface = state.current_tab == AppTab::Chat && !dashboard_shown;
    let main: Box<dyn Element> = if !panel_surface {
        // Flat: the workspace sheet carries the only edge; no 1 px outline.
        main
    } else if state.side_panel_maximized && state.right_sidebar_open {
        // The side panel replaces the main card at full width. A real file,
        // review, file tab or terminal owns the surface; the side panel's own
        // quick-ask composer floats OVER that content from the panel's bottom
        // edge. The main composer is not built in this branch — it belongs to
        // the hidden main pane and is never moved or replaced.
        let panel = chrome::build_side_panel(app, state, actions);
        let panel: Box<dyn Element> = if panel_composer::fullscreen_panel_composer_visible(state) {
            panel_composer::build_side_panel_composer_overlay(app, state, actions, panel)
        } else {
            panel
        };
        shell::build_workspace_surface(app, state, panel, sidebar_left_inset)
    } else {
        let row: Box<dyn Element> = if side_split {
            let panel = chrome::build_side_panel(app, state, actions);
            let on_drag_start = actions.on_side_split_drag_start.clone();
            let on_drag_move = actions.on_side_split_drag_move.clone();
            let on_drag_end = actions.on_side_split_drag_end.clone();
            SideSplitLayout::new(main, panel, state.side_split_ratio)
                .with_side_fraction(side_panel_fraction)
                .with_dragging(state.side_split_dragging)
                .with_on_drag_start(move || (on_drag_start.borrow_mut())())
                .with_on_drag_move(move |ratio| (on_drag_move.borrow_mut())(ratio))
                .with_on_drag_end(move || (on_drag_end.borrow_mut())())
                .finish()
        } else {
            main
        };
        shell::build_workspace_surface(app, state, row, sidebar_left_inset)
    };
    // 682-685: Automations replaces the workspace + side panel as a full
    // content page; the sidebar stays visible and usable. Customizations is
    // the same kind of page and exclusive with it, so only one can be drawn.
    let main: Box<dyn Element> = if state.automations_open {
        crons::build_automations_page(app, state, actions)
    } else if state.customizations_open {
        customizations::build_customizations_page(app, state, actions)
    } else {
        main
    };
    let body: Box<dyn Element> = if sidebar_shown {
        let on_drag_start = actions.on_sidebar_drag_start.clone();
        let on_drag_move = actions.on_sidebar_drag_move.clone();
        let on_drag_end = actions.on_sidebar_drag_end.clone();
        shell::SidebarLayout::new(sidebar, main, state.sidebar_width * sidebar_fraction)
            .with_dragging(state.sidebar_dragging)
            .with_on_drag_start(move |x| (on_drag_start.borrow_mut())(x))
            .with_on_drag_move(move |x| (on_drag_move.borrow_mut())(x))
            .with_on_drag_end(move || (on_drag_end.borrow_mut())())
            .finish()
    } else {
        // With the sidebar retracted the main area (and its resizable divider)
        // is gone, so the chat/terminal column fills the whole window.
        drop(sidebar);
        main
    };

    let mut shell_col = Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch);
    // The toolbar is layered *above* the shell body (see the stack below) so the
    // trays it opens — the "+ ▾" environment menu above all — paint over the
    // sidebar and the pane surface instead of being covered by them. This first
    // child reserves the toolbar's own height plus the band under it
    // ([`shell::TOPBAR_BOTTOM_BAND`]) and paints that band full width in the
    // window's own `Bg`, so the bar block reads as one dark piece whose bottom
    // edge is the top of the content sheet: the floating pills end above it and
    // the selected tab's fill crosses it into the surface below.
    // The general topbar is retired: the sidebar and the panel own the top
    // edge, so the shell body starts at the window's first pixel.
    // No rule under the toolbar: Chrome has none between its tab strip and
    // the toolbar, and in Goble the two-tone does the separating — the bar and
    // its band are the window frame's `Bg`, and the content sheet's `Surface`
    // begins exactly on the band's bottom edge. The selected workspace tab's
    // fill runs through the band and into that sheet, so a rule here would be
    // the very seam that merge is meant to erase. The body therefore starts at
    // `TOPBAR_HEIGHT + TOPBAR_BOTTOM_BAND`, and the panel surface starts there
    // too — its `PANE_AREA_INSET` frame is part of the painted `Surface`, so no
    // dark strip is left under the band. The tab slots' `PANE_INSET` gutter
    // sits below that edge, not inside the band.
    // First-run: a compact getting-started hint on the chat workspace, shown
    // after the workspace choice is made, until dismissed.
    if state.current_tab == AppTab::Chat && state.show_onboarding_tip {
        shell_col = shell_col.with_child(chat::build_onboarding_tip(app, actions));
        shell_col = shell_col.with_child(Divider::horizontal().finish());
    }
    // The body must consume only the *remaining* height below the topbar, so
    // wrap it in `Expanded`; otherwise the chat composer would be pushed past
    // the bottom edge of the window.
    // 689: while Automations owns the content area, the general topbar to the
    // right of the sidebar is hidden; only the sidebar column remains.
    // The general topbar stays mounted above the Settings sheet: the sheet
    // begins under it (see the overlay's top inset) and never disables it.
    // Linux/Windows: the dedicated custom title-bar row sits at the very top of
    // the window, above the existing general chrome row. macOS keeps its
    // native transparent titlebar/native lights and draws no extra row.
    #[cfg(not(target_os = "macos"))]
    {
        shell_col = shell_col.with_child(chrome::build_title_bar(app, state, actions));
    }
    shell_col = shell_col.with_child(chrome::build_chrome_row(app, state, actions));
    shell_col = shell_col.with_child(Expanded::new(body).finish());

    let on_close_crons = actions.on_close_crons.clone();
    let crons_sheet = Sheet::new(crons::build_crons_drawer(app, state, actions))
        .with_expanded(state.crons_open)
        .with_width(SHEET_DEFAULT_WIDTH)
        .with_on_close(move || (on_close_crons.borrow_mut())())
        .finish();

    // The global inbox: approvals and questions from every pane, plus the
    // terminal reports of turns and sub-agents. It is a popover hung from the
    // topbar's inbox control (see [`inbox::build_inbox_popover`]) rather than a
    // dialog: nothing is dimmed, the workspace underneath stays live, and a
    // press anywhere else closes it.
    let inbox_popover = inbox::build_inbox_popover(app, state, actions);

    let on_close_connectors = ai_actions.on_close_connectors.clone();
    let connectors_sheet = Sheet::new(connectors::build_connectors_sheet(app, ai, ai_actions))
        .with_expanded(ai.connectors_open)
        .with_width(CONNECTORS_WIDTH)
        .with_on_close(move || (on_close_connectors.borrow_mut())())
        .finish();

    let on_close_vault = ai_actions.on_close_vault.clone();
    let vault_sheet = Sheet::new(vault::build_vault_sheet(app, ai, ai_actions))
        .with_expanded(ai.vault_open)
        .with_width(SHEET_DEFAULT_WIDTH)
        .with_on_close(move || (on_close_vault.borrow_mut())())
        .finish();

    // The agent panel (routines + scheduled tasks) floats over the workspace
    // as a right-anchored sheet, with an explicit X close button plus the
    // standard backdrop-click-to-close. `right_sidebar_open` is its open flag.
    let on_close_chat_panel = actions.on_toggle_right_sidebar.clone();
    // The agent panel is a secondary surface: below the responsive breakpoint
    // it leaves the view with the dashboard, so the panes keep their width.
    let chat_panel_sheet = Sheet::new(chat::build_chat_panel_overlay(app, state, actions))
        .with_expanded(state.right_sidebar_open && !state.responsive.secondary_hidden)
        .with_width(SHEET_DEFAULT_WIDTH)
        .with_on_close(move || (on_close_chat_panel.borrow_mut())())
        .finish();

    // Settings is not a sheet: it is a tab — a space whose root is a settings
    // leaf — so its surface is drawn by the pane tree with the other tabs, and
    // it is closed by its tab's ✕ (see `UiState::open_settings_tab`).

    // The keyboard shortcuts panel: a centered sheet over the workspace, the
    // shape grok-build's cheatsheet has. Ctrl+. toggles it; it is stacked last
    // (see the stack's children) so it is the top-most overlay while open.
    let on_close_shortcuts = actions.on_close_shortcuts_help.clone();
    let shortcuts_help_dialog =
        Dialog::new(shortcuts_help::build_shortcuts_help(app, state, actions))
            .with_open(state.shortcuts_help_open)
            .with_width(shortcuts_help::SHORTCUTS_PANEL_WIDTH)
            .with_on_close(move || (on_close_shortcuts.borrow_mut())())
            .finish();

    // Cmd+Shift+N's saved-host list, and the offer shown when a saved host's
    // session ends. Both are dialogs over the workspace; the picker is modal
    // while it is up, the reconnect offer only takes the click it is given.
    let settings_overlay = settings::overlay::build_settings_overlay(app, state, actions);
    // Settings -> Environment's add/edit overlays are real dialogs over the
    // settings sheet: a window scrim and a centred rounded card, not the sheet.
    let environment_dialog = settings::overlay::build_environment_dialog(app, state, actions);
    // Models -> Add/Edit is a centred app modal over the settings sheet.
    let model_dialog = settings::overlay::build_model_dialog(app, state, actions);
    // Conversations -> Add/Edit host is the same centred modal over the sheet.
    let host_dialog = settings::overlay::build_host_dialog(app, state, actions);
    // Agent CLIs -> Configure is the same centred modal over the sheet.
    let harness_dialog = settings::overlay::build_harness_dialog(app, state, actions);
    // Create Project: one window-level modal for the composer pill, the
    // Conversations "+" and the Workspaces "+". It is inert while closed and
    // takes the window's pointer and keyboard while open.
    let new_project_dialog = new_project::build_new_project_dialog(app, state, actions);
    let host_picker_dialog = hosts::build_host_picker(app, state, actions);
    let ssh_target_dialog = hosts::build_ssh_target_overlay(app, state, actions);
    let ssh_reconnect_dialog = hosts::build_reconnect_prompt(app, state, actions);
    // Closing a file pane with unsaved edits asks here, above the workspace.
    let close_prompt_dialog = super::file_view::build_close_prompt(app, state, actions);

    // 382: floating windows are application-window level: above the sidebar
    // and side panel, below the settings/spotlight layers.
    let floating_overlay = state
        .spaces
        .get(state.active_space)
        .and_then(|space| panes::build_floating_overlay(app, state, actions, space));
    // The enlarged transcript photo preview is a window-level modal: its
    // backdrop, aspect-fit photo and absolute top-right close control cover the
    // whole app window, including the general topbar/chrome, and it owns the
    // pointer/keyboard while open. The cell is the same app-owned
    // `PaneControls::photo_preview` the transcript writes when a photo is
    // clicked, so the overlay survives the per-frame rebuild.
    let photo_preview = photo_preview_from_snapshot(state);
    let modal_open =
        state.settings_overlay_open || state.new_project.open || photo_preview.is_some();
    let mut children = vec![ModalHoverGate::new(shell_col.finish(), modal_open).finish()];
    if let Some(floating) = floating_overlay {
        children.push(floating);
    }
    children.extend(vec![
        // The toolbar paints after the body so the popups/trays anchored in it
        // (the "+ ▾" environment menu) sit above the sidebar and the pane
        // surface, and it is dispatched first within the shell for the same
        // reason. Sheets and dialogs below stay above the toolbar.
        crons_sheet,
        connectors_sheet,
        vault_sheet,
        host_picker_dialog,
        ssh_target_dialog,
        ssh_reconnect_dialog,
        close_prompt_dialog,
        // The shortcuts panel goes last: Ctrl+. is a global chord, so wherever
        // the keyboard is, the panel it opens is the top-most surface and the
        // first to see Escape and a backdrop click.
        shortcuts_help_dialog,
        // The session menu's own surfaces stay above the sheets: the Rename
        // dialog and the stop-and-archive confirmation take the keyboard while
        // they are open (each an inert zero-size dialog otherwise).
        session_menu::build_rename_dialog_surface(app, state, actions),
        session_menu::build_archive_confirm_surface(app, state, actions),
        // The Workspaces list's own Rename dialog (workspace rows' "Rename
        // workspace"): same casing, its own copy and callbacks.
        session_menu::build_workspace_rename_dialog_surface(app, state, actions),
        // Settings floats above every workspace surface; it is a sheet, not a
        // pane, so it never takes a tab. It is queued in the last paint layer
        // as well, so the topbar's own last-layer menu triggers cannot draw
        // through a narrow settings sheet that reaches the window's top edge.
        chrome::TopLayer::new(settings_overlay).finish(),
        // The Environment add/edit modal is above the settings sheet so its
        // scrim dims the whole window and its fields take the keyboard.
        chrome::TopLayer::new(environment_dialog).finish(),
        chrome::TopLayer::new(model_dialog).finish(),
        chrome::TopLayer::new(host_dialog).finish(),
        chrome::TopLayer::new(harness_dialog).finish(),
        // Create Project sits above the workspace and the sheets, below the
        // spotlight and the window edge.
        chrome::TopLayer::new(new_project_dialog).finish(),
        // Q: the topbar spotlight is the last surface; while open it paints a
        // scrim and its own card, menus and keyboard above everything else.
        chrome::TopLayer::new(crate::ui::spotlight::build_spotlight(
            app,
            state,
            actions,
            state.window_size,
        ))
        .finish(),
        // 849: the Files launcher's recent-file spotlight paints above the
        // shell and the Q spotlight; choosing a row closes it and opens the
        // file in the side panel.
        chrome::TopLayer::new(crate::ui::file_spotlight::build_file_spotlight(
            app,
            state,
            actions,
            state.window_size,
        ))
        .finish(),
    ]);
    let mut stack = Stack::new().with_children(children);

    // Finished/failed turns and session notices share one bottom-right stack:
    // it floats above every page and sheet without shifting them, shows the
    // newest card fully with older cards stepped behind it, and expands to a
    // vertical list while hovered/focused.
    if let Some(toasts) = toast_stack::build_toast_stack(app, state, actions) {
        stack = stack.with_overlay(toasts, vec2f(0.0, 0.0));
    }
    // The inbox panel is anchored, so it is placed by its own element against
    // the rect the topbar's control recorded. It is the last of the two, so it
    // takes the keyboard before the banner does.
    if let Some(popover) = inbox_popover {
        stack = stack.with_overlay(popover, vec2f(0.0, 0.0));
    }

    // First-run onboarding overlays: the local/remote workspace choice. The
    // missing-API-key error is no longer a dialog — it renders inline at the
    // top of the chat area (see `ChatView::with_notice`), so it stays next to
    // the conversation it blocks.
    let on_dismiss_workspace = actions.on_dismiss_workspace_choice.clone();
    if state.show_workspace_choice && !state.show_llm_key_banner {
        stack = stack.with_overlay(
            Dialog::new(chat::build_workspace_choice(app, actions))
                .with_open(true)
                .with_width(DIALOG_DEFAULT_WIDTH)
                .with_on_close(move || (on_dismiss_workspace.borrow_mut())())
                .finish(),
            vec2f(0.0, 0.0),
        );
    }

    // The model-provider dialog floats above everything (including the sheets).
    stack = stack.with_overlay(
        model_form::build_llm_dialog(app, state, actions),
        vec2f(0.0, 0.0),
    ); // "Add a new environment" dialog, opened from the topbar "+" menu. It only
       // paints/intercepts events while open (see [`super::media::build_add_medium_dialog`]).
    stack = stack.with_overlay(
        media::build_add_medium_dialog(app, state, media_actions, actions),
        vec2f(0.0, 0.0),
    );
    // First-run onboarding is the top-most surface: it fills the window, so
    // nothing behind it takes a click or a key until the flow is finished.
    if state.onboarding_open {
        stack = stack.with_overlay(
            Dialog::new(onboarding::build_onboarding(app, state, actions))
                .with_open(true)
                .with_inset(0.0)
                .finish(),
            vec2f(0.0, 0.0),
        );
    }
    // A file row/card context menu is a window-level surface: it hangs from the
    // pointer over the sidebar or a review card and paints above both.
    if let Some(target) = state.file_menu.borrow().clone() {
        stack = stack.with_overlay(
            super::file_menu::build_file_menu(&target, actions),
            vec2f(0.0, 0.0),
        );
    }
    // The window's own edge: a neutral 1 px rule around the whole window, drawn
    // above every page. The panel does not outline its tabs — the focused pane
    // wears its accent corner marker instead — so the window edge stays
    // neutral, topbar included. The rule is mounted last so it is the topmost
    // thing painted — and the first offered an event, which it never takes (see
    // [`WindowBorder`]).
    let fullscreen = app
        .window_control
        .window_fullscreen()
        .unwrap_or(state.fullscreen);
    stack = stack.with_overlay(build_window_border(app, fullscreen), vec2f(0.0, 0.0));

    // The modal photo preview is mounted above everything, on the frame's
    // highest layer: above the topbar, panels, sheets, menus, tooltips and the
    // window edge alike. No strip of the topbar or chrome is left uncovered.
    if let Some((path, cell)) = photo_preview {
        let close_cell = cell;
        let on_close = Rc::new(RefCell::new(move || {
            *close_cell.borrow_mut() = None;
        })) as Rc<RefCell<dyn FnMut()>>;
        let overlay = goble_ui::elements::photo_lightbox(&path, app, on_close);
        stack = stack.with_overlay(
            chrome::TopLayer::highest(overlay).finish(),
            vec2f(0.0, 0.0),
        );
    }

    Container::new(stack.finish())
        .with_background(Fill::Solid(app.theme.color(ColorToken::Bg)))
        .finish()
}

/// The open transcript photo preview path and its shared app-owned cell.
fn photo_preview_from_snapshot(
    state: &UiSnapshot,
) -> Option<(String, Rc<RefCell<Option<String>>>)> {
    let from_controls = |controls: &crate::state::PaneControls| {
        let path = controls.photo_preview.borrow().clone()?;
        Some((path, Rc::clone(&controls.photo_preview)))
    };
    state
        .pane_controls
        .get(&state.active_pane_id)
        .and_then(from_controls)
        .or_else(|| state.pane_controls.values().find_map(from_controls))
}
