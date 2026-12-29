//! The per-frame rebuild: snapshots, per-pane composer context and tree.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use goble_ui::elements::{PopupMenuItem, PopupMenuSearch};
use goble_ui::AppContext;

use crate::actions::make_actions;
use crate::ai::make_ai_actions;
use crate::media::{make_media_actions, medium_icon};
use crate::projects::make_projects_actions;
use crate::state::PaneWorkItem;
use crate::ui::pickers::PARENT_LABEL;
use crate::ui::{
    build_ui, AiSnapshot, ComposerContext, MediaSnapshot, ProjectsSnapshot, SidebarView, UiSnapshot,
};

use super::{ComposerMenuBuilds, RootView};

/// How many paths a `@` draft lists. A long directory is windowed by the band
/// anyway, and a prompt only ever names a few.
const MENTION_PATH_LIMIT: usize = 200;

/// The action behind one row of the composer's SSH flyout: resolve the config
/// alias, remember it as recent, adopt it as a workspace and open its terminal
/// pane on the host. Unresolvable aliases report the honest remote-unavailable
/// notice instead of opening a local shell that pretends to be remote.
fn ssh_host_action(
    state: Rc<RefCell<crate::state::UiState>>,
    desktop: Option<std::sync::Arc<goble_desktop_service::DesktopState>>,
    alias: String,
) -> impl FnMut() + 'static {
    move || {
        let mut state = state.borrow_mut();
        let target = format!("ssh:{alias}");
        let Some(host) = state.ssh_workspace_host(&target) else {
            state.show_toast(crate::state::ToastKind::RemoteUnavailable);
            return;
        };
        state.note_ssh_recent(&alias, desktop.as_deref());
        if let Err(error) = state.request_ssh_window(host, alias.clone()) {
            log::warn!("{error}");
        }
        *state.harness_menu_open.borrow_mut() = false;
    }
}

/// The action behind "Work in a New Worktree": create a sibling worktree on a
/// worker thread and move the pane there when it lands, leaving the original
/// checkout's HEAD and files alone. The frame that clicks never waits on git.
fn new_worktree_action(
    state: Rc<RefCell<crate::state::UiState>>,
) -> impl FnMut() + 'static {
    move || {
        let mut state = state.borrow_mut();
        let pane_id = state.active_pane_id;
        let cwd = state
            .pane_sessions
            .get(&pane_id)
            .map(|session| session.path.clone())
            .unwrap_or_default();
        let flag = state.pane_controls_mut(pane_id).branch_menu_open.clone();
        *flag.borrow_mut() = false;
        if !cwd.trim().is_empty() {
            state.start_sibling_worktree(pane_id, cwd);
        }
    }
}

impl RootView {
    /// How many times the sidebar's derived model has been built. Tests use
    /// this to lock the per-frame caching contract.
    #[cfg(test)]
    pub(crate) fn sidebar_model_builds(&self) -> u64 {
        self.sidebar_cache.builds
    }

    /// Slash menu cache build counts: `(command_list_builds, filter_builds)`.
    #[cfg(test)]
    pub(crate) fn slash_cache_builds(&self) -> (u64, u64) {
        let cache = self.slash_cache.borrow();
        (cache.command_builds(), cache.filter_builds())
    }

    /// Composer menu build counts: `(ssh_hosts, dir, branch)`.
    #[cfg(test)]
    pub(crate) fn composer_menu_builds(&self) -> (u64, u64, u64) {
        (
            self.composer_menu_builds.ssh_hosts_menu,
            self.composer_menu_builds.dir_menu,
            self.composer_menu_builds.branch_menu,
        )
    }

    /// Rebuild the element tree from the current app state.
    pub(super) fn rebuild(&mut self, app: &AppContext) {
        // A remote SSH window closed by Stop SSH Server asks the platform to
        // close this window once the remote stop finished (the local window is
        // a separate RootView/UiState and is untouched).
        if self.state.borrow().ssh_window_should_close() {
            self.window_control.request_close();
        }
        // The control socket's UI verbs run here, on the thread that owns the
        // state, before the frame is built from it. A window with nothing
        // animating still rebuilds on the idle heartbeat, so a queued command
        // is answered within one beat even when the user is not touching the
        // window; when the window closes, the receiver drops and the handler
        // gets a structured "closed" error.
        #[cfg(unix)]
        self.process_control_requests();
        self.drain_events();
        // Fold remote daemon transport events/snapshots into the UI state
        // before any surface reads its caches (SSH window / remote backend).
        self.state
            .borrow_mut()
            .pump_remote_backend(self.desktop.as_deref());
        let remote_backend = self.state.borrow_mut().sync_remote_backend();
        // A clicked OS notification names the conversation to open/focus. The
        // backend queues the id off the UI thread; adopt it here on the frame
        // thread, then ask the window to come forward.
        let notification_clicks = self
            .state
            .borrow_mut()
            .poll_notification_clicks(self.desktop.as_deref());
        if notification_clicks > 0 {
            self.window_control.request_activate();
            self.redraw_requested = true;
        }
        // Collect the global search the worker has finished, if it answered the
        // query the field holds now. The walk runs off this thread, so this is
        // where its answer reaches the rows the sidebar draws.
        self.state.borrow_mut().take_global_search_result();
        // The Open File spotlight's walk runs on a worker; fold its answer in
        // before the snapshot reads the recent list.
        self.state.borrow_mut().poll_recent_files();
        // A finished turn's announcement is timed: the frame clock runs it out
        // (see `Element::wants_animation`) and this is where the deadline is
        // honoured, before the snapshot the banner is drawn from is taken.
        self.state.borrow_mut().expire_announcement();
        // The session menu's notice is timed the same way: its deadline is
        // honoured here, before the snapshot the toast is drawn from.
        self.state.borrow_mut().expire_toast();
        // Retire a finished side-panel width transition before the frame's
        // snapshot reads the eased fraction, so the clock stops exactly when
        // the panel has reached its final width.
        self.state.borrow_mut().advance_side_panel_animation();
        self.state.borrow_mut().advance_sidebar_animation();
        // Poll the remote window process's status file for the single status
        // line shown in the main-window SSH overlay.
        self.state.borrow_mut().refresh_ssh_connect_progress();
        // Follow what every pane's own shell reports as its working directory
        // before anything reads a path: the rich input's directory pill, the tab
        // label that derives from it and the explorer all draw from the pane's
        // session, and a `cd` at the pane's prompt moves all three.
        self.state.borrow_mut().adopt_reported_cwds();
        // A tab's name comes from what it holds: keep every tab nobody has
        // renamed labelled by its focused pane (the working directory of a
        // terminal, the conversation's subject of an agent) before the snapshot
        // the topbar draws from is taken. A tab the user renamed is untouched.
        self.state.borrow_mut().refresh_space_labels();
        // Give every rendered pane its own rich-input controls entry before the
        // snapshot is built, so two pty/agent panes never share the composer's
        // buttons.
        self.state.borrow_mut().ensure_pane_controls();
        // The side panel always has a tab surface to draw: the strip is never
        // empty and its selected index is always one of its tabs.
        self.state.borrow_mut().ensure_side_tabs();
        // The side-panel strip follows the live terminals: opening one adds
        // its `Terminal` tab, closing the last one removes it. This runs
        // before the snapshot, so every open/close path (pane, space, rail or
        // dock) is reflected in the same frame without a general-topbar chip.
        self.state.borrow_mut().sync_terminal_side_tab();
        // Native preview decoders run on their own threads: fold their decoded
        // pixels, metadata and playback events into the tab state before the
        // snapshot is taken, so the frame draws the newest result.
        self.state.borrow_mut().poll_previews();
        // A TUI agent's own terminal reports whether it is running a command or
        // sitting at a prompt; fold that into the pane's agent state before the
        // snapshot draws it.
        self.state.borrow_mut().refresh_tui_agent_states();
        // A review pane's commit, push or pull request runs on its own thread.
        // Its word — and the refresh a commit needs — lands here, before the
        // snapshot reads the pane.
        self.state.borrow_mut().collect_diff_git_results();
        // Worktree creation and the file menu's revert-target lookup run on
        // their own workers: fold their answers in before the snapshot reads
        // pane paths and the open menu. Settings test/discovery probes run on
        // their workers the same way.
        if let Some(desktop) = self.desktop.as_ref() {
            self.state.borrow_mut().poll_git_tasks(Some(desktop));
        }
        self.state.borrow_mut().poll_settings_tasks();
        // SQLite-backed harness titles/sessions resolve on their own worker:
        // fold a landed answer in before the snapshot names the cards.
        if let Some(desktop) = self.desktop.as_ref() {
            self.state.borrow_mut().poll_harness_title_results(desktop);
        }
        // The sidebar's status squares are live pane state: a turn settling or
        // a pane stopping changes them without writing to the store, so they
        // are re-read here, before the snapshot takes them.
        self.state.borrow_mut().refresh_conversation_statuses();
        // A pane's daemon session is created while it paints, after the layout
        // save that opened it. Fold the live ids into the pane state and write
        // the layout once when one changes, so the next app start can reattach
        // to the same shell even if no pane action follows.
        if self.state.borrow_mut().adopt_daemon_session_ids() {
            if let Some(desktop) = self.desktop.as_ref() {
                self.state.borrow().save_panes(desktop);
            }
        }
        // A reveal request the transcript has already scrolled is spent: drop
        // it before this frame's snapshot so the view stops asking.
        self.state.borrow_mut().clear_applied_reveal();
        // The Connections page's `~/.ssh` read is cached in app state, like the
        // picker and explorer caches beside it: it is refilled when the page is
        // shown (or by its reload row) and never while the page draws.
        self.state.borrow_mut().ensure_ssh_hosts();
        // The composer's SSH submenu lists `~/.ssh/config` without opening the
        // Workspaces overlay; read it once, not every frame.
        self.state.borrow_mut().ensure_ssh_config_hosts();
        // The update checker publishes from its own thread; the frame reads the
        // last word here rather than waiting for one.
        self.state.borrow_mut().refresh_update_view();
        if self
            .state
            .borrow_mut()
            .take_update_restart_request()
        {
            // The install thread only signals; closing the window makes the
            // event loop leave and `main` run the full shutdown before exit.
            self.window_control.request_close();
        }
        // 1031: integration detection runs on its own thread. Fold a completed
        // pass into the app/settings views here, so the open frame never waits
        // on a CLI probe but the Providers page fills in as soon as it lands.
        self.state.borrow_mut().sync_cached_integrations();
        // The composer's context pills are the pane's own: the environment the
        // pane's conversation runs on (a conversation on a worker picks one) and
        // the working directory and branch, which describe one shell. All three
        // are filled in per pane below; what is built here is the frame they
        // share.
        let composer_context = {
            let state_s = self.state.borrow();
            ComposerContext {
                harness_label: String::new(),
                harness_icon: "environment-computer",
                harness_ids: Vec::new(),
                harness_items: Vec::new(),
                harness_menu_open: state_s.harness_menu_open.clone(),
                harness_submenu_index: state_s
                    .pane_controls
                    .values()
                    .next()
                    .map(|controls| controls.harness_submenu_index.clone())
                    .unwrap_or_default(),
                harness_submenu_highlight: Rc::new(RefCell::new(0)),
                harness_submenu_keyboard: Rc::new(std::cell::Cell::new(false)),
                ssh_menu_query: Rc::new(RefCell::new(String::new())),
                ssh_menu_caret: Rc::new(RefCell::new(0)),
                dir_menu_open: state_s.dir_menu_open.clone(),
                dir_menu_highlight: Rc::new(RefCell::new(None)),
                dir_menu_scroll: state_s.dir_menu_scroll.clone(),
                dir_ids: Vec::new(),
                dir_items: Vec::new(),
                dir_label: String::new(),
                branch_label: String::new(),
                branch_ids: Vec::new(),
                branch_items: Vec::new(),
                branch_menu_open: state_s.branch_menu_open.clone(),
                branch_menu_highlight: Rc::new(RefCell::new(None)),
                diff: None,
                diff_menu_open: Rc::new(RefCell::new(false)),
                diff_menu_scroll: Default::default(),
            }
        };
        // A reader whose transcript reached the loaded page's top edge gets
        // the next older page before this frame is built. The state owns the
        // debounce and the loading/error status the sentinel draws.
        if let Some(desktop) = self.desktop.clone() {
            self.state
                .borrow_mut()
                .maybe_load_older_for_visible_panes(&desktop);
        }
        // The sidebar's derived order/directory/starred model: hashed inputs are
        // compared instead of rebuilding it every frame, and the snapshot
        // shares its maps with the root's Cmd/Ctrl+1..9 shortcut.
        let selected_medium = self.media_state.borrow().selected_medium.clone();
        let sidebar_model = {
            let fingerprint = {
                let s = self.state.borrow();
                crate::ui::sidebar::sidebar_model_fingerprint(&s, &selected_medium)
            };
            if self.sidebar_cache.fingerprint != Some(fingerprint) {
                let model = {
                    let s = self.state.borrow();
                    crate::ui::sidebar::build_sidebar_model(&s, &selected_medium)
                };
                self.sidebar_cache.model = model;
                self.sidebar_cache.fingerprint = Some(fingerprint);
                self.sidebar_cache.builds += 1;
            }
            self.sidebar_cache.model.clone()
        };
        let mut composer_menu_builds = ComposerMenuBuilds::default();
        // The composer's `@`: the paths under the active pane's working
        // directory. The right-click menu's listing is read on its own thread
        // and cached, so only a draft that asks for a mention pays for it and
        // even then the frame never waits on `read_dir`.
        let (mention_asked, mention_cwd) = {
            let s = self.state.borrow();
            let pane_id = s.active_pane_id;
            let draft = s
                .pane_sessions
                .get(&pane_id)
                .map(|session| session.draft.clone())
                .unwrap_or_default();
            let asked = !*s.pane_controls(pane_id).slash_dismissed.borrow()
                && goble_ui::elements::DraftTrigger::from_draft(&draft)
                    == Some(goble_ui::elements::DraftTrigger::Mention);
            let cwd = if asked {
                s.pane_sessions
                    .get(&pane_id)
                    .map(|session| session.path.clone())
                    .unwrap_or_default()
            } else {
                String::new()
            };
            (asked, cwd)
        };
        let mention_paths = self.mention.paths_for(
            &mention_cwd,
            mention_asked,
            MENTION_PATH_LIMIT,
            std::time::Instant::now(),
        );
        // Fold every finished background file save into its buffer before the
        // frame reads the file caches and draws the buffers.
        self.file_cache.borrow_mut().poll_saves();
        self.diff_files.borrow_mut().poll_saves();
        // A Refresh press marks its path for a forced re-read even if the stat
        // throttle would otherwise reuse the cached answer.
        let file_refreshes = std::mem::take(&mut self.state.borrow_mut().file_refresh_requests);
        if !file_refreshes.is_empty() {
            self.file_cache.borrow_mut().invalidate(&file_refreshes);
        }
        // The Wry download handler reads this shared cell, so a Change in
        // Settings → Browser takes effect for the very next download.
        let browser_download_dir = {
            let state = self.state.borrow();
            let configured = state.settings.browser_download_dir.trim();
            let dir = if configured.is_empty() {
                crate::state::home_directory()
                    .map(|home| format!("{}/Downloads", home.trim_end_matches('/')))
                    .unwrap_or_else(|| "~/Downloads".to_string())
            } else {
                configured.to_string()
            };
            crate::state::expand_path(&dir)
        };
        self.window_control
            .set_browser_download_dir(&browser_download_dir);
        let snapshot = {
            let s = self.state.borrow();
            let pane_chat = s.pane_chat_snapshot();
            // What each mounted pane calls itself when it talks to an agent.
            // The agent view centres it in the pane bar, so it is read here
            // once per frame with the rest of the pane's own state.
            let pane_titles = {
                let mut leaves = Vec::new();
                if let Some(space) = s.spaces.get(s.active_space) {
                    space.root.leaves(&mut leaves);
                }
                leaves
                    .into_iter()
                    .map(|(pane_id, _)| (pane_id, s.pane_subject(pane_id)))
                    .collect()
            };
            // The topbar's live cue reads C1's one accessor once; the count and
            // phase are carried on the snapshot so `build_topbar` stays pure.
            let live_work = s.live_work();
            // Fan the composer pills out per pane: the harness (medium) choice
            // is window-level, but each pane keeps its own working directory,
            // branch and dropdown open flags. The directory and branch menus are
            // the pane's own two, and both are windows onto the real machine:
            // the directory lists what sits under the pane's cwd, the branch
            // lists the repository's local branches. Neither is read while its
            // menu is closed, which is why the rows arrive with the open flag.
            let composer_context: HashMap<u64, ComposerContext> = {
                let mut pickers = self.pickers.borrow_mut();
                let media = self.media_state.borrow();
                pane_chat
                    .keys()
                    .map(|&pid| {
                        let mut ctx = composer_context.clone();
                        let controls = s.pane_controls(pid);
                        let cwd = s
                            .pane_sessions
                            .get(&pid)
                            .map(|session| session.path.clone())
                            .unwrap_or_default();
                        ctx.harness_menu_open = controls.harness_menu_open.clone();
                        ctx.harness_submenu_index = controls.harness_submenu_index.clone();
                        ctx.harness_submenu_highlight = controls.harness_submenu_highlight.clone();
                        ctx.harness_submenu_keyboard = controls.harness_submenu_keyboard.clone();
                        ctx.ssh_menu_query = controls.ssh_menu_query.clone();
                        ctx.ssh_menu_caret = controls.ssh_menu_caret.clone();

                        // The environment chip names where this pane's work
                        // runs. A conversation on a worker keeps its own medium
                        // (A3); a local pane names the environment of the tab it
                        // sits in. The menu always lists every configured
                        // environment, so a local pane can route itself to a
                        // worker and a worker pane can come back. The glyph is
                        // the routing's own: computer for local, cloud for a
                        // worker.
                        let space_medium = s
                            .spaces
                            .iter()
                            .find(|space| space.leaf_kind(pid).is_some())
                            .map(|space| space.medium.clone())
                            .unwrap_or_else(|| media.selected_medium.clone());
                        let environment = s
                            .pane_environment(pid)
                            .unwrap_or_else(|| space_medium.clone());
                        ctx.harness_label = if environment == "local" {
                            "This Computer".to_string()
                        } else if environment == "remote" {
                            "Remote".to_string()
                        } else if let Some(alias) = environment.strip_prefix("ssh:") {
                            alias.to_string()
                        } else {
                            media
                                .mediums
                                .iter()
                                .find(|m| m.id == environment)
                                .map(|m| m.label.clone())
                                .unwrap_or_else(|| environment.clone())
                        };
                        ctx.harness_icon = medium_icon(&environment);
                        // The reference's environment menu is the three
                        // places this machine can run work: here, a cloud
                        // worker, or an SSH host with its own search flyout.
                        // Its rows and per-row SSH action closures are built
                        // only on the frames the menu is open.
                        if *controls.harness_menu_open.borrow() {
                            composer_menu_builds.ssh_hosts_menu += 1;
                            ctx.harness_ids =
                                vec!["local".to_string(), "remote".to_string(), String::new()];
                            let query = controls.ssh_menu_query.borrow().trim().to_lowercase();
                            let recent: Vec<String> = s
                                .ssh_recent_hosts
                                .iter()
                                .filter(|alias| {
                                    query.is_empty() || alias.to_lowercase().contains(&query)
                                })
                                .cloned()
                                .collect();
                            let config_hosts: Vec<goble_core::ssh_hosts::SshHost> = s
                                .ssh_config_hosts
                                .iter()
                                .filter(|host| {
                                    (query.is_empty() || host.alias.to_lowercase().contains(&query))
                                        && !recent.iter().any(|alias| alias == &host.alias)
                                })
                                .cloned()
                                .collect();
                            let ssh_state = Rc::clone(&self.state);
                            let ssh_desktop = self.desktop.clone();
                            let mut ssh_items: Vec<PopupMenuItem> = Vec::new();
                            if !recent.is_empty() {
                                ssh_items.push(PopupMenuItem::new("Recent").as_header());
                                for alias in recent {
                                    ssh_items.push(
                                        PopupMenuItem::new(alias.clone())
                                            .with_icon("history")
                                            .with_on_select(ssh_host_action(
                                                Rc::clone(&ssh_state),
                                                ssh_desktop.clone(),
                                                alias,
                                            )),
                                    );
                                }
                            }
                            if !config_hosts.is_empty() {
                                ssh_items.push(PopupMenuItem::new("SSH Config").as_header());
                                for host in config_hosts {
                                    ssh_items.push(
                                        PopupMenuItem::new(host.alias.clone())
                                            .with_icon("terminal-input")
                                            .with_on_select(ssh_host_action(
                                                Rc::clone(&ssh_state),
                                                ssh_desktop.clone(),
                                                host.alias,
                                            )),
                                    );
                                }
                            }
                            let open_ssh = Rc::clone(&ssh_state);
                            let open_ssh_desktop = ssh_desktop.clone();
                            ssh_items.push(
                                PopupMenuItem::new("+ Connect to SSH Host…")
                                    .with_icon("plus")
                                    .with_separator_before()
                                    .with_on_select(move || {
                                        let mut state = open_ssh.borrow_mut();
                                        state.open_ssh_target();
                                        if let Some(desktop) = open_ssh_desktop.as_deref() {
                                            // The overlay reads the same config;
                                            // keep its path stable when the
                                            // submenu already resolved it.
                                            let _ = desktop;
                                        }
                                        *state.harness_menu_open.borrow_mut() = false;
                                    }),
                            );
                            ctx.harness_items = vec![
                                PopupMenuItem::new("This Computer")
                                    .with_icon("monitor")
                                    .with_description("Runs on this machine")
                                    .selected_if(environment == "local"),
                                PopupMenuItem::new("Remote")
                                    .with_icon("cloud")
                                    .with_description("Runs in a cloud environment")
                                    .selected_if(
                                        environment != "local"
                                            && crate::media::medium_routing(&environment) == "remote",
                                    ),
                                PopupMenuItem::new("SSH Host")
                                    .with_icon("terminal-input")
                                    .with_children(ssh_items)
                                    .with_search(PopupMenuSearch::new(
                                        controls.ssh_menu_query.clone(),
                                        controls.ssh_menu_caret.clone(),
                                        "Search Hosts…",
                                    ))
                                    .with_separator_before(),
                            ];
                        } else {
                            ctx.harness_ids = Vec::new();
                            ctx.harness_items = Vec::new();
                        }

                        ctx.dir_menu_open = controls.dir_menu_open.clone();
                        ctx.dir_menu_highlight = controls.dir_menu_highlight.clone();
                        ctx.dir_menu_scroll = controls.dir_menu_scroll.clone();
                        // 1611: no project is still the home workspace for
                        // the Files tree, search, the shell and the terminal,
                        // but the rich composer names the absence explicitly.
                        // An empty label is what `ChatComposer` draws as the
                        // iconless "No Project" chip; the `~` home label stays
                        // on the surfaces that name a directory.
                        let no_project = crate::state::is_no_project_workspace(&cwd);
                        ctx.dir_label = if no_project {
                            String::new()
                        } else {
                            let shown = crate::state::display_path(&cwd);
                            std::path::Path::new(&shown)
                                .file_name()
                                .map(|name| name.to_string_lossy().to_string())
                                .filter(|name| !name.trim().is_empty())
                                .unwrap_or(shown)
                        };
                        // The project tray rows and the chooser's action closure
                        // are built lazily: a closed tray is just the label.
                        if *controls.dir_menu_open.borrow() {
                            composer_menu_builds.dir_menu += 1;
                            // The project tray is the reference's short list of
                            // project folders, not a directory browser: the
                            // workspaces the sidebar knows (the current cwd is
                            // folded in when it is not one yet), then New Project
                            // and No Project. Selection marks the folder the pane
                            // currently sits in.
                            let mut project_paths: Vec<(String, String)> = Vec::new();
                            for workspace in &s.sidebar_workspaces {
                                if workspace.path.trim().is_empty()
                                    || workspace.target.starts_with("ssh:")
                                    || project_paths
                                        .iter()
                                        .any(|(path, _)| path == &workspace.path)
                                {
                                    continue;
                                }
                                project_paths.push((workspace.path.clone(), workspace.display_title()));
                            }
                            if !no_project && !project_paths.iter().any(|(path, _)| path == &cwd) {
                                project_paths.insert(0, (cwd.clone(), ctx.dir_label.clone()));
                            }
                            ctx.dir_ids = project_paths.iter().map(|(path, _)| path.clone()).collect();
                            ctx.dir_ids
                                .push(crate::ui::COMPOSER_NEW_PROJECT.to_string());
                            ctx.dir_ids
                                .push(crate::ui::COMPOSER_CLEAR_PROJECT.to_string());
                            ctx.dir_items = project_paths
                                .iter()
                                .map(|(path, label)| {
                                    let mut item =
                                        PopupMenuItem::new(label.clone()).with_icon("folder");
                                    if path == &cwd {
                                        item = item.selected();
                                    }
                                    item
                                })
                                .collect();
                            // The reference's last folder rows: New Project opens
                            // the Create Project modal, No Project clears the folder
                            // (and with it the branch chip), and the native chooser
                            // binds a directory from the OS panel. Each is a
                            // sentinel id the picker handler recognises before it
                            // treats the value as a path.
                            ctx.dir_ids
                                .push(crate::ui::pickers::NEW_PROJECT_ROW.to_string());
                            ctx.dir_items.push(
                                PopupMenuItem::new("New Project")
                                    .with_icon("project-add")
                                    .with_separator_before(),
                            );
                            ctx.dir_ids
                                .push(crate::ui::pickers::NO_PROJECT_ROW.to_string());
                            ctx.dir_items.push(
                                PopupMenuItem::new("No Project")
                                    .with_icon("file")
                                    .selected_if(no_project),
                            );
                            // The native chooser is the last row: the same
                            // bind-project gesture the old composer pill used, so
                            // the chosen directory is persisted on the conversation
                            // as well as shown over the input.
                            {
                                let choose_state = self.state.clone();
                                let choose_desktop = self.desktop.clone();
                                ctx.dir_ids.push(String::new());
                                ctx.dir_items.push(
                                    PopupMenuItem::new("Choose folder…")
                                        .with_icon("folder")
                                        .with_separator_before()
                                        .with_on_select(move || {
                                            match goble_ui::platform::current::pick(
                                                goble_ui::platform::current::PickRequest::Directory,
                                            ) {
                                                goble_ui::platform::current::PickOutcome::Picked(
                                                    paths,
                                                ) => {
                                                    let Some(path) = paths.into_iter().next() else {
                                                        return;
                                                    };
                                                    let mut state = choose_state.borrow_mut();
                                                    state.leave_content_pages();
                                                    state.set_active_pane_path(path.clone());
                                                    if let (Some(chat), Some(desktop)) = (
                                                        state.pane_conversation_id(
                                                            state.active_pane_id,
                                                        ),
                                                        choose_desktop.as_ref(),
                                                    ) {
                                                        if let Err(e) =
                                                            desktop.set_chat_working_dir(
                                                                &chat, &path,
                                                            )
                                                        {
                                                            log::warn!(
                                                                "set_chat_working_dir failed: {e}"
                                                            );
                                                        }
                                                    }
                                                }
                                                goble_ui::platform::current::PickOutcome::Cancelled => {}
                                                goble_ui::platform::current::PickOutcome::Unavailable => {
                                                    crate::actions::picker::report_unavailable(
                                                        &mut choose_state.borrow_mut(),
                                                        "folder",
                                                    );
                                                }
                                            }
                                        }),
                                );
                            }

                        } else {
                            ctx.dir_ids = Vec::new();
                            ctx.dir_items = Vec::new();
                        }

                        // The pill names where the pane is; a directory that is
                        // no repository has no branch and draws no branch pill.
                        // The tray leads with the project header the reference
                        // shows, then the local branches, then the worktree
                        // action that leaves this checkout untouched.
                        ctx.branch_label = controls.branch.clone();
                        ctx.branch_menu_open = controls.branch_menu_open.clone();
                        ctx.branch_menu_highlight = controls.branch_menu_highlight.clone();
                        let branch_menu_open = *controls.branch_menu_open.borrow();
                        // Calling the picker even while closed drops its cached
                        // listing so the next open reads the repository fresh;
                        // the rows and row actions are only built while open.
                        let branch_rows = pickers.branches(&cwd, branch_menu_open);
                        if branch_menu_open {
                            composer_menu_builds.branch_menu += 1;
                            let project_label = if ctx.dir_label.trim().is_empty() {
                                "No Project".to_string()
                            } else {
                                ctx.dir_label.clone()
                            };
                            ctx.branch_ids = std::iter::once(String::new())
                                .chain(branch_rows.iter().map(|row| row.name.clone()))
                                .chain(std::iter::once(
                                    crate::ui::COMPOSER_NEW_WORKTREE.to_string(),
                                ))
                                .collect();
                            let mut branch_items = vec![PopupMenuItem::new(project_label)
                                .with_icon("folder")
                                .as_header()];
                            for row in branch_rows {
                                let mut item = PopupMenuItem::new(row.name.clone()).with_icon("branch");
                                if row.current {
                                    item = item.selected();
                                }
                                branch_items.push(item);
                            }
                            if !cwd.trim().is_empty() {
                                branch_items.push(
                                    PopupMenuItem::new("Work in a New Worktree")
                                        .with_icon("branch-plus")
                                        .with_description("Keeps your checkout untouched")
                                        .with_separator_before()
                                        .with_on_select(new_worktree_action(
                                            Rc::clone(&self.state),
                                        )),
                                );
                            }
                            ctx.branch_items = branch_items;

                        } else {
                            ctx.branch_ids = Vec::new();
                            ctx.branch_items = Vec::new();
                        }

                        // The working tree's changes, for the diff control.
                        // Only a local pane's own directory is read: a worker
                        // pane's work lives on the worker, and an SSH-bound
                        // pane's reported path is the remote host's.
                        ctx.diff_menu_open = controls.diff_menu_open.clone();
                        ctx.diff_menu_scroll = controls.diff_menu_scroll.clone();
                        let bound_to_ssh = s
                            .pane_ssh
                            .get(&pid)
                            .is_some_and(|binding| binding.session.is_some());
                        ctx.diff = if let Some(backend) = remote_backend.as_deref() {
                            match backend.changed_state(&cwd) {
                                crate::remote_backend::DiffSlot::Ready(json) => {
                                    crate::ui::pickers::diff_summary_from_remote(&json)
                                }
                                _ => None,
                            }
                        } else if s.pane_workers.contains_key(&pid) || bound_to_ssh {
                            None
                        } else {
                            pickers.diff(&cwd)
                        };
                        if ctx.diff.as_ref().is_none_or(|diff| diff.is_empty()) {
                            *controls.diff_menu_open.borrow_mut() = false;
                        }
                        (pid, ctx)
                    })
                    .collect()
            };
            // The project explorer is the active pane's working directory. Its
            // rows are read only while the explorer is the view on screen; the
            // cache lives beside the state, so a frame that changes nothing
            // reads no directory.
            let explorer_root = s.active_working_directory();
            // 322: an Explorer pane in the workspace reads the same tree as the
            // old sidebar explorer, so the cache is live when either surface is
            // on screen.
            let side_file_tree_visible = s.right_sidebar_open
                && s.side_file_tree_open
                && matches!(
                    s.active_side_tab_kind(),
                    crate::state::SideTabKind::Files | crate::state::SideTabKind::FileTab
                )
                && (s.side_file.is_some() || s.side_file_tab.is_some());
            let explorer_visible = s.sidebar_view == SidebarView::Explorer
                || side_file_tree_visible
                || s.spaces.iter().any(|space| {
                    let mut leaves = Vec::new();
                    space.root.leaves(&mut leaves);
                    leaves
                        .iter()
                        .any(|(_, kind)| matches!(kind, crate::state::PaneKind::Explorer))
                });
            let explorer_rows = self.explorer.borrow_mut().rows_with_remote(
                remote_backend.as_deref(),
                &explorer_root,
                &s.explorer_expanded,
                explorer_visible,
            );
            // The sticky root row's disclosure: a tree with any open folder is
            // expanded, so its chevron and collapse-all control point the way
            // the next press will move the tree.
            let explorer_root_expanded = explorer_rows.iter().any(|row| row.is_dir && row.expanded);
            // Every file view on screen reads its file here, once — when the
            // file changed — instead of per frame in the element tree, and the
            // same pass highlights the lines it just read. Only the active
            // space is mounted, so only its file views are read.
            let (pane_files, pane_open_files) = {
                let mut leaves = Vec::new();
                if let Some(space) = s.spaces.get(s.active_space) {
                    space.root.file_leaves(&mut leaves);
                    // 381: detached floating file windows are not tree leaves;
                    // read them in the same pass so their content is real.
                    for pane in &space.floating {
                        if let Some(crate::state::PaneKind::File { path }) = pane.kind.as_ref() {
                            if !space.root.contains_leaf(pane.pane_id) {
                                leaves.push((pane.pane_id, path.clone()));
                            }
                        }
                    }
                }
                let mut open = Vec::new();
                let mut active = HashMap::new();
                let mut lists = HashMap::new();
                for (pane_id, path) in leaves {
                    // A pane restored from a saved layout has no chip list yet;
                    // the file it shows is the one it has open.
                    let mut paths = s.pane_open_files.get(&pane_id).cloned().unwrap_or_default();
                    if paths.is_empty() {
                        paths.push(path.clone());
                    } else if !paths.iter().any(|open| open == &path) {
                        paths.push(path.clone());
                    }
                    for file in &paths {
                        open.push((pane_id, file.clone()));
                    }
                    active.insert(pane_id, path);
                    lists.insert(pane_id, paths);
                }
                if let Some(path) = s.side_file.clone() {
                    open.push((crate::state::SIDE_FILE_PANE_ID, path.clone()));
                    active.insert(crate::state::SIDE_FILE_PANE_ID, path);
                    lists.insert(crate::state::SIDE_FILE_PANE_ID, Vec::new());
                }
                let contents = self
                    .file_cache
                    .borrow_mut()
                    .read_open_with(remote_backend.as_deref(), &open, &active);
                (contents, lists)
            };
            // The editing state sits beside the read it was just settled
            // against, so a pane that opened this frame draws its buffer, not
            // the read-only body.
            let file_buffers = self.file_cache.borrow().buffers();
            // Every review pane on screen reads its repository's changes here,
            // under the pickers' short cache: the panel is rebuilt every frame,
            // and one `git diff` per frame would make the app wait on the disk.
            // The panes that draw the review this frame. A diff leaf owns its
            // own comparison; the side-panel Review tab draws the ACTIVE pane's
            // review (and keeps the pane it was opened from), and neither is
            // necessarily a diff leaf. Both the read and the highlight-job pass
            // walk this one list, so a card in the side panel gets its colour
            // exactly like a card in a split diff pane.
            let review_panes: Vec<(u64, String)> = {
                let mut panes: Vec<(u64, String)> = Vec::new();
                if let Some(space) = s.spaces.get(s.active_space) {
                    let mut leaves = Vec::new();
                    space.root.diff_leaves(&mut leaves);
                    panes.extend(leaves);
                }
                if s.active_side_tab_kind() == crate::state::SideTabKind::Review {
                    if let Some((pane, cwd)) = s.side_review.clone() {
                        if !panes.iter().any(|(id, _)| *id == pane) {
                            panes.push((pane, cwd));
                        }
                    }
                    let active = s.active_pane_id;
                    if !panes.iter().any(|(id, _)| *id == active) {
                        let cwd = s
                            .pane_sessions
                            .get(&active)
                            .map(|session| session.path.clone())
                            .filter(|path| !path.trim().is_empty())
                            .unwrap_or_else(|| s.composer_path.clone());
                        if !cwd.trim().is_empty() {
                            panes.push((active, cwd));
                        }
                    }
                }
                panes
            };
            let pane_diffs: HashMap<u64, Option<Rc<crate::ui::pickers::DiffDetail>>> =
                if let Some(backend) = remote_backend.as_deref() {
                    review_panes
                        .iter()
                        .map(|(id, cwd)| {
                            let detail = match backend.diff_state(cwd, None) {
                                crate::remote_backend::DiffSlot::Ready(json) => {
                                    crate::ui::pickers::diff_detail_from_remote(&json, None)
                                        .map(Rc::new)
                                }
                                _ => None,
                            };
                            (*id, detail)
                        })
                        .collect()
                } else {
                    let mut pickers = self.pickers.borrow_mut();
                    review_panes
                        .iter()
                        .filter_map(|(id, cwd)| {
                            let generation = *s.pane_controls(*id).diff_refresh.borrow();
                            let detail = pickers.diff_detail(cwd, generation);
                            pickers
                                .diff_detail_ready(cwd)
                                .then_some((*id, detail))
                        })
                        .collect()
                };
            // The changed files the review panes last laid out. Only those are
            // read: the file pane's own parser and highlighter do the work, the
            // path-keyed cache keeps the read between frames, and a review of a
            // thousand files costs the handful in view.
            let pane_diff_editors = {
                let mut editors_wanted: Vec<(u64, String)> = Vec::new();
                let mut cards_wanted: Vec<(u64, String)> = Vec::new();
                for (id, _cwd) in &review_panes {
                    let id = *id;
                    let Some(Some(detail)) = pane_diffs.get(&id) else {
                        continue;
                    };
                    let visible = s.pane_controls(id).diff_visible.borrow().clone();
                    let editing = s.pane_controls(id).diff_editing.borrow().clone();
                    let mut paths = visible;
                    if paths.is_empty() {
                        // The first frame has no measured boxes yet: take
                        // the first few files so the list opens with their
                        // text instead of a row of placeholders.
                        paths = detail
                            .files
                            .iter()
                            .filter(|file| !file.binary && !file.truncated)
                            .take(4)
                            .map(|file| file.absolute_path.clone())
                            .collect();
                    }
                    for path in paths {
                        // A file showing its whole text needs the read; a
                        // card needs only its changed lines coloured. Both
                        // sides ask the pane which body it draws, so the
                        // read and the paint agree on one answer.
                        let shows_editor = detail
                            .files
                            .iter()
                            .find(|file| file.absolute_path == path)
                            .is_some_and(|file| {
                                crate::ui::diff_panel::file_shows_editor(file, &editing)
                            });
                        if shows_editor {
                            editors_wanted.push((id, path));
                        } else {
                            cards_wanted.push((id, path));
                        }
                    }
                }
                let editors = self
                    .diff_files
                    .borrow_mut()
                    .read_with_remote(remote_backend.as_deref(), &editors_wanted);
                self.diff_files
                    .borrow_mut()
                    .highlight_diffs(&cards_wanted, &pane_diffs);
                editors
            };
            // The pane header's work chip is per pane, where `live_work` above
            // is app-wide, so it is built from each pane's own runtime. A pane
            // with nothing in flight gets no entry and draws no chip.
            let pane_live_work: HashMap<u64, Vec<PaneWorkItem>> = s
                .pane_runtime
                .keys()
                .map(|&pane_id| (pane_id, s.pane_live_work(pane_id)))
                .filter(|(_, items)| !items.is_empty())
                .collect();
            // The terminal rail needs the finished runs too, so it reads a
            // separate per-pane list that keeps completed tasks and output.
            let pane_background_tasks: HashMap<u64, Vec<crate::state::BackgroundTaskRecord>> = s
                .pane_runtime
                .keys()
                .map(|&pane_id| (pane_id, s.pane_background_tasks(pane_id)))
                .filter(|(_, tasks)| !tasks.is_empty())
                .collect();
            let side_terminal_pane = s.side_terminal_pane_id();
            let side_terminal_ids = s.side_terminal_ids();
            let side_task_output = s.side_task_output.clone();
            // The panes a lifted pane can be dropped on are the ones this frame
            // draws: the live registry is cleared and rebuilt by the paint that
            // follows. This copy is the frame before, and it is what a pane's
            // content reads to adapt to the width it is drawn at.
            let pane_bounds_prev = s.pane_bounds.borrow().clone();
            let (browser_title, browser_favicon, browser_page_url) = {
                let meta = s.browser_meta.borrow();
                (
                    meta.title.clone(),
                    meta.favicon.clone(),
                    meta.page_url.clone(),
                )
            };
            // Settings → Browser keeps the live visit history; the WebView's
            // committed page is the real source, and the shared cell makes this
            // write reach the settings state without a mutable borrow.
            if !browser_page_url.is_empty() {
                s.settings.record_browser_visit(&browser_page_url);
            }
            UiSnapshot {
                current_tab: s.current_tab,
                conversations: s.conversations.clone(),
                selected_id: s.selected_id.clone(),
                active_conversation_empty: s
                    .pane_runtime
                    .get(&s.active_pane_id)
                    .map(|runtime| runtime.messages.is_empty())
                    .unwrap_or(true),
                can_nav_back: s.can_navigate_back(),
                can_nav_forward: s.can_navigate_forward(),
                search_query: s.search_query.clone(),
                search_focused: s.search_focused,
                sidebar_search_caret: s.sidebar_search_caret.clone(),
                new_conversation_draft: s.new_conversation_draft.clone(),
                create_focused: s.create_focused,
                chat_messages: s.chat_messages.shared(),
                turn_fold: s.turn_fold.clone(),
                chat_row_cache: s.chat_row_cache.clone(),
                pending_ask: s.pending_ask.clone(),
                queued_prompts: s
                    .pane_runtime
                    .get(&s.active_pane_id)
                    .map(|runtime| runtime.queued_prompts.clone())
                    .unwrap_or_default(),
                composer_draft: s.composer_draft.clone(),
                composer_focused: s.composer_focused,
                side_composer_focused: s.side_composer_focused,
                models: s.models.clone(),
                model_groups: s.model_groups.clone(),
                integrations: s.integrations.clone(),
                llm_credential_source: s.llm_credential_source.clone(),
                browser_url: s.browser_url.clone(),
                browser_url_draft: s.browser_url_draft.clone(),
                browser_url_focused: s.browser_url_focused.clone(),
                browser_url_caret: s.browser_url_caret.clone(),
                browser_url_scroll: s.browser_url_scroll.clone(),
                browser_url_select_all: s.browser_url_select_all.clone(),
                browser_title,
                browser_favicon,
                review_rail_width: s.review_rail_width.clone(),
                review_rail_resizing: s.review_rail_resizing.clone(),
                review_uncommitted_open: s.review_uncommitted_open.clone(),
                review_commit_open: s.review_commit_open.clone(),
                composer_catalog: s.composer_catalog.clone(),
                mention_paths,
                context_quota_indicator: s.context_quota_indicator,
                selected_model: s.selected_model.clone(),
                harnesses: s.harnesses.clone(),
                selected_harness: s.selected_harness.clone(),
                model_menu_open: s.model_menu_open.clone(),
                agent_name: s.agent_name.clone(),
                agent_busy: s.agent_busy,
                live_work_count: live_work.work_count(),
                live_work_phase: live_work.spinner_phase(),
                pane_live_work,
                pane_background_tasks,
                side_terminal_pane,
                side_terminal_ids,
                side_task_output,
                auto_approve: s.auto_approve,
                agent_teamwork: s.agent_teamwork,
                approval_mode: s.approval_mode,
                onboarding_open: s.onboarding_open,
                onboarding_step: s.onboarding_step,
                onboarding_usage: s.onboarding_usage.clone(),
                onboarding_name: s.onboarding_name.clone(),
                onboarding_share: s.onboarding_share,
                share_telemetry: s.share_telemetry,
                settings_default_model: s.settings_default_model.clone(),
                settings: s.settings.shared(),
                settings_profile_name: s.settings_profile_name.clone(),
                settings_dark_mode: s.settings_dark_mode,
                settings_llm_provider: s.settings_llm_provider.clone(),
                settings_llm_model: s.settings_llm_model.clone(),
                settings_llm_api_key: s.settings_llm_api_key.clone(),
                settings_llm_base_url: s.settings_llm_base_url.clone(),
                settings_llm_temperature: s.settings_llm_temperature.clone(),
                settings_workers: s.settings_workers.clone(),
                right_sidebar_open: s.right_sidebar_open,
                fullscreen: s.fullscreen,
                maximized_pane: s.maximized_pane,
                terminal_filters: s.terminal_filters.clone(),
                reasoning_expanded: s.reasoning_expanded.clone(),
                tool_fold: s.tool_fold.clone(),
                card_fold: s.card_fold.clone(),
                tool_hover: s.tool_hover.clone(),
                credential_focus: s.credential_focus.clone(),
                terminal_global_filters: s.terminal_global_filters.clone(),
                pane_terminal_scroll: s.pane_terminal_scroll.clone(),
                crons_open: s.crons_open,
                work_dock_phase: s
                    .pane_runtime
                    .get(&s.active_pane_id)
                    .map(|runtime| runtime.work_dock_phase())
                    .unwrap_or(0.0),
                shortcuts_help_open: s.shortcuts_help_open,
                shortcuts_help_filter: s.shortcuts_help_filter.clone(),
                shortcuts_help_index: s.shortcuts_help_index,
                shortcuts_help_scroll: s.shortcuts_help_scroll.clone(),
                crons: s.crons.clone(),
                workflows: s.workflows.clone(),
                workflow_runs: s.workflow_runs.clone(),
                executions: s.executions.clone(),
                tasks: s.tasks.clone(),
                timeline: s.timeline.clone(),
                costs: s.costs.clone(),
                update: s.update_view.clone(),
                update_configured: s.update.is_some(),
                remote_agents: s.remote_agents.clone(),
                remote_mode: s.remote_mode,
                remote_gateway_url: s.remote_gateway_url.clone(),
                remote_configured: s.remote_configured(),
                remote_status: s.remote_status_line(),
                remote_config_path: s.remote_config_path.clone(),
                vim_mode: s.vim_mode,
                interface_layout: s.interface_layout,
                reduce_motion: s.reduce_motion,
                auto_save_on_close: s.auto_save_on_close,
                word_wrap: s.word_wrap,
                pending_close_pane: s.pending_close_pane,
                pending_close_file: s.pending_close_file.clone(),
                theme_primary: s.theme_primary.clone(),
                theme_secondary: s.theme_secondary.clone(),
                theme_accent: s.theme_accent.clone(),
                theme_bg: s.theme_bg.clone(),
                theme_surface: s.theme_surface.clone(),
                theme_preset: s.theme_preset.clone(),
                theme_color_target: s.theme_color_target,
                theme_color_drag: s.theme_color_drag.clone(),
                show_llm_key_banner: s.show_llm_key_banner,
                llm_notice_heading: s.llm_notice_heading(),
                show_workspace_choice: s.show_workspace_choice,
                workspace_routing: s.workspace_routing,
                llm_dialog_open: s.llm_dialog_open,
                llm_dialog_provider: s.llm_dialog_provider.clone(),
                llm_dialog_model: s.llm_dialog_model.clone(),
                llm_dialog_api_key: s.llm_dialog_api_key.clone(),
                llm_dialog_base_url: s.llm_dialog_base_url.clone(),
                llm_dialog_temperature: s.llm_dialog_temperature.clone(),
                llm_dialog_focus: s.llm_dialog_focus.clone(),
                spaces: s.spaces.clone(),
                active_space: s.active_space,
                space_hover: s.space_hover,
                space_press: s.space_press,
                space_press_at: s.space_press_at,
                space_drag: s.space_drag,
                pane_drag: s.pane_drag.clone(),
                pane_bounds: s.pane_bounds.clone(),
                pane_bounds_prev,
                floating_drag: s.floating_drag.clone(),
                ssh_host_entries: s.ssh_host_entries.clone(),
                ssh_host_picker_open: s.ssh_host_picker_open,
                ssh_target_open: s.ssh_target_open,
                ssh_target_draft: s.ssh_target_draft.clone(),
                ssh_target_focused: s.ssh_target_focused,
                ssh_config_path: s.ssh_config_path.clone(),
                ssh_config_hosts: s.ssh_config_hosts.clone(),
                ssh_target_error: s.ssh_target_error.clone(),
                ssh_recent_hosts: s.ssh_recent_hosts.clone(),
                ssh_connect_progress: s.ssh_connect_progress.clone(),
                ssh_window: s.ssh_window.as_ref().map(|session| {
                    let state = session.state();
                    crate::ui::SshWindowSnapshot {
                        host: session.label.clone(),
                        address: session.host.target(),
                        status_label: state.label(),
                        connected: state.is_connected(),
                        state,
                    }
                }),
                ssh_selector_menu_open: s.ssh_selector_menu_open.clone(),
                ssh_host_picker_index: s.ssh_host_picker_index,
                ssh_reconnect_prompt: s.ssh_reconnect_prompt.clone(),
                active_pane_id: s.active_pane_id,
                dragging_pane_id: s.dragging_pane_id,
                composer_path: s.composer_path.clone(),
                composer_context,
                pane_hover: s.pane_hover.clone(),
                pane_chat,
                pane_titles,
                pane_controls: s.pane_controls_snapshot(),
                slash_cache: self.slash_cache.clone(),
                terminal: s.terminal.clone(),
                sidebar_width: s.sidebar_width,
                sidebar_dragging: s.sidebar_dragging,
                side_split_ratio: s.side_split_ratio,
                side_panel_fraction: s.side_panel_fraction(),
                side_split_dragging: s.side_split_dragging,
                content_lane_prefs: s.content_lane_prefs.clone(),
                content_lane_drag_pane: s.content_lane_drag_pane,
                content_lane_dragging: s.content_lane_dragging,
                content_lane_drag_edge: s.content_lane_drag_edge,
                sidebar_visible: s.sidebar_visible,
                sidebar_fraction: s.sidebar_fraction(),
                responsive: s.responsive,
                conversations_expanded: s.conversations_expanded,
                sidebar_view: s.sidebar_view,
                sidebar_visible_ids: sidebar_model.visible_ids.clone(),
                sidebar_shortcut_digits: sidebar_model.shortcut_digits.clone(),
                card_directories: sidebar_model.directories.clone(),
                starred: sidebar_model.starred.clone(),
                collapsed_sections: sidebar_model.collapsed.clone(),
                explorer_root: explorer_root.clone(),
                explorer_rows,
                explorer_root_expanded,
                explorer_hover: s.explorer_hover.clone(),
                review_hover: s.review_hover.clone(),
                sidebar_hover_row: s.sidebar_hover_row.clone(),
                sidebar_focus_row: s.sidebar_focus_row.clone(),
                sidebar_menu_open: s.sidebar_menu_open.clone(),
                sidebar_add_menu_open: s.sidebar_add_menu_open.clone(),
                conversations_add_menu_open: s.conversations_add_menu_open.clone(),
                automations_open: s.automations_open,
                automations_filter: s.automations_filter.clone(),
                automations_new_menu_open: s.automations_new_menu_open.clone(),
                automations_highlight: s.automations_highlight,
                customizations_open: s.customizations_open,
                plugins_page: s.plugins_page.clone(),
                project_menu_open: s.project_menu_open.clone(),
                changed_files_open: s.changed_files_open.clone(),
                settings_overlay_open: s.settings_overlay_open,
                settings_overlay_hamburger: s.settings_overlay_hamburger.clone(),
                settings_overlay_wide: s.settings_overlay_wide,
                chrome_overview_open: s.chrome_overview_open.clone(),
                chrome_more_open: s.chrome_more_open.clone(),
                side_panel_maximized: s.side_panel_maximized,
                side_tabs: s.side_tabs.clone(),
                active_side_tab: s.active_side_tab,
                side_sub_agent_view: s.side_sub_agent_view.as_ref().map(|view| {
                    crate::ui::SubAgentViewSnapshot {
                        child_id: view.child_id.clone(),
                        // The refresh loop writes the current record onto the
                        // view; the mounted copy is the fallback when the
                        // child has left the pane's live set.
                        row: view.row.clone(),
                        messages: view.messages.shared(),
                        draft: view.draft.clone(),
                        caret: view.caret.clone(),
                        selection_anchor: view.selection_anchor.clone(),
                        scroll: s.side_sub_agent_scroll.clone(),
                    }
                }),
                side_rail_open: s.side_rail_open,
                side_file: s.side_file.clone(),
                side_file_tab: s.side_file_tab.clone(),
                preview_tabs: s
                    .preview_tabs
                    .iter()
                    .map(|entry| entry.snapshot())
                    .collect(),
                side_file_formatted: s.side_file_formatted,
                side_files_show_explorer: s.side_files_show_explorer,
                side_file_tree_open: s.side_file_tree_open,
                file_topbar_menu_open: s.file_topbar_menu_open.clone(),
                side_file_tree_width: s.side_file_tree_width.clone(),
                side_file_tree_resizing: s.side_file_tree_resizing.clone(),
                file_find_open: s.file_find_open,
                file_find_query: s.file_find_query.clone(),
                file_find_case_sensitive: s.file_find_case_sensitive,
                file_find_whole_word: s.file_find_whole_word,
                file_find_regex: s.file_find_regex,
                file_find_current: s.file_find_current,
                file_find_focus: s.file_find_focus,
                file_find_caret: s.file_find_caret,
                file_find_scroll: s.file_find_scroll,
                file_find_total: s.file_find_total.clone(),
                file_find_scroll_pending: s.file_find_scroll_pending.clone(),
                recent_files: s.recent_files.clone(),
                recent_files_loading: s.recent_files_loading,
                file_spotlight_open: s.file_spotlight_open,
                file_spotlight_query: s.file_spotlight_query.clone(),
                file_spotlight_expanded: s.file_spotlight_expanded,
                file_spotlight_selected: s.file_spotlight_selected,
                file_spotlight_scroll: s.file_spotlight_scroll.clone(),
                spotlight: s.spotlight.clone(),
                side_tab_add_menu_open: s.side_tab_add_menu_open.clone(),
                side_swipe_accum: s.side_swipe_accum.clone(),
                sidebar_flat_list: s.sidebar_flat_list.clone(),
                sidebar_recent_first: s.sidebar_recent_first.clone(),
                sidebar_archived_filter: s.archived_filter(),
                sidebar_rename: s.sidebar_rename.clone(),
                sidebar_workspaces: s.sidebar_workspaces.clone(),
                sidebar_workspace_rename: s.sidebar_workspace_rename.clone(),
                sidebar_group_ui: s.sidebar_group_ui.clone(),
                archive_confirm: s.archive_confirm.clone(),
                toast_cards: {
                    use crate::ui::toast_stack::{
                        announcement_message, announcement_tone, ToastCardKind, ToastCardModel,
                        ToastTone,
                    };
                    let mut cards: Vec<ToastCardModel> = s
                        .announcements
                        .iter()
                        .rev()
                        .filter_map(|entry| {
                            let item = s.inbox.iter().find(|item| item.id == entry.item_id)?;
                            Some(ToastCardModel {
                                kind: ToastCardKind::Announcement {
                                    item_id: item.id.clone(),
                                },
                                message: announcement_message(item),
                                tone: announcement_tone(item.kind),
                                shown_at: entry.shown_at,
                            })
                        })
                        .collect();
                    if let Some(notice) = &s.toast {
                        cards.push(ToastCardModel {
                            kind: ToastCardKind::Notice { seq: notice.seq },
                            message: notice.kind.message(),
                            tone: if notice.kind.is_warning() {
                                ToastTone::Error
                            } else {
                                ToastTone::Success
                            },
                            shown_at: notice.shown_at,
                        });
                    }
                    cards.sort_by_key(|card| card.shown_at);
                    cards
                },
                toast_stack_focused: s.toast_stack_focused.clone(),
                window_size: self.size.unwrap_or_default(),
                sidebar_drag: s.sidebar_drag.clone(),
                sidebar_session_order: s.sidebar_session_order.clone(),
                global_search_query: s.global_search_query.clone(),
                global_search_rows: s.global_search_rows.clone(),
                global_search_searched: s.global_search_searched,
                global_search_error: s.global_search_error.clone(),
                global_search_focused: s.global_search_focused,
                global_search_caret: s.global_search_caret.clone(),
                sidebar_scroll: s.sidebar_scroll.clone(),
                explorer_scroll: s.explorer_scroll.clone(),
                global_search_scroll: s.global_search_scroll.clone(),
                side_questions: s.side_questions(),
                artifacts: s.artifacts(),
                overview_hidden_sections: s.overview_hidden_sections.iter().cloned().collect(),
                overview_expanded_sections: {
                    let mut keys: Vec<String> =
                        s.overview_expanded_sections.iter().cloned().collect();
                    keys.sort();
                    keys
                },
                overview_section_page: s.overview_section_page.clone(),
                overview_focus_key: s.overview_focus_key.clone(),
                overview_scroll: s.overview_scroll.clone(),
                space_rename_editing: s.space_rename_editing,
                command_held: s.command_held,
                space_rename_draft: s.space_rename_draft.clone(),
                space_rename_focused: s.space_rename_focused,
                space_menu: s.space_menu.clone(),
                file_menu: s.file_menu.clone(),
                agent_cards: s.agent_cards.clone(),
                new_agent_hover: s.new_agent_hover.clone(),
                command_palette_open: s.command_palette_open,
                command_palette_query: s.command_palette_query.clone(),
                command_palette_index: s.command_palette_index,
                inbox_items: s.inbox.clone(),
                inbox_unread_count: s.unread_inbox_count(),
                inbox_open: s.inbox_open,
                inbox_index: s.inbox_index,
                inbox_error: s.inbox_error.clone(),
                inbox_scroll: s.inbox_scroll.clone(),
                inbox_anchor: s.inbox_anchor.clone(),
                agent_dashboard: s.agent_dashboard.clone(),
                show_onboarding_tip: s.show_onboarding_tip,
                add_space_menu_open: s.add_space_menu_open.clone(),
                env_selector_open: s.env_selector_open.clone(),
                env_selector_hover: s.env_selector_hover.clone(),
                add_medium_dialog_open: s.add_medium_dialog_open,
                add_medium_draft: s.add_medium_draft.clone(),
                add_medium_focused: s.add_medium_focused,
                new_project: s.new_project.clone(),
                terminal_run_agent_menu_open: s.terminal_run_agent_menu_open.clone(),
                file_scroll: s.file_scroll.clone(),
                file_hscroll: s.file_hscroll.clone(),
                pane_files,
                pane_diffs,
                pane_diff_editors,
                pane_open_files,
                file_buffers,
            }
        };
        self.composer_menu_builds = composer_menu_builds;
        // The buffers are the same shared handles the frame drew, so a close
        // action can see a dirty edit and save it without the file cache.
        self.state.borrow_mut().file_buffers = self.file_cache.borrow().buffers();
        let actions = make_actions(
            Rc::clone(&self.state),
            self.desktop.clone(),
            Rc::clone(&self.media_state),
            self.window_control.clone(),
            self.ui_zoom.clone(),
        );
        let ai_snapshot = {
            let s = self.ai_state.borrow();
            AiSnapshot {
                connectors_open: s.connectors_open,
                vault_open: s.vault_open,
                vault_unlocked: s.vault_unlocked,
                vault_secrets: s.vault_secrets.clone(),
                vault_unlock_draft: s.vault_unlock_draft.clone(),
                vault_new_key: s.vault_new_key.clone(),
                vault_new_value: s.vault_new_value.clone(),
                vault_error: s.vault_error.clone(),
                connector_search: s.connector_search.clone(),
                connectors: s.connectors.clone(),
                install_open: s.install_open,
                install_editing_id: s.install_editing_id.clone(),
                install_name: s.install_name.clone(),
                install_source: s.install_source.clone(),
                install_source_value: s.install_source_value.clone(),
                install_search_query: s.install_search_query.clone(),
                install_search_results: s.install_search_results.clone(),
                install_selected_secrets: s.install_selected_secrets.clone(),
                install_error: s.install_error.clone(),
                installing: s.installing,
            }
        };
        let ai_actions = make_ai_actions(Rc::clone(&self.ai_state), self.desktop.clone());
        let projects_snapshot = {
            let s = self.projects_state.borrow();
            ProjectsSnapshot {
                projects: s.projects.clone(),
            }
        };
        let projects_actions =
            make_projects_actions(Rc::clone(&self.projects_state), self.desktop.clone());
        let media_snapshot = {
            let s = self.media_state.borrow();
            MediaSnapshot {
                mediums: s.mediums.clone(),
                selected_medium: s.selected_medium.clone(),
                selected_project: s.selected_project.clone(),
                selected_session: s.selected_session.clone(),
                expanded: s.expanded.clone(),
            }
        };
        let media_actions = make_media_actions(
            Rc::clone(&self.media_state),
            Rc::clone(&self.state),
            self.desktop.clone(),
        );
        // The panes a lifted pane can be dropped on are the ones this frame
        // draws: the bounds registry is rebuilt from the paint that follows, so
        // a tab that is no longer on screen cannot shadow a real target.
        self.state.borrow().pane_bounds.borrow_mut().clear();
        self.element = build_ui(&crate::ui::BuildContext {
            app,
            state: &snapshot,
            actions: &actions,
            ai: &ai_snapshot,
            ai_actions: &ai_actions,
            projects: &projects_snapshot,
            projects_actions: &projects_actions,
            media: &media_snapshot,
            media_actions: &media_actions,
        });
        // Register the app commands the native menubar (macOS) dispatches into.
        // The closures are rebuilt each frame, so the menu always triggers the
        // current actions. `window_control` is the same shared handle the mac
        // native menu holds (installation happens in goble-ui window.rs).
        {
            let mut commands: HashMap<String, Rc<RefCell<dyn FnMut()>>> = HashMap::new();
            commands.insert("new_space".into(), actions.on_add_space.clone());
            commands.insert(
                "new_conversation".into(),
                actions.on_create_submit.clone(),
            );
            commands.insert("split_right".into(), actions.on_split_right.clone());
            commands.insert("split_down".into(), actions.on_split_down.clone());
            commands.insert("close_pane".into(), actions.on_close_pane.clone());
            commands.insert(
                "toggle_fullscreen".into(),
                actions.on_toggle_fullscreen.clone(),
            );
            commands.insert(
                "clear_transcript".into(),
                actions.on_clear_transcript.clone(),
            );
            commands.insert(
                "toggle_right_sidebar".into(),
                actions.on_toggle_right_sidebar.clone(),
            );
            commands.insert("open_settings".into(), actions.on_settings.clone());
            commands.insert("copy".into(), actions.on_copy.clone());
            // The Window menu's tab-strip items. The action takes a direction,
            // so each menu command gets its own no-argument wrapper.
            let next_space = actions.on_switch_space.clone();
            commands.insert(
                "next_space".into(),
                Rc::new(RefCell::new(move || (next_space.borrow_mut())(1))),
            );
            let previous_space = actions.on_switch_space.clone();
            commands.insert(
                "previous_space".into(),
                Rc::new(RefCell::new(move || (previous_space.borrow_mut())(-1))),
            );
            *self.window_control.commands.borrow_mut() = commands;
        }
        self.actions = Some(actions);
    }
}
