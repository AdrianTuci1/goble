/// 360: the first real launch starts with the sidebar closed; later launches
/// respect the persisted preference. Test fixtures default open so existing
/// layout assertions keep their historical shape.
fn initial_sidebar_visible(desktop: &DesktopState) -> bool {
    #[cfg(test)]
    {
        let _ = desktop;
        true
    }
    #[cfg(not(test))]
    {
        desktop.get_ui_sidebar_visible().unwrap_or(false)
    }
}

use super::session::is_unnamed_harness_title;
use super::title::deterministic_subject;
use super::*;

impl UiState {
    /// Keep the side panel's tab list and selection usable. The list is never
    /// empty — closing the last tab brings Overview back — and an active index
    /// left out of range (a test fixture, a stale layout) falls back to the
    /// first tab instead of drawing nothing.
    pub fn ensure_side_tabs(&mut self) {
        // One tab per kind, always: a stale state can carry duplicates (four
        // Terminal tabs for one terminal). The active KIND survives.
        let active_kind = self
            .side_tabs
            .get(self.active_side_tab)
            .copied()
            .unwrap_or(super::SideTabKind::Overview);
        let had_browser = self.side_tabs.contains(&super::SideTabKind::Browser);
        let mut seen: Vec<super::SideTabKind> = Vec::new();
        self.side_tabs.retain(|kind| {
            if seen.contains(kind) {
                false
            } else {
                seen.push(*kind);
                true
            }
        });
        if had_browser && !self.side_tabs.contains(&super::SideTabKind::Browser) {
            self.browser_close_requested.set(true);
        }
        if self.side_tabs.is_empty() {
            self.side_tabs.push(super::SideTabKind::Overview);
        }
        self.active_side_tab = self
            .side_tabs
            .iter()
            .position(|kind| *kind == active_kind)
            .unwrap_or(0);
        self.prune_preview_tabs();
    }

    /// Whether at least one terminal is open: a live shell session. The
    /// side-panel `Terminal` tab is driven by this, so opening a terminal adds
    /// the tab and closing the last one removes it, whatever path performed the
    /// open or close. Main-work-area terminal panes are gone; the side-panel
    /// Terminal tab is the only terminal surface.
    pub fn has_open_terminal(&self) -> bool {
        !self.terminal.borrow().sessions.is_empty()
    }

    /// Keep the side-panel strip in step with the live terminals. Opening a
    /// terminal appends the panel's `Terminal` tab without stealing the
    /// current selection; closing the last terminal closes that tab (and its
    /// neighbour takes over). The same tab is the only terminal surface: there
    /// is no separate general-topbar chip.
    ///
    /// The strip is a direct function of the live terminals, not a history:
    /// a stale tab from a saved panel, a test fixture or a shell that has
    /// already started is kept only while [`Self::has_open_terminal`] is true.
    pub fn sync_terminal_side_tab(&mut self) {
        let open = self.has_open_terminal();
        if self.side_tabs.is_empty() {
            self.side_tabs.push(super::SideTabKind::Overview);
            self.active_side_tab = 0;
        }
        if open {
            if !self.side_tabs.contains(&super::SideTabKind::Terminal) {
                self.side_tabs.push(super::SideTabKind::Terminal);
            }
        } else if let Some(index) = self
            .side_tabs
            .iter()
            .position(|kind| *kind == super::SideTabKind::Terminal)
        {
            self.close_side_tab(index);
        }
        // Closing the last tab leaves the list empty; the panel always draws a
        // surface, so restore Overview before the snapshot reads the strip.
        self.ensure_side_tabs();
    }

    /// The pane id the side panel's Terminal tab is attached to.
    ///
    /// The side terminal owns a reserved id outside the workspace pane tree,
    /// so it never shares a session key with a chat pane or its agent shell.
    /// It is the only interactive terminal surface.
    pub fn side_terminal_pane_id(&self) -> u64 {
        super::SIDE_TERMINAL_PANE_ID
    }

    /// Attach the side panel's Terminal tab to its one terminal, starting one
    /// only when the app has no live session at all. Re-opening or focusing
    /// the tab calls this and therefore never spawns a second shell.
    pub fn ensure_side_terminal(&mut self) -> u64 {
        let pane_id = self.side_terminal_pane_id();
        self.side_terminal_pane = Some(pane_id);
        // The side terminal follows the active pane's directory as its start
        // cwd, but owns no workspace pane session state of its own.
        let active = self.active_pane_id;
        let cwd = self
            .pane_sessions
            .get(&pane_id)
            .map(|session| session.path.clone())
            .filter(|path| !path.trim().is_empty())
            .or_else(|| {
                self.pane_sessions
                    .get(&active)
                    .map(|session| session.path.clone())
                    .filter(|path| !path.trim().is_empty())
            })
            .unwrap_or_else(|| self.composer_path.clone());
        self.terminal.borrow_mut().ensure_session(pane_id, &cwd);
        pane_id
    }

    /// Every terminal the panel's rail lists: the panel's one attached
    /// terminal. With the main-work-area terminal panel removed there is no
    /// terminal leaf to list beside it, so the rail always names exactly one
    /// side-panel shell.
    pub fn side_terminal_ids(&self) -> Vec<u64> {
        vec![self.side_terminal_pane_id()]
    }

    /// Point the Terminal tab at its one terminal without moving the pane
    /// tree. The side terminal always keeps its reserved id, so selecting it
    /// never attaches to (or kills) a workspace pane's shell.
    pub fn select_side_terminal(&mut self, _pane_id: u64) {
        self.side_terminal_pane = Some(self.side_terminal_pane_id());
        self.ensure_side_terminal();
    }

    /// Show `task_id`'s output in the side panel's Background Task Output
    /// tab. Opening the same task twice focuses the existing tab instead of
    /// stacking a duplicate; the panel is brought forward when collapsed.
    /// Background tasks live in the side panel and its tabs only, never as a
    /// chip beside the main conversation title.
    pub fn open_side_task_output(&mut self, task_id: String) {
        self.side_task_output = Some(task_id);
        self.add_side_tab(SideTabKind::TaskOutput);
        self.right_sidebar_open = true;
        self.start_side_panel_animation();
    }

    /// The tab the side panel is showing. Overview is the fallback, so the
    /// panel has a surface even before the first [`Self::ensure_side_tabs`].
    pub fn active_side_tab_kind(&self) -> SideTabKind {
        self.side_tabs
            .get(self.active_side_tab)
            .copied()
            .unwrap_or(SideTabKind::Overview)
    }

    /// Y/848: open `path` in the side panel's file tab. No pane is split or
    /// retargeted: the tab reads the file under `SIDE_FILE_PANE_ID`, with the
    /// workspace tree beside it. A file opened from inside the hover file tab
    /// stays in that tab instead of adding a second Files tab.
    pub fn open_file_side(&mut self, path: String) {
        // Opening a file is side-panel navigation, never the full-window
        // transcript photo overlay: close a lingering transcript lightbox so
        // it cannot keep controlling the frame.
        self.close_transcript_photo_preview();
        // A photo or video is its own native preview tab, not a text read. The
        // Files tree and every file row route through here, so this one check
        // covers them all.
        if self.open_media_preview(path.clone()) {
            return;
        }
        let keep_file_tab = self.active_side_tab_kind() == super::SideTabKind::FileTab;
        // 938: a different file opens at its first line; the same one keeps its
        // place. The side panel shows every file in this one viewport, so a
        // change of path is what resets it.
        if self.side_file.as_deref() != Some(path.as_str()) {
            self.reset_file_scroll(super::SIDE_FILE_PANE_ID);
        }
        self.last_opened_file = Some(path.clone());
        self.side_files_show_explorer = false;
        self.side_file = Some(path.clone());
        // A Markdown document reopens in the mode the user last chose for it;
        // every other file has only the source view.
        self.side_file_formatted = self.remembered_markdown_preview(&path);
        self.side_file_tree_open = true;
        self.file_spotlight_open = false;
        if keep_file_tab {
            self.side_file_tab = Some(path);
            self.active_side_tab = self
                .side_tabs
                .iter()
                .position(|tab| *tab == super::SideTabKind::FileTab)
                .unwrap_or(self.active_side_tab);
        } else {
            self.add_side_tab(super::SideTabKind::Files);
        }
        self.right_sidebar_open = true;
    }

    /// JI 2018-2021: open a skill's `SKILL.md` from the Customizations skill
    /// list in the side panel's formatted document view. A user skill under
    /// `~/.goble/skills/<name>/SKILL.md` wins over the bundled copy in
    /// `~/.goble/bundled/skills/<name>/SKILL.md`; a bundled skill is
    /// materialized on demand so the viewer always reads a real file.
    pub fn open_skill_document(&mut self, name: String) {
        let name = name.trim().trim_start_matches('/').trim();
        if name.is_empty() || name.contains(['/', '\\']) || name == "." || name == ".." {
            return;
        }
        let Ok(home) = goble_core::app_home::GobleHome::locate() else {
            return;
        };
        let mut path = None;
        for root in home.skill_roots() {
            let candidate = root.join(name).join("SKILL.md");
            if candidate.is_file() {
                path = Some(candidate);
                break;
            }
        }
        if path.is_none() && goble_core::bundled_skills::get(name).is_some() {
            let bundled = home.bundled_skills_dir();
            if goble_core::bundled_skills::materialize(&bundled).is_ok() {
                let candidate = bundled.join(name).join("SKILL.md");
                if candidate.is_file() {
                    path = Some(candidate);
                }
            }
        }
        let Some(path) = path else {
            return;
        };
        self.leave_content_pages();
        self.open_file_side(path.to_string_lossy().into_owned());
    }

    /// 1611: open a file the transcript links to in its own File tab.
    ///
    /// The generic Files tab belongs to the explicit Open File/Overview
    /// navigation, so a click in chat closes it for this navigation instead
    /// of leaving a "Files" chip beside the file. The tab that opens is the
    /// ordinary file tab — its own name, typed icon, path row, close control,
    /// context menu and viewer — so the second file from chat updates that
    /// same tab with the new file.
    pub fn open_file_from_chat(&mut self, path: String) {
        let (file_path, position) =
            goble_ui::elements::chat_content::split_file_position(&path);
        let file_path = file_path.to_string();
        // Every chat mention/markdown image/tool row route is a side-panel
        // open. Clear any open user-photo lightbox first so a mention opened
        // through a non-click route never leaves the overlay on top.
        self.close_transcript_photo_preview();
        if let Some(index) = self
            .side_tabs
            .iter()
            .position(|tab| *tab == super::SideTabKind::Files)
        {
            self.close_side_tab(index);
        }
        let is_media = super::PreviewKind::from_path(&file_path).is_some();
        self.open_file_tab(file_path);
        if let Some(position) = position {
            // A mention's `:line` opens the file scrolled to that line. The
            // scroll state stores the target until the file body is measured,
            // then clamps it to the real scroll range. Media opens its native
            // preview tab, where a text line position is irrelevant.
            if !is_media {
                self.reset_file_scroll(super::SIDE_FILE_PANE_ID);
                if let Some(scroll) = self.file_scroll.get(&super::SIDE_FILE_PANE_ID) {
                    let line = position.line.max(1) as f32;
                    scroll
                        .borrow_mut()
                        .scroll_to((line - 1.0) * crate::ui::file_view::LINE_BOX);
                }
            }
        }
    }

    /// Dismiss every pane's full-window transcript photo preview, if any.
    ///
    /// The enlarged lightbox belongs only to a clicked user-attached photo
    /// tile. Any file mention, markdown image, file row or tree navigation
    /// opens in the side panel and must not leave the overlay controlling the
    /// window.
    pub fn close_transcript_photo_preview(&mut self) {
        for controls in self.pane_controls.values() {
            let mut preview = controls.photo_preview.borrow_mut();
            if preview.is_some() {
                *preview = None;
            }
        }
    }

    /// Open a Markdown artifact in the side panel's file tab, rendered as
    /// formatted Markdown rather than the ordinary text editor. The tab still
    /// names the real file, so every other file control keeps working.
    pub fn open_artifact(&mut self, path: String) {
        if self.side_file_tab.as_deref() != Some(path.as_str()) {
            self.reset_file_scroll(super::SIDE_FILE_PANE_ID);
        }
        self.last_opened_file = Some(path.clone());
        self.side_files_show_explorer = false;
        self.side_file = Some(path.clone());
        self.side_file_tab = Some(path.clone());
        self.side_file_formatted = true;
        self.markdown_preview_modes.insert(path, true);
        self.side_file_tree_open = true;
        self.file_spotlight_open = false;
        self.add_side_tab(super::SideTabKind::FileTab);
        self.right_sidebar_open = true;
    }

    /// 849: the side panel's "Open File" action opens the recent-file
    /// spotlight, not a tree-only Files surface.
    pub fn open_files_tab(&mut self) {
        self.open_file_spotlight();
    }

    /// The Files tab always opens onto the file the user last touched or the
    /// file the active pane shows, so it is never an empty placeholder when a
    /// file exists to show.
    fn hydrate_side_file(&mut self) {
        if self.side_file.is_some() {
            return;
        }
        if let Some(path) = self.last_opened_file.clone() {
            self.reset_file_scroll(super::SIDE_FILE_PANE_ID);
            self.side_file = Some(path);
            return;
        }
        let active = self.active_pane_id;
        let pane_file = self
            .spaces
            .get(self.active_space)
            .and_then(|space| space.leaf_kind(active))
            .and_then(|kind| match kind {
                crate::state::PaneKind::File { path } => Some(path.clone()),
                _ => None,
            });
        if let Some(path) = pane_file {
            self.reset_file_scroll(super::SIDE_FILE_PANE_ID);
            self.side_file = Some(path);
        }
    }

    /// The eased width fraction the side panel is drawn at: `0` closed, `1`
    /// fully open, and a value in between while an opening/closing transition
    /// is running. With no transition it simply follows the open flag, so a
    /// state set directly (a restore, a test, a preview) draws its final width
    /// on the first frame.
    /// 832: the sidebar's eased width fraction (`1` expanded, `0` retracted).
    /// A direct restore/test set draws its final width on the first frame.
    pub fn sidebar_fraction(&self) -> f32 {
        match &self.sidebar_anim {
            Some(animation) => animation
                .fraction_at(std::time::Instant::now())
                .clamp(0.0, 1.0),
            None if self.sidebar_visible => 1.0,
            None => 0.0,
        }
    }

    /// Start the sidebar transition toward its current visibility. The sheet's
    /// left inset is derived from the same fraction, so the content and the
    /// side panel move with the column.
    pub fn start_sidebar_animation(&mut self) {
        let from = self.sidebar_fraction();
        self.start_sidebar_animation_from(from);
    }

    /// Start from a fraction captured before a toggle changed `sidebar_visible`,
    /// so a collapse always has the previous width as its starting point.
    pub fn start_sidebar_animation_from(&mut self, from: f32) {
        let to = if self.sidebar_visible { 1.0 } else { 0.0 };
        if (from - to).abs() < 0.0001 {
            self.sidebar_anim = None;
            return;
        }
        self.sidebar_anim = Some(super::SidePanelAnimation {
            started: std::time::Instant::now(),
            from,
            to,
        });
    }

    pub fn advance_sidebar_animation(&mut self) {
        let Some(animation) = self.sidebar_anim else {
            return;
        };
        if std::time::Instant::now().saturating_duration_since(animation.started)
            >= super::SIDE_PANEL_ANIMATION
        {
            self.sidebar_anim = None;
        }
    }

    pub fn sidebar_animating(&self) -> bool {
        self.sidebar_anim.is_some()
    }

    pub fn side_panel_fraction(&self) -> f32 {
        match &self.side_panel_anim {
            Some(animation) => animation
                .fraction_at(std::time::Instant::now())
                .clamp(0.0, 1.0),
            None if self.right_sidebar_open => 1.0,
            None => 0.0,
        }
    }

    /// Start the side panel's width transition toward its current open flag.
    /// Called by the toggle and by the paths that open the panel from a pane
    /// action, after they have set `right_sidebar_open`.
    pub fn start_side_panel_animation(&mut self) {
        let from = self.side_panel_fraction();
        let to = if self.right_sidebar_open { 1.0 } else { 0.0 };
        if (from - to).abs() < 0.0001 {
            self.side_panel_anim = None;
            return;
        }
        self.side_panel_anim = Some(super::SidePanelAnimation {
            started: std::time::Instant::now(),
            from,
            to,
        });
    }

    /// Run the frame clock's part of the transition: once its duration has
    /// elapsed the animation is retired, so the idle window stops asking for
    /// frames. The width itself is read through [`Self::side_panel_fraction`],
    /// which takes the elapsed time at the frame that paints it.
    pub fn advance_side_panel_animation(&mut self) {
        let Some(animation) = self.side_panel_anim else {
            return;
        };
        let now = std::time::Instant::now();
        if now.saturating_duration_since(animation.started) >= super::SIDE_PANEL_ANIMATION {
            self.side_panel_anim = None;
        }
    }

    /// Whether the side panel is mid-transition and the frame clock should
    /// keep running.
    pub fn side_panel_animating(&self) -> bool {
        self.side_panel_anim.is_some()
    }

    /// The side panel was opened: keep the tabs and land on the one that was
    /// active. The Overview surface is the body's home when there is no tab,
    /// but it is not a chip and opening the panel must not add one.
    pub fn open_side_panel(&mut self) {
        if self.side_tabs.is_empty() {
            self.active_side_tab = 0;
            self.prune_preview_tabs();
            return;
        }
        self.active_side_tab = self.active_side_tab.min(self.side_tabs.len() - 1);
    }

    /// Make the tab at `index` the panel's surface. An index outside the strip
    /// is ignored rather than selecting a tab that is not there.
    pub fn select_side_tab(&mut self, index: usize) {
        if index < self.side_tabs.len() {
            let was_agent = self.active_side_tab_kind() == super::SideTabKind::Agent;
            if self.side_tabs[index] == super::SideTabKind::Files {
                self.hydrate_side_file();
            }
            self.active_side_tab = index;
            match self.active_side_tab_kind() {
                super::SideTabKind::Agent => {
                    // Opening the Side Question tab is the gesture that types
                    // into it: focus its composer and release the main editor.
                    self.side_composer_focused = true;
                    self.composer_focused = false;
                }
                _ if was_agent => self.side_composer_focused = false,
                _ => {}
            }
        }
    }

    /// Add a tab kind, or show it when it is already in the strip: one tab per
    /// kind, so the "+" menu never stacks duplicates of the same pane view.
    pub fn add_side_tab(&mut self, kind: SideTabKind) {
        let was_agent = self.active_side_tab_kind() == SideTabKind::Agent;
        let new_browser =
            kind == SideTabKind::Browser && !self.side_tabs.contains(&SideTabKind::Browser);
        if kind == SideTabKind::Browser && self.browser_url.borrow().trim().is_empty() {
            *self.browser_url.borrow_mut() = "https://www.google.com/".to_string();
        }
        if new_browser {
            // 1015/1017: a newly opened Browser starts with no title or icon.
            // The page's own handlers fill both in once it loads.
            let url = self.browser_url.borrow().clone();
            self.browser_meta.borrow_mut().start_page(&url);
            // Settings → Browser clears this live list; opening a page records
            // it, and the frame snapshot records later commits from the
            // WebView's shared page record.
            self.settings.record_browser_visit(&url);
        }
        if kind == SideTabKind::Files {
            self.hydrate_side_file();
        }
        *self.side_tab_add_menu_open.borrow_mut() = false;
        if kind != SideTabKind::NewTab {
            if let Some(index) = self
                .side_tabs
                .iter()
                .position(|tab| *tab == SideTabKind::NewTab)
            {
                if index == self.active_side_tab {
                    self.side_tabs[index] = kind;
                    if kind == SideTabKind::Agent {
                        self.side_composer_focused = true;
                        self.composer_focused = false;
                    }
                    return;
                }
            }
        }
        match self.side_tabs.iter().position(|tab| *tab == kind) {
            Some(index) => self.active_side_tab = index,
            None => {
                self.side_tabs.push(kind);
                self.active_side_tab = self.side_tabs.len() - 1;
            }
        }
        if self.active_side_tab_kind() == SideTabKind::Agent {
            self.side_composer_focused = true;
            self.composer_focused = false;
        } else if was_agent {
            self.side_composer_focused = false;
        }
    }

    /// 297: move a tab, keeping the active tab selected.
    pub fn reorder_side_tab(&mut self, from: usize, to: usize) {
        if from >= self.side_tabs.len() || to >= self.side_tabs.len() || from == to {
            return;
        }
        let active = self.side_tabs.get(self.active_side_tab).copied();
        let tab = self.side_tabs.remove(from);
        self.side_tabs.insert(to, tab);
        if let Some(active) = active {
            self.active_side_tab = self
                .side_tabs
                .iter()
                .position(|tab| *tab == active)
                .unwrap_or(0);
        }
    }

    /// Terminate the terminal the side panel's Terminal tab shows. Only the
    /// side terminal's own reserved session is killed: the active chat pane's
    /// agent shell (and every workspace pane) is untouched. Returns the pane
    /// id of the side terminal that was closed.
    fn close_side_terminal_pane(&mut self) -> u64 {
        let pane_id = self.side_terminal_pane_id();
        self.terminal.borrow_mut().kill_pane(pane_id);
        if self.side_terminal_pane == Some(pane_id) {
            self.side_terminal_pane = None;
        }
        pane_id
    }

    /// Close the tab at `index`. Closing the Terminal tab terminates the
    /// terminal session it shows: when another terminal is still live the tab
    /// stays and reattaches to the surviving terminal, and when it was the last
    /// terminal the tab closes like any other tab. Closing the active tab
    /// selects its neighbour — the next one when there is one, the previous one
    /// otherwise — and closing the last tab brings Overview back, so the panel
    /// always has a surface.
    pub fn close_side_tab(&mut self, index: usize) {
        let Some(kind) = self.side_tabs.get(index).copied() else {
            return;
        };
        let was_agent = self.active_side_tab_kind() == SideTabKind::Agent;
        if kind == super::SideTabKind::Terminal {
            self.close_side_terminal_pane();
            if self.has_open_terminal() {
                // The Terminal tab is an invariant of live terminals: another
                // shell still owns it, and the next frame attaches the tab to
                // it through `side_terminal_pane_id`.
                self.ensure_side_tabs();
                return;
            }
        }
        let removed = self.side_tabs.remove(index);
        if removed == super::SideTabKind::SubAgent {
            self.side_sub_agent_view = None;
        }
        if removed == super::SideTabKind::Browser {
            // Closing the Browser tab must actually destroy the native WebView,
            // not only hide it behind the next surface.
            self.browser_close_requested.set(true);
        }
        if self.side_tabs.is_empty() {
            self.active_side_tab = 0;
            self.prune_preview_tabs();
            if was_agent {
                self.side_composer_focused = false;
            }
            return;
        }
        if index < self.active_side_tab {
            self.active_side_tab -= 1;
        } else if index == self.active_side_tab {
            self.active_side_tab = index.min(self.side_tabs.len() - 1);
        }
        self.prune_preview_tabs();
        if was_agent && self.active_side_tab_kind() != SideTabKind::Agent {
            self.side_composer_focused = false;
        }
    }

    /// Move the selection by `step` tabs, wrapping at both ends. A horizontal
    /// swipe on the panel sends one step per completed gesture, so a swipe past
    /// the last tab returns to the first.
    pub fn cycle_side_tab(&mut self, step: i32) {
        self.ensure_side_tabs();
        let len = self.side_tabs.len();
        if len <= 1 || step == 0 {
            return;
        }
        let was_agent = self.active_side_tab_kind() == SideTabKind::Agent;
        self.active_side_tab = (self.active_side_tab as i32 + step).rem_euclid(len as i32) as usize;
        if self.active_side_tab_kind() == SideTabKind::Agent {
            self.side_composer_focused = true;
            self.composer_focused = false;
        } else if was_agent {
            self.side_composer_focused = false;
        }
    }

    /// Take the search the worker has finished, when it answered the newest
    /// query. Called once per frame, so a result appears as soon as the walk
    /// behind it lands — whichever pane's directory the user has moved to.
    pub fn take_global_search_result(&mut self) {
        self.take_global_search_result_at(std::time::Instant::now());
    }

    /// Take the search answer for the newest query, after letting a query that
    /// has rested past its debounce start its walk. The frame loop calls the
    /// clock-driven form every frame; tests drive it with an explicit time.
    pub fn take_global_search_result_at(&mut self, now: std::time::Instant) {
        self.advance_global_search_at(now);
        let Some(outcome) = self.global_search_worker.take() else {
            return;
        };
        self.global_search_rows = outcome.rows;
        self.global_search_error = outcome.error;
        self.global_search_searched = true;
    }

    /// Start the pending query's walk once its quiet period has passed.
    pub fn advance_global_search_at(&mut self, now: std::time::Instant) {
        let Some((root, query)) = self.global_search_debounce.take_due(now) else {
            return;
        };
        if self.global_search_query == query && !query.trim().is_empty() {
            self.global_search_worker.search(&root, &query);
        }
    }

    /// Whether the global search debounce or the worker still has work in
    /// flight, so the frame clock keeps running until its answer lands.
    pub fn global_search_pending(&self) -> bool {
        self.global_search_debounce.is_pending()
    }

    /// Start from real backend data. Falls back to an empty state when the
    /// store has no conversations yet; the sidebar shows an empty list until
    /// the user creates the first chat.
    pub fn from_desktop(desktop: &DesktopState) -> Self {
        let read_conversations: std::collections::HashSet<String> = desktop
            .get_ui_read_chats()
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default();
        let mut state = Self {
            current_tab: AppTab::Chat,
            selected_id: None,
            read_conversations,
            nav_back: Vec::new(),
            nav_forward: Vec::new(),
            nav_navigating: false,
            conversations: Vec::new(),
            search_query: String::new(),
            search_focused: false,
            sidebar_search_caret: Rc::new(RefCell::new(0)),
            new_conversation_draft: String::new(),
            create_focused: false,
            chat_messages: SharedTranscript::default(),
            pending_ask: None,
            queued_messages_collapsed: HashMap::new(),
            side_question_origin: None,
            side_inserts: HashMap::new(),
            reveal_request: None,
            composer_draft: String::new(),
            composer_focused: false,
            side_composer_focused: false,
            models: Vec::new(),
            model_groups: Vec::new(),
            integrations: Vec::new(),
            composer_catalog: goble_harness_types::HarnessCatalog::empty(),
            selected_model: String::new(),
            harnesses: vec![HarnessEntry::internal("internal", "Goble")],
            selected_harness: "internal".to_string(),
            model_menu_open: Rc::new(RefCell::new(false)),
            harness_menu_open: Rc::new(RefCell::new(false)),
            dir_menu_open: Rc::new(RefCell::new(false)),
            dir_menu_scroll: PanelScroll::default(),
            branch_menu_open: Rc::new(RefCell::new(false)),
            composer_branch: current_branch(&home_workspace_path()),
            agent_name: "Goble Agent".to_string(),
            agent_busy: false,
            auto_approve: false,
            agent_teamwork: false,
            approval_mode: ApprovalMode::Manual,
            approval_allowlist: Vec::new(),
            pane_approval_allowlist: std::collections::HashMap::new(),
            onboarding_open: false,
            onboarding_step: 0,
            onboarding_usage: String::new(),
            onboarding_name: String::new(),
            onboarding_share: false,
            share_telemetry: false,
            telemetry_override: None,
            settings_default_model: String::new(),
            right_sidebar_open: false,
            fullscreen: false,
            sub_agent_views: HashMap::new(),
            side_sub_agent_view: None,
            side_sub_agent_scroll: Rc::new(RefCell::new(ScrollState::following())),
            work_dock_open: Rc::new(RefCell::new(HashMap::new())),
            work_dock_show_all: Rc::new(RefCell::new(HashMap::new())),
            maximized_pane: None,
            terminal_filters: Rc::new(RefCell::new(HashMap::new())),
            reasoning_expanded: Rc::new(RefCell::new(HashMap::new())),
            tool_fold: Rc::new(RefCell::new(HashMap::new())),
            card_fold: Rc::new(RefCell::new(HashMap::new())),
            turn_fold: Rc::new(RefCell::new(HashMap::new())),
            chat_row_cache: Rc::new(RefCell::new(goble_ui::elements::ChatRowCache::default())),
            chat_pages: HashMap::new(),
            conversation_scroll: HashMap::new(),
            tool_hover: Rc::new(RefCell::new(None)),
            credential_focus: Rc::new(RefCell::new(None)),
            terminal_global_filters: HashMap::new(),
            crons_open: false,
            workflow_views: HashMap::new(),
            shortcuts_help_open: false,
            shortcuts_help_filter: String::new(),
            shortcuts_help_index: 0,
            shortcuts_help_scroll: Rc::new(RefCell::new(ScrollState::default())),
            crons: Vec::new(),
            workflows: Vec::new(),
            workflow_runs: Vec::new(),
            executions: Vec::new(),
            tasks: Vec::new(),
            timeline: Vec::new(),
            costs: Vec::new(),
            settings_profile_name: String::new(),
            settings_dark_mode: false,
            settings_llm_provider: "openai".to_string(),
            settings_llm_model: "gpt-4o".to_string(),
            settings_llm_api_key: String::new(),
            llm_credential_source: None,
            settings_llm_base_url: String::new(),
            settings_llm_temperature: "0.7".to_string(),
            settings_workers: Vec::new(),
            settings: crate::ui::settings::SharedSettings::default(),
            update: None,
            update_view: crate::update::UpdateView::default(),
            vim_mode: false,
            auto_save_on_close: false,
            word_wrap: true,
            conversation_width: crate::ui::settings::state::ConversationWidth::default(),
            context_quota_indicator: false,
            screen_reader_mode: false,
            pending_close_pane: None,
            pending_close_file: None,
            conversation_usage: HashMap::new(),
            conversation_last_usage: HashMap::new(),
            conversation_usage_calls: HashMap::new(),
            conversation_context_input: HashMap::new(),
            conversation_context_breakdown: HashMap::new(),
            model_context_windows: HashMap::new(),
            theme_primary: None,
            theme_secondary: None,
            theme_accent: None,
            theme_bg: None,
            theme_surface: None,
            theme_preset: None,
            theme_color_target: crate::ui::color_picker::ColorTarget::Primary,
            theme_color_drag: Rc::new(RefCell::new(None)),
            show_llm_key_banner: false,
            show_workspace_choice: false,
            workspace_routing: None,
            remote_agents: Vec::new(),
            remote_mode: goble_core::config::RemoteMode::default(),
            remote_gateway_url: String::new(),
            remote_gateway_token: String::new(),
            remote_config_path: String::new(),
            remote_deploy: RemoteDeploy::default(),
            llm_dialog_open: false,
            llm_dialog_provider: Rc::new(RefCell::new(String::new())),
            llm_dialog_model: Rc::new(RefCell::new(String::new())),
            llm_dialog_api_key: Rc::new(RefCell::new(String::new())),
            llm_dialog_base_url: Rc::new(RefCell::new(String::new())),
            llm_dialog_temperature: Rc::new(RefCell::new(String::new())),
            llm_dialog_focus: Rc::new(RefCell::new(None)),
            sidebar_width: SIDEBAR_WIDTH,
            sidebar_dragging: false,
            sidebar_drag_origin_x: 0.0,
            sidebar_drag_start_width: SIDEBAR_WIDTH,
            side_split_ratio: 0.5,
            side_panel_anim: None,
            side_split_dragging: false,
            content_lane_prefs: std::collections::HashMap::new(),
            content_lane_drag_pane: None,
            content_lane_dragging: false,
            content_lane_drag_edge: None,
            content_lane_drag_origin_x: 0.0,
            content_lane_drag_start_width: 0.0,
            content_lane_drag_column: 0.0,
            content_lane_drag_start_pref: None,
            content_lane_drag_moved: false,
            sidebar_visible: initial_sidebar_visible(desktop),
            sidebar_anim: None,
            responsive: Responsive::default(),
            responsive_narrow: false,
            sidebar_narrow_expanded: false,
            responsive_width: 0.0,
            conversations_expanded: false,
            sidebar_view: SidebarView::default(),
            starred_conversations: HashSet::new(),
            collapsed_sections: HashSet::new(),
            explorer_expanded: HashSet::new(),
            global_search_query: String::new(),
            global_search_rows: Vec::new(),
            global_search_searched: false,
            global_search_error: None,
            global_search_focused: false,
            global_search_caret: Rc::new(RefCell::new(0)),
            global_search_worker: Rc::new(SearchWorker::new()),
            global_search_debounce: SearchDebounce::default(),
            sidebar_scroll: Rc::new(RefCell::new(ScrollState::default())),
            explorer_hover: Rc::new(RefCell::new(None)),
            review_hover: Rc::new(RefCell::new(None)),
            sidebar_hover_row: Rc::new(RefCell::new(None)),
            sidebar_focus_row: Rc::new(RefCell::new(None)),
            sidebar_menu_open: Rc::new(RefCell::new(false)),
            sidebar_flat_list: Rc::new(RefCell::new(false)),
            sidebar_recent_first: Rc::new(RefCell::new(true)),
            sidebar_archived_filter: Rc::new(RefCell::new(crate::ui::ArchivedFilter::Default)),
            sidebar_rename: None,
            sidebar_workspaces: Vec::new(),
            sidebar_workspace_rename: None,
            sidebar_group_ui: Rc::new(RefCell::new(HashMap::new())),
            archive_confirm: None,
            toast: None,
            toast_until: None,
            toast_stack_focused: Rc::new(RefCell::new(false)),
            next_toast_seq: 0,
            sidebar_drag: Rc::new(RefCell::new(Default::default())),
            sidebar_session_order: Rc::new(RefCell::new(std::collections::HashMap::new())),
            explorer_scroll: Rc::new(RefCell::new(ScrollState::default())),
            global_search_scroll: Rc::new(RefCell::new(ScrollState::default())),
            overview_expanded_sections: HashSet::new(),
            overview_section_page: None,
            overview_focus_key: Rc::new(RefCell::new(None)),
            overview_hidden_sections: HashSet::new(),
            overview_scroll: Rc::new(RefCell::new(ScrollState::default())),
            spotlight: crate::ui::spotlight::SpotlightState::default(),
            space_rename_editing: false,
            command_held: false,
            space_press_run: Rc::new(RefCell::new(None)),
            space_rename_draft: String::new(),
            space_rename_focused: false,
            space_menu: Rc::new(RefCell::new(None)),
            file_menu: Rc::new(RefCell::new(None)),
            git_jobs: Rc::new(RefCell::new(crate::git_process::GitJobRegistry::new())),
            git_tasks: Default::default(),
            settings_tasks: Default::default(),
            agent_cards: HashMap::new(),
            new_agent_hover: Rc::new(RefCell::new(false)),
            spaces: default_spaces(),
            active_space: 0,
            space_hover: None,
            space_press: None,
            space_press_at: None,
            space_drag: None,
            pane_drag: None,
            pane_bounds: Rc::new(RefCell::new(HashMap::new())),
            next_pane_id: 2,
            active_pane_id: 1,
            dragging_pane_id: None,
            composer_path: home_workspace_path(),
            pane_hover: HashMap::from([(1u64, Rc::new(RefCell::new(false)))]),
            pane_sessions: HashMap::from([(
                1u64,
                PaneSession {
                    conversation_id: String::new(),
                    draft: String::new(),
                    path: home_workspace_path(),
                    daemon_session_id: String::new(),
                },
            )]),
            pane_runtime: HashMap::new(),
            refresh_work: RefreshWorkCounters::default(),
            pane_workers: HashMap::new(),
            pane_ssh: HashMap::new(),
            harness_chats: HashMap::new(),
            harness_title_attempts: HashMap::new(),
            harness_session_titles: std::collections::HashSet::new(),
            harness_title_worker: super::harness_titles::HarnessTitleWorker::new(),
            ssh_host_entries: Vec::new(),
            ssh_host_picker_open: false,
            ssh_host_picker_index: 0,
            ssh_target_open: false,
            ssh_target_draft: String::new(),
            ssh_target_focused: false,
            ssh_config_path: String::new(),
            ssh_config_hosts: Vec::new(),
            ssh_config_hosts_loaded: false,
            ssh_recent_hosts: Vec::new(),
            ssh_target_error: None,
            ssh_window: None,
            remote_traces: HashMap::new(),
            remote_streaming: HashMap::new(),
            ssh_connect_progress: None,
            ssh_connect_status_file: None,
            ssh_connect_status_checked: None,
            ssh_selector_menu_open: Rc::new(RefCell::new(false)),
            ssh_window_launch_requests: Vec::new(),
            ssh_window_launcher: None,
            sidebar_add_menu_open: Rc::new(RefCell::new(false)),
            conversations_add_menu_open: Rc::new(RefCell::new(false)),
            automations_open: false,
            automations_restore_sidebar: None,
            automations_filter: std::rc::Rc::new(std::cell::Cell::new(0)),
            automations_new_menu_open: std::rc::Rc::new(std::cell::RefCell::new(false)),
            automations_highlight: 0,
            customizations_open: false,
            customizations_restore_sidebar: None,
            plugins_page: Rc::new(RefCell::new(
                crate::ui::customizations::PluginsPageState::default(),
            )),
            project_menu_open: Rc::new(RefCell::new(false)),
            changed_files_open: Rc::new(RefCell::new(false)),
            settings_overlay_open: false,
            settings_overlay_hamburger: Rc::new(RefCell::new(false)),
            settings_overlay_wide: true,
            chrome_overview_open: Rc::new(RefCell::new(false)),
            chrome_more_open: Rc::new(RefCell::new(false)),
            side_panel_maximized: false,
            side_tabs: Vec::new(),
            side_panel_by_chat: std::collections::HashMap::new(),
            browser_url: std::rc::Rc::new(std::cell::RefCell::new(String::new())),
            browser_url_draft: std::rc::Rc::new(std::cell::RefCell::new(String::new())),
            browser_url_focused: std::rc::Rc::new(std::cell::RefCell::new(false)),
            browser_url_caret: std::rc::Rc::new(std::cell::RefCell::new(0)),
            browser_url_scroll: std::rc::Rc::new(std::cell::RefCell::new(0.0)),
            browser_url_select_all: std::rc::Rc::new(std::cell::RefCell::new(false)),
            browser_meta: std::rc::Rc::new(std::cell::RefCell::new(Default::default())),
            browser_close_requested: std::rc::Rc::new(std::cell::Cell::new(false)),
            review_rail_width: std::rc::Rc::new(std::cell::RefCell::new(0.0)),
            review_rail_resizing: std::rc::Rc::new(std::cell::RefCell::new(false)),
            review_uncommitted_open: std::rc::Rc::new(std::cell::RefCell::new(false)),
            review_commit_open: std::rc::Rc::new(std::cell::RefCell::new(false)),
            side_review: None,
            side_file: None,
            side_file_formatted: false,
            markdown_preview_modes: HashMap::new(),
            conversation_artifacts: HashMap::new(),
            artifact_claims: HashMap::new(),
            artifact_claim_workspaces: HashSet::new(),
            side_file_tab: None,
            preview_tabs: Vec::new(),
            preview_next_id: 1,
            last_opened_file: None,
            side_files_show_explorer: false,
            side_file_tree_open: true,
            file_topbar_menu_open: Rc::new(RefCell::new(false)),
            side_file_tree_width: std::rc::Rc::new(std::cell::RefCell::new(240.0)),
            side_file_tree_resizing: std::rc::Rc::new(std::cell::RefCell::new(false)),
            file_find_open: false,
            file_find_query: String::new(),
            file_find_case_sensitive: false,
            file_find_whole_word: false,
            file_find_regex: false,
            file_find_current: 0,
            file_find_focus: false,
            file_find_caret: 0,
            file_find_scroll: 0.0,
            file_find_total: std::rc::Rc::new(std::cell::RefCell::new(0)),
            file_find_scroll_pending: std::rc::Rc::new(std::cell::RefCell::new(false)),
            recent_files: Vec::new(),
            recent_files_loading: false,
            recent_scan_worker: RecentScanWorker::new(),
            file_spotlight_open: false,
            file_spotlight_query: String::new(),
            file_spotlight_expanded: false,
            file_spotlight_selected: 0,
            file_spotlight_scroll: std::rc::Rc::new(
                std::cell::RefCell::new(ScrollState::default()),
            ),
            active_side_tab: 0,
            side_rail_open: true,
            side_terminal_pane: None,
            side_task_output: None,
            side_tab_add_menu_open: Rc::new(RefCell::new(false)),
            side_swipe_accum: Rc::new(RefCell::new(0.0)),
            send_immediately: false,
            send_with_cmd_enter: false,
            remote_enabled: true,
            interface_layout: super::super::InterfaceLayout::default(),
            reduce_motion: false,
            ssh_reconnect_prompt: None,
            floating_drag: Rc::new(RefCell::new(None)),
            live_executions: HashMap::new(),
            pane_controls: HashMap::new(),
            diff_reviews: Rc::new(RefCell::new(HashMap::new())),
            pane_chat_scroll: HashMap::new(),
            pane_transcript_selection: HashMap::new(),
            pane_usage_open: HashMap::new(),
            pane_context_open: HashMap::new(),
            pane_running_work_open: HashMap::new(),
            pane_attachments: HashMap::new(),
            pane_terminal_scroll: HashMap::new(),
            file_scroll: HashMap::new(),
            file_hscroll: HashMap::new(),
            file_refresh_requests: HashSet::new(),
            pane_open_files: HashMap::new(),
            file_buffers: HashMap::new(),
            terminal: Rc::new(RefCell::new(TerminalRegistry::for_app())),
            command_palette_open: false,
            command_palette_query: String::new(),
            command_palette_index: 0,
            inbox: Vec::new(),
            inbox_open: false,
            inbox_index: 0,
            inbox_error: None,
            inbox_scroll: Rc::new(RefCell::new(ScrollState::default())),
            inbox_anchor: Rc::new(RefCell::new(None)),
            announcements: Vec::new(),
            next_inbox_id: 1,
            agent_notifications: true,
            agent_sounds: false,
            agent_sound_volume: 100,
            window_focused: Rc::new(Cell::new(true)),
            notification_backend: crate::notifications::platform_backend(),
            notification_policy: crate::notifications::NotificationPolicy::new(),
            last_alert_outcome: None,
            agent_dashboard: AgentDashboardState::default(),
            show_onboarding_tip: false,
            add_space_menu_open: Rc::new(RefCell::new(false)),
            env_selector_open: Rc::new(RefCell::new(false)),
            env_selector_hover: Rc::new(RefCell::new(None)),
            open_menu: None,
            add_medium_dialog_open: false,
            add_medium_draft: String::new(),
            add_medium_focused: false,
            new_project: crate::ui::new_project::NewProjectDialog::default(),
            terminal_run_agent_menu_open: Rc::new(RefCell::new(false)),
            onboarding_done: false,
        };
        state.refresh_from_desktop(desktop);
        state.refresh_harnesses();
        state.prime_llm_form();
        state.restore_panes(desktop);
        state.ensure_pane_sessions(Some(desktop));
        state.refresh_messages(desktop);
        state.sync_active_view();
        // The answers the onboarding flow and the Profile page share. Whether
        // the overlay opens is the app entry point's call (it knows this is a
        // real launch, not a test mounting the tree): see
        // `UiState::open_onboarding_if_first_run`.
        state.onboarding_done = desktop.onboarding_done();
        state.settings_profile_name = desktop.get_friendly_name();
        state.onboarding_name = state.settings_profile_name.clone();
        state.onboarding_usage = desktop.get_usage();
        state.sync_telemetry_consent();
        state.onboarding_share = state.share_telemetry;
        state
    }

    /// Reload conversations, messages, crons and agent name from the backend.
    pub fn refresh_from_desktop(&mut self, desktop: &DesktopState) {
        self.refresh_conversations(desktop);
        self.refresh_workspaces(desktop);
        self.refresh_ssh_recents(desktop);
        self.refresh_crons(desktop);
        self.refresh_agent_name(desktop);
        self.refresh_settings_all(desktop);
        self.auto_approve = desktop.get_auto_approve();
        self.agent_teamwork = desktop.get_agent_teamwork();
        // The app-wide approval policy: a stored mode wins; before one was
        // stored, mirror the legacy auto-approve switch.
        let mode = desktop
            .get_approval_mode()
            .map(|value| ApprovalMode::from_label(&value))
            .unwrap_or(if self.auto_approve {
                ApprovalMode::AlwaysApprove
            } else {
                ApprovalMode::Manual
            });
        self.apply_approval_mode(mode);
        self.approval_allowlist = desktop.get_approval_allowlist();
        self.refresh_observability(desktop);
    }

    /// Reload the harness observability pages (workflows, executions, tasks,
    /// timeline, costs) from the embedded daemon / store.
    pub fn refresh_observability(&mut self, desktop: &DesktopState) {
        self.refresh_workflows(desktop);
        self.refresh_workflow_runs(desktop);
        self.refresh_executions(desktop);
        self.refresh_tasks(desktop);
        self.refresh_timeline(desktop);
        self.refresh_costs(desktop);
    }

    /// Workflows registered with the daemon (all of them, not just cron ones).
    pub fn refresh_workflows(&mut self, desktop: &DesktopState) {
        self.workflows = desktop
            .list_workflows()
            .into_iter()
            .map(|wf| WorkflowEntry {
                id: wf.id,
                name: wf.name,
                description: wf.description,
                steps: wf
                    .steps
                    .into_iter()
                    .map(|step| WorkflowStepEntry {
                        name: step.name,
                        agent_id: step.agent_id.0,
                    })
                    .collect(),
                trigger: trigger_label(&wf.trigger),
                enabled: wf.enabled,
                created_at: time_ago(&wf.created_at),
            })
            .collect();
    }

    /// Workflow runs from the persisted ledger, newest first: the live ones —
    /// recorded when they start — and the settled ones.
    pub fn refresh_workflow_runs(&mut self, desktop: &DesktopState) {
        self.workflow_runs = desktop
            .list_workflow_runs()
            .into_iter()
            .map(|run| WorkflowRunEntry {
                id: run.id,
                workflow_id: run.workflow_id,
                status: run.status,
                error: run.error,
                steps: run
                    .steps
                    .into_iter()
                    .map(|step| WorkflowRunStepEntry {
                        name: step.name,
                        status: step.status,
                        detail: step.detail,
                    })
                    .collect(),
                started_at: time_ago(&run.started_at),
                // A settled run's duration is its whole span; a live one is
                // measured to now, so its clock keeps moving.
                elapsed: match run.finished_at.as_deref() {
                    Some(finished_at) => elapsed_between(&run.started_at, finished_at),
                    None => elapsed_since(&run.started_at),
                },
                // A live run's clock keeps moving from the moment the ledger
                // was read; a settled run's span is final.
                elapsed_measured_at: run.finished_at.is_none().then(std::time::Instant::now),
                finished_at: run.finished_at.as_deref().map(time_ago),
                output: run.output,
                log: run.log,
            })
            .collect();
    }

    /// The newest run recorded for `workflow_id`.
    pub fn latest_run(&self, workflow_id: &str) -> Option<&WorkflowRunEntry> {
        self.workflow_runs
            .iter()
            .find(|run| run.workflow_id == workflow_id)
    }

    /// Executions from the daemon execution ledger.
    pub fn refresh_executions(&mut self, desktop: &DesktopState) {
        self.executions = desktop
            .list_executions()
            .into_iter()
            .map(|ex| ExecutionEntry {
                id: ex.id,
                agent_id: ex.agent_id.unwrap_or_default(),
                worker_id: ex.worker_id,
                status: ex.status,
                started_at: time_ago(&ex.started_at),
                finished_at: ex.finished_at.as_deref().map(time_ago),
                step_count: ex.trace.steps.len(),
            })
            .collect();
    }

    /// Durable tasks from the persistence layer.
    pub fn refresh_tasks(&mut self, desktop: &DesktopState) {
        self.tasks = desktop
            .list_tasks()
            .into_iter()
            .map(|task| TaskEntry {
                id: task.task_id,
                session_id: task.session_id.0,
                trigger: task.trigger,
                status: task.status,
                created_at: time_ago(&task.created_at),
            })
            .collect();
    }

    /// Merge execution + session + task records into one chronological event
    /// stream (most recent first). Sessions fall back to `default`/`local` when
    /// their project/medium identity is empty. Rows are sorted by the raw RFC3339
    /// timestamp (which orders correctly for UTC), then rendered with a relative
    /// "time ago" label.
    pub fn refresh_timeline(&mut self, desktop: &DesktopState) {
        // (raw_at, display_label, kind, status) so sorting stays chronological.
        let mut entries: Vec<(String, TimelineEntry)> = Vec::new();
        // Read raw timestamps from the desktop rather than the relativized
        // execution entries so the sort order is truly chronological.
        for ex in desktop.list_executions() {
            entries.push((
                ex.started_at.clone(),
                TimelineEntry {
                    at: time_ago(&ex.started_at),
                    kind: "execution".to_string(),
                    label: format!(
                        "Execution {} (agent {})",
                        ex.id,
                        ex.agent_id.unwrap_or_default()
                    ),
                    status: Some(ex.status),
                },
            ));
        }
        for task in &self.tasks {
            entries.push((
                task.created_at.clone(),
                TimelineEntry {
                    at: time_ago(&task.created_at),
                    kind: "task".to_string(),
                    label: format!("Task {} ({})", task.id, task.trigger),
                    status: Some(task.status.clone()),
                },
            ));
        }
        for session in desktop.list_sessions() {
            let project = if session.project_id.0.is_empty() {
                "default".to_string()
            } else {
                session.project_id.0.clone()
            };
            let medium = if session.medium_id.0.is_empty() {
                "local".to_string()
            } else {
                session.medium_id.0.clone()
            };
            entries.push((
                session.created_at.clone(),
                TimelineEntry {
                    at: time_ago(&session.created_at),
                    kind: "session".to_string(),
                    label: format!("Session {} ({project}/{medium})", session.session_id.0),
                    status: None,
                },
            ));
        }
        entries.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.label.cmp(&b.1.label)));
        self.timeline = entries.into_iter().map(|(_, entry)| entry).collect();
    }

    /// Cost rows derived from real execution/usage records. There is no cost
    /// backend yet; when an execution trace carries a cost-like metric we sum
    /// it, otherwise we surface an honest derived aggregate rather than
    /// fabricated billing numbers.
    pub fn refresh_costs(&mut self, desktop: &DesktopState) {
        let mut total_cost: f64 = 0.0;
        let mut cost_metrics = 0usize;
        for ex in desktop.list_executions() {
            for metric in &ex.trace.metrics {
                let name = metric.name.to_lowercase();
                if name.contains("cost") || name.contains("usd") || name.contains("price") {
                    total_cost += metric.value;
                    cost_metrics += 1;
                }
            }
        }
        self.costs.clear();
        if cost_metrics > 0 {
            self.costs.push(CostEntry {
                id: "derived-cost".to_string(),
                label: "Estimated spend".to_string(),
                amount: format!("${:.4}", total_cost),
                note: format!(
                    "Summed from {cost_metrics} cost metric(s) across executions; no cost backend wired."
                ),
            });
        }
        let executions = self.executions.len();
        let tasks = self.tasks.len();
        if cost_metrics == 0 {
            self.costs.push(CostEntry {
                id: "derived-usage".to_string(),
                label: "Recorded usage".to_string(),
                amount: format!("{} executions · {} tasks", executions, tasks),
                note: "No cost metric is recorded by the daemon yet; showing real usage counts instead of fabricated billing.".to_string(),
            });
        }
    }

    /// Rebuild the harness list the composer can route to. In this build the
    /// only harness is the native internal one; external harnesses are launched
    /// from a terminal rather than registered here.
    pub fn refresh_harnesses(&mut self) {
        self.harnesses = vec![HarnessEntry::internal("internal", "Goble")];
        self.selected_harness = "internal".to_string();
    }

    /// The status a conversation's sidebar card carries, read off the live pane
    /// runtime that owns it.
    ///
    /// A running turn outranks the conversation's history: while it runs, or
    /// while it waits on an approval or a question, the card is
    /// [`ConversationStatus::Waiting`]; a turn that failed leaves
    /// [`ConversationStatus::Error`]; a pane stopped at a prompt is
    /// [`ConversationStatus::Stopped`]; a finished turn is
    /// [`ConversationStatus::Success`]. A pane that has not reported a turn
    /// reads its conversation's history instead, which is what keeps a
    /// restored conversation green rather than gray until its next turn. A
    /// conversation no pane accounts for is read the same way: an agent reply
    /// means the last turn finished ([`ConversationStatus::Success`]), and no
    /// reply means there is nothing to report ([`ConversationStatus::Default`]).
    /// Whether a CLI harness is running in the pane that holds
    /// `conversation_id`. A harness keeps its turns in its own terminal, so this
    /// is the sign that the conversation is live even when the store holds no
    /// assistant row for it.
    fn conversation_runs_a_harness(&self, conversation_id: &str) -> bool {
        self.pane_id_for_conversation(conversation_id)
            .is_some_and(|pane_id| self.terminal.borrow().pane_harness(pane_id).is_some())
    }

    /// The harness a conversation's sidebar card draws its mark from: the CLI
    /// agent running in the pane that holds it, else the model provider the
    /// store recorded, else Goble's own native harness.
    fn conversation_harness(&self, conversation_id: &str, provider: Option<&str>) -> String {
        if let Some(harness) = self
            .pane_id_for_conversation(conversation_id)
            .and_then(|pane_id| self.terminal.borrow().pane_harness(pane_id))
        {
            return harness.id.to_string();
        }
        provider.unwrap_or("goble").to_string()
    }

    pub fn conversation_status(
        &self,
        conversation_id: &str,
        has_agent_reply: bool,
    ) -> ConversationStatus {
        let pane_id = self.pane_id_for_conversation(conversation_id);
        self.conversation_status_for(conversation_id, has_agent_reply, pane_id)
    }

    /// [`Self::conversation_status`] with the pane lookup already resolved, so
    /// the per-frame pass resolves every conversation's owning pane once
    /// instead of scanning the sessions for each card.
    fn conversation_status_for(
        &self,
        conversation_id: &str,
        has_agent_reply: bool,
        pane_id: Option<u64>,
    ) -> ConversationStatus {
        let runtime = pane_id.and_then(|pane_id| self.pane_runtime.get(&pane_id));
        if let Some(rt) = runtime {
            // DSH separates "running" (the spinner ring) from "stopped on the
            // user" (the amber dot): a pending approval/question is the latter,
            // and it outranks the turn's own busy flag.
            let waiting_on_user = rt.pending_command.is_some() || rt.pending_ask.is_some();
            if waiting_on_user || rt.agent_state == PaneAgentState::NeedsInput {
                return ConversationStatus::Waiting;
            }
            if rt.busy || rt.agent_state == PaneAgentState::Working {
                return ConversationStatus::Running;
            }
            if rt.turn_error.is_some() || rt.agent_state == PaneAgentState::Errored {
                return ConversationStatus::Error;
            }
            match rt.agent_state {
                PaneAgentState::Idle => return ConversationStatus::Stopped,
                PaneAgentState::Done => return self.finished_status(conversation_id),
                // No turn observed in this run: the conversation's own history
                // is the only honest report (a restored pane lands here).
                PaneAgentState::Unknown => {}
                PaneAgentState::Working | PaneAgentState::NeedsInput | PaneAgentState::Errored => {
                    // Already answered above; kept exhaustive on purpose.
                }
            }
        }
        if has_agent_reply {
            self.finished_status(conversation_id)
        } else {
            ConversationStatus::Default
        }
    }

    /// A finished turn is green only while unread: the conversation the reader
    /// is looking at (or has opened) stays neutral.
    fn finished_status(&self, conversation_id: &str) -> ConversationStatus {
        if self.read_conversations.contains(conversation_id) {
            ConversationStatus::Default
        } else {
            ConversationStatus::Success
        }
    }

    /// Whether a turn is still writing into `conversation_id` — running, or
    /// suspended on an approval or a question.
    ///
    /// While that is true the conversation's transcript is growing token by
    /// token, so its sidebar card keeps the preview it already shows instead
    /// of re-reading the half-written reply on every delta.
    pub(crate) fn conversation_is_live(&self, conversation_id: &str) -> bool {
        let Some(rt) = self
            .pane_id_for_conversation(conversation_id)
            .and_then(|pane_id| self.pane_runtime.get(&pane_id))
        else {
            return false;
        };
        rt.busy
            || rt.pending_command.is_some()
            || rt.pending_ask.is_some()
            || matches!(
                rt.agent_state,
                PaneAgentState::Working | PaneAgentState::NeedsInput
            )
    }

    /// Re-derive every conversation's card status from the pane runtime.
    ///
    /// A turn settling — or a pane stopping — changes a card's colour without
    /// writing anything to the store, so the statuses are re-read each frame
    /// rather than only when a conversation changes.
    pub fn refresh_conversation_statuses(&mut self) {
        let _ = self.refresh_conversation_statuses_counted();
    }

    /// Re-derive the card statuses, writing only the entries that changed and
    /// resolving the pane owners in one pass. Returns how many statuses were
    /// written, which is zero on a frame where nothing moved.
    pub fn refresh_conversation_statuses_counted(&mut self) -> usize {
        let statuses: Vec<ConversationStatus> = {
            let mut owners: std::collections::HashMap<&str, u64> = std::collections::HashMap::new();
            for (pane_id, session) in &self.pane_sessions {
                if !session.conversation_id.is_empty() {
                    owners.entry(session.conversation_id.as_str()).or_insert(*pane_id);
                }
            }
            self.conversations
                .iter()
                .map(|entry| {
                    let pane_id = owners.get(entry.id.as_str()).copied();
                    self.conversation_status_for(&entry.id, entry.has_agent_reply, pane_id)
                })
                .collect()
        };
        let mut changed = 0;
        for (entry, status) in self.conversations.iter_mut().zip(statuses) {
            if entry.status != status {
                entry.status = status;
                changed += 1;
            }
        }
        changed
    }

    /// The directory a harness conversation ran in.
    ///
    /// A harness conversation is opened without a working directory of its own,
    /// so the pane bound to it names where the harness ran — the directory the
    /// card labels itself with. Without it the lookup below would have nothing
    /// to ask a session store about.
    fn harness_directory(
        &self,
        chat: &goble_desktop_service::Chat,
        harness: &goble_core::harness::HarnessSpec,
        peers: &[goble_desktop_service::Chat],
    ) -> String {
        let direct = self.direct_harness_directory(chat, harness);
        if !direct.is_empty() {
            return direct;
        }
        // A card with neither a directory of its own nor a pane still works in
        // the workspace its sibling conversations of the same harness use, when
        // they all agree on one. Two projects leave it unnamed rather than
        // guessing which session store its thread lives in.
        let mut siblings: Vec<String> = peers
            .iter()
            .filter(|peer| peer.id != chat.id && peer.provider.as_deref() == Some(harness.id))
            .map(|peer| self.direct_harness_directory(peer, harness))
            .filter(|directory| !directory.is_empty())
            // Two cards may spell one directory as `/Users/me/...` and as
            // `~/...`; they name the same workspace and must not look like two.
            .map(|directory| crate::state::display_path(&directory))
            .collect();
        siblings.sort_unstable();
        siblings.dedup();
        match siblings.as_slice() {
            [directory] => directory.clone(),
            _ => String::new(),
        }
    }

    /// The directory `chat` names itself, without asking a sibling: what it
    /// recorded, the pane that holds it, or the old `Harness · directory` title.
    fn direct_harness_directory(
        &self,
        chat: &goble_desktop_service::Chat,
        harness: &goble_core::harness::HarnessSpec,
    ) -> String {
        if let Some(directory) = chat
            .working_dir
            .as_deref()
            .map(str::trim)
            .filter(|directory| !directory.is_empty())
        {
            return directory.to_string();
        }
        if let Some(directory) = self
            .pane_id_for_conversation(&chat.id)
            .and_then(|pane| self.pane_sessions.get(&pane))
            .map(|session| session.path.trim())
            .filter(|path| !path.is_empty())
        {
            return directory.to_string();
        }
        // A card created before the directory was recorded still carries it in
        // the old `Harness · directory` title. Recovering it here is what lets
        // those conversations find their session store and be renamed.
        let prefix = format!("{} · ", harness.name);
        chat.title
            .strip_prefix(&prefix)
            .map(str::trim)
            .filter(|directory| {
                goble_ui::path_util::is_absolute(directory) || directory.starts_with('~')
            })
            .map(crate::state::expand_path)
            .unwrap_or_default()
    }

    /// Whether `harness` keeps its sessions in SQLite, whose reads go through
    /// the bounded `sqlite3` helper and therefore run on the title worker.
    fn harness_title_uses_sqlite(harness_id: &str) -> bool {
        matches!(harness_id, "antigravity" | "hermes")
    }

    /// Name the harness conversations that are still named for their harness,
    /// from the title the harness recorded for the session each one owns.
    ///
    /// A CLI harness writes its turns into its own store, so the naming native
    /// conversations get from their transcript never reaches one. What the
    /// harness does keep is a title — a summary, the first prompt — for the
    /// session it ran in the conversation's directory, and that is the
    /// conversation's name, read the same way a native conversation's is. The
    /// session is the one the conversation claimed for itself
    /// ([`Self::claim_harness_sessions`]), so two conversations of one directory
    /// keep two names.
    ///
    /// The lookup reads the filesystem, so each conversation is looked at once
    /// per run: a store that names nothing is not walked again when the next
    /// event rebuilds the list ([`UiState::harness_title_attempts`]), and a
    /// conversation named from its own session is not read again either
    /// ([`UiState::harness_session_titles`]). Returns the titles written, by
    /// conversation id, because the rows built from this refresh were read from
    /// the store before the write.
    fn retitle_harness_conversations(
        &mut self,
        desktop: &DesktopState,
        chats: &[goble_desktop_service::Chat],
    ) -> HashMap<String, String> {
        // Fold any finished background SQLite lookup first: its answers name
        // cards and settle session claims before this pass builds the rows.
        let mut retitled = self.apply_harness_lookup_results(desktop);
        // Which session each non-SQLite conversation owns is still settled
        // synchronously (those stores are plain files). SQLite-backed stores
        // are read on the worker thread instead.
        self.claim_harness_sessions(desktop, chats);
        let all_chats = desktop.list_chats();
        for chat in &all_chats {
            // Only a conversation the store records a CLI harness for: a model
            // provider's own chats are named from their transcript, and an
            // empty provider is the native harness.
            let Some(harness) = chat
                .provider
                .as_deref()
                .and_then(goble_core::harness::harness_by_id)
                .filter(|spec| spec.tui)
            else {
                continue;
            };
            if Self::harness_title_uses_sqlite(harness.id) {
                continue;
            }
            let session = chat
                .agent_id
                .as_deref()
                .map(str::trim)
                .filter(|id| !id.is_empty());
            // The title the card carries now, when the app wrote it: a name the
            // user typed is theirs and is left alone.
            let ours = self.harness_title_attempts.get(&chat.id) == Some(&chat.title);
            let directory = self.harness_directory(chat, harness, &all_chats);
            if session.is_some() && self.harness_session_titles.contains(&chat.id) {
                continue;
            }
            if session.is_none() && ours {
                continue;
            }
            if !ours && !is_unnamed_harness_title(&chat.title, harness, &directory) {
                continue;
            }
            // The directory recovered from an old title is the key the harness
            // store is read with and the row the card draws, so it is recorded
            // with the conversation rather than re-derived every refresh.
            if !directory.is_empty()
                && chat
                    .working_dir
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or_default()
                    .is_empty()
            {
                if let Err(e) =
                    desktop.set_chat_working_dir(&chat.id, &crate::state::display_path(&directory))
                {
                    log::warn!("set_chat_working_dir for {} failed: {e}", chat.id);
                }
            }
            let directory = crate::state::expand_path(&directory);
            let title = match session {
                Some(session) => {
                    crate::terminal::session_title_for(harness.id, &directory, session)
                }
                // A store with no list to choose from still names its newest
                // session; a store whose sessions all belong to other
                // conversations names nothing here, so two cards never carry
                // the same title.
                None if crate::terminal::sessions_newest_first(harness.id, &directory)
                    .is_empty() =>
                {
                    crate::terminal::session_title(harness.id, &directory)
                }
                None => None,
            };
            let Some(title) = title else {
                self.harness_title_attempts
                    .insert(chat.id.clone(), String::new());
                continue;
            };
            let renamed = self.retitle_unnamed_harness_conversation(
                &chat.id,
                harness,
                Some(title.clone()),
                desktop,
            );
            if session.is_some() {
                self.harness_session_titles.insert(chat.id.clone());
            }
            self.harness_title_attempts
                .insert(chat.id.clone(), title.clone());
            if renamed {
                retitled.insert(chat.id.clone(), title);
            }
        }
        // SQLite-backed harnesses go to the background worker: a locked store
        // must never block this refresh.
        self.schedule_harness_lookups(desktop, &all_chats);
        retitled
    }

    /// Apply any finished background SQLite harness lookups to the store and
    /// return the conversation titles that were written.
    fn apply_harness_lookup_results(&mut self, desktop: &DesktopState) -> HashMap<String, String> {
        let results = self.harness_title_worker.drain();
        let mut retitled = HashMap::new();
        for result in results {
            for (chat_id, signature) in result.completed {
                self.harness_title_worker.clear_pending(&chat_id, &signature);
            }
            for (chat_id, session) in result.claims {
                let chats = desktop.list_chats();
                let Some(chat) = chats.iter().find(|chat| chat.id == chat_id) else {
                    continue;
                };
                if chat
                    .agent_id
                    .as_deref()
                    .map(str::trim)
                    .is_some_and(|id| !id.is_empty())
                {
                    continue;
                }
                if chats
                    .iter()
                    .any(|other| other.id != chat_id && other.agent_id.as_deref() == Some(session.as_str()))
                {
                    continue;
                }
                if let Err(error) = desktop.set_chat_agent_id(&chat_id, Some(&session)) {
                    log::warn!("set_chat_agent_id for {chat_id} failed: {error}");
                }
            }
            for outcome in result.titles {
                let chats = desktop.list_chats();
                let Some(chat) = chats.iter().find(|chat| chat.id == outcome.chat_id).cloned() else {
                    continue;
                };
                let Some(harness) = chat
                    .provider
                    .as_deref()
                    .and_then(goble_core::harness::harness_by_id)
                    .filter(|spec| spec.tui)
                else {
                    continue;
                };
                let directory = self.harness_directory(&chat, harness, &chats);
                let directory = crate::state::expand_path(&directory);
                let ours = self.harness_title_attempts.get(&chat.id) == Some(&chat.title);
                let unnamed = is_unnamed_harness_title(&chat.title, harness, &directory);
                match outcome.title {
                    Some(title) => {
                        if !(ours || unnamed || chat.title == title) {
                            // The user renamed the conversation while the
                            // lookup was in flight: their name stands.
                            continue;
                        }
                        let renamed = self.retitle_unnamed_harness_conversation(
                            &chat.id,
                            harness,
                            Some(title.clone()),
                            desktop,
                        );
                        if outcome.session.is_some() {
                            self.harness_session_titles.insert(chat.id.clone());
                        }
                        self.harness_title_attempts
                            .insert(chat.id.clone(), title.clone());
                        self.harness_title_worker.clear_negative(&chat.id);
                        if renamed {
                            retitled.insert(chat.id.clone(), title);
                        }
                    }
                    None => {
                        if !(ours || unnamed) {
                            continue;
                        }
                        let signature = super::harness_titles::lookup_signature(
                            &chat,
                            harness.id,
                            &directory,
                            outcome.session.as_deref(),
                        );
                        if signature == outcome.signature {
                            self.harness_title_attempts
                                .insert(chat.id.clone(), String::new());
                            self.harness_title_worker
                                .mark_negative(chat.id.clone(), outcome.signature);
                        }
                    }
                }
            }
        }
        retitled
    }

    /// Drain finished background harness lookups on the frame path. Called
    /// beside the other background collectors so a landed title paints even if
    /// no store event follows.
    pub fn poll_harness_title_results(&mut self, desktop: &DesktopState) {
        let _ = self.apply_harness_lookup_results(desktop);
    }

    /// Whether a background harness title/session lookup is still in flight.
    pub fn harness_title_lookups_pending(&self) -> bool {
        self.harness_title_worker.has_work()
    }

    /// Hand every unresolved SQLite-backed harness conversation to the title
    /// worker. The helper processes run off this thread with their own timeout,
    /// so a locked database never freezes the refresh pass.
    fn schedule_harness_lookups(
        &mut self,
        desktop: &DesktopState,
        chats: &[goble_desktop_service::Chat],
    ) {
        let mut job_chats = Vec::new();
        let mut pending = Vec::new();
        let mut recovered = Vec::new();
        for chat in chats {
            let Some(harness) = chat
                .provider
                .as_deref()
                .and_then(goble_core::harness::harness_by_id)
                .filter(|spec| spec.tui)
            else {
                continue;
            };
            if !Self::harness_title_uses_sqlite(harness.id) {
                continue;
            }
            if self.harness_title_worker.is_pending(&chat.id) {
                continue;
            }
            let session = chat
                .agent_id
                .as_deref()
                .map(str::trim)
                .filter(|id| !id.is_empty());
            let directory = self.harness_directory(chat, harness, chats);
            if directory.trim().is_empty() {
                continue;
            }
            if chat
                .working_dir
                .as_deref()
                .map(str::trim)
                .unwrap_or_default()
                .is_empty()
            {
                recovered.push((
                    chat.id.clone(),
                    crate::state::display_path(&directory),
                ));
            }
            let expanded = crate::state::expand_path(&directory);
            let ours = self.harness_title_attempts.get(&chat.id) == Some(&chat.title);
            let mut lookup_title = !(session.is_some()
                && self.harness_session_titles.contains(&chat.id))
                && !(session.is_none() && ours)
                && (ours || is_unnamed_harness_title(&chat.title, harness, &directory));
            let signature =
                super::harness_titles::lookup_signature(chat, harness.id, &expanded, session);
            if lookup_title && self.harness_title_worker.is_negative(&chat.id, &signature) {
                lookup_title = false;
            }
            let needs_claim = session.is_none();
            if !needs_claim && !lookup_title {
                continue;
            }
            self.harness_title_worker
                .mark_pending(chat.id.clone(), signature.clone());
            pending.push((chat.id.clone(), signature.clone()));
            job_chats.push(super::harness_titles::HarnessTitleJobChat {
                chat: chat.clone(),
                harness_id: harness.id.to_string(),
                directory: expanded,
                signature,
                needs_claim,
                lookup_title,
            });
        }
        for (chat_id, directory) in recovered {
            if let Err(error) = desktop.set_chat_working_dir(&chat_id, &directory) {
                log::warn!("set_chat_working_dir for {chat_id} failed: {error}");
            }
        }
        if job_chats.is_empty() {
            return;
        }
        let job = super::harness_titles::HarnessTitleJob { chats: job_chats };
        if !self.harness_title_worker.enqueue(job) {
            for (chat_id, signature) in pending {
                self.harness_title_worker.clear_pending(&chat_id, &signature);
            }
        }
    }

    /// Give every harness conversation of a directory the session its own
    /// timestamp points at.
    ///
    /// Pairing starts from the closest timestamp and works outwards, so two
    /// conversations in one directory take two sessions and a conversation with
    /// no session of its own takes none — never a neighbour's. A session another
    /// conversation already recorded is out of the running.
    fn claim_harness_sessions(
        &mut self,
        desktop: &DesktopState,
        chats: &[goble_desktop_service::Chat],
    ) {
        let taken: std::collections::HashSet<String> = chats
            .iter()
            .filter_map(|chat| chat.agent_id.as_deref())
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_string)
            .collect();
        let mut groups: HashMap<(&'static str, String), Vec<&goble_desktop_service::Chat>> =
            HashMap::new();
        for chat in chats {
            if chat
                .agent_id
                .as_deref()
                .is_some_and(|id| !id.trim().is_empty())
            {
                continue;
            }
            let Some(harness) = chat
                .provider
                .as_deref()
                .and_then(goble_core::harness::harness_by_id)
                .filter(|spec| spec.tui)
            else {
                continue;
            };
            if Self::harness_title_uses_sqlite(harness.id) {
                continue;
            }
            let directory = self.harness_directory(chat, harness, chats);
            if directory.trim().is_empty() {
                continue;
            }
            groups
                .entry((harness.id, directory))
                .or_default()
                .push(chat);
        }
        for ((harness, directory), group) in groups {
            let directory = crate::state::expand_path(&directory);
            let sessions: Vec<(String, std::time::SystemTime)> =
                crate::terminal::sessions_newest_first(harness, &directory)
                    .into_iter()
                    .filter(|(id, _)| !taken.contains(id))
                    .collect();
            if sessions.is_empty() {
                continue;
            }
            for (conversation, session) in sessions_for_chats(&group, &sessions) {
                if let Err(e) = desktop.set_chat_agent_id(&conversation, Some(&session)) {
                    log::warn!("set_chat_agent_id for {conversation} failed: {e}");
                }
            }
        }
    }

    /// Name a conversation from the first prompt the user sends into it.
    ///
    /// A conversation is created under [`NEW_CONVERSATION_TITLE`], and the
    /// first thing the user says in it is what it is about. Naming it from that
    /// prompt as the turn starts is what gives a conversation a subject while it
    /// is still new: the sidebar row, the tab label and the pane's own bar read
    /// a real name instead of the placeholder for the whole first turn (and no
    /// reply ever names a conversation).
    ///
    /// The name written here is the deterministic subject
    /// ([`deterministic_subject`]): the topic keywords of the prompt, not the
    /// prompt itself. It is the fallback that stands when no provider key exists,
    /// and the name the conversation carries while the model-backed title
    /// request ([`spawn_title_generation`]) is in flight; that request replaces
    /// it with a generated subject when it returns.
    ///
    /// Only the placeholder is replaced. A subject the user typed (in the create
    /// row, or through the sidebar's rename row) is theirs and stands, and a
    /// conversation already named keeps that name — the first prompt is the one
    /// that names a conversation.
    ///
    /// The write reaches the store, the in-memory list the sidebar is built
    /// from, and the frontends through the `chats:updated` it emits, so the card,
    /// the tab and the pane bar update without a restart. The local row and tab
    /// label are also updated at once, so this frame already names the
    /// conversation.
    ///
    /// Returns whether this was the conversation's first prompt (whether it was
    /// still under the placeholder), which is what tells the caller to ask the
    /// model for a subject. A prompt with nothing to name in it (`thanks!`)
    /// writes nothing but still reports the first prompt.
    pub fn name_conversation_from_prompt(
        &mut self,
        conversation_id: &str,
        prompt: &str,
        desktop: &DesktopState,
    ) -> bool {
        if conversation_id.is_empty() {
            return false;
        }
        let Some(chat) = desktop
            .list_chats()
            .into_iter()
            .find(|chat| chat.id == conversation_id)
        else {
            return false;
        };
        // Only the placeholder is the agent's to replace: anything else was
        // typed by the user or written by an earlier naming pass.
        if chat.title != NEW_CONVERSATION_TITLE {
            return false;
        }
        // A slash command is not a human topic: it must not name the
        // conversation (and must not spawn a title request carrying `/help`).
        let prompt = prompt.trim();
        if prompt.is_empty() || prompt.starts_with('/') || prompt.starts_with('!') {
            return false;
        }
        let subject = deterministic_subject(prompt);
        if let Some(subject) = subject
            .as_deref()
            .filter(|subject| *subject != NEW_CONVERSATION_TITLE)
        {
            if let Err(e) = desktop.set_chat_title(conversation_id, subject) {
                log::warn!("set_chat_title for {conversation_id} failed: {e}");
                return true;
            }
            // The card the frame draws reads `conversations`, so the row reads
            // the new name now rather than at the refresh the write emits; the
            // tab and the pane bar follow the card.
            if let Some(entry) = self
                .conversations
                .iter_mut()
                .find(|entry| entry.id == conversation_id)
            {
                entry.name = subject.to_string();
            }
            self.refresh_space_labels();
        }
        true
    }

    /// Rebuild the sidebar's conversation list from the service.
    ///
    /// A conversation is named from its first prompt, not from its replies: the
    /// subject is written at turn start by
    /// [`Self::name_conversation_from_prompt`] (and refined by the model-backed
    /// title request). This pass only reads the durable titles back, so a
    /// conversation keeps the subject it was given however many turns follow.
    /// A conversation that ran in a CLI harness has no transcript here, so it is
    /// named from the title the harness recorded for its session
    /// ([`Self::retitle_harness_conversations`]) instead.
    ///
    /// A conversation whose turn is still running keeps the preview and reply
    /// flag its card already carries. Every streamed delta rewrites its
    /// transcript, and re-reading that would rewrite the card on every token —
    /// a list that flickers while the harness works. The settled refresh after
    /// the turn ends picks the finished text up once.
    pub fn refresh_conversations(&mut self, desktop: &DesktopState) {
        self.refresh_work.full_conversation_refreshes += 1;
        let chats = self.window_chats(desktop);
        // The session menu's two durable flags live beside the title in the
        // store: the archived filter reads one set, the Starred block the
        // other, and both are loaded once here rather than per row.
        let archived: std::collections::HashSet<String> = desktop
            .archived_chat_ids()
            .unwrap_or_default()
            .into_iter()
            .collect();
        let starred: std::collections::HashSet<String> = desktop
            .starred_chat_ids()
            .unwrap_or_default()
            .into_iter()
            .collect();
        // What each card reads now, by conversation id, so a live turn has
        // something settled to keep showing.
        let settled: std::collections::HashMap<String, (String, bool)> = self
            .conversations
            .iter()
            .map(|entry| {
                (
                    entry.id.clone(),
                    (entry.last_response.clone(), entry.has_agent_reply),
                )
            })
            .collect();
        // A harness conversation is named by the harness's own session store
        // rather than by its messages (there are none in the store), so those
        // titles are read before the list is built: the rows below carry the
        // names this pass wrote.
        let retitled = self.retitle_harness_conversations(desktop, &chats);
        let mut entries = Vec::with_capacity(chats.len());
        for c in &chats {
            let title = retitled
                .get(&c.id)
                .cloned()
                .unwrap_or_else(|| c.title.clone());
            let previous = settled
                .get(&c.id)
                .map(|(last, has_agent_reply)| (last.as_str(), *has_agent_reply));
            entries.push(self.build_conversation_entry(
                c,
                desktop,
                title,
                previous,
                archived.contains(&c.id),
                starred.contains(&c.id),
            ));
        }
        self.conversations = entries;
        // The Starred block is the persisted pin: keep the UI set in step with
        // the store so a restart restores it and a menu toggle (which writes
        // through the service) is reflected on the next refresh.
        self.starred_conversations = starred;
        // Keep one shared card-state entry per conversation id so hover / the
        // delete menu survive across frames; drop entries for removed chats.
        let ids: std::collections::HashSet<String> =
            self.conversations.iter().map(|c| c.id.clone()).collect();
        self.agent_cards.retain(|id, _| ids.contains(id));
        self.harness_title_attempts.retain(|id, _| ids.contains(id));
        self.harness_session_titles.retain(|id| ids.contains(id));
        self.harness_title_worker.retain(&ids);
        for c in &self.conversations {
            self.agent_cards
                .entry(c.id.clone())
                .or_insert_with(|| Rc::new(RefCell::new(AgentCardUi::default())));
        }
        if let Some(selected) = &self.selected_id {
            if !chats.iter().any(|c| &c.id == selected) {
                self.selected_id = chats.first().map(|c| c.id.clone());
            }
        } else {
            self.selected_id = chats.first().map(|c| c.id.clone());
        }
        self.refresh_messages(desktop);
    }

    /// Refresh only the one conversation a live `chat:updated` event named.
    ///
    /// A streamed delta is one chat's transcript growing: rebuilding every
    /// card, every pane's page, and every workspace artifact scan for it was
    /// the streaming hot path. This pass updates that conversation's own
    /// sidebar card (keeping the settled preview while its turn is live),
    /// re-derives its place in the authoritative recency order, and reloads
    /// only the pane(s) and child view(s) bound to it. Artifact scans are
    /// opt-in: writes record their own document, turn finish and loads pass
    /// `true`, streaming deltas pass `false`.
    pub fn refresh_conversation_event(
        &mut self,
        conversation_id: &str,
        desktop: &DesktopState,
        refresh_artifacts: bool,
    ) {
        if conversation_id.trim().is_empty() {
            self.refresh_conversations(desktop);
            return;
        }
        self.refresh_work.scoped_conversation_refreshes += 1;
        let chats = self.window_chats(desktop);
        // A CLI harness conversation takes its name from the harness's own
        // session store, not from streamed messages. Only that rare case pays
        // for the harness pass here; native streaming never touches it.
        let target_is_harness = chats
            .iter()
            .find(|chat| chat.id == conversation_id)
            .and_then(|chat| chat.provider.as_deref())
            .and_then(goble_core::harness::harness_by_id)
            .is_some_and(|harness| harness.tui);
        let retitled = if target_is_harness {
            self.retitle_harness_conversations(desktop, &chats)
        } else {
            HashMap::new()
        };
        let known: std::collections::HashSet<&str> = self
            .conversations
            .iter()
            .map(|entry| entry.id.as_str())
            .collect();
        let has_missing = chats.iter().any(|chat| !known.contains(chat.id.as_str()));
        let (archived, starred) = if has_missing {
            (
                desktop
                    .archived_chat_ids()
                    .unwrap_or_default()
                    .into_iter()
                    .collect::<std::collections::HashSet<_>>(),
                desktop
                    .starred_chat_ids()
                    .unwrap_or_default()
                    .into_iter()
                    .collect::<std::collections::HashSet<_>>(),
            )
        } else {
            (
                std::collections::HashSet::new(),
                std::collections::HashSet::new(),
            )
        };
        let mut existing: std::collections::HashMap<String, ConversationEntry> = self
            .conversations
            .drain(..)
            .map(|entry| (entry.id.clone(), entry))
            .collect();
        let target_previous = existing.get(conversation_id).map(|entry| {
            (
                entry.last_response.clone(),
                entry.has_agent_reply,
                entry.archived,
                entry.starred,
            )
        });
        let mut rebuilt = Vec::with_capacity(chats.len());
        for chat in &chats {
            if chat.id == conversation_id {
                let previous = target_previous
                    .as_ref()
                    .map(|(last, has_agent_reply, _, _)| (last.as_str(), *has_agent_reply));
                let (archived_flag, starred_flag) = match target_previous.as_ref() {
                    Some((_, _, archived, starred)) => (*archived, *starred),
                    None => (archived.contains(&chat.id), starred.contains(&chat.id)),
                };
                let title = retitled
                    .get(&chat.id)
                    .cloned()
                    .unwrap_or_else(|| chat.title.clone());
                rebuilt.push(self.build_conversation_entry(
                    chat,
                    desktop,
                    title,
                    previous,
                    archived_flag,
                    starred_flag,
                ));
            } else if let Some(entry) = existing.remove(&chat.id) {
                rebuilt.push(entry);
            } else {
                rebuilt.push(self.build_conversation_entry(
                    chat,
                    desktop,
                    chat.title.clone(),
                    None,
                    archived.contains(&chat.id),
                    starred.contains(&chat.id),
                ));
            }
        }
        self.conversations = rebuilt;
        if has_missing {
            self.starred_conversations = starred;
        }
        let ids: std::collections::HashSet<String> =
            chats.iter().map(|chat| chat.id.clone()).collect();
        self.agent_cards.retain(|id, _| ids.contains(id));
        self.harness_title_attempts.retain(|id, _| ids.contains(id));
        self.harness_session_titles.retain(|id| ids.contains(id));
        for c in &self.conversations {
            self.agent_cards
                .entry(c.id.clone())
                .or_insert_with(|| Rc::new(RefCell::new(AgentCardUi::default())));
        }
        if let Some(selected) = &self.selected_id {
            if !chats.iter().any(|c| &c.id == selected) {
                self.selected_id = chats.first().map(|c| c.id.clone());
            }
        } else {
            self.selected_id = chats.first().map(|c| c.id.clone());
        }
        let mut pane_ids: Vec<u64> = self
            .pane_sessions
            .keys()
            .copied()
            .filter(|pane_id| {
                self.pane_conversation_id(*pane_id).as_deref() == Some(conversation_id)
            })
            .collect();
        pane_ids.sort_unstable();
        let mut active_refreshed = false;
        for pane_id in pane_ids {
            self.refresh_pane_scoped(pane_id, conversation_id, desktop, refresh_artifacts);
            if pane_id == self.active_pane_id {
                active_refreshed = true;
            }
        }
        let child_panes: Vec<u64> = self
            .sub_agent_views
            .iter()
            .filter_map(|(pane_id, view)| (view.child_id == conversation_id).then_some(*pane_id))
            .collect();
        for pane_id in child_panes {
            let row = self.live_sub_agent_row(pane_id, conversation_id);
            if let Some(view) = self.sub_agent_views.get_mut(&pane_id) {
                view.refresh(row, desktop);
            }
        }
        if self
            .side_sub_agent_view
            .as_ref()
            .is_some_and(|view| view.child_id == conversation_id)
        {
            self.refresh_side_sub_agent_view(desktop);
        }
        if active_refreshed {
            self.sync_active_view();
        }
    }

    /// The top-level chats this window lists, newest first, already scoped to
    /// a remote window's own project folders when one is open.
    fn window_chats(&self, desktop: &DesktopState) -> Vec<goble_desktop_service::Chat> {
        let mut chats = desktop.list_chats();
        if self.ssh_window.is_some() {
            // Remote window: never pull the local window's conversations (and
            // therefore its implied project folders) into the remote sidebar.
            // Only conversations living under one of this remote window's own
            // project folders belong here — exactly like local projects, just
            // isolated from the local store.
            let remote_folders: Vec<String> = self
                .sidebar_workspaces
                .iter()
                .flat_map(SidebarWorkspace::project_folders)
                .collect();
            chats.retain(|chat| {
                chat.working_dir
                    .as_deref()
                    .map(str::trim)
                    .filter(|dir| !dir.is_empty())
                    .is_some_and(|dir| {
                        remote_folders.iter().any(|folder| {
                            let folder = folder.trim();
                            !folder.is_empty() && goble_ui::path_util::is_within(folder, dir)
                        })
                    })
            });
        }
        chats
    }

    /// Build one sidebar card from a store chat row, keeping the settled
    /// preview for a live turn and reading the transcript only for the card
    /// this pass is actually rebuilding.
    fn build_conversation_entry(
        &mut self,
        c: &goble_desktop_service::Chat,
        desktop: &DesktopState,
        title: String,
        previous: Option<(&str, bool)>,
        archived: bool,
        starred: bool,
    ) -> ConversationEntry {
        let live = self.conversation_is_live(&c.id);
        let (last, has_agent_reply) = match previous {
            Some((last, has_agent_reply)) if live => (last.to_string(), has_agent_reply),
            _ => {
                // One read of the conversation's messages answers what its
                // card previews, whether the agent has said anything in it,
                // and what it is about.
                self.refresh_work.conversation_preview_reads += 1;
                let messages = desktop.list_chat_messages(&c.id).unwrap_or_default();
                let last = messages
                    .last()
                    .map(|m| m.content.clone())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "New conversation".to_string());
                // An assistant delta is written the moment the model starts
                // answering and a tool result the moment one runs, so this
                // turns true as soon as the conversation stops being a place
                // the user typed into and becomes one the agent answered. The
                // roles are the store's own strings; `system` is neither.
                let has_agent_reply = messages
                    .iter()
                    .any(|m| m.role == "assistant" || m.role == "tool");
                (last, has_agent_reply)
            }
        };
        ConversationEntry::new(c.id.clone(), title, last, time_ago(&c.updated_at))
            // The Workspaces group the row is listed under: the last segment
            // of the directory it works in, so conversations sit under the
            // same "workspace" the DSH sidebar shows.
            .with_folder(conversation_group(c.working_dir.as_deref()))
            // The raw stamp the row formats itself (the compact relative
            // time); the preformatted `timestamp` above stays for the
            // dashboard and the older card.
            .with_updated_at(c.updated_at.clone())
            .with_workspace_routing(
                c.workspace_routing
                    .clone()
                    .unwrap_or_else(|| "local".to_string()),
            )
            // The directory the conversation works in, drawn on its card under
            // the subject.
            .with_directory(c.working_dir.clone().unwrap_or_default())
            // A CLI harness writes its turns into its own terminal, so its
            // conversation has no assistant row in the store — and a card with
            // no reply is not listed. The pane running the harness is the proof
            // the conversation is live, so it is what keeps that card in the
            // sidebar.
            .with_has_agent_reply(
                has_agent_reply
                    || self.conversation_runs_a_harness(&c.id)
                    // A conversation opened for a CLI harness records that
                    // harness as its provider; it stays listed after the CLI
                    // exits, because its thread lives in the terminal's
                    // scrollback, not in the store.
                    || c.provider.as_deref().is_some_and(|provider| {
                        goble_core::harness::harness_by_id(provider).is_some()
                    }),
            )
            // What the badge on the card's harness mark reports, from the pane
            // that is running the conversation right now.
            .with_status(self.conversation_status(&c.id, has_agent_reply))
            // Which harness's mark the card leads with. The pane that holds
            // the conversation knows the CLI agent running in it; a chat with
            // no live pane falls back to its model provider (the only harness
            // identity the store records), and a chat with neither runs the
            // native harness.
            .with_harness(self.conversation_harness(&c.id, c.provider.as_deref()))
            // The row's archived styling/behaviour and the persisted pin, both
            // read from the store this pass.
            .with_archived(archived)
            .with_starred(starred)
    }

    /// Reload every chat pane's transcript from its own conversation, then
    /// re-derive the global "active pane" view. Pane identity is per-pane
    /// ([`UiState::pane_sessions`]), so two panes never share a transcript.
    pub fn refresh_messages(&mut self, desktop: &DesktopState) {
        let pane_ids: Vec<u64> = self.pane_sessions.keys().copied().collect();
        for pane_id in pane_ids {
            let conv = self.pane_conversation_id(pane_id);
            if let Some(conv) = conv {
                if !conv.is_empty() {
                    self.refresh_pane(pane_id, &conv, desktop);
                }
            }
        }
        // A child view open in a pane is a live transcript too: the child keeps
        // writing rows to its own conversation while the user reads it, and its
        // record keeps changing status, activity and elapsed time.
        let open_children: Vec<u64> = self.sub_agent_views.keys().copied().collect();
        for pane_id in open_children {
            let child_id = match self.sub_agent_views.get(&pane_id) {
                Some(view) => view.child_id.clone(),
                None => continue,
            };
            let row = self.live_sub_agent_row(pane_id, &child_id);
            if let Some(view) = self.sub_agent_views.get_mut(&pane_id) {
                view.refresh(row, desktop);
            }
        }
        self.refresh_side_sub_agent_view(desktop);
        self.sync_active_view();
    }
}

/// Pair conversations with the sessions of their directory, by the distance
/// between the conversation's `updated_at` and the session's own time.
///
/// Pairs are taken nearest first, and neither side is paired twice, so the
/// conversation whose timestamp sits on a session gets it, and a conversation
/// that sits on nothing is left without one.
pub(super) fn sessions_for_chats(
    chats: &[&goble_desktop_service::Chat],
    sessions: &[(String, std::time::SystemTime)],
) -> Vec<(String, String)> {
    let mut pairs: Vec<(std::time::Duration, &str, &str)> = Vec::new();
    for chat in chats {
        let Ok(updated) = chrono::DateTime::parse_from_rfc3339(&chat.updated_at) else {
            continue;
        };
        let updated = std::time::SystemTime::from(updated);
        for (session, when) in sessions {
            let distance = when
                .duration_since(updated)
                .or_else(|_| updated.duration_since(*when))
                .unwrap_or_default();
            pairs.push((distance, chat.id.as_str(), session.as_str()));
        }
    }
    pairs.sort_by_key(|(distance, _, _)| *distance);
    let mut paired_chats: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut paired_sessions: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut paired = Vec::new();
    for (_, conversation, session) in pairs {
        if paired_chats.contains(conversation) || paired_sessions.contains(session) {
            continue;
        }
        paired_chats.insert(conversation);
        paired_sessions.insert(session);
        paired.push((conversation.to_string(), session.to_string()));
    }
    paired
}

#[cfg(test)]
mod tests {
    use super::*;

    /// JA2 revised: the side panel's Terminal tab is tied to the live shells.
    /// Opening one appends it without stealing the current tab, a second sync
    /// never duplicates it, and closing the last shell removes it.
    #[test]
    fn the_side_terminal_tab_tracks_live_shells() {
        let mut state = UiState::mock();
        state.side_tabs = vec![SideTabKind::Overview];
        state.active_side_tab = 0;
        assert!(!state.has_open_terminal());

        state.sync_terminal_side_tab();
        assert_eq!(state.side_tabs, vec![SideTabKind::Overview]);
        assert_eq!(state.active_side_tab_kind(), SideTabKind::Overview);

        let pane = state.active_pane_id;
        state
            .terminal
            .borrow_mut()
            .sessions
            .insert(pane, crate::terminal::TerminalSession::preview_screen("$ "));
        state.sync_terminal_side_tab();
        assert_eq!(
            state.side_tabs,
            vec![SideTabKind::Overview, SideTabKind::Terminal],
            "opening a shell adds the panel's Terminal tab"
        );
        assert_eq!(
            state.active_side_tab_kind(),
            SideTabKind::Overview,
            "adding the terminal tab does not steal the selection"
        );
        assert!(state.has_open_terminal());

        state.sync_terminal_side_tab();
        assert_eq!(
            state
                .side_tabs
                .iter()
                .filter(|kind| **kind == SideTabKind::Terminal)
                .count(),
            1,
            "a second frame never duplicates the tab"
        );

        state.terminal.borrow_mut().sessions.clear();
        state.sync_terminal_side_tab();
        assert_eq!(
            state.side_tabs,
            vec![SideTabKind::Overview],
            "closing the last shell removes the terminal tab"
        );
        assert!(!state.has_open_terminal());
    }

    /// The strip is an invariant, not a history: a Terminal tab left in a
    /// saved panel (or a stale fixture) is removed on the first sync when no
    /// terminal is actually open, and the selection falls back to Overview.
    #[test]
    fn a_stale_terminal_tab_is_removed_when_no_shell_is_open() {
        let mut state = UiState::mock();
        state.side_tabs = vec![SideTabKind::Overview, SideTabKind::Terminal];
        state.active_side_tab = 1;
        state.sync_terminal_side_tab();
        assert_eq!(
            state.side_tabs,
            vec![SideTabKind::Overview],
            "no live shell means no Terminal tab"
        );
        assert_eq!(state.active_side_tab_kind(), SideTabKind::Overview);
    }

    /// 1611: a file opened from the transcript replaces the generic Files tab
    /// with the file's own tab; a second file from chat updates that tab and
    /// never brings Files back. The explicit Files navigation is untouched.
    #[test]
    fn a_file_opened_from_chat_closes_files_and_uses_a_file_tab() {
        let mut state = UiState::mock();
        state.right_sidebar_open = false;
        state.side_tabs = vec![SideTabKind::Agent, SideTabKind::Files];
        state.active_side_tab = 1;
        state.side_files_show_explorer = true;

        state.open_file_from_chat("/tmp/chat/first.rs".to_string());
        assert!(
            !state.side_tabs.contains(&SideTabKind::Files),
            "the generic Files tab is gone: {:?}",
            state.side_tabs
        );
        assert_eq!(
            state
                .side_tabs
                .iter()
                .filter(|tab| **tab == SideTabKind::FileTab)
                .count(),
            1,
            "one file tab: {:?}",
            state.side_tabs
        );
        assert_eq!(state.active_side_tab_kind(), SideTabKind::FileTab);
        assert_eq!(state.side_file_tab.as_deref(), Some("/tmp/chat/first.rs"));
        assert!(state.right_sidebar_open);
        assert!(!state.side_files_show_explorer);

        state.open_file_from_chat("/tmp/chat/second.rs".to_string());
        assert!(!state.side_tabs.contains(&SideTabKind::Files));
        assert_eq!(
            state
                .side_tabs
                .iter()
                .filter(|tab| **tab == SideTabKind::FileTab)
                .count(),
            1,
            "the second file reuses the single file tab: {:?}",
            state.side_tabs
        );
        assert_eq!(state.active_side_tab_kind(), SideTabKind::FileTab);
        assert_eq!(state.side_file_tab.as_deref(), Some("/tmp/chat/second.rs"));
    }

    /// A chat file mention carrying `:line` opens the path without the suffix
    /// and stores the mentioned line's scroll position for the file view.
    #[test]
    fn opening_a_chat_file_mention_at_a_line_scrolls_to_that_line() {
        let mut state = UiState::mock();
        state.right_sidebar_open = false;
        state.side_tabs = vec![SideTabKind::Agent];

        state.open_file_from_chat("/tmp/chat/long.rs:120".to_string());
        assert_eq!(state.side_file_tab.as_deref(), Some("/tmp/chat/long.rs"));
        assert_eq!(state.side_file.as_deref(), Some("/tmp/chat/long.rs"));
        assert_eq!(state.active_side_tab_kind(), SideTabKind::FileTab);
        let scroll = state
            .file_scroll
            .get(&crate::state::SIDE_FILE_PANE_ID)
            .cloned()
            .expect("opened file pane has its scroll state");
        let expected = 119.0 * crate::ui::file_view::LINE_BOX;
        assert!(
            (scroll.borrow().offset() - expected).abs() < 0.01,
            "the file opens at the mentioned line: {} vs {expected}",
            scroll.borrow().offset()
        );

        // A plain path (no position) for a different file still opens at the
        // top, while a column suffix on the same file jumps to that line.
        state.open_file_from_chat("/tmp/chat/other.rs".to_string());
        let scroll = state
            .file_scroll
            .get(&crate::state::SIDE_FILE_PANE_ID)
            .cloned()
            .expect("scroll state");
        assert_eq!(scroll.borrow().offset(), 0.0);
        state.open_file_from_chat("/tmp/chat/long.rs:42:7".to_string());
        assert_eq!(state.side_file_tab.as_deref(), Some("/tmp/chat/long.rs"));
        let scroll = state
            .file_scroll
            .get(&crate::state::SIDE_FILE_PANE_ID)
            .cloned()
            .expect("scroll state");
        assert!(
            (scroll.borrow().offset() - 41.0 * crate::ui::file_view::LINE_BOX).abs() < 0.01
        );
    }

    /// 832: collapsing the sidebar starts one app-owned transition and the
    /// sheet inset is derived from the same eased fraction, while the side
    /// panel keeps its own width.
    #[test]
    fn collapsing_the_sidebar_animates_the_sheet_inset_without_moving_the_side_panel() {
        let mut state = UiState::mock();
        state.right_sidebar_open = true;
        state.sidebar_visible = false;
        state.start_sidebar_animation_from(1.0);
        let mut animation = state.sidebar_anim.expect("a collapse transition");
        animation.started = std::time::Instant::now() - super::super::SIDE_PANEL_ANIMATION / 2;
        state.sidebar_anim = Some(animation);
        let fraction = state.sidebar_fraction();
        assert!(fraction > 0.0 && fraction < 1.0, "mid collapse: {fraction}");
        let inset = crate::ui::shell::WORKSPACE_MARGIN * (1.0 - fraction);
        assert!(inset > 0.0 && inset < crate::ui::shell::WORKSPACE_MARGIN);
        assert_eq!(
            state.side_panel_fraction(),
            1.0,
            "the side panel is untouched"
        );
    }

    /// The card's status is the owning pane's own state: a running turn (and a
    /// turn held on an approval or a question) is `Waiting`, the failure it
    /// settles with is `Error`, a successful finish is `Success` and a stop is
    /// `Stopped`. A conversation no pane owns falls back to its messages.
    #[test]
    fn a_conversations_status_reads_the_pane_that_owns_it() {
        let mut state = UiState::mock();

        // The pane has observed no turn in this run — a restored conversation —
        // so its own answered history is what the card reports.
        assert_eq!(
            state.conversation_status("c1", true),
            ConversationStatus::Success
        );

        // A turn the app issued is running: the sidebar draws the running ring.
        state.begin_turn(1);
        assert_eq!(
            state.conversation_status("c1", true),
            ConversationStatus::Running
        );

        // A turn that finished while its conversation is on screen is read, so
        // the card stays neutral rather than turning green for the reader who
        // just watched it finish.
        state.begin_turn(1);
        state.finish_turn(1, TurnOutcome::Success);
        assert_eq!(
            state.conversation_status("c1", true),
            ConversationStatus::Default
        );

        // The failed turn it settles into is the red square, even though the
        // conversation holds an agent reply.
        state.begin_turn(1);
        state.apply_turn_error("c1", "model overloaded");
        assert_eq!(
            state.conversation_status("c1", true),
            ConversationStatus::Error
        );

        // A stopped turn is quiet again.
        state.begin_turn(1);
        state.stop_turn(1);
        assert_eq!(
            state.conversation_status("c1", true),
            ConversationStatus::Stopped
        );

        // A question the agent is waiting on is `Waiting` even with no turn
        // running, because the card's yellow is the user's turn to act.
        let mut waiting = UiState::mock();
        waiting.apply_ask_user("c1", "Deploy?", Vec::new());
        assert_eq!(
            waiting.conversation_status("c1", true),
            ConversationStatus::Waiting
        );

        // A conversation no pane holds is read from its own messages.
        assert_eq!(
            state.conversation_status("c2", true),
            ConversationStatus::Success
        );
        assert_eq!(
            state.conversation_status("c2", false),
            ConversationStatus::Default
        );
    }

    /// The statuses the sidebar draws are re-read from the pane runtime, so a
    /// turn settling colours its card without a store write.
    #[test]
    fn refreshing_the_statuses_colours_the_cards_the_panes_report() {
        let mut state = UiState::mock();
        state.begin_turn(1);
        state.refresh_conversation_statuses();
        let card = |state: &UiState, id: &str| {
            state
                .conversations
                .iter()
                .find(|entry| entry.id == id)
                .map(|entry| entry.status)
        };
        assert_eq!(card(&state, "c1"), Some(ConversationStatus::Running));
        assert_eq!(card(&state, "c2"), Some(ConversationStatus::Success));

        state.finish_turn(1, TurnOutcome::Success);
        state.refresh_conversation_statuses();
        assert_eq!(card(&state, "c1"), Some(ConversationStatus::Default));
    }

    /// The per-frame status pass writes only changed cards, and resolves each
    /// conversation's pane once; a settled frame writes nothing.
    #[test]
    fn refreshing_statuses_writes_only_the_cards_that_changed() {
        let mut state = UiState::mock();
        let _ = state.refresh_conversation_statuses_counted();
        assert_eq!(
            state.refresh_conversation_statuses_counted(),
            0,
            "a frame where nothing moved writes no status"
        );
        state.begin_turn(1);
        assert!(
            state.refresh_conversation_statuses_counted() >= 1,
            "starting a turn changes its card and writes it once"
        );
        assert_eq!(
            state.refresh_conversation_statuses_counted(),
            0,
            "a busy card already showing Running is not rewritten"
        );
        state.finish_turn(1, TurnOutcome::Success);
        assert!(state.refresh_conversation_statuses_counted() >= 1);
        assert_eq!(state.refresh_conversation_statuses_counted(), 0);
    }

    /// The per-frame tab-label pass skips tabs whose derived label did not
    /// change and rewrites one when its pane moves.
    #[test]
    fn refreshing_space_labels_writes_only_the_tabs_that_changed() {
        let mut state = UiState::mock();
        let _ = state.refresh_space_labels_counted();
        assert_eq!(state.refresh_space_labels_counted(), 0);
        let old_label = state.spaces[state.active_space].name.clone();
        state.conversations[0].name = "Q4 renamed subject".to_string();
        assert!(state.refresh_space_labels_counted() >= 1);
        assert_eq!(
            state.spaces[state.active_space].name, "Q4 renamed subject",
            "the renamed conversation's tab label follows it"
        );
        assert_ne!(old_label, state.spaces[state.active_space].name);
        assert_eq!(state.refresh_space_labels_counted(), 0);
    }

    /// A live turn's card keeps the preview it already shows. The harness
    /// appends the reply delta by delta, and following that would rewrite the
    /// card on every token; the refresh after the turn ends reads the finished
    /// text once.
    #[test]
    fn a_live_turn_keeps_the_card_preview_until_it_settles() {
        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = DesktopState::new(
            goble_core::store::Store::open_in_memory().expect("in-memory store"),
            goble_desktop_service::ThreadStore::new(dir.path()).expect("thread store"),
        );
        let chat = desktop.create_chat("Ada", None, None).expect("create chat");
        desktop
            .add_chat_message(&chat, "assistant", "the settled reply")
            .expect("settled reply");

        let mut state = UiState::mock();
        state
            .pane_sessions
            .get_mut(&1)
            .expect("pane 1")
            .conversation_id = chat.clone();
        state.conversations =
            vec![
                ConversationEntry::new(chat.clone(), "Ada", "the settled reply", "10:42")
                    .with_has_agent_reply(true),
            ];
        state.begin_turn(1);

        // The harness writes the reply as its deltas arrive.
        desktop
            .add_chat_message(&chat, "assistant", "the reply, half")
            .expect("streamed reply");
        state.refresh_conversations(&desktop);
        assert_eq!(
            state.conversations[0].last_response, "the settled reply",
            "a live turn does not rewrite the card's preview"
        );

        state.finish_turn(1, TurnOutcome::Success);
        state.refresh_conversations(&desktop);
        assert_eq!(
            state.conversations[0].last_response, "the reply, half",
            "the settled refresh reads the finished transcript"
        );
    }

    /// The whole path a new conversation's subject takes: it opens under the
    /// placeholder, its first prompt names it at once with a deterministic
    /// subject (a topic, not the message), the write is durable and the sidebar
    /// entry, the tab label and the pane's own bar all read the subject. The
    /// model-backed title request then replaces the fallback with a generated
    /// subject; later turns leave that subject alone, and a name the user typed
    /// is never taken back.
    #[test]
    fn a_new_conversation_is_named_from_its_first_prompt() {
        use goble_core::llm::{CompletionResponse, MockProvider};

        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = DesktopState::new(
            goble_core::store::Store::open_in_memory().expect("in-memory store"),
            goble_desktop_service::ThreadStore::new(dir.path()).expect("thread store"),
        );

        // A tab the sidebar's "New conversation" row opens: one pane on a
        // conversation created under the placeholder.
        let mut state = UiState::mock();
        let pane_id = state.active_pane_id;
        state.bind_pane_new_conversation_titled(pane_id, NEW_CONVERSATION_TITLE, Some(&desktop));
        let chat = state
            .pane_conversation_id(pane_id)
            .expect("the tab's conversation");
        state.refresh_space_labels();
        assert_eq!(
            state.spaces[state.active_space].name, NEW_AGENT_TAB_LABEL,
            "a conversation nobody has named opens on the placeholder tab label"
        );
        assert_eq!(state.pane_subject(pane_id), NEW_AGENT_TAB_LABEL);

        // The first prompt names it at once — there is no assistant reply in the
        // store yet — with the deterministic subject: the leading words of the
        // prompt, whitespace-normalised and capped, exactly as the reference's
        // fallback titles a session. The model may refine it afterwards.
        let prompt = "Arata un text colorat in chat";
        assert!(
            state.name_conversation_from_prompt(&chat, prompt, &desktop),
            "the first prompt is the one that names the conversation"
        );
        let fallback = "Arata un text colorat in chat";
        assert_eq!(
            desktop.list_chats()[0].title,
            fallback,
            "the deterministic subject is written to the store"
        );
        assert_eq!(
            fallback.split_whitespace().count(),
            prompt.split_whitespace().count(),
            "a short prompt keeps its own leading words"
        );

        // The `chats:updated` the write emits is what rebuilds the list: the
        // entry, the tab label and the pane bar all read the subject.
        state.refresh_conversations(&desktop);
        state.refresh_space_labels();
        assert_eq!(state.conversations[0].name, fallback);
        assert_eq!(
            state.spaces[state.active_space].name, fallback,
            "the topbar tab reads the conversation subject"
        );
        assert_eq!(
            state.pane_subject(pane_id),
            fallback,
            "the pane header reads the conversation subject"
        );

        // The model-backed request replaces the fallback with the generated
        // subject, and every surface reads the refined title after the refresh
        // the write's `chats:updated` triggers.
        let provider = MockProvider::new(
            "title-test",
            CompletionResponse::new("Colorful chat text", Vec::new()),
        );
        let runtime = tokio::runtime::Runtime::new().expect("build runtime");
        let generated = runtime
            .block_on(super::title::generate_and_store_title(
                &desktop,
                &provider,
                "title-test",
                "title-model",
                &chat,
                prompt,
            ))
            .expect("the generated subject");
        assert_eq!(generated, "Colorful chat text");
        assert_eq!(
            desktop.list_chats()[0].title,
            "Colorful chat text",
            "the generated subject is durable"
        );
        state.refresh_conversations(&desktop);
        state.refresh_space_labels();
        assert_eq!(state.conversations[0].name, "Colorful chat text");
        assert_eq!(state.spaces[state.active_space].name, "Colorful chat text");
        assert_eq!(state.pane_subject(pane_id), "Colorful chat text");

        // Later turns do not retitle the conversation: replies name nothing.
        assert!(
            !state.name_conversation_from_prompt(&chat, "Now make it green", &desktop),
            "a conversation a prompt already named keeps its name"
        );
        desktop
            .add_chat_message(&chat, "user", prompt)
            .expect("the prompt the turn ran");
        desktop
            .add_chat_message(&chat, "assistant", "Textul colorat apare acum in chat.")
            .expect("the agent's reply");
        state.refresh_conversations(&desktop);
        assert_eq!(
            state.conversations[0].name, "Colorful chat text",
            "the settled turn leaves the subject alone"
        );

        // A subject the user typed is never taken back.
        desktop
            .set_chat_title(&chat, "Planul de lansare")
            .expect("the user's rename");
        assert!(
            !state.name_conversation_from_prompt(&chat, "Something else entirely", &desktop),
            "a prompt does not rename a conversation the user named"
        );
        assert_eq!(
            runtime.block_on(super::title::generate_and_store_title(
                &desktop,
                &provider,
                "title-test",
                "title-model",
                &chat,
                prompt,
            )),
            None,
            "a user's name is not the app's to replace"
        );
        state.refresh_conversations(&desktop);
        assert_eq!(
            desktop.list_chats()[0].title,
            "Planul de lansare",
            "the conversation's own words do not take a user's name back"
        );

        // A conversation created under a subject the user typed is left alone
        // from the start — the create row's draft is the user's name.
        let named = desktop
            .create_chat("Ship the topbar", None, None)
            .expect("a conversation the user named");
        assert!(!state.name_conversation_from_prompt(&named, "fix the sidebar", &desktop));
        assert_eq!(
            desktop
                .list_chats()
                .into_iter()
                .find(|chat| chat.id == named)
                .map(|chat| chat.title),
            Some("Ship the topbar".to_string())
        );
    }

    /// The reference's fallback does not judge greetings: a pleasantry is still
    /// the first prompt, so it names the conversation with its own leading
    /// words. Only a prompt with nothing in it — blank, a slash command — leaves
    /// the placeholder standing.
    #[test]
    fn a_pleasantry_names_a_new_conversation_and_keeps_its_name() {
        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = DesktopState::new(
            goble_core::store::Store::open_in_memory().expect("in-memory store"),
            goble_desktop_service::ThreadStore::new(dir.path()).expect("thread store"),
        );
        let chat = desktop
            .create_chat(NEW_CONVERSATION_TITLE, None, None)
            .expect("a conversation nobody has named");
        let mut state = UiState::mock();
        assert!(
            state.name_conversation_from_prompt(&chat, "Thanks!", &desktop),
            "the pleasantry is still the conversation's first prompt"
        );
        assert_eq!(desktop.list_chats()[0].title, "Thanks!");
        // The first prompt is the only one that names it: a blank line and a
        // later turn leave the name it was given.
        assert!(!state.name_conversation_from_prompt(&chat, "   ", &desktop));
        assert!(!state.name_conversation_from_prompt(&chat, "fix the sidebar", &desktop));
        assert_eq!(desktop.list_chats()[0].title, "Thanks!");

        // A prompt with nothing to name at all keeps the placeholder, so the
        // first real message can still name the conversation.
        let blank = desktop
            .create_chat(NEW_CONVERSATION_TITLE, None, None)
            .expect("a second conversation nobody has named");
        assert!(!state.name_conversation_from_prompt(&blank, "   ", &desktop));
        assert!(!state.name_conversation_from_prompt(&blank, "/help", &desktop));
        assert_eq!(
            desktop
                .list_chats()
                .into_iter()
                .find(|chat| chat.id == blank)
                .map(|chat| chat.title),
            Some(NEW_CONVERSATION_TITLE.to_string())
        );
    }

    /// The deterministic subject is the leading words, capped at the reference's
    /// six words / 48 characters: a long first prompt gets a subject, not the
    /// message handed back.
    #[test]
    fn a_long_first_prompt_is_capped_to_a_subject() {
        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = DesktopState::new(
            goble_core::store::Store::open_in_memory().expect("in-memory store"),
            goble_desktop_service::ThreadStore::new(dir.path()).expect("thread store"),
        );
        let chat = desktop
            .create_chat(NEW_CONVERSATION_TITLE, None, None)
            .expect("a conversation nobody has named");
        let mut state = UiState::mock();
        let prompt = "Please refactor the sidebar and then make the topbar match the reference";
        assert!(state.name_conversation_from_prompt(&chat, prompt, &desktop));
        let title = desktop.list_chats()[0].title.clone();
        assert_eq!(title, "Please refactor the sidebar and then");
        assert_ne!(title, prompt, "the fallback is not the whole message");
        assert!(title.split_whitespace().count() <= 6);
        assert!(title.chars().count() <= 48);
    }

    /// A harness conversation the user named is not looked up in the harness's
    /// session store at all: the store is the filesystem, and a name the user
    /// typed is not the harness's to replace.
    #[test]
    fn a_harness_conversation_named_by_the_user_is_not_looked_up() {
        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = DesktopState::new(
            goble_core::store::Store::open_in_memory().expect("in-memory store"),
            goble_desktop_service::ThreadStore::new(dir.path()).expect("thread store"),
        );
        let chat = desktop
            .create_chat("Planul de lansare", Some("grok"), None)
            .expect("harness chat");
        desktop
            .set_chat_working_dir(&chat, "/Users/me/Projects/goble")
            .expect("working dir");

        let mut state = UiState::mock();
        state.refresh_conversations(&desktop);

        let card = state
            .conversations
            .iter()
            .find(|entry| entry.id == chat)
            .expect("the harness card");
        assert_eq!(card.name, "Planul de lansare");
        assert!(
            state.harness_title_attempts.is_empty(),
            "a named conversation is not read from the harness store"
        );
    }

    /// A harness conversation is opened without a directory of its own, so the
    /// pane that ran the harness names where its session store is read.
    #[test]
    fn a_harness_conversation_is_looked_up_where_its_pane_runs() {
        let mut state = UiState::mock();
        let harness = goble_core::harness::harness_by_id("grok").expect("grok harness");
        {
            let pane = state.pane_sessions.get_mut(&1).expect("pane 1");
            pane.conversation_id = "harness-chat".to_string();
            pane.path = "/Users/me/Projects/goble".to_string();
        }
        let chat = goble_desktop_service::Chat {
            id: "harness-chat".to_string(),
            title: "Grok".to_string(),
            provider: Some("grok".to_string()),
            model: None,
            agent_id: None,
            worker_id: None,
            workspace_routing: None,
            working_dir: None,
            updated_at: String::new(),
        };
        assert_eq!(
            state.harness_directory(&chat, harness, &[]),
            "/Users/me/Projects/goble",
            "the pane's directory names the harness conversation"
        );

        let stored = goble_desktop_service::Chat {
            working_dir: Some("/Users/me/Projects/other".to_string()),
            ..chat.clone()
        };
        assert_eq!(
            state.harness_directory(&stored, harness, &[]),
            "/Users/me/Projects/other",
            "a conversation that recorded its own directory keeps it"
        );

        let unbound = goble_desktop_service::Chat {
            id: "no-pane".to_string(),
            ..chat.clone()
        };
        assert_eq!(
            state.harness_directory(&unbound, harness, &[]),
            "",
            "a conversation no pane holds names no directory"
        );

        // A harness card that never recorded a directory takes the one its
        // siblings use, so its session store is still reachable.
        let sibling = goble_desktop_service::Chat {
            id: "sibling".to_string(),
            working_dir: Some("/Users/me/Projects/goble".to_string()),
            ..chat.clone()
        };
        assert_eq!(
            state.harness_directory(&unbound, harness, &[chat.clone(), sibling]),
            "/Users/me/Projects/goble",
            "a lone sibling directory names the unbound harness conversation"
        );

        let home = crate::state::home_directory().expect("a home directory");
        let title_path = goble_ui::path_util::join(&crate::state::display_path(&home), "Projects/goble");
        let legacy = goble_desktop_service::Chat {
            id: "legacy".to_string(),
            title: format!("Grok · {title_path}"),
            ..chat.clone()
        };
        assert_eq!(
            state.harness_directory(&legacy, harness, &[]),
            goble_ui::path_util::join(&home, "Projects/goble"),
            "the old title still names the directory its session store is read with"
        );
    }
}

/// The "workspace" group a conversation is listed under: the last segment of
/// the directory it works in.
///
/// A conversation with no project is not a workspace group. "No Project" is
/// represented by the home fallback workspace (1346), not by a project, so
/// such a conversation is listed under the plain "Conversations" heading —
/// flush with the other loose rows — never under a project/default workspace
/// or a generic "general" group. Choosing a project later writes that project's
/// directory onto the conversation (`set_chat_working_dir`), so the next
/// refresh reads it back and moves the row under the project's own group. A
/// conversation that has not run anywhere is loose too; only a real filesystem
/// root keeps the `General` fallback.
pub fn conversation_group(directory: Option<&str>) -> String {
    let Some(directory) = directory.map(str::trim).filter(|d| !d.is_empty()) else {
        // Conversations that have not run in a directory are listed under a
        // plain "Conversations" heading: no folder icon and no workspace menu.
        return "Conversations".to_string();
    };
    // 1745: the no-project fallback workspace is not a project. Grouping it by
    // its home directory's last segment would file it under a "General" (or
    // the user's name) section, which is exactly the generic project group the
    // owner does not want.
    if crate::state::is_no_project_workspace(directory) {
        return "Conversations".to_string();
    }
    let normalized = goble_ui::path_util::normalize(directory);
    if normalized.is_empty() {
        return "General".to_string();
    }
    if goble_ui::path_util::is_root(&normalized) {
        return "General".to_string();
    }
    let name = goble_ui::path_util::basename(&normalized);
    if name.is_empty() {
        "General".to_string()
    } else {
        name.to_string()
    }
}

#[cfg(test)]
mod conversation_group_tests {
    use super::conversation_group;

    /// 1745: "No Project" is the home fallback workspace, so it is a loose
    /// conversation under "Conversations" — never a "General" or project group.
    #[test]
    fn a_no_project_conversation_is_a_loose_conversation() {
        let home = crate::state::home_workspace_path();
        assert_eq!(conversation_group(None), "Conversations");
        assert_eq!(conversation_group(Some("")), "Conversations");
        assert_eq!(conversation_group(Some("   ")), "Conversations");
        assert_eq!(conversation_group(Some(&home)), "Conversations");
        assert_eq!(
            conversation_group(Some(&format!(
                "{}{}",
                goble_ui::path_util::trim_trailing_separators(&home),
                goble_ui::path_util::preferred_separator(&home)
            ))),
            "Conversations",
            "a trailing separator is the same home workspace"
        );
        assert_ne!(
            conversation_group(Some(&home)),
            "General",
            "no project must not become the generic general section"
        );
    }

    /// Choosing a project writes its directory onto the conversation, which is
    /// what makes the next refresh list the row under the project's group.
    #[test]
    fn a_project_directory_keeps_its_last_segment() {
        assert_eq!(
            conversation_group(Some("/srv/work/acme-storefront")),
            "acme-storefront"
        );
        assert_eq!(
            conversation_group(Some("/srv/work/acme-storefront/")),
            "acme-storefront"
        );
        // Only the filesystem root keeps the legacy fallback.
        assert_eq!(conversation_group(Some("/")), "General");
    }

    #[test]
    fn windows_and_unc_project_directories_keep_their_last_segment() {
        assert_eq!(
            conversation_group(Some(r"C:\Users\me\Projects\goble")),
            "goble"
        );
        assert_eq!(
            conversation_group(Some(r"C:\Users\me\Projects\goble\")),
            "goble"
        );
        assert_eq!(
            conversation_group(Some(r"\\server\share\team\acme-storefront")),
            "acme-storefront"
        );
        assert_eq!(conversation_group(Some(r"C:\")), "General");
    }
}

#[cfg(test)]
mod animation_tests {
    use super::*;

    /// The width transition is a 210 ms ease-out inside the owner's 180–240 ms
    /// window: it starts at the closed fraction, lands on the open one, and
    /// moves fastest at the beginning.
    #[test]
    fn the_side_panel_transition_is_a_short_ease_out() {
        let started = std::time::Instant::now();
        let animation = super::super::SidePanelAnimation {
            started,
            from: 0.0,
            to: 1.0,
        };
        assert_eq!(animation.fraction_at(started), 0.0);
        let quarter = animation.fraction_at(started + std::time::Duration::from_millis(52));
        let half = animation.fraction_at(started + std::time::Duration::from_millis(105));
        let landed = animation.fraction_at(started + super::super::SIDE_PANEL_ANIMATION);
        assert!(
            (landed - 1.0).abs() < 1e-5,
            "the transition lands on the open width: {landed}"
        );
        assert!(
            half > quarter && quarter > 0.0,
            "the panel keeps growing through the transition: {quarter} -> {half}"
        );
        // Ease-out: the first quarter of the time covers more than a quarter of
        // the distance.
        assert!(
            quarter > 0.25,
            "the transition eases out, got {quarter} after a quarter of the time"
        );
        assert!(
            (super::super::SIDE_PANEL_ANIMATION.as_millis() as i64 - 210).abs() <= 30,
            "the duration stays inside the owner's 180–240 ms window"
        );
    }
    #[test]
    fn closing_the_browser_tab_requests_native_webview_destroy() {
        let mut state = UiState::mock();
        state.side_tabs = vec![SideTabKind::Overview, SideTabKind::Browser];
        state.active_side_tab = 1;
        assert!(!state.browser_close_requested.get());

        // Switching to another tab hides the WebView; it does not destroy it.
        state.select_side_tab(0);
        assert!(!state.browser_close_requested.get());

        state.close_side_tab(1);
        assert!(
            state.browser_close_requested.get(),
            "closing the Browser tab destroys the native WebView"
        );
    }

}
