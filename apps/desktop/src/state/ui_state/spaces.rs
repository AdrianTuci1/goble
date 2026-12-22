use super::*;

impl UiState {
    /// Restore the persisted pane layout (spaces + active space/pane) that a
    /// previous run saved, if any. Leaves the in-memory defaults untouched when
    /// nothing was persisted or the blob cannot be parsed, so a fresh install
    /// starts clean. The id counter is recomputed from the restored tree so new
    /// panes never collide with restored ones.
    pub fn restore_panes(&mut self, desktop: &DesktopState) {
        let Some(json) = desktop.get_ui_panes() else {
            return;
        };
        let Ok(saved) = serde_json::from_str::<PersistedPaneState>(&json) else {
            log::warn!("failed to parse persisted pane state");
            return;
        };
        if saved.spaces.is_empty() {
            return;
        }
        self.spaces = saved.spaces;
        for space in &mut self.spaces {
            space.recompute_layout();
        }
        self.active_space = saved.active_space.min(self.spaces.len() - 1);
        // Restore the per-pane session data (conversation id, draft, cwd) so a
        // pane stays the same independent conversation across a restart.
        self.pane_sessions = saved.pane_sessions;
        // A pane opened on a saved SSH host comes back bound to it: the chip
        // and the shell-tool route read the same registry entry a freshly
        // opened pane fills.
        self.pane_ssh = saved.pane_ssh;
        self.side_split_ratio = saved.side_split_ratio.clamp(0.25, 0.75);
        for (pane_id, binding) in &self.pane_ssh {
            if let Some(session) = &binding.session {
                self.terminal
                    .borrow_mut()
                    .set_ssh_session(*pane_id, Some(session.clone()));
            }
        }
        // Seed the terminal registry with the daemon sessions the panes were
        // attached to. `ensure_session` reuses an id only while the daemon still
        // reports that session alive.
        {
            let mut terminal = self.terminal.borrow_mut();
            for (pane_id, session) in &self.pane_sessions {
                terminal.adopt_session_id(*pane_id, session.daemon_session_id.clone());
            }
        }
        // A conversation the store no longer holds — deleted in another process,
        // or cleaned out of the database — is not restored: the pane goes back
        // to following the sidebar selection instead of owning a thread that is
        // gone (a turn sent to it would write rows under a chat that is not
        // there, leaving them unreachable from the sidebar).
        let live: HashSet<String> = desktop
            .list_chats()
            .into_iter()
            .map(|chat| chat.id)
            .collect();
        for session in self.pane_sessions.values_mut() {
            if !session.conversation_id.is_empty() && !live.contains(&session.conversation_id) {
                session.conversation_id.clear();
            }
        }
        let max_id = self
            .spaces
            .iter()
            .map(|space| space.root.max_id())
            .max()
            .unwrap_or(0);
        self.next_pane_id = max_id + 1;
        let root = &self.spaces[self.active_space].root;
        if root.contains_leaf(saved.active_pane_id) {
            self.active_pane_id = saved.active_pane_id;
        } else {
            self.active_pane_id = root.first_leaf_id();
        }
        // A docked window is not on screen: restore the keyboard to the first
        // window the dock leaves visible, so the first keys typed after a
        // restart do not land in a pane the user cannot see.
        if self.spaces[self.active_space].pane_minimized(self.active_pane_id) {
            if let Some(next) = self.spaces[self.active_space]
                .visible_leaf_ids()
                .first()
                .copied()
            {
                self.active_pane_id = next;
            }
        }
        // Rebuild the per-pane hover flags so pane-header hover survives the
        // per-frame element rebuild for the restored tree.
        let mut ids = Vec::new();
        for space in &self.spaces {
            collect_pane_ids(&space.root, &mut ids);
        }
        for id in ids {
            self.pane_hover
                .entry(id)
                .or_insert_with(|| Rc::new(RefCell::new(false)));
        }
        // Seed the per-pane rich-input controls for the restored tree as well.
        self.ensure_pane_controls();
    }

    /// Start the shell behind every restored pane.
    ///
    /// There is no workspace terminal pane any more: the only interactive
    /// terminal is the side-panel Terminal tab, which starts its session
    /// lazily when the tab is opened (`ensure_side_terminal`). The window
    /// still calls this once before its first frame for the restored layout,
    /// and the restored chat/agent panes need no shell started here.
    pub fn start_terminal_sessions(&self) {}

    /// Close every pane's shell. The window calls this when it leaves the event
    /// loop: a session that is only detached stays alive in the daemon, which
    /// is how an app that is no longer running leaves orphan shells behind.
    pub fn kill_terminal_sessions(&self) {
        self.terminal.borrow_mut().kill_all();
    }

    /// Close detached daemon sessions the layout does not name. A run that
    /// was killed before it could close its shells leaves them detached; every
    /// launch can sweep them independently because the daemon only reaps
    /// sessions with no attached client. Viewer panes never own a local shell,
    /// so any session still claiming their pane id is an orphan too.
    pub fn prune_orphan_terminal_sessions(&self) {
        let mut keep = HashSet::new();
        for space in &self.spaces {
            let mut ids = Vec::new();
            collect_leaf_pane_ids(&space.root, &mut ids);
            for id in ids {
                if matches!(space.root.leaf_kind(id), Some(PaneKind::Worker)) {
                    continue;
                }
                let session_id = self
                    .pane_sessions
                    .get(&id)
                    .map(|session| session.daemon_session_id.as_str())
                    .unwrap_or("");
                if !session_id.is_empty() {
                    keep.insert((format!("pane-{id}"), session_id.to_string()));
                }
            }
        }
        self.terminal.borrow_mut().kill_orphan_sessions(&keep);
    }

    /// Copy the daemon session ids the terminal registry holds into the pane
    /// state, so the next layout save remembers which shell each pane is on.
    /// The session is started by [`Self::start_terminal_sessions`] at launch or
    /// by the action that opens the pane; this runs before the frame's snapshot
    /// and reports whether a pane's id changed.
    pub fn adopt_daemon_session_ids(&mut self) -> bool {
        let live: Vec<(u64, String)> = {
            let terminal = self.terminal.borrow();
            terminal
                .session_ids
                .iter()
                .map(|(pane_id, session_id)| (*pane_id, session_id.clone()))
                .collect()
        };
        let mut changed = false;
        for (pane_id, session_id) in live {
            if let Some(session) = self.pane_sessions.get_mut(&pane_id) {
                if session.daemon_session_id != session_id {
                    session.daemon_session_id = session_id;
                    changed = true;
                }
            }
        }
        changed
    }

    /// Persist the pane layout (spaces + active space/pane) so it survives an
    /// app restart. Called whenever a pane action mutates the layout.
    pub fn save_panes(&self, desktop: &DesktopState) {
        // A session's daemon id is assigned when the pane starts, which can be
        // after the action that saved the layout. Overlay the registry's live
        // ids so the persisted state can reattach next run instead of starting
        // a new shell.
        let mut pane_sessions = self.pane_sessions.clone();
        {
            let terminal = self.terminal.borrow();
            for (pane_id, session_id) in &terminal.session_ids {
                if let Some(session) = pane_sessions.get_mut(pane_id) {
                    session.daemon_session_id = session_id.clone();
                }
            }
        }
        let persisted = PersistedPaneState {
            spaces: self.spaces.clone(),
            active_space: self.active_space,
            active_pane_id: self.active_pane_id,
            pane_sessions,
            pane_ssh: self.pane_ssh.clone(),
            side_split_ratio: self.side_split_ratio,
        };
        if let Ok(json) = serde_json::to_string(&persisted) {
            if let Err(e) = desktop.set_ui_panes(&json) {
                log::warn!("failed to persist pane state: {e}");
            }
        }
    }

    /// Rename the active space, persisting the pane layout. A blank name is
    /// ignored so the frame can never be left unnamed.
    ///
    /// This is the user's own name: the space is marked named, so the label
    /// derived from what the tab holds never takes it back, however the pane's
    /// directory or conversation changes later.
    pub fn rename_active_space(&mut self, name: String, desktop: Option<&DesktopState>) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        if let Some(space) = self.spaces.get_mut(self.active_space) {
            space.name = name.to_string();
            space.named = true;
        }
        if let Some(desktop) = desktop {
            self.save_panes(desktop);
        }
    }

    /// Open the inline rename field on the tab at `index`, seeded with the label
    /// that tab draws right now. One entry point for both paths that start a
    /// rename — a double click on the tab and the tab menu's "Rename tab" — so
    /// the two can never open the field in different states.
    ///
    /// The tab becomes the active one first: the field is drawn in the *active*
    /// tab's slot (see `build_workspace_strip`), so renaming a tab the menu was
    /// opened on while another one is on screen would otherwise open a field the
    /// user cannot see.
    pub fn begin_space_rename(&mut self, index: usize) {
        if index >= self.spaces.len() {
            return;
        }
        if self.active_space != index {
            self.active_space = index;
            self.active_pane_id = self.spaces[index].root.first_leaf_id();
            self.sync_active_view();
        }
        self.space_rename_draft = self.space_label(index);
        self.space_rename_editing = true;
        self.space_rename_focused = true;
    }

    /// Record whether the platform's chord modifier is held, reporting whether
    /// that changed. The caller draws a frame only on the transition, not once
    /// per key event: the tab strip's hints are the same in every frame the
    /// modifier stays down.
    pub fn set_command_held(&mut self, held: bool) -> bool {
        let changed = self.command_held != held;
        self.command_held = held;
        changed
    }

    /// The label the tab at `index` draws: the name the user typed for it, or —
    /// for a tab nobody has named — what the tab holds, read off its **focused**
    /// pane.
    ///
    /// * A terminal pane names its working directory the way the `~` symbol
    ///   reads it (`~`, `~/Projects/goble`), the same shortening the composer's
    ///   working-directory pill uses. A tab opened on another path therefore
    ///   reads that path.
    /// * An agent pane names its conversation's subject (the chat's title), or
    ///   [`NEW_AGENT_TAB_LABEL`] while that conversation has no subject yet.
    /// * A file view names the file's path.
    ///
    /// A tab holding several panes — terminal and agent mixed — reads as its
    /// focused pane, so the tab names whatever the user is working in; a tab
    /// that is not on screen (whose own focus is not tracked) reads as its
    /// first pane.
    pub fn space_label(&self, index: usize) -> String {
        let Some(space) = self.spaces.get(index) else {
            return String::new();
        };
        if space.named {
            return space.name.clone();
        }
        let pane_id = self.space_focused_pane(index);
        match space.leaf_kind(pane_id) {
            Some(PaneKind::Chat) => self.pane_subject(pane_id),
            Some(PaneKind::File { path }) => display_path(path),
            Some(PaneKind::Diff { .. }) => "Changes".to_string(),
            // A viewer pane has no local directory to be named after: its
            // conversation runs on a worker, so the tab reads the conversation's
            // subject, exactly as a chat pane's does.
            Some(PaneKind::Worker) => self.pane_subject(pane_id),
            // A terminal pane — and any leaf kind that later appears — names
            // where it runs.
            _ => display_path(&self.pane_working_path(pane_id)),
        }
    }

    /// The title the ghost card of a lifted pane draws (see
    /// [`PaneDrag`](crate::state::PaneDrag)): the same naming rule a tab's
    /// label uses, but read off the pane itself — a split's tab names its
    /// *focused* pane, and the pane being dragged is often not that one.
    pub fn pane_title(&self, pane_id: u64) -> String {
        let kind = self
            .spaces
            .iter()
            .find_map(|space| space.leaf_kind(pane_id).cloned());
        match kind {
            Some(PaneKind::Chat) => self.pane_subject(pane_id),
            Some(PaneKind::File { path }) => display_path(&path),
            Some(PaneKind::Diff { .. }) => "Changes".to_string(),
            Some(PaneKind::Worker) => self.pane_subject(pane_id),
            _ => display_path(&self.pane_working_path(pane_id)),
        }
    }

    /// Keep every unnamed tab's label honest: it is re-derived from what the tab
    /// holds now, so a terminal tab that moves to another directory renames
    /// itself and an agent tab takes its conversation's subject the moment it
    /// has one. A tab the user renamed is left exactly as they typed it.
    pub fn refresh_space_labels(&mut self) {
        let _ = self.refresh_space_labels_counted();
    }

    /// Derive every unnamed tab's label, writing only the tabs whose label
    /// actually changed. Returns how many labels were written, so the work the
    /// per-frame pass skips is observable in tests.
    pub fn refresh_space_labels_counted(&mut self) -> usize {
        let mut changed = 0;
        for index in 0..self.spaces.len() {
            if self.spaces[index].named {
                continue;
            }
            let label = self.space_label(index);
            if self.spaces[index].name != label {
                self.spaces[index].name = label;
                changed += 1;
            }
        }
        changed
    }

    /// The settings tab: the space index and the leaf id of the **first**
    /// settings leaf in traversal order, wherever it sits in the layout.
    ///
    /// The lookup is by leaf kind, never by name or id: closing the tab and
    /// lifting the pane into another space both change an id, and the tab can
    /// be renamed like any other, so only the kind is stable. A layout that
    /// somehow holds two settings leaves answers with the first and is left
    /// exactly as it is — silently rewriting the user's layout on load would be
    /// the worse failure.
    pub fn settings_pane(&self) -> Option<(usize, u64)> {
        self.spaces
            .iter()
            .enumerate()
            .find_map(|(index, space)| space.settings_leaf().map(|id| (index, id)))
    }

    /// The page the settings tab shows. The page rides in the leaf, so the rail
    /// and the pane cannot drift apart and the page comes back with the pane.
    /// A layout with no settings leaf has no page: `General`.
    pub fn settings_page(&self) -> SettingsCategory {
        match self
            .settings_pane()
            .and_then(|(space, id)| self.spaces[space].leaf_kind(id))
        {
            Some(PaneKind::Settings { page }) => *page,
            _ => SettingsCategory::General,
        }
    }

    /// Point the settings tab's leaf at another page, so the page travels with
    /// the pane. The rail, the keyboard region and the page's focus reset to
    /// that page's first row, exactly as if the rail had been used.
    pub fn settings_set_page(&mut self, page: SettingsCategory) {
        if let Some((space, id)) = self.settings_pane() {
            self.spaces[space].set_leaf_kind(id, PaneKind::Settings { page });
        }
        self.settings.page = page;
        // Choosing a menu page leaves any selected project's individual page:
        // the sidebar selection is the only navigation between them.
        self.settings.open_project = None;
        self.settings.project_name_editing = false;
        self.settings.project_name_focused = false;
        self.settings.project_name_draft.clear();
        self.settings.nav_index = SettingsUiState::nav_index_of(page);
        self.settings.region = crate::ui::settings::SettingsRegion::Rail;
        self.settings.row_index = 0;
        self.settings.focused_field = None;
    }

    /// Open the settings tab, or bring the one that already exists to the
    /// front. At most one is ever created: the lookup is by kind, so pressing
    /// the button again lands on the same tab however it is renamed.
    pub fn open_settings_tab(&mut self, _desktop: Option<&DesktopState>) {
        // 1031: opening Settings is a cached, instant flag flip. Startup already
        // warmed the file/theme/model state, and integration detection runs on
        // its own thread; the open path must not read files or probe CLIs.
        // Settings is exclusive with the full Customizations page: close it and
        // restore the side panel it hid before the sheet draws.
        self.leave_customizations();
        let started = std::time::Instant::now();
        self.current_tab = AppTab::Chat;
        self.settings_overlay_open = true;
        self.settings.region = crate::ui::settings::SettingsRegion::Rail;
        self.settings.focused_field = None;
        eprintln!("[settings-profile] open={:?}", started.elapsed());
    }

    /// Put the keyboard at the settings tab's rail, on its page's row, with no
    /// field holding the caret — the state it opens in.
    fn focus_settings_pane(&mut self) {
        let page = self.settings_page();
        self.settings.page = page;
        self.settings.nav_index = SettingsUiState::nav_index_of(page);
        self.settings.region = crate::ui::settings::SettingsRegion::Rail;
        self.settings.row_index = 0;
        self.settings.focused_field = None;
        self.settings.search_focused = false;
    }

    /// The pane a tab's label follows: the focused leaf of the active tab, and
    /// the first leaf of a tab that is not on screen (a background tab's own
    /// focus is not tracked).
    fn space_focused_pane(&self, index: usize) -> u64 {
        let space = &self.spaces[index];
        if index == self.active_space && space.root.contains_leaf(self.active_pane_id) {
            self.active_pane_id
        } else {
            space.root.first_leaf_id()
        }
    }

    /// The directory a pane runs in, falling back to the window's own when the
    /// pane never got a session (a layout restored or built by hand).
    fn pane_working_path(&self, pane_id: u64) -> String {
        self.pane_sessions
            .get(&pane_id)
            .map(|session| session.path.clone())
            .filter(|path| !path.trim().is_empty())
            .unwrap_or_else(|| self.composer_path.clone())
    }

    /// The subject a pane's conversation carries: the title the conversation was
    /// created with, or the placeholder while it has none — [`NEW_CLOUD_AGENT_TITLE`]
    /// for a pane on a worker, [`NEW_AGENT_TAB_LABEL`] for a local one. A
    /// conversation nobody named is titled [`NEW_CONVERSATION_TITLE`], which is a
    /// placeholder rather than a subject.
    pub(crate) fn pane_subject(&self, pane_id: u64) -> String {
        let subject = self
            .pane_conversation_id(pane_id)
            .and_then(|id| self.conversations.iter().find(|c| c.id == id))
            .map(|c| c.name.trim().to_string())
            .unwrap_or_default();
        if subject.is_empty() || subject == NEW_CONVERSATION_TITLE {
            // A pane that runs on a worker is a cloud agent: its placeholder
            // says so, where a local pane keeps the native agent's label.
            if self.pane_workers.contains_key(&pane_id) {
                NEW_CLOUD_AGENT_TITLE.to_string()
            } else {
                NEW_AGENT_TAB_LABEL.to_string()
            }
        } else {
            subject
        }
    }

    /// Move the active space `delta` tabs along the strip (Ctrl+Tab /
    /// Ctrl+Shift+Tab), wrapping at both ends: the last tab's next tab is the
    /// first, the first tab's previous is the last. One tab has nowhere to go,
    /// so nothing is touched — the layout is not rewritten for a switch that
    /// did not happen.
    ///
    /// The keyboard lands on the target tab's first leaf, the pane
    /// `on_select_space` focuses — or on the settings rail when that leaf is the
    /// settings pane, whose body would otherwise keep the keys the switch just
    /// took. Returns whether the active space moved.
    pub fn switch_space(&mut self, delta: i32) -> bool {
        let len = self.spaces.len();
        if len <= 1 {
            return false;
        }
        let target = (self.active_space as i32 + delta).rem_euclid(len as i32) as usize;
        if target == self.active_space {
            return false;
        }
        self.active_space = target;
        // A menu opened over the previous tab's settings page has no page to
        // hang from on this one.
        self.spaces[target].recompute_layout();
        self.active_pane_id = self.spaces[target].root.first_leaf_id();
        if matches!(
            self.spaces[target].leaf_kind(self.active_pane_id),
            Some(PaneKind::Settings { .. })
        ) {
            self.focus_settings_pane();
        }
        true
    }

    /// Select a layout for the space at `index` and persist it. Returns whether
    /// a space was found; a no-op when it already has that layout still saves,
    /// because the caller's action is the explicit choice.
    pub fn set_space_layout(
        &mut self,
        index: usize,
        layout: LayoutKind,
        desktop: Option<&DesktopState>,
    ) -> bool {
        let Some(space) = self.spaces.get_mut(index) else {
            return false;
        };
        space.set_layout(layout);
        if self.active_space == index {
            self.floating_drag.borrow_mut().take();
        }
        if let Some(desktop) = desktop {
            self.save_panes(desktop);
        }
        true
    }

    /// Cycle the active space through BSP → master-stack → floating →
    /// carousel, the gesture Cmd+Shift+L and the palette entry run.
    pub fn cycle_space_layout(&mut self, desktop: Option<&DesktopState>) -> LayoutKind {
        let index = self.active_space;
        let Some(space) = self.spaces.get(index) else {
            return LayoutKind::Bsp;
        };
        let next = space.layout.cycle();
        self.set_space_layout(index, next, desktop);
        next
    }

    /// Read the saved hosts from `~/.goble/hosts.toml`. The picker calls this
    /// when it opens, so an edit to the file is seen without a restart; a
    /// missing file (or no home) yields an empty list rather than an error the
    /// picker would have nothing to say about.
    pub fn reload_saved_hosts(&mut self) {
        self.ssh_host_entries = goble_core::app_home::GobleHome::locate()
            .ok()
            .and_then(|home| goble_core::hosts::HostsFile::load(&home.hosts_path()).ok())
            .map(|file| file.valid_hosts())
            .unwrap_or_default();
    }

    /// Bind `pane_id` to `session`, remembering `host_name` when the pane was
    /// opened from a saved host. The registry is the one place the chip and the
    /// shell route read, so the binding is written there too.
    pub fn bind_ssh_pane(
        &mut self,
        pane_id: u64,
        host_name: Option<String>,
        session: goble_core::ssh_command::SshSession,
    ) {
        self.terminal
            .borrow_mut()
            .set_ssh_session(pane_id, Some(session.clone()));
        // A live session answers the offer: a pane that reconnected by typing
        // its own `ssh` line is not asked about the host it left.
        if self
            .ssh_reconnect_prompt
            .as_ref()
            .is_some_and(|(pane, _)| *pane == pane_id)
        {
            self.ssh_reconnect_prompt = None;
        }
        self.pane_ssh.insert(
            pane_id,
            SshPaneBinding {
                host_name,
                session: Some(session),
                reconnect: None,
            },
        );
    }

    /// Note that the pane's SSH session ended. A pane opened from a saved host
    /// keeps the host's name as the reconnect offer; a typed, anonymous session
    /// leaves nothing behind.
    pub fn note_ssh_ended(&mut self, pane_id: u64) -> Option<String> {
        self.terminal.borrow_mut().set_ssh_session(pane_id, None);
        let binding = self.pane_ssh.get_mut(&pane_id)?;
        binding.session = None;
        let reconnect = binding.host_name.clone();
        binding.reconnect = reconnect.clone();
        if reconnect.is_none() {
            self.pane_ssh.remove(&pane_id);
        }
        reconnect
    }

    /// Read a line the user submitted at a shell's own prompt for where it
    /// leaves that shell: an interactive `ssh` line binds the pane to the host
    /// it names, and `exit` returns it to the local shell — and offers a saved
    /// host again. A line typed in the grid and one typed at the rich input bar
    /// both land here, so the chip and the reconnect offer do not depend on
    /// which surface the key went through.
    pub fn note_shell_line(&mut self, pane_id: u64, line: &str) {
        if self.pane_is_viewer(pane_id) {
            return;
        }
        if let Some(target) = goble_core::ssh_command::parse_ssh_command(line) {
            let hosts = self.ssh_hosts_for_command();
            let session = target.resolve(hosts.as_ref(), &goble_core::ssh_hosts::current_user());
            self.bind_ssh_pane(pane_id, None, session);
        } else if goble_core::ssh_command::returns_to_local_shell(line) {
            if let Some(host) = self.note_ssh_ended(pane_id) {
                self.ssh_reconnect_prompt = Some((pane_id, host));
            }
        }
    }

    /// The saved hosts file as the picker and the Connections page read it.
    pub fn saved_hosts(&self) -> &[HostEntry] {
        &self.ssh_host_entries
    }

    /// Move the space at `from` to index `to`, keeping the active space the
    /// same pane tree wherever it lands. The active pane id is unchanged (it
    /// points into the active space, whose identity does not change).
    pub fn reorder_space(&mut self, from: usize, to: usize) {
        let len = self.spaces.len();
        if from == to || from >= len || to >= len {
            return;
        }
        let space = self.spaces.remove(from);
        self.spaces.insert(to, space);
        if self.active_space == from {
            self.active_space = to;
        } else if self.active_space < from && self.active_space >= to {
            self.active_space += 1;
        } else if self.active_space > from && self.active_space <= to {
            self.active_space -= 1;
        }
    }
}

impl UiState {
    /// The conversation titles of panes that currently have running work, in
    /// pane order, excluding `exclude` (the pane already in front of the user).
    /// The macOS menu-bar item lists exactly these.
    pub fn running_agent_titles(&self, exclude: u64) -> Vec<String> {
        let mut titles = Vec::new();
        for space in &self.spaces {
            let mut ids = Vec::new();
            collect_leaf_pane_ids(&space.root, &mut ids);
            for id in ids {
                if id == exclude {
                    continue;
                }
                if !self.running_work_items(id).is_empty() {
                    titles.push(self.pane_title(id));
                }
            }
        }
        titles
    }
}


#[cfg(test)]
mod restore_migration_tests {
    use super::*;
    use goble_core::store::Store;
    use goble_desktop_service::{DesktopState, ThreadStore};
    use std::sync::Arc;

    fn desktop() -> (Arc<DesktopState>, tempfile::TempDir) {
        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        );
        (desktop, dir)
    }

    /// A layout saved before the main terminal pane was removed: a space whose
    /// only pane is `"Terminal"`, plus a normal chat workspace beside it.
    fn legacy_panes_json(legacy_chat: &str, kept_chat: &str) -> String {
        serde_json::json!({
            "spaces": [
                {
                    "name": "Kept workspace",
                    "named": true,
                    "root": {
                        "Leaf": { "id": 2, "kind": "Chat" }
                    },
                    "medium": "local",
                    "color": null,
                    "layout": "bsp",
                    "floating": []
                },
                {
                    "name": "",
                    "named": false,
                    "root": {
                        "Leaf": { "id": 1, "kind": "Terminal" }
                    },
                    "medium": "local",
                    "color": null,
                    "layout": "bsp",
                    "floating": []
                }
            ],
            "active_space": 1,
            "active_pane_id": 1,
            "pane_sessions": {
                "1": {
                    "conversation_id": legacy_chat,
                    "draft": "",
                    "path": "/home/preview",
                    "daemon_session_id": ""
                },
                "2": {
                    "conversation_id": kept_chat,
                    "draft": "",
                    "path": "/home/preview/kept",
                    "daemon_session_id": ""
                }
            },
            "pane_ssh": {},
            "side_split_ratio": 0.5
        })
        .to_string()
    }

    #[test]
    fn a_legacy_terminal_only_pane_restores_as_an_agent_view_and_keeps_the_rest() {
        let (desktop, _dir) = desktop();
        let legacy = desktop
            .create_chat("Legacy terminal conversation", None, None)
            .expect("create legacy chat");
        desktop
            .add_chat_message(&legacy, "user", "Keep this thread alive")
            .expect("seed user row");
        desktop
            .add_chat_message(&legacy, "assistant", "It survives the migration.")
            .expect("seed assistant row");
        let kept = desktop
            .create_chat("Kept workspace conversation", None, None)
            .expect("create kept chat");
        desktop
            .add_chat_message(&kept, "assistant", "Untouched.")
            .expect("seed kept row");
        desktop
            .set_ui_panes(&legacy_panes_json(&legacy, &kept))
            .expect("persist legacy layout");

        let state = UiState::from_desktop(&desktop);
        assert_eq!(state.spaces.len(), 2, "the rest of the workspace stays");
        assert_eq!(
            state.spaces[0].leaf_kind(2),
            Some(&PaneKind::Chat),
            "the normal chat pane is untouched"
        );
        assert_eq!(
            state.spaces[1].leaf_kind(1),
            Some(&PaneKind::Chat),
            "the removed terminal leaf migrates to the agent chat view"
        );
        assert_eq!(state.active_space, 1);
        assert_eq!(state.active_pane_id, 1);
        assert_eq!(
            state.pane_conversation_id(1).as_deref(),
            Some(legacy.as_str()),
            "the migrated pane keeps its conversation"
        );
        assert_eq!(
            state
                .pane_runtime
                .get(&1)
                .map(|runtime| runtime.messages.len())
                .unwrap_or(0),
            2,
            "its transcript opens instead of an empty pane"
        );
        assert_eq!(
            state.pane_conversation_id(2).as_deref(),
            Some(kept.as_str()),
            "the rest of the workspace keeps its conversation"
        );
        assert!(
            !state.has_open_terminal(),
            "no main-work-area terminal session is resurrected"
        );
    }

    #[test]
    fn a_legacy_terminal_pane_with_no_conversation_gets_the_home_agent_view() {
        let (desktop, _dir) = desktop();
        let json = serde_json::json!({
            "spaces": [{
                "name": "",
                "named": false,
                "root": { "Leaf": { "id": 1, "kind": "Terminal" } },
                "medium": "local",
                "color": null,
                "layout": "bsp",
                "floating": []
            }],
            "active_space": 0,
            "active_pane_id": 1,
            "pane_sessions": {
                "1": {
                    "conversation_id": "",
                    "draft": "",
                    "path": "",
                    "daemon_session_id": ""
                }
            },
            "pane_ssh": {},
            "side_split_ratio": 0.5
        })
        .to_string();
        desktop.set_ui_panes(&json).expect("persist legacy layout");

        let state = UiState::from_desktop(&desktop);
        assert_eq!(state.spaces.len(), 1);
        assert_eq!(
            state.spaces[0].leaf_kind(1),
            Some(&PaneKind::Chat),
            "the persisted terminal-only space opens as chat, not a terminal"
        );
        let conversation = state
            .pane_conversation_id(1)
            .expect("the restored pane has a conversation");
        assert!(!conversation.is_empty(), "a fresh conversation is bound");
        assert_eq!(
            state.pane_sessions.get(&1).map(|s| s.path.as_str()),
            Some(home_workspace_path().as_str()),
            "an empty path falls back to the home workspace"
        );
        assert!(
            !state.has_open_terminal(),
            "no main terminal session is started for the migrated pane"
        );
    }
}
