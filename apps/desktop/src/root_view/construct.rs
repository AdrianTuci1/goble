//! Mounting the root and the state accessors the render tests drive it through.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use goble_desktop_service::{CollectingEventBus, DesktopState};
use goble_ui::elements::{Empty, HoverChipLayer};
use goble_ui::AppContext;

use crate::ai::AiState;
use crate::media::MediaState;
use crate::projects::ProjectsState;
use crate::state::UiState;
use crate::ui::explorer::ExplorerCache;
use crate::ui::file_view::{DiffFileCache, FileCache};
use crate::ui::pickers::PickerCache;

use super::{ComposerMenuBuilds, RootView, SidebarCache};

impl RootView {
    pub fn new(
        app: &AppContext,
        desktop: &Arc<DesktopState>,
        event_bus: Option<CollectingEventBus>,
    ) -> Self {
        // The app always runs on the real backend store; there is no mock
        // fallback when a store is unavailable (see `main`).
        let state = Rc::new(RefCell::new(UiState::from_desktop(desktop)));
        // 1015/1017: the platform WebView and the element tree share one page
        // record, so a document title or favicon event lands in the next frame.
        state.borrow_mut().browser_meta = app.window_control.browser_meta_handle();
        state.borrow_mut().browser_close_requested =
            app.window_control.browser_close_handle();
        app.window_control
            .install_browser_url(state.borrow().browser_url.clone());
        // A page's target=_blank/window.open goes through the same guarded
        // external opener as the Browser topbar's Open external control.
        app.window_control.install_external_open(|url| {
            if let Err(error) = crate::state::open_external_url(url) {
                log::warn!("browser external link refused {url}: {error}");
            }
        });
        state.borrow_mut().window_focused = app.window_control.focused_handle();
        if let Some(width) = desktop.get_ui_sidebar_width() {
            state.borrow_mut().sidebar_width = width.clamp(200.0, 480.0);
        }
        let ai_state = Rc::new(RefCell::new(AiState::from_desktop(desktop)));
        let projects_state = Rc::new(RefCell::new(ProjectsState::from_desktop(desktop)));
        let media_state = Rc::new(RefCell::new(MediaState::from_desktop(desktop)));

        // The restored layout keeps its active tab on screen, and that tab
        // carries the environment it was opened on. The selector and the
        // sidebar filter read the window's selected medium, so point them at
        // the tab before the first frame; otherwise a restored local tab would
        // start on whatever environment the media tree defaults to.
        let space_medium = {
            let s = state.borrow();
            s.spaces
                .get(s.active_space)
                .map(|space| space.medium.clone())
        };
        if let Some(medium) = space_medium.filter(|medium| !medium.trim().is_empty()) {
            let _ = media_state.borrow_mut().select_medium(&medium);
            let mut s = state.borrow_mut();
            if s.workspace_routing.is_none() {
                s.workspace_routing = Some(crate::ui::WorkspaceRouting::from_routing(
                    crate::media::medium_routing(&medium),
                ));
            }
        }

        let mut view = Self {
            element: Box::new(Empty::new()),
            state,
            ai_state,
            projects_state,
            media_state,
            desktop: Some(desktop.clone()),
            event_bus,
            window_control: app.window_control.clone(),
            ui_zoom: app.ui_zoom.clone(),
            app_context: None,
            pickers: Rc::new(RefCell::new(PickerCache::default())),
            explorer: Rc::new(RefCell::new(ExplorerCache::default())),
            file_cache: Rc::new(RefCell::new(FileCache::default())),
            diff_files: Rc::new(RefCell::new(DiffFileCache::default())),
            mention: crate::ui::palette::MentionCache::default(),
            sidebar_cache: SidebarCache::default(),
            composer_menu_builds: ComposerMenuBuilds::default(),
            slash_cache: Rc::new(RefCell::new(crate::ui::palette::SlashCommandCache::default())),
            actions: None,
            #[cfg(unix)]
            control: None,
            hover_chips: HoverChipLayer::new(),
            size: None,
            origin: None,
            redraw_requested: false,
            image_pending: app.image_pending_counter(),
            #[cfg(test)]
            settings_refreshes: 0,
        };
        view.rebuild(app);
        view
    }

    /// Open a window whose own `UiState` belongs to the remote SSH host
    /// `host`: the local window's state is a different `RootView` and is not
    /// touched here.
    pub fn new_ssh_window(
        app: &AppContext,
        desktop: &Arc<DesktopState>,
        event_bus: Option<CollectingEventBus>,
        host: goble_core::hosts::HostEntry,
        label: String,
    ) -> Self {
        let mut view = Self::new(app, desktop, event_bus);
        {
            let mut state = view.state.borrow_mut();
            state.enter_ssh_window(host, label);
            // The remote window's Projects are its own isolated list, never
            // the local window's `ui.workspaces` rows.
            state.refresh_workspaces(desktop);
        }
        view.rebuild(app);
        view
    }

    /// Enter the remote SSH window state (production transport, background
    /// connection) and rebuild the frame.
    pub fn enter_ssh_window(&mut self, host: goble_core::hosts::HostEntry, label: String) {
        let Some(app) = self.app_context.clone() else {
            return;
        };
        let app = app.borrow().clone();
        {
            let mut state = self.state.borrow_mut();
            state.enter_ssh_window(host, label);
            if let Some(desktop) = self.desktop.clone() {
                state.refresh_workspaces(desktop.as_ref());
            }
        }
        self.rebuild(&app);
    }

    /// Enter the remote SSH window state with an injected remote transport and
    /// an explicit spawn/inline choice (tests and previews).
    #[doc(hidden)]
    pub fn enter_ssh_window_for_test(
        &mut self,
        app: &AppContext,
        host: goble_core::hosts::HostEntry,
        label: String,
        remote: Arc<dyn crate::ssh_remote::SshRemoteSession>,
        spawn: bool,
    ) {
        {
            let mut state = self.state.borrow_mut();
            state.enter_ssh_window_with_remote(host, label, remote, spawn);
            if let Some(desktop) = self.desktop.clone() {
                state.refresh_workspaces(desktop.as_ref());
            }
        }
        self.rebuild(app);
    }

    /// Enter the remote SSH window with an injected SSH session and remote
    /// daemon transport (tests for the window wiring without a real ssh host).
    #[doc(hidden)]
    pub fn enter_ssh_window_with_transport_for_test(
        &mut self,
        app: &AppContext,
        host: goble_core::hosts::HostEntry,
        label: String,
        remote: Arc<dyn crate::ssh_remote::SshRemoteSession>,
        transport: Option<Arc<dyn crate::ssh_remote::RemoteTransportConnector>>,
        spawn: bool,
    ) {
        {
            let mut state = self.state.borrow_mut();
            state.enter_ssh_window_with_transport(host, label, remote, transport, spawn);
            if let Some(desktop) = self.desktop.clone() {
                state.refresh_workspaces(desktop.as_ref());
            }
        }
        self.rebuild(app);
    }

    /// Install the OS launcher the local window uses when a connect flow opens
    /// a new SSH window. `main` hands this the real process spawner; tests and
    /// previews leave it unset and observe `ssh_window_launch_requests`.
    pub fn with_ssh_window_launcher<F>(mut self, launcher: F) -> Self
    where
        F: FnMut(&goble_core::hosts::HostEntry, &str) -> Result<(), String> + 'static,
    {
        self.state.borrow_mut().ssh_window_launcher =
            Some(Rc::new(RefCell::new(launcher)));
        self
    }

    /// Provide the shared `AppContext` so the live theme can be applied each
    /// frame. Called by `main`; skipped by test/render harnesses.
    pub fn with_app_context(mut self, app_context: Rc<RefCell<AppContext>>) -> Self {
        self.app_context = Some(app_context);
        self
    }

    /// Attach the update checker. The service starts its own threads; the root
    /// only reads the view it publishes and hands it the section's commands.
    pub fn with_updates(self, service: Arc<crate::update::UpdateService>) -> Self {
        self.state.borrow_mut().attach_update_service(service);
        self
    }

    /// Attach the control socket's server. Its UI verbs are answered by
    /// [`Self::process_control_requests`] on this thread.
    #[cfg(unix)]
    pub fn with_control(mut self, control: crate::control::ControlBridge) -> Self {
        self.control = Some(control);
        self
    }

    /// Expose the backing UI state so integration render tests can drive
    /// first-run flags (e.g. the model-key banner overlay) before mounting.
    #[doc(hidden)]
    pub fn state_rc(&self) -> Rc<RefCell<UiState>> {
        Rc::clone(&self.state)
    }

    /// Start the shell behind every restored pane, once, before the window's
    /// first frame. Rendering a pane never starts a process.
    pub fn start_terminal_sessions(&self) {
        self.state.borrow().start_terminal_sessions();
    }

    /// Close detached daemon sessions no pane in the restored layout owns.
    /// Every window may call this: the daemon only reaps sessions with no
    /// attached client, so another live window's shells are never touched.
    pub fn prune_orphan_terminal_sessions(&self) {
        self.state.borrow().prune_orphan_terminal_sessions();
    }

    /// Expose the backing environment state so integration render tests can
    /// assert which environment is the active/default one (the environment new
    /// spaces start in).
    #[doc(hidden)]
    pub fn media_state_rc(&self) -> Rc<RefCell<MediaState>> {
        Rc::clone(&self.media_state)
    }
}
