//! The global-search worker kick-off.

use super::*;

/// Run the global search over the active pane's working directory and store the
/// rows. The query field calls this when the query changes, never per frame:
/// the search reads every file under the root, so it runs on the worker's own
/// thread and the frame collects the answer when it lands. Clearing the query
/// abandons a walk in flight and clears the results rather than searching for
/// nothing.
pub(super) fn run_global_search(state: &mut UiState) {
    let query = state.global_search_query.clone();
    if query.trim().is_empty() {
        state.global_search_worker.cancel();
        state.global_search_debounce.cancel();
        state.global_search_rows.clear();
        state.global_search_searched = false;
        state.global_search_error = None;
        return;
    }
    let root = state.active_working_directory();
    // Schedule the walk behind the quiet-period gate: a superseded query is
    // abandoned immediately, and the worker only starts once typing rests.
    state.global_search_worker.cancel();
    state
        .global_search_debounce
        .schedule(root, query, std::time::Instant::now());
    // Until the walk answers, the summary says it is still searching. The rows
    // of the previous query stay on screen meanwhile, so typing does not blank
    // the band on every keystroke.
    state.global_search_searched = false;
    state.global_search_error = None;
}
