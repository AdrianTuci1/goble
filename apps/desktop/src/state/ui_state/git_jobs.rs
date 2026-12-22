//! UiState bindings for the desktop git-job cancellation registry.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use super::*;
use crate::git_process::GitJobHandle;

impl UiState {
    /// Register a new git job tied to `pane_id` (or only to the window) and
    /// return its cancellation/completion handle.
    pub fn start_git_job(&mut self, pane_id: Option<u64>) -> GitJobHandle {
        self.git_jobs.borrow_mut().register(pane_id)
    }

    /// Cancel every git job a closing pane started.
    pub fn cancel_git_jobs_for_pane(&mut self, pane_id: u64) {
        self.git_jobs.borrow_mut().cancel_pane(pane_id);
    }

    /// Cancel every in-flight git job when the window shuts down.
    pub fn shutdown_git_jobs(&self) {
        self.git_jobs.borrow_mut().cancel_all();
    }

    /// The window-wide cancellation flag used by synchronous git reads that
    /// are not attached to a single job handle (diff first-read, file menu).
    pub(crate) fn git_window_cancel(&self) -> Arc<AtomicBool> {
        self.git_jobs.borrow().window_cancel()
    }
}
