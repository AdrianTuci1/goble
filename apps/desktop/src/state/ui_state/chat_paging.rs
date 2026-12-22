//! Paged transcript history and per-conversation reading positions.
//!
//! A pane keeps only the pages it has loaded: the latest page on mount, then
//! older pages requested by the top-edge sentinel (or explicitly by its row).
//! The store query is index-bounded by `(chat_id, seq)`; the app never loads a
//! whole conversation to draw one screen. The scroll policy lives in
//! `goble-ui` (`ScrollState`); this module records positions per conversation
//! and keeps the app-owned fold map for completed turns.

use std::time::Instant;

use super::*;

impl UiState {
    /// The pane's conversation id, when it has one.
    pub(crate) fn pane_chat_id(&self, pane_id: u64) -> Option<String> {
        self.pane_sessions
            .get(&pane_id)
            .map(|session| session.conversation_id.clone())
            .filter(|id| !id.is_empty())
    }

    /// Remember `pane_id`'s reading position under `conversation_id`.
    pub fn remember_chat_scroll(&mut self, conversation_id: &str, pane_id: u64) {
        if conversation_id.is_empty() {
            return;
        }
        let (offset, pinned) = self.pane_scroll(pane_id).borrow().position();
        self.conversation_scroll.insert(
            conversation_id.to_string(),
            ChatScrollMemory { offset, pinned },
        );
    }

    /// Restore the reading position remembered for `conversation_id` into the
    /// pane's scroll state. A conversation with no memory starts following the
    /// tail.
    pub fn restore_chat_scroll(&mut self, conversation_id: &str, pane_id: u64) {
        let memory = self
            .conversation_scroll
            .get(conversation_id)
            .copied()
            .unwrap_or(ChatScrollMemory {
                offset: 0.0,
                pinned: true,
            });
        let scroll = self
            .pane_chat_scroll
            .entry(pane_id)
            .or_insert_with(|| Rc::new(RefCell::new(ScrollState::following())))
            .clone();
        scroll
            .borrow_mut()
            .restore_position(memory.offset, memory.pinned);
    }

    /// Merge the newest page into the rows the pane already loaded. The latest
    /// page replaces its own overlapping rows; every older loaded row is kept,
    /// in order, so a refresh never throws away the reader's loaded window.
    fn merge_latest_page(
        loaded: &[goble_desktop_service::ChatMessage],
        latest: &[goble_desktop_service::ChatMessage],
    ) -> Vec<goble_desktop_service::ChatMessage> {
        if latest.is_empty() {
            return Vec::new();
        }
        let latest_ids: std::collections::HashSet<&str> =
            latest.iter().map(|row| row.id.as_str()).collect();
        let mut merged: Vec<goble_desktop_service::ChatMessage> = loaded
            .iter()
            .filter(|row| !latest_ids.contains(row.id.as_str()))
            .cloned()
            .collect();
        merged.extend(latest.iter().cloned());
        merged
    }

    /// Refresh one pane's transcript from its conversation's latest page. A
    /// pane switching conversations saves the old position, starts from the new
    /// conversation's latest page and restores what was remembered for it.
    pub(crate) fn refresh_pane_page(
        &mut self,
        pane_id: u64,
        conversation_id: &str,
        desktop: &DesktopState,
    ) {
        let switching = self
            .pane_runtime
            .get(&pane_id)
            .map(|rt| rt.loaded_for != conversation_id)
            .unwrap_or(true);
        if switching {
            if let Some(previous) = self
                .pane_runtime
                .get(&pane_id)
                .map(|rt| rt.loaded_for.clone())
                .filter(|previous| !previous.is_empty())
            {
                self.remember_chat_scroll(&previous, pane_id);
            }
            if let Some(rt) = self.pane_runtime.get_mut(&pane_id) {
                rt.loaded_rows.clear();
                rt.loaded_for = conversation_id.to_string();
            }
            self.chat_pages.remove(conversation_id);
            self.restore_chat_scroll(conversation_id, pane_id);
        }

        self.refresh_work.pane_page_reads += 1;
        let latest = match desktop.list_chat_messages_page(conversation_id, None, CHAT_PAGE_LIMIT) {
            Ok(page) => page,
            Err(error) => {
                log::warn!("list_chat_messages_page({conversation_id}): {error}");
                let page = self
                    .chat_pages
                    .entry(conversation_id.to_string())
                    .or_default();
                page.status = goble_ui::elements::HistoryLoadStatus::Error;
                return;
            }
        };
        let rt = self.pane_runtime.entry(pane_id).or_default();
        rt.loaded_rows = Self::merge_latest_page(&rt.loaded_rows, &latest.messages);
        let fresh = latest.messages.is_empty() && rt.loaded_rows.is_empty();
        rt.messages = rt.parse_cache.resolve(&rt.loaded_rows).into();
        let page = self
            .chat_pages
            .entry(conversation_id.to_string())
            .or_insert_with(|| ChatPageState {
                has_more: latest.has_more,
                before_cursor: latest.before_cursor,
                status: goble_ui::elements::HistoryLoadStatus::Idle,
                last_request: None,
            });
        if switching || fresh {
            page.has_more = latest.has_more;
            page.before_cursor = latest.before_cursor;
            page.status = goble_ui::elements::HistoryLoadStatus::Idle;
        }
    }

    /// Load the next older page into `pane_id`'s transcript. Returns whether a
    /// page was read. This is the explicit path (the sentinel's row and its
    /// retry); the scroll-edge path is [`Self::maybe_load_older_near_top`],
    /// which debounces repeated wheel events.
    pub fn load_older_chat_page(&mut self, pane_id: u64, desktop: &DesktopState) -> bool {
        let Some(conversation_id) = self.pane_chat_id(pane_id) else {
            return false;
        };
        let Some(page) = self.chat_pages.get(&conversation_id).cloned() else {
            return false;
        };
        if !page.has_more || !page.status.can_request() {
            return false;
        }
        let Some(cursor) = page.before_cursor else {
            return false;
        };
        self.chat_pages
            .entry(conversation_id.clone())
            .or_default()
            .status = goble_ui::elements::HistoryLoadStatus::Loading;
        let now = Instant::now();
        match desktop.list_chat_messages_page(&conversation_id, Some(cursor), CHAT_PAGE_LIMIT) {
            Ok(older) => {
                let rt = self.pane_runtime.entry(pane_id).or_default();
                let mut rows = older.messages.clone();
                rows.extend(rt.loaded_rows.drain(..));
                rt.loaded_rows = rows;
                rt.messages = rt.parse_cache.resolve(&rt.loaded_rows).into();
                // Completed turns beyond the newest loaded one start folded, so
                // a page of older work reads as batch summaries instead of
                // expanding every historical row at once. The map is app-owned,
                // so opening one of them survives later rebuilds.
                for row in &older.messages {
                    if row.role == "user" {
                        self.turn_fold.borrow_mut().insert(row.id.clone(), true);
                    }
                }
                let entry = self.chat_pages.entry(conversation_id.clone()).or_default();
                entry.has_more = older.has_more;
                entry.before_cursor = older.before_cursor;
                entry.status = goble_ui::elements::HistoryLoadStatus::Idle;
                entry.last_request = Some(now);
                // The next layout adds the prepended height to the reader's
                // offset, which is what keeps the anchor row still.
                self.pane_scroll(pane_id).borrow_mut().begin_prepend();
                true
            }
            Err(error) => {
                log::warn!("list_chat_messages_page({conversation_id}, older): {error}");
                let entry = self.chat_pages.entry(conversation_id).or_default();
                entry.status = goble_ui::elements::HistoryLoadStatus::Error;
                entry.last_request = Some(now);
                false
            }
        }
    }

    /// The scroll-edge trigger: when the reader is within
    /// [`CHAT_PAGE_EDGE`] of the loaded page's top and no request is in flight
    /// or inside the debounce window, load one older page.
    pub fn maybe_load_older_near_top(
        &mut self,
        pane_id: u64,
        desktop: &DesktopState,
        now: Instant,
    ) -> bool {
        let Some(conversation_id) = self.pane_chat_id(pane_id) else {
            return false;
        };
        let can = self
            .chat_pages
            .get(&conversation_id)
            .map(|page| page.can_load_older(now))
            .unwrap_or(false);
        if !can {
            return false;
        }
        let offset = self.pane_scroll(pane_id).borrow().offset();
        if offset > CHAT_PAGE_EDGE {
            return false;
        }
        self.load_older_chat_page(pane_id, desktop)
    }

    /// Ask every mounted chat pane whose transcript sits at its top edge for
    /// one older page. Called once per frame before the snapshot is taken.
    pub fn maybe_load_older_for_visible_panes(&mut self, desktop: &DesktopState) {
        let panes: Vec<u64> = self.pane_runtime.keys().copied().collect();
        let now = Instant::now();
        for pane_id in panes {
            self.maybe_load_older_near_top(pane_id, desktop, now);
        }
    }

    /// The paged-history state for a conversation, for the transcript's
    /// top-edge sentinel. A conversation never opened has no state.
    pub fn chat_page(&self, conversation_id: &str) -> Option<&ChatPageState> {
        self.chat_pages.get(conversation_id)
    }
}
