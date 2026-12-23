//! UI builder for the native Goble app.
//!
//! Builds the complete element tree from a [`UiSnapshot`] / [`AiSnapshot`]
//! every frame. Lives in the executable (matching warp-new's "thick app"
//! model) so the app owns both the state and the tree; there is no separate
//! hot-reusable dylib or ABI boundary anymore.
//!
//! One module per surface: the pane-tree model ([`pane`]), the plain snapshots
//! the tree is built from ([`snapshot`]), the host callbacks that mutate app
//! state ([`actions`]), the value types the panels render ([`types`]) and the
//! builder itself ([`build`]). Their items are re-exported here, so
//! `crate::ui::X` keeps naming them.

/// Reset the process/thread-local menu interaction cells every mounted app
/// tree shares. Open-menu tests call this around their chain so a previous
/// scene's menu scroll offset, hover timer, breadcrumb flag or Overview cell
/// cannot leak into the next one.
#[cfg(test)]
pub(crate) fn reset_open_menu_state() {
    goble_ui::elements::popup_menu::reset_menu_interactions();
    // Switch rows (the model footer and Settings controls) keep a per-origin
    // animation cell; a rebuilt app tree in the same process must not start
    // from an earlier scene's mid-animation frame.
    goble_ui::elements::reset_switch_animation();
    chrome::reset_menu_session_state();
    file_breadcrumbs::close_menus();
}

pub mod agent_dashboard;
pub mod chat;
pub mod chrome;
pub mod color_picker;
pub mod connectors;
pub mod crons;
pub mod customizations;
pub mod diff_panel;
pub mod explorer;
pub mod file_breadcrumbs;
pub mod file_find;
pub mod file_menu;
pub mod file_spotlight;
pub mod file_view;
pub mod global_search;
pub mod harness;
pub mod hosts;
pub mod inbox;
pub mod media;
pub mod model_form;
pub mod new_project;
pub mod onboarding;
pub mod palette;
pub mod panel_composer;
pub mod panes;
pub mod pickers;
pub mod preview;
mod project_menu;
pub mod projects;
pub mod remote_tint;
pub mod reviewer;
pub mod session_menu;
pub mod shell;
pub mod shortcuts_help;
mod side_file;
pub mod sidebar;
pub mod space_bar;
pub mod spotlight;
pub mod tab_menu;
pub mod terminal;
pub mod toast_stack;
pub mod vault;
pub mod worker;

mod actions;
mod browser;
mod build;
mod pane;
mod path_text;
pub mod settings;
mod shortcut_hints;
mod split_segment;
mod snapshot;
pub mod ssh_connect;
mod types;

pub use actions::{
    AgentDashboardAction, AiActions, DiffPanelAction, FileViewAction, FloatStartHandler,
    MediaActions, ProjectsActions, SideChatAction, UiActions,
};
pub use build::{build_ui, BuildContext};
pub use file_menu::FileMenuAction;
pub use file_spotlight::FileSpotlightAction;
pub use new_project::{
    NewProjectAction, NewProjectDialog, NewProjectResource, NewProjectTab, NewProjectTarget,
};
pub use pane::{
    default_floating_rect, DropSide, FloatingDrag, FloatingDragMode, FloatingPane, LayoutKind,
    NavDir, Pane, PaneDropTarget, PaneKind, PaneRect, Space, SplitDir,
};
pub use snapshot::{
    AiSnapshot, ComposerContext, MediaNode, MediaProject, MediaSession, MediaSnapshot,
    PaneChatSnapshot, ProjectEntry, ProjectSessionEntry, ProjectsSnapshot, SshWindowSnapshot,
    SubAgentViewSnapshot, UiSnapshot, WorkerPaneSnapshot, WorkflowViewSnapshot,
    COMPOSER_CLEAR_PROJECT,
    COMPOSER_NEW_PROJECT, COMPOSER_NEW_WORKTREE,
};
pub use tab_menu::{TabMenuAction, TabMenuTab};
pub use types::{
    AgentDashboardGrouping, AgentDashboardState, AppTab, ArchivedFilter, CostEntry, CronEntry,
    ExecutionEntry, ExplorerRow, HarnessEntry, HarnessKind, LlmFormField, McpSearchEntry,
    McpServerEntry, OnboardingAction, RemoteAgentEntry, RemoteDeploy, SearchRow, SettingsCategory,
    SidebarView, TaskEntry, TimelineEntry, VaultSecretEntry, WorkflowEntry, WorkflowRunEntry,
    WorkflowRunStepEntry, WorkflowStepEntry, WorkspaceRouting,
};

/// Width of the left conversation sidebar.
pub const SIDEBAR_WIDTH: f32 = 300.0;

/// Width of the connectors sheet (wider than the default panels).
pub const CONNECTORS_WIDTH: f32 = 480.0;

#[cfg(test)]
mod diff_panel_tests;
#[cfg(test)]
mod open_menu_tests;
#[cfg(test)]
mod preview_tests;
#[cfg(test)]
mod pane_tests;
#[cfg(test)]
mod settings_category_tests;
#[cfg(test)]
mod sidebar_menu_tests;
