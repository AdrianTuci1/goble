//! MD: the sidebar's Command/Ctrl shortcut labels are real actions.
//!
//! While the chord modifier is held the sidebar advertises `N` on the New
//! conversation row and `1`..`9` on the visible conversation cards. These cases
//! dispatch the actual key events through the whole app tree — not just chip
//! rendering — and verify that Cmd/Ctrl+N opens/focuses a fresh conversation
//! and Cmd/Ctrl+1..9 selects the card whose number matches, in expanded and
//! collapsed sidebars, with fewer than nine conversations, and with the
//! keyboard in the composer versus elsewhere.

use super::*;
use goble_ui::elements::ConversationEntry;
use goble_ui::event::{DispatchedEvent, ModifiersState};
use goble_ui::geometry::vec2f;
use goble_ui::render::RenderCommand;
use goble_ui::test_util::render_element;
use goble_ui::EventContext;

/// The platform's chord modifier as the key events report it: Command on
/// macOS, Ctrl everywhere else.
fn chord_modifier() -> ModifiersState {
    let mut modifiers = ModifiersState::default();
    if cfg!(target_os = "macos") {
        modifiers.command = true;
    } else {
        modifiers.ctrl = true;
    }
    modifiers
}

fn frame_at(root: &mut Box<dyn Element>, app: &AppContext, width: f32) -> Vec<RenderCommand> {
    render_element(root, vec2f(width, 768.0), app)
}

/// A key event through the whole app tree after a frame at `width`, so the
/// actions exist and the responsive sidebar state reflects the window size.
fn press_at(
    root: &mut Box<dyn Element>,
    app: &AppContext,
    width: f32,
    key: &str,
    modifiers: ModifiersState,
) -> bool {
    let _ = frame_at(root, app, width);
    let mut ctx = EventContext::default();
    root.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: key.to_string(),
            modifiers,
        },
        &mut ctx,
        app,
    )
}

fn root_over(desktop: &Arc<DesktopState>, app: &AppContext) -> RootView {
    let view = RootView::new(app, desktop, None);
    {
        let state = view.state_rc();
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.show_onboarding_tip = false;
        s.onboarding_open = false;
        s.right_sidebar_open = false;
        s.crons_open = false;
        s.sidebar_visible = true;
        s.conversations_expanded = true;
        *s.sidebar_flat_list.borrow_mut() = false;
        *s.sidebar_recent_first.borrow_mut() = true;
        s.sidebar_workspaces.clear();
        s.starred_conversations.clear();
        s.collapsed_sections.clear();
    }
    view
}

/// Seed `count` answered store chats and make the sidebar list them in the
/// deterministic top-to-bottom order `Conversation 1` .. `Conversation N`.
fn scene(
    app: &AppContext,
    count: usize,
) -> (
    Box<dyn Element>,
    Rc<RefCell<UiState>>,
    Arc<DesktopState>,
    tempfile::TempDir,
) {
    let dir = tempfile::tempdir().expect("temp thread-store dir");
    let desktop = DesktopState::new(
        Store::open_in_memory().expect("in-memory store"),
        ThreadStore::new(dir.path()).expect("thread store"),
    );
    let mut ids = Vec::new();
    for index in 0..count {
        let id = desktop
            .create_chat(&format!("Conversation {}", index + 1), None, None)
            .expect("create a conversation");
        desktop
            .add_chat_message(&id, "assistant", "done")
            .expect("the agent's reply");
        ids.push(id);
    }
    let view = root_over(&desktop, app);
    let state = view.state_rc();
    {
        let mut s = state.borrow_mut();
        s.conversations = ids
            .iter()
            .enumerate()
            .map(|(index, id)| {
                ConversationEntry::new(
                    id.clone(),
                    format!("Conversation {}", index + 1),
                    "last reply",
                    format!("10:{:02}", 59 - index),
                )
                .with_folder("Conversations")
                .with_has_agent_reply(true)
            })
            .collect();
    }
    (Box::new(view), state, desktop, dir)
}

fn conversation_ids(state: &Rc<RefCell<UiState>>) -> Vec<String> {
    state
        .borrow()
        .conversations
        .iter()
        .map(|entry| entry.id.clone())
        .collect()
}

fn active_conversation(state: &Rc<RefCell<UiState>>) -> Option<String> {
    let s = state.borrow();
    s.pane_sessions
        .get(&s.active_pane_id)
        .map(|session| session.conversation_id.clone())
        .filter(|id| !id.is_empty())
}

/// Cmd/Ctrl+N creates and opens a new conversation exactly like clicking New
/// conversation, and hands the keyboard to its composer — whether the keyboard
/// was already in a composer or somewhere else. A bare `n` typed in the
/// composer is ordinary text, not the shortcut.
#[test]
fn cmd_n_creates_and_focuses_a_new_conversation_from_composer_and_elsewhere() {
    let app = AppContext::default();
    let (mut root, state, desktop, _dir) = scene(&app, 1);
    let spaces_before = state.borrow().spaces.len();
    let chats_before = desktop.list_chats().len();
    let first_conversation = desktop.list_chats()[0].id.clone();

    // Typing in the composer: the shortcut still starts a fresh conversation
    // and the new composer owns the keyboard.
    state.borrow_mut().composer_focused = true;
    state.borrow_mut().composer_draft = "half-typed draft".to_string();
    assert!(press_at(&mut root, &app, 1024.0, "n", chord_modifier()));
    {
        let s = state.borrow();
        assert_eq!(s.spaces.len(), spaces_before + 1, "Cmd/Ctrl+N opens a tab");
        assert_eq!(s.active_space, s.spaces.len() - 1, "the new tab is active");
        assert!(
            s.composer_focused,
            "the new conversation focuses its composer"
        );
        assert_eq!(s.composer_draft, "", "the new composer starts empty");
        let created = active_conversation(&state).expect("the new pane owns a conversation");
        assert_ne!(created, first_conversation, "it is a fresh conversation");
    }
    assert_eq!(
        desktop.list_chats().len(),
        chats_before + 1,
        "the new conversation is persisted"
    );

    // Elsewhere: not in the composer, the same shortcut still creates and
    // focuses a new conversation.
    state.borrow_mut().composer_focused = false;
    let spaces_before = state.borrow().spaces.len();
    assert!(press_at(&mut root, &app, 1024.0, "N", chord_modifier()));
    {
        let s = state.borrow();
        assert_eq!(s.spaces.len(), spaces_before + 1, "a second new tab");
        assert!(s.composer_focused, "it takes the keyboard too");
    }
    assert_eq!(desktop.list_chats().len(), chats_before + 2);

    // Bare `n` and `1` typed into the focused composer are text, not chords:
    // they neither create nor select a conversation.
    let spaces = state.borrow().spaces.len();
    let selected = state.borrow().selected_id.clone();
    let _ = press_at(&mut root, &app, 1024.0, "n", ModifiersState::none());
    let _ = press_at(&mut root, &app, 1024.0, "1", ModifiersState::none());
    assert_eq!(
        state.borrow().spaces.len(),
        spaces,
        "typing n did not open a tab"
    );
    assert_eq!(
        state.borrow().selected_id,
        selected,
        "typing 1 did not switch conversations"
    );
}

/// Cmd/Ctrl+1/2/3 select the first three conversations in the sidebar's visible
/// top-to-bottom order, in the expanded sidebar.
#[test]
fn cmd_digits_select_the_visible_conversations_in_the_expanded_sidebar() {
    let app = AppContext::default();
    let (mut root, state, _desktop, _dir) = scene(&app, 3);
    let ids = conversation_ids(&state);
    assert_eq!(ids.len(), 3);
    assert!(state.borrow().sidebar_visible);
    assert!(!state.borrow().responsive.sidebar_collapsed);

    for (key, expected) in [("1", &ids[0]), ("2", &ids[1]), ("3", &ids[2])] {
        assert!(
            press_at(&mut root, &app, 1024.0, key, chord_modifier()),
            "Cmd/Ctrl+{key} is a handled chord"
        );
        assert_eq!(
            state.borrow().selected_id.as_deref(),
            Some(expected.as_str()),
            "Cmd/Ctrl+{key} selects the matching visible card"
        );
        assert_eq!(
            active_conversation(&state).as_deref(),
            Some(expected.as_str()),
            "the selected conversation is the active pane's"
        );
    }
}

/// The digit shortcuts keep working when the sidebar is collapsed (hidden) or
/// auto-collapsed by a narrow window: the list order is unchanged.
#[test]
fn cmd_digits_select_when_the_sidebar_is_collapsed() {
    let app = AppContext::default();

    // User-hidden (collapsed) sidebar.
    let (mut root, state, _desktop, _dir) = scene(&app, 3);
    let ids = conversation_ids(&state);
    state.borrow_mut().sidebar_visible = false;
    assert!(press_at(&mut root, &app, 1024.0, "2", chord_modifier()));
    assert_eq!(state.borrow().selected_id.as_deref(), Some(ids[1].as_str()));
    assert!(press_at(&mut root, &app, 1024.0, "3", chord_modifier()));
    assert_eq!(state.borrow().selected_id.as_deref(), Some(ids[2].as_str()));

    // Narrow window: the responsive layout auto-collapses the sidebar.
    let (mut root, state, _desktop, _dir) = scene(&app, 3);
    let ids = conversation_ids(&state);
    let _ = frame_at(&mut root, &app, 800.0);
    assert!(state.borrow().responsive.sidebar_collapsed);
    assert!(press_at(&mut root, &app, 800.0, "1", chord_modifier()));
    assert_eq!(state.borrow().selected_id.as_deref(), Some(ids[0].as_str()));
    assert!(press_at(&mut root, &app, 800.0, "3", chord_modifier()));
    assert_eq!(state.borrow().selected_id.as_deref(), Some(ids[2].as_str()));
}

/// With fewer than nine conversations only the drawn cards have numbers: a
/// digit past the last card does nothing, and the ninth slot works when present.
#[test]
fn cmd_digits_past_the_last_conversation_do_nothing() {
    let app = AppContext::default();
    let (mut root, state, _desktop, _dir) = scene(&app, 2);
    let ids = conversation_ids(&state);
    assert!(press_at(&mut root, &app, 1024.0, "2", chord_modifier()));
    assert_eq!(state.borrow().selected_id.as_deref(), Some(ids[1].as_str()));
    let spaces = state.borrow().spaces.len();
    for key in ["3", "4", "9"] {
        let _ = press_at(&mut root, &app, 1024.0, key, chord_modifier());
        assert_eq!(
            state.borrow().selected_id.as_deref(),
            Some(ids[1].as_str()),
            "Cmd/Ctrl+{key} has no third card to select"
        );
        assert_eq!(state.borrow().spaces.len(), spaces, "and opens no tab");
    }

    // Ten conversations: the ninth card is still Cmd/Ctrl+9, the tenth has no chip.
    let (mut root, state, _desktop, _dir) = scene(&app, 10);
    let ids = conversation_ids(&state);
    assert!(press_at(&mut root, &app, 1024.0, "9", chord_modifier()));
    assert_eq!(state.borrow().selected_id.as_deref(), Some(ids[8].as_str()));
    let _ = press_at(&mut root, &app, 1024.0, "0", chord_modifier());
    assert_eq!(state.borrow().selected_id.as_deref(), Some(ids[8].as_str()));
}

/// The visible order follows the sidebar's grouping: Starred first, collapsed
/// groups skipped, then the remaining project groups; the digits skip rows the
/// list does not draw.
#[test]
fn cmd_digits_follow_starred_and_collapsed_group_order() {
    let app = AppContext::default();
    let (mut root, state, _desktop, _dir) = scene(&app, 4);
    let ids = conversation_ids(&state);
    {
        let mut s = state.borrow_mut();
        s.starred_conversations.insert(ids[0].clone());
        s.collapsed_sections.insert("folder:alpha".to_string());
        s.conversations = vec![
            ConversationEntry::new(ids[0].clone(), "Starred one", "last", "09:00")
                .with_folder("alpha")
                .with_has_agent_reply(true),
            ConversationEntry::new(ids[1].clone(), "Alpha hidden", "last", "08:00")
                .with_folder("alpha")
                .with_has_agent_reply(true),
            ConversationEntry::new(ids[2].clone(), "Beta newest", "last", "10:02")
                .with_folder("beta")
                .with_has_agent_reply(true),
            ConversationEntry::new(ids[3].clone(), "Beta older", "last", "10:01")
                .with_folder("beta")
                .with_has_agent_reply(true),
        ];
    }
    // Visible order: Starred one (1), Beta newest (2), Beta older (3). The
    // collapsed alpha card is not visible and takes no digit.
    assert!(press_at(&mut root, &app, 1024.0, "1", chord_modifier()));
    assert_eq!(state.borrow().selected_id.as_deref(), Some(ids[0].as_str()));
    assert!(press_at(&mut root, &app, 1024.0, "2", chord_modifier()));
    assert_eq!(state.borrow().selected_id.as_deref(), Some(ids[2].as_str()));
    assert!(press_at(&mut root, &app, 1024.0, "3", chord_modifier()));
    assert_eq!(state.borrow().selected_id.as_deref(), Some(ids[3].as_str()));
    let _ = press_at(&mut root, &app, 1024.0, "4", chord_modifier());
    assert_eq!(
        state.borrow().selected_id.as_deref(),
        Some(ids[3].as_str()),
        "the collapsed card takes no fourth digit"
    );
}

/// A remote/SSH window selects from its own conversation list; the local
/// window's list and selection stay untouched.
#[test]
fn cmd_digits_select_from_the_windows_own_remote_list() {
    let app = AppContext::default();
    let dir = tempfile::tempdir().expect("temp thread-store dir");
    let desktop = DesktopState::new(
        Store::open_in_memory().expect("in-memory store"),
        ThreadStore::new(dir.path()).expect("thread store"),
    );
    let local_id = desktop
        .create_chat("Local conversation", None, None)
        .expect("create local conversation");
    desktop
        .add_chat_message(&local_id, "assistant", "done")
        .expect("reply");
    let remote_a = desktop
        .create_chat("Remote A", None, None)
        .expect("create remote conversation");
    desktop
        .add_chat_message(&remote_a, "assistant", "done")
        .expect("reply");
    let remote_b = desktop
        .create_chat("Remote B", None, None)
        .expect("create remote conversation");
    desktop
        .add_chat_message(&remote_b, "assistant", "done")
        .expect("reply");
    let entry = |id: &str, name: &str, routing: &str, stamp: &str| {
        ConversationEntry::new(id, name, "last reply", stamp)
            .with_folder("Conversations")
            .with_workspace_routing(routing)
            .with_has_agent_reply(true)
    };

    let local = root_over(&desktop, &app);
    let local_state = local.state_rc();
    local_state.borrow_mut().conversations =
        vec![entry(&local_id, "Local conversation", "local", "10:00")];
    let mut local_root: Box<dyn Element> = Box::new(local);

    // The remote window's own RootView/UiState/media pair: its list carries
    // only its own conversations, in its own order.
    let remote = root_over(&desktop, &app);
    remote.media_state_rc().borrow_mut().select_medium("remote");
    let remote_state = remote.state_rc();
    remote_state.borrow_mut().conversations = vec![
        entry(&remote_a, "Remote A", "remote", "10:02"),
        entry(&remote_b, "Remote B", "remote", "10:01"),
        entry(&local_id, "Local conversation", "local", "10:00"),
    ];
    let mut remote_root: Box<dyn Element> = Box::new(remote);

    assert!(press_at(
        &mut remote_root,
        &app,
        1024.0,
        "1",
        chord_modifier()
    ));
    assert_eq!(
        remote_state.borrow().selected_id.as_deref(),
        Some(remote_a.as_str()),
        "the remote window's 1 is its first remote card"
    );
    assert!(press_at(
        &mut remote_root,
        &app,
        1024.0,
        "2",
        chord_modifier()
    ));
    assert_eq!(
        remote_state.borrow().selected_id.as_deref(),
        Some(remote_b.as_str()),
        "the remote window's 2 is its second remote card"
    );

    assert!(press_at(
        &mut local_root,
        &app,
        1024.0,
        "1",
        chord_modifier()
    ));
    assert_eq!(
        local_state.borrow().selected_id.as_deref(),
        Some(local_id.as_str()),
        "the local window still selects from its own list"
    );
}
