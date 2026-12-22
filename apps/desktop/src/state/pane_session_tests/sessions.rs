use super::*;

/// 558: opening Browser starts on Google, not a blank state.
#[test]
fn a_new_browser_tab_starts_on_google() {
    let mut state = UiState::mock();
    state.add_side_tab(crate::state::SideTabKind::Browser);
    assert_eq!(
        state.browser_url.borrow().as_str(),
        "https://www.google.com/"
    );
}

/// 616: a Review file hover opens its dedicated file tab.
#[test]
fn opening_a_file_tab_activates_it() {
    let mut state = UiState::mock();
    state.open_file_tab("/tmp/project/src/main.rs".to_string());
    assert_eq!(
        state.side_file_tab.as_deref(),
        Some("/tmp/project/src/main.rs")
    );
    assert!(state
        .side_tabs
        .contains(&crate::state::SideTabKind::FileTab));
    assert_eq!(
        state.active_side_tab_kind(),
        crate::state::SideTabKind::FileTab
    );
}

/// A file row's open action uses the same side-panel opener as every other
/// file link: the Files tab appears and the viewer names the clicked path.
#[test]
fn opening_a_file_side_adds_the_files_tab() {
    let mut state = UiState::mock();
    state.open_file_side("/tmp/project/src/lib.rs".to_string());
    assert!(
        state.side_tabs.contains(&crate::state::SideTabKind::Files),
        "the side panel gains its Files tab"
    );
    assert_eq!(
        state.side_file.as_deref(),
        Some("/tmp/project/src/lib.rs"),
        "the viewer names the clicked file"
    );
    assert!(state.right_sidebar_open, "the side panel is visible");
    assert_eq!(
        state.active_side_tab_kind(),
        crate::state::SideTabKind::Files,
        "the Files tab is active"
    );
}

/// 772: back/forward moves through per-window conversation history.
#[test]
fn conversation_history_back_and_forward_round_trips() {
    let mut state = UiState::mock();
    state.selected_id = None;
    state.bind_active_pane_conversation("a".to_string(), None);
    state.bind_active_pane_conversation("b".to_string(), None);
    state.bind_active_pane_conversation("c".to_string(), None);
    assert!(state.can_navigate_back());
    assert!(!state.can_navigate_forward());
    assert!(state.navigate_back(None));
    assert_eq!(state.selected_id.as_deref(), Some("b"));
    assert!(state.navigate_back(None));
    assert_eq!(state.selected_id.as_deref(), Some("a"));
    assert!(!state.navigate_back(None));
    assert!(state.can_navigate_forward());
    assert!(state.navigate_forward(None));
    assert_eq!(state.selected_id.as_deref(), Some("b"));
}

/// 537: the browser URL travels with the conversation.
#[test]
fn switching_conversations_restores_their_own_browser_url() {
    let mut state = UiState::mock();
    state.selected_id = Some("conv-a".to_string());
    *state.browser_url.borrow_mut() = "https://a.example".to_string();
    state.bind_active_pane_conversation("conv-b".to_string(), None);
    assert_eq!(state.browser_url.borrow().as_str(), "");
    *state.browser_url.borrow_mut() = "https://b.example".to_string();
    state.bind_active_pane_conversation("conv-a".to_string(), None);
    assert_eq!(state.browser_url.borrow().as_str(), "https://a.example");
}

/// 512: each conversation keeps its own side-panel tabs/active tab/open state.
#[test]
fn switching_conversations_restores_their_own_side_panel() {
    let mut state = UiState::mock();
    state.selected_id = Some("conv-a".to_string());
    state.right_sidebar_open = true;
    state.side_tabs = vec![crate::state::SideTabKind::Review];
    state.active_side_tab = 0;

    state.bind_active_pane_conversation("conv-b".to_string(), None);
    assert!(
        !state.right_sidebar_open,
        "a new conversation starts closed"
    );
    assert_eq!(state.side_tabs, vec![crate::state::SideTabKind::Overview]);
    state.right_sidebar_open = true;
    state.side_tabs = vec![crate::state::SideTabKind::Files];
    state.active_side_tab = 0;

    state.bind_active_pane_conversation("conv-a".to_string(), None);
    assert!(state.right_sidebar_open);
    assert_eq!(state.side_tabs, vec![crate::state::SideTabKind::Review]);
}

#[test]
fn unbound_active_pane_falls_back_to_selected_conversation() {
    let mut state = UiState::mock();
    state
        .pane_sessions
        .get_mut(&1)
        .unwrap()
        .conversation_id
        .clear();
    state.selected_id = Some("sel".to_string());
    assert_eq!(state.pane_conversation_id(1).as_deref(), Some("sel"));
}

#[test]
fn non_active_unbound_pane_has_no_conversation() {
    let mut state = UiState::mock();
    state
        .pane_sessions
        .get_mut(&1)
        .unwrap()
        .conversation_id
        .clear();
    // Pane 2 is not active and has no conversation -> None (not the fallback).
    assert_eq!(state.pane_conversation_id(2), None);
}

/// Every chat pane is bound at creation, not only the ones opened by a
/// split. The initial pane takes the conversation the sidebar is showing,
/// so its turn events resolve to it even after the focus moves.
#[test]
fn ensure_pane_sessions_binds_the_initial_chat_pane() {
    let dir = tempfile::tempdir().expect("create temp thread store dir");
    let desktop = DesktopState::new(
        goble_core::store::Store::open_in_memory().expect("open in-memory store"),
        goble_desktop_service::ThreadStore::new(dir.path()).expect("open thread store"),
    );
    let selected = desktop
        .create_chat("Sidebar selection", None, None)
        .expect("create chat");
    let mut state = UiState::mock();
    state.pane_sessions.clear();
    state.selected_id = Some(selected.clone());

    state.ensure_pane_sessions(Some(&desktop));

    let conversation = state
        .pane_sessions
        .get(&1)
        .expect("the initial pane has a session")
        .conversation_id
        .clone();
    assert_eq!(
        conversation, selected,
        "the initial pane binds the conversation the sidebar shows"
    );
    assert_eq!(state.pane_id_for_conversation(&conversation), Some(1));
}

/// With nothing selected, the initial pane still gets a conversation: it is
/// a real store record, not an empty binding that can only be resolved by
/// whichever pane has focus later.
#[test]
fn ensure_pane_sessions_creates_a_conversation_when_nothing_is_selected() {
    let dir = tempfile::tempdir().expect("create temp thread store dir");
    let desktop = DesktopState::new(
        goble_core::store::Store::open_in_memory().expect("open in-memory store"),
        goble_desktop_service::ThreadStore::new(dir.path()).expect("open thread store"),
    );
    let mut state = UiState::mock();
    state.pane_sessions.clear();
    state.selected_id = None;

    state.ensure_pane_sessions(Some(&desktop));

    let conversation = state
        .pane_sessions
        .get(&1)
        .expect("the initial pane has a session")
        .conversation_id
        .clone();
    assert!(
        !conversation.is_empty(),
        "the initial pane owns a conversation"
    );
    assert!(
        desktop
            .list_chats()
            .iter()
            .any(|chat| chat.id == conversation),
        "the conversation is a real store record, so the sidebar can list it"
    );
    assert_eq!(state.pane_id_for_conversation(&conversation), Some(1));
}

#[test]
fn bind_pane_new_conversation_assigns_distinct_mock_id() {
    let mut state = UiState::mock();
    let pane1 = state.pane_sessions.get(&1).unwrap().conversation_id.clone();
    state.bind_pane_new_conversation(2, None);
    let pane2 = state.pane_sessions.get(&2).unwrap().conversation_id.clone();
    assert_eq!(pane2, "pane-2");
    assert_ne!(pane1, pane2, "two panes never share a conversation");
}

/// What a turn on a pane would run on: the pane's own model first, then the
/// window-global selection, then the configured default.
#[test]
fn a_panes_own_model_wins_over_the_windows_selection() {
    let mut state = UiState::mock();
    state.selected_model = "pane-choice".to_string();
    state.settings_llm_model = "configured".to_string();
    state.ensure_pane_controls();
    assert_eq!(state.pane_agent_model(1), "pane-choice");

    // A later window-wide pick does not move a pane that already chose.
    state.selected_model = "another".to_string();
    assert_eq!(state.pane_agent_model(1), "pane-choice");

    // A pane that never chose follows the window selection, and with no
    // selection at all the configured default is what a turn would use.
    assert_eq!(state.pane_agent_model(2), "another");
    state.selected_model.clear();
    assert_eq!(state.pane_agent_model(2), "configured");
}

/// A turn runs only with a key, a provider and a model. Anything missing
/// means no conversation is created and nothing is written: the composer's
/// notice band names what is missing instead.
#[test]
fn a_turn_runs_only_with_a_key_a_provider_and_a_model() {
    let mut state = UiState::mock();
    state.selected_model = "mock".to_string();
    state.settings_llm_provider = "openai".to_string();
    state.settings_llm_api_key = String::new();
    assert!(!state.can_run_agent_turn(1), "no key: nothing can answer");
    assert_eq!(state.llm_notice_heading(), "No API key configured");

    state.settings_llm_api_key = "sk-test".to_string();
    assert!(state.can_run_agent_turn(1));

    // 480: with that configured model/key, Enter is a real send gesture.
    let sent: std::rc::Rc<std::cell::RefCell<Vec<String>>> = Default::default();
    let sink = sent.clone();
    use goble_ui::elements::Element;
    let mut composer = goble_ui::ChatComposer::new()
        .with_value("ship it")
        .with_focused(true)
        .with_on_send(move |text| sink.borrow_mut().push(text));
    let app = goble_ui::AppContext::default();
    let _ = composer.layout(
        goble_ui::elements::SizeConstraint::loose(goble_ui::geometry::vec2f(600.0, 500.0)),
        &mut goble_ui::elements::LayoutContext::default(),
        &app,
    );
    assert!(composer.dispatch_event(
        &goble_ui::event::DispatchedEvent::KeyDown {
            key: "Enter".to_string(),
            modifiers: goble_ui::event::ModifiersState::none(),
        },
        &mut goble_ui::EventContext::default(),
        &app,
    ));
    assert_eq!(sent.borrow().as_slice(), ["ship it"]);

    state.settings_llm_provider.clear();
    assert!(
        !state.can_run_agent_turn(1),
        "a key with no provider cannot run either"
    );
    assert_eq!(state.llm_notice_heading(), "No model configured");

    state.settings_llm_provider = "openai".to_string();
    state.selected_model.clear();
    state.settings_llm_model.clear();
    assert!(
        !state.can_run_agent_turn(1),
        "a key with no model cannot run"
    );
}

/// A focus that moves to another pane ends the expansion: warp-new's rule
/// (`pane_group/focus_state.rs` clears its maximized pane whenever the
/// focused pane changes), so a pane that gave up the focus cannot keep the
/// whole space. Focusing the pane that is already expanded leaves it alone,
/// which is what makes the retract control a toggle rather than a way to
/// re-expand.
#[test]
fn focusing_another_pane_ends_the_expansion() {
    let mut state = UiState::mock();
    state.active_pane_id = 1;
    state.maximized_pane = Some(1);

    state.focus_pane(1);
    assert_eq!(state.active_pane_id, 1);
    assert_eq!(
        state.maximized_pane,
        Some(1),
        "the pane that is already the expanded one keeps the space"
    );

    state.focus_pane(2);
    assert_eq!(state.active_pane_id, 2, "the focus moved");
    assert_eq!(
        state.maximized_pane, None,
        "and the pane it left cannot keep the whole space"
    );
}

#[test]
fn sync_active_view_reflects_active_pane() {
    let mut state = UiState::mock();
    state.pane_sessions.insert(
        1,
        PaneSession {
            conversation_id: "a".into(),
            draft: "draft1".into(),
            path: "/a".into(),
            daemon_session_id: String::new(),
        },
    );
    state.pane_sessions.insert(
        2,
        PaneSession {
            conversation_id: "b".into(),
            draft: "draft2".into(),
            path: "/b".into(),
            daemon_session_id: String::new(),
        },
    );
    state.pane_runtime.insert(
        1,
        PaneRuntime {
            messages: vec![ChatMessage::from_markdown(ChatRole::User, "m1")].into(),
            pending_ask: None,
            queued_prompts: Vec::new(),
            busy: false,
            ..PaneRuntime::default()
        },
    );
    state.pane_runtime.insert(
        2,
        PaneRuntime {
            messages: vec![ChatMessage::from_markdown(ChatRole::User, "m2")].into(),
            pending_ask: None,
            queued_prompts: Vec::new(),
            busy: true,
            ..PaneRuntime::default()
        },
    );

    state.active_pane_id = 1;
    state.sync_active_view();
    assert_eq!(state.selected_id.as_deref(), Some("a"));
    assert_eq!(state.composer_draft, "draft1");
    assert_eq!(state.composer_path, "/a");
    assert_eq!(state.chat_messages.len(), 1);
    assert!(!state.agent_busy);

    state.active_pane_id = 2;
    state.sync_active_view();
    assert_eq!(state.selected_id.as_deref(), Some("b"));
    assert_eq!(state.composer_draft, "draft2");
    assert_eq!(state.composer_path, "/b");
    assert!(state.agent_busy);
}
