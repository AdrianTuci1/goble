use std::time::{Duration, Instant};

use super::*;

fn state_with_desktop() -> (tempfile::TempDir, UiState, std::sync::Arc<DesktopState>) {
    let dir = tempfile::tempdir().expect("temp thread store");
    let desktop = DesktopState::new(
        goble_core::store::Store::open_in_memory().expect("open store"),
        goble_desktop_service::ThreadStore::new(dir.path()).expect("thread store"),
    );
    let mut state = UiState::mock();
    state.pane_sessions.get_mut(&1).unwrap().conversation_id = String::new();
    state.pane_runtime.remove(&1);
    (dir, state, desktop)
}

/// 762: a pane refresh reads the latest page only, and each older request
/// prepends one page until the store says there is no more.
#[test]
fn refresh_and_load_older_read_one_page_at_a_time() {
    let (_dir, mut state, desktop) = state_with_desktop();
    let conv = desktop.create_chat("Paged", None, None).unwrap();
    for index in 0..150 {
        desktop
            .add_chat_message(&conv, "user", &format!("row {index}"))
            .unwrap();
    }
    state.pane_sessions.get_mut(&1).unwrap().conversation_id = conv.clone();

    state.refresh_pane_page(1, &conv, &desktop);
    let rt = state.pane_runtime.get(&1).unwrap();
    assert_eq!(rt.messages.len(), CHAT_PAGE_LIMIT);
    assert_eq!(rt.loaded_rows.len(), CHAT_PAGE_LIMIT);
    assert_eq!(rt.messages.last().unwrap().fragments.len(), 1);
    let page = state.chat_page(&conv).expect("a page state");
    assert!(page.has_more);
    let first_cursor = page.before_cursor;

    assert!(state.load_older_chat_page(1, &desktop));
    assert_eq!(state.pane_runtime.get(&1).unwrap().messages.len(), 120);
    assert!(state.chat_page(&conv).unwrap().has_more);
    assert_ne!(state.chat_page(&conv).unwrap().before_cursor, first_cursor);

    assert!(state.load_older_chat_page(1, &desktop));
    assert_eq!(state.pane_runtime.get(&1).unwrap().messages.len(), 150);
    assert!(!state.chat_page(&conv).unwrap().has_more);
    assert!(
        !state.load_older_chat_page(1, &desktop),
        "nothing older is left"
    );
    // Loading older work folds the completed turns it brought in; the map is
    // app-owned so opening one survives later frames.
    assert!(
        state.turn_fold.borrow().values().any(|folded| *folded),
        "older completed turns arrive folded"
    );
}

/// 763: the scroll-edge request is debounced, and a reader away from the top
/// never triggers it.
#[test]
fn scroll_edge_requests_are_debounced_and_top_bounded() {
    let (_dir, mut state, desktop) = state_with_desktop();
    let conv = desktop.create_chat("Paged", None, None).unwrap();
    for index in 0..150 {
        desktop
            .add_chat_message(&conv, "user", &format!("row {index}"))
            .unwrap();
    }
    state.pane_sessions.get_mut(&1).unwrap().conversation_id = conv.clone();
    state.refresh_pane_page(1, &conv, &desktop);
    assert_eq!(state.pane_runtime.get(&1).unwrap().messages.len(), 60);

    // Away from the top: no request.
    state
        .pane_scroll(1)
        .borrow_mut()
        .restore_position(400.0, false);
    let now = Instant::now();
    assert!(!state.maybe_load_older_near_top(1, &desktop, now));
    assert_eq!(state.pane_runtime.get(&1).unwrap().messages.len(), 60);

    // At the top: one request, and a second wheel event inside the debounce
    // window is refused.
    state
        .pane_scroll(1)
        .borrow_mut()
        .restore_position(0.0, false);
    assert!(state.maybe_load_older_near_top(1, &desktop, now));
    assert_eq!(state.pane_runtime.get(&1).unwrap().messages.len(), 120);
    assert!(!state.maybe_load_older_near_top(1, &desktop, now + Duration::from_millis(10)));
    assert_eq!(state.pane_runtime.get(&1).unwrap().messages.len(), 120);
    // Outside the window it is allowed again.
    assert!(state.maybe_load_older_near_top(1, &desktop, now + CHAT_PAGE_DEBOUNCE * 2));
    assert_eq!(state.pane_runtime.get(&1).unwrap().messages.len(), 150);
}

/// 763: each conversation remembers its own reading position. Rebinding the
/// pane saves the old conversation's offset and restores the new one's.
#[test]
fn per_conversation_scroll_positions_are_recalled() {
    let (_dir, mut state, desktop) = state_with_desktop();
    let first = desktop.create_chat("First", None, None).unwrap();
    let second = desktop.create_chat("Second", None, None).unwrap();
    for index in 0..80 {
        desktop
            .add_chat_message(&first, "user", &format!("first {index}"))
            .unwrap();
        desktop
            .add_chat_message(&second, "user", &format!("second {index}"))
            .unwrap();
    }
    state.pane_sessions.get_mut(&1).unwrap().conversation_id = first.clone();
    state.refresh_pane_page(1, &first, &desktop);
    state
        .pane_scroll(1)
        .borrow_mut()
        .restore_position(321.0, false);
    state.remember_chat_scroll(&first, 1);

    // The pane follows the sidebar selection to another conversation: its
    // refresh saves the first position and starts the second at the tail.
    state.pane_sessions.get_mut(&1).unwrap().conversation_id = second.clone();
    state.refresh_pane_page(1, &second, &desktop);
    state
        .pane_scroll(1)
        .borrow_mut()
        .restore_position(77.0, false);
    state.remember_chat_scroll(&second, 1);

    // Back to the first: the reader's offset is recalled, not the tail.
    state.pane_sessions.get_mut(&1).unwrap().conversation_id = first.clone();
    state.refresh_pane_page(1, &first, &desktop);
    let restored = state.pane_scroll(1).borrow().position();
    assert_eq!(restored, (321.0, false));

    // And the second conversation still remembers its own place.
    state.restore_chat_scroll(&second, 1);
    assert_eq!(state.pane_scroll(1).borrow().position(), (77.0, false));
}
