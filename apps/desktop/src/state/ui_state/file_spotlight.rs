//! 849–851: the side panel's "Open File" spotlight.
//!
//! The launcher does not show a tree surface: it opens a centered overlay
//! listing the workspace's real files, newest first. The list is read from the
//! workspace when the overlay opens, the query narrows it, and choosing a row
//! opens that file in a side-panel tab with the tree beside it.

use std::path::Path;

use super::recent;
use super::*;

/// Whether `path` is a Markdown document: the two extensions the File tab
/// offers a formatted preview for.
pub fn is_markdown_file(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| matches!(extension.to_ascii_lowercase().as_str(), "md" | "markdown"))
}

/// Whether `path` is a skill document (`SKILL.md`). A skill file opens in the
/// formatted document view so its front matter is parsed into document
/// metadata instead of appearing as raw YAML/source lines.
pub fn is_skill_document(path: &str) -> bool {
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("SKILL.md"))
}

impl UiState {
    /// Open the "Open File" spotlight, re-reading the workspace's files. The
    /// launcher action and the Files tab's folder control both land here.
    pub fn open_file_spotlight(&mut self) {
        self.recent_files =
            recent::scan_recent_files(&self.active_working_directory());
        self.file_spotlight_open = true;
        self.file_spotlight_query.clear();
        self.file_spotlight_expanded = false;
        self.file_spotlight_selected = 0;
    }

    /// Dismiss the spotlight without opening anything.
    pub fn close_file_spotlight(&mut self) {
        self.file_spotlight_open = false;
        self.file_spotlight_query.clear();
        self.file_spotlight_expanded = false;
        self.file_spotlight_selected = 0;
    }

    /// Narrow the recent-file list. A new query starts from the first row and
    /// folds the "Show N more…" list back to its first four.
    pub fn set_file_spotlight_query(&mut self, query: String) {
        self.file_spotlight_query = query;
        self.file_spotlight_selected = 0;
        self.file_spotlight_expanded = false;
    }

    /// Move the keyboard selection through the filtered rows, wrapping at both
    /// ends.
    pub fn move_file_spotlight(&mut self, step: i32) {
        let len = recent::filter_recent_files(&self.recent_files, &self.file_spotlight_query).len();
        if len == 0 {
            self.file_spotlight_selected = 0;
            return;
        }
        self.file_spotlight_selected = (self.file_spotlight_selected as i32 + step)
            .rem_euclid(len as i32) as usize;
    }

    /// Expand the list past its first four rows, or fold it back.
    pub fn toggle_file_spotlight_expanded(&mut self) {
        self.file_spotlight_expanded = !self.file_spotlight_expanded;
    }

    /// Open the filtered row at `index` (the keyboard selection when `None`) in
    /// the side panel, then close the spotlight.
    pub fn activate_file_spotlight(&mut self, index: Option<usize>) {
        let rows = recent::filter_recent_files(&self.recent_files, &self.file_spotlight_query);
        let picked = index.unwrap_or(self.file_spotlight_selected);
        let Some(path) = rows.get(picked).map(|file| file.path.clone()) else {
            return;
        };
        self.close_file_spotlight();
        self.open_file_side(path);
    }

    /// 1318: navigate a File-tab breadcrumb popover to a folder. The folder is
    /// revealed in the tab's own tree (its ancestors and itself expanded) so
    /// the selection lands on a visible row, and the tab keeps its file.
    pub fn reveal_side_folder(&mut self, path: String) {
        self.side_file_tree_open = true;
        self.right_sidebar_open = true;
        let root = self.active_working_directory();
        let root = root.trim_end_matches('/');
        if root.is_empty() || path != root && !path.starts_with(&format!("{root}/")) {
            return;
        }
        self.explorer_expanded.insert(root.to_string());
        let mut current = path.trim_end_matches('/').to_string();
        while current.len() > root.len() {
            self.explorer_expanded.insert(current.clone());
            match current.rsplit_once('/') {
                Some((parent, _)) => current = parent.to_string(),
                None => break,
            }
        }
    }

    /// 848: show or hide the tree column beside the side-panel file.
    pub fn toggle_side_file_tree(&mut self) {
        self.side_file_tree_open = !self.side_file_tree_open;
    }

    /// 1360: switch the File tab between the formatted Markdown preview and
    /// the source editor. Only a Markdown document has the second mode, so any
    /// other file ignores the toggle. The choice is stored by path, which is
    /// what makes it survive leaving the tab and coming back to the file.
    pub fn toggle_side_file_markdown(&mut self) {
        let Some(path) = self
            .side_file
            .clone()
            .or_else(|| self.side_file_tab.clone())
        else {
            return;
        };
        if !is_markdown_file(&path) {
            return;
        }
        let formatted = !self.side_file_formatted;
        self.side_file_formatted = formatted;
        self.markdown_preview_modes.insert(path, formatted);
    }

    /// The mode a Markdown document opens in: the one the user last chose for
    /// this path, or source (the ordinary editor) when it has never been
    /// toggled.
    pub(crate) fn remembered_markdown_preview(&self, path: &str) -> bool {
        self.markdown_preview_modes
            .get(path)
            .copied()
            .unwrap_or_else(|| is_skill_document(path))
    }
}
