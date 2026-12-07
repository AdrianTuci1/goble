//! The side-panel file tab's Find bar state (1299/1300).
//!
//! The query, the three options, the current match and the pending scroll are
//! app-owned so they survive the per-frame rebuild of the element tree. The
//! matches themselves are derived from the file the snapshot read, not stored
//! here; the bar's next/previous steps only need the count the last frame
//! reported, which is what `file_find_total` carries.

use super::UiState;

impl UiState {
    /// Open the file tab's Find bar. An existing query is kept, so reopening
    /// the bar finds the same text again, but the first match is current.
    pub fn open_file_find(&mut self) {
        self.file_find_open = true;
        self.file_find_focus = true;
        self.file_find_current = 0;
        *self.file_find_scroll_pending.borrow_mut() = !self.file_find_query.is_empty();
    }

    /// Close the bar and restore the plain code view.
    pub fn close_file_find(&mut self) {
        self.file_find_open = false;
        self.file_find_focus = false;
        self.file_find_current = 0;
        *self.file_find_scroll_pending.borrow_mut() = false;
    }

    pub fn toggle_file_find(&mut self) {
        if self.file_find_open {
            self.close_file_find();
        } else {
            self.open_file_find();
        }
    }

    /// A new query starts at its first match and asks the viewer to reveal it.
    pub fn set_file_find_query(&mut self, query: String) {
        self.file_find_caret = query.chars().count();
        self.file_find_scroll = 0.0;
        self.file_find_query = query;
        self.file_find_current = 0;
        *self.file_find_scroll_pending.borrow_mut() = !self.file_find_query.is_empty();
    }

    /// The field's caret, shared with the query so a rebuild keeps the
    /// insertion point where the user left it.
    pub fn set_file_find_caret(&mut self, caret: usize, scroll: f32) {
        self.file_find_caret = caret;
        self.file_find_scroll = scroll;
    }

    pub fn set_file_find_focus(&mut self, focused: bool) {
        self.file_find_focus = focused;
    }

    fn reset_file_find_results(&mut self) {
        self.file_find_current = 0;
        *self.file_find_scroll_pending.borrow_mut() = !self.file_find_query.is_empty();
    }

    pub fn toggle_file_find_case(&mut self) {
        self.file_find_case_sensitive = !self.file_find_case_sensitive;
        self.reset_file_find_results();
    }

    pub fn toggle_file_find_whole_word(&mut self) {
        self.file_find_whole_word = !self.file_find_whole_word;
        self.reset_file_find_results();
    }

    pub fn toggle_file_find_regex(&mut self) {
        self.file_find_regex = !self.file_find_regex;
        self.reset_file_find_results();
    }

    /// Step to the next match, wrapping at the end. The current index is enough
    /// for the next step: the last frame reported the match count.
    pub fn next_file_find(&mut self) {
        let total = *self.file_find_total.borrow();
        self.file_find_current = if total == 0 {
            0
        } else {
            (self.file_find_current % total + 1) % total
        };
        *self.file_find_scroll_pending.borrow_mut() = total > 0;
    }

    /// Step to the previous match, wrapping at the start.
    pub fn previous_file_find(&mut self) {
        let total = *self.file_find_total.borrow();
        self.file_find_current = if total == 0 {
            0
        } else if self.file_find_current % total == 0 {
            total - 1
        } else {
            (self.file_find_current % total) - 1
        };
        *self.file_find_scroll_pending.borrow_mut() = total > 0;
    }
}
