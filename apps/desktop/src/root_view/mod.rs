//! Root element of the native UI.
//!
//! Owns only the element tree. The data lives in [`crate::state`], the
//! callbacks live in [`crate::actions`], and runtime orchestration (where a
//! turn executes) lives in [`crate::runtime`].
//!
//! One module per surface of the root: the mount and the accessors the render
//! tests drive it through (`construct`), the backend-event drain (`events`), the
//! per-frame rebuild (`rebuild`), the live theme (`theme`) and the [`Element`]
//! impl (`element`). What the surfaces share — the root's own element and the
//! app state it renders — stays here.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use goble_desktop_service::{CollectingEventBus, DesktopState};
use goble_ui::elements::{Element, HoverChipLayer};
use goble_ui::platform::WindowControl;
use goble_ui::{AppContext, Point, Vector2F};

use crate::ai::AiState;
use crate::media::MediaState;
use crate::projects::ProjectsState;
use crate::state::UiState;
use crate::ui::explorer::ExplorerCache;
use crate::ui::file_view::{DiffFileCache, FileCache};
use crate::ui::pickers::PickerCache;
use crate::ui::UiActions;

mod construct;
mod control;
mod element;
mod events;
mod rebuild;
mod theme;

#[cfg(test)]
mod tests;

/// How many times the lazy composer menus were built (only while open).
/// Tests read this to lock the closed-menu zero-allocation contract.
#[derive(Default)]
struct ComposerMenuBuilds {
    ssh_hosts_menu: u64,
    dir_menu: u64,
    branch_menu: u64,
}

/// One cached sidebar model and the fingerprint of the inputs it was built
/// from, plus a build counter the performance tests read.
#[derive(Default)]
struct SidebarCache {
    fingerprint: Option<u64>,
    model: crate::ui::sidebar::SidebarModel,
    builds: u64,
}

/// Root element that renders the app UI and drives the event loop.
pub struct RootView {
    element: Box<dyn Element>,
    state: Rc<RefCell<UiState>>,
    ai_state: Rc<RefCell<AiState>>,
    projects_state: Rc<RefCell<ProjectsState>>,
    media_state: Rc<RefCell<MediaState>>,
    desktop: Option<Arc<DesktopState>>,
    event_bus: Option<CollectingEventBus>,
    /// Handle used to request window-level changes (e.g. toggling fullscreen).
    /// Cloned from `AppContext`, so the handler installed by the platform event
    /// loop (once the window exists) is visible to the actions built each frame.
    window_control: WindowControl,
    /// The whole-app zoom shared with `AppContext.ui_zoom`. Kept here so the
    /// settings "font size" action can drive the same value the keyboard and
    /// menubar zoom use.
    ui_zoom: Rc<RefCell<f32>>,
    /// The shared `AppContext` so the live theme (from the color wheel) can be
    /// written back each frame. `None` in tests/render harnesses, which skip
    /// theme application.
    app_context: Option<Rc<RefCell<AppContext>>>,
    /// The working-directory and branch rows an open composer pill menu lists.
    /// Kept beside the state rather than inside it: the tree is built while the
    /// state is borrowed, and a listing is a read of the machine, not app state.
    pickers: Rc<RefCell<PickerCache>>,
    /// The open project explorer's directory listings. Beside the state for the
    /// same reason as the pickers: the tree is built while the state is
    /// borrowed, and reading a directory is a read of the machine.
    explorer: Rc<RefCell<ExplorerCache>>,
    /// The files the open file views have read. Beside the state for the same
    /// reason: a file view is built while the state is borrowed, and a frame
    /// that changes nothing must read nothing.
    file_cache: Rc<RefCell<FileCache>>,
    /// The changed files the review panes have opened for editing. Keyed by
    /// path beside the state for the same reason: the tree is built while the
    /// state is borrowed, and a frame that changes nothing reads nothing.
    diff_files: Rc<RefCell<DiffFileCache>>,
    /// The composer's `@` mention listings, read off the frame thread and
    /// cached so typing a mention does not `read_dir` on every frame.
    mention: crate::ui::palette::MentionCache,
    /// The sidebar's derived order/directory/starred model, shared with the
    /// frame snapshot and the Cmd/Ctrl+1..9 shortcut; rebuilt only when its
    /// inputs change.
    sidebar_cache: SidebarCache,
    /// Composer menu build counts for the last frame.
    composer_menu_builds: ComposerMenuBuilds,
    /// Per-query cache for the composer's `/`, `$` and `@` menus, shared with
    /// the frame snapshot so repeated frames reuse the list and its rows.
    slash_cache: Rc<RefCell<crate::ui::palette::SlashCommandCache>>,
    /// The callbacks built on the last rebuild; kept here so the root can
    /// dispatch global keyboard shortcuts (split/space) before the tree does.
    actions: Option<UiActions>,
    /// The control socket's server and its UI-command receiver. The server's
    /// handler forwards non-PTY verbs here; [`Self::process_control_requests`]
    /// answers them on this thread, once per frame.
    #[cfg(unix)]
    control: Option<crate::control::ControlBridge>,
    /// The chips hovered this frame, drawn after the whole element tree (see
    /// [`Element::paint`]). It is the last thing the window paints, so a chip is
    /// never covered by the pane to the right of the element it belongs to, nor
    /// by an open overlay.
    hover_chips: HoverChipLayer,
    size: Option<Vector2F>,
    origin: Option<Point>,
    /// Set when an event changed something the tree draws but earns no frame of
    /// its own: a chord modifier that went down or came up (the tab hints), or
    /// a window that lost the keyboard. [`Element::wants_animation`] reports it
    /// once, so the platform pulls the frame in instead of waiting out the idle
    /// heartbeat, and the frame that draws the change clears it.
    redraw_requested: bool,
    /// Shared count of image decodes requested through the app's context. While
    /// it is non-zero the clock stays live so the placeholder is replaced by the
    /// image as soon as the worker answers instead of at the idle heartbeat.
    image_pending: Rc<Cell<usize>>,
    /// Test-only count of coalesced settings refreshes, so a burst of settings
    /// events proves it re-read the files once rather than once per event.
    #[cfg(test)]
    settings_refreshes: usize,
}

#[cfg(target_os = "macos")]
impl RootView {
    /// Keep the macOS menu-bar item in step with the focused pane: its
    /// conversation title and whether any work is running.
    fn refresh_status_item(&self) {
        let state = self.state.borrow();
        let pane_id = state.active_pane_id;
        let running = state.running_agent_titles(pane_id);
        drop(state);
        goble_ui::platform::mac::status_item::install();
        goble_ui::platform::mac::status_item::update(&running);
    }
}
