use super::*;

#[test]
fn pane_chat_snapshot_has_distinct_per_pane_data() {
    let mut state = UiState::mock();
    state.pane_sessions.insert(
        1,
        PaneSession {
            conversation_id: "a".into(),
            draft: "d1".into(),
            path: "/a".into(),
            daemon_session_id: String::new(),
        },
    );
    state.pane_sessions.insert(
        2,
        PaneSession {
            conversation_id: "b".into(),
            draft: "d2".into(),
            path: "/b".into(),
            daemon_session_id: String::new(),
        },
    );
    state.pane_runtime.insert(
        1,
        PaneRuntime {
            messages: vec![ChatMessage::from_markdown(ChatRole::Assistant, "x")].into(),
            pending_ask: None,
            queued_prompts: Vec::new(),
            busy: false,
            ..PaneRuntime::default()
        },
    );
    state.pane_runtime.insert(
        2,
        PaneRuntime {
            messages: Vec::new().into(),
            pending_ask: None,
            queued_prompts: Vec::new(),
            busy: false,
            ..PaneRuntime::default()
        },
    );
    let snap = state.pane_chat_snapshot();
    assert_eq!(snap.get(&1).map(|s| s.conversation_id.as_str()), Some("a"));
    assert_eq!(snap.get(&1).unwrap().messages.len(), 1);
    assert_eq!(snap.get(&1).unwrap().composer_path, "/a");
    assert_eq!(snap.get(&2).unwrap().composer_path, "/b");
    // Distinct draft/path per pane => independent sessions.
    assert_eq!(snap.get(&1).unwrap().composer_draft, "d1");
    assert_eq!(snap.get(&2).unwrap().composer_draft, "d2");
}

#[test]
fn pane_controls_are_isolated_per_pane() {
    let mut state = UiState::mock();
    state.active_pane_id = 1;
    state.selected_model = "global-model".into();
    {
        let c1 = state.pane_controls_mut(1);
        c1.model = "m1".into();
        c1.auto_approve = true;
        c1.harness_mode = true;
        let flag = c1.model_menu_open.clone();
        *flag.borrow_mut() = true;
    }
    {
        let c2 = state.pane_controls_mut(2);
        c2.model = "m2".into();
    }
    // Two pty/agent panes in one workspace never share the composer state.
    assert_eq!(state.pane_controls(1).model, "m1");
    assert_eq!(state.pane_controls(2).model, "m2");
    assert!(state.pane_controls(1).auto_approve);
    assert!(!state.pane_controls(2).auto_approve);
    assert!(state.pane_controls(1).harness_mode);
    assert!(!state.pane_controls(2).harness_mode);
    let menu_1 = state.pane_controls(1).model_menu_open;
    let menu_2 = state.pane_controls(2).model_menu_open;
    assert!(*menu_1.borrow(), "pane 1's model menu is open");
    assert!(!*menu_2.borrow(), "pane 2's model menu stays closed");
    // A pane with no entry yet reads the window globals.
    assert_eq!(state.pane_controls(99).model, "global-model");
    // Every rendered pane gets an entry when the snapshot is prepared.
    state.spaces = vec![Space::new(
        "A",
        Pane::Split {
            id: 10,
            dir: crate::ui::SplitDir::Vertical,
            ratio: 0.5,
            first: Box::new(Pane::Leaf {
                id: 1,
                kind: PaneKind::Chat,
            }),
            second: Box::new(Pane::Leaf {
                id: 2,
                kind: PaneKind::Chat,
            }),
        },
    )];
    state.ensure_pane_controls();
    assert!(state.pane_controls.contains_key(&1));
    assert!(state.pane_controls.contains_key(&2));
}

/// The copy the views draw names the model the pane's turns would run, and
/// reads `not configured` when nothing resolves: a blank control would say
/// nothing at all exactly while the pane cannot run a turn — the state the
/// notice band is there to explain. The pane's own value stays as it was,
/// because the label is the view's, not a choice the pane made.
#[test]
fn the_model_control_reads_not_configured_while_nothing_is() {
    let mut state = UiState::mock();
    state.selected_model = String::new();
    state.settings_llm_model = String::new();
    state.ensure_pane_controls();

    assert_eq!(
        state
            .pane_controls_snapshot()
            .get(&1)
            .map(|c| c.model.clone()),
        Some(MODEL_NOT_CONFIGURED.to_string()),
        "nothing is configured, so the control says so"
    );
    assert_eq!(
        state.pane_controls(1).model,
        "",
        "the pane's own value is untouched"
    );

    // The window-global selection, then the configured default, resolve
    // through the pane exactly as its turn would.
    state.selected_model = "goble-agent".to_string();
    assert_eq!(
        state
            .pane_controls_snapshot()
            .get(&1)
            .map(|c| c.model.clone()),
        Some("goble-agent".to_string())
    );
    state.selected_model = String::new();
    state.settings_llm_model = "gpt-4o".to_string();
    assert_eq!(
        state
            .pane_controls_snapshot()
            .get(&1)
            .map(|c| c.model.clone()),
        Some("gpt-4o".to_string())
    );

    // A model the pane chose itself is what its control already showed.
    state.pane_controls_mut(1).model = "m1".to_string();
    assert_eq!(
        state
            .pane_controls_snapshot()
            .get(&1)
            .map(|c| c.model.clone()),
        Some("m1".to_string())
    );
}

#[test]
fn refresh_reparses_only_the_changed_message() {
    let dir = tempfile::tempdir().expect("create temp thread store dir");
    let desktop = DesktopState::new(
        goble_core::store::Store::open_in_memory().expect("open in-memory store"),
        goble_desktop_service::ThreadStore::new(dir.path()).expect("open thread store"),
    );
    let chat_id = desktop
        .create_chat("Stream", None, None)
        .expect("create chat");
    let store = desktop.store_clone();
    let now = "2026-09-10T00:00:00Z";
    store
        .insert_chat_message("m1", &chat_id, "user", "hello", None, now)
        .expect("insert user row");
    store
        .insert_chat_message("m2", &chat_id, "assistant", "first ", None, now)
        .expect("insert assistant row");

    let mut state = UiState::mock();
    state.pane_sessions.get_mut(&1).unwrap().conversation_id = chat_id.clone();
    state.selected_id = Some(chat_id.clone());
    let parses = |s: &UiState| s.pane_runtime.get(&1).unwrap().parse_cache.parse_count();

    state.refresh_messages(&desktop);
    assert_eq!(parses(&state), 2, "the first load parses every row once");
    assert_eq!(state.pane_runtime.get(&1).unwrap().messages.len(), 2);

    // A frame with no new delta must re-parse nothing.
    state.refresh_messages(&desktop);
    assert_eq!(parses(&state), 2, "an unchanged refresh parses nothing");

    // One delta lands on the last row; only that row is re-parsed.
    store
        .append_chat_message_content("m2", "delta")
        .expect("append delta");
    state.refresh_messages(&desktop);
    assert_eq!(parses(&state), 3, "only the changed row is re-parsed");

    let msgs = &state.pane_runtime.get(&1).unwrap().messages;
    assert_eq!(msgs.len(), 2, "both rows are still in the transcript");
    assert_eq!(
        msgs[0].fragments,
        ChatMessage::from_markdown(ChatRole::User, "hello").fragments
    );
    assert_eq!(
        msgs[1].fragments,
        ChatMessage::from_markdown(ChatRole::Assistant, "first delta").fragments,
        "the delta is reflected in the re-parsed message"
    );
}

#[test]
fn the_workflow_view_is_the_panes_own_surface() {
    let mut state = UiState::mock();
    for pane_id in [1u64, 2] {
        state.pane_sessions.insert(
            pane_id,
            PaneSession {
                conversation_id: format!("c{pane_id}"),
                draft: String::new(),
                path: format!("/p{pane_id}"),
                daemon_session_id: String::new(),
            },
        );
    }
    state.open_workflow_view(1, Some("run-1".to_string()));

    let snap = state.pane_chat_snapshot();
    assert_eq!(
        snap.get(&1)
            .and_then(|pane| pane.workflow_view.as_ref())
            .and_then(|view| view.selected.as_deref()),
        Some("run-1"),
        "the pane opens on the run the dock row named"
    );
    assert!(
        snap.get(&2)
            .and_then(|pane| pane.workflow_view.as_ref())
            .is_none(),
        "a sibling pane keeps its own surface"
    );

    // The detail's way back to the list, and the toggle's close.
    assert!(state.select_workflow_run(1, None));
    let snap = state.pane_chat_snapshot();
    assert_eq!(
        snap.get(&1)
            .and_then(|pane| pane.workflow_view.as_ref())
            .and_then(|view| view.selected.as_deref()),
        None,
        "no selected run draws the list"
    );
    assert!(state.close_workflow_view(1));
    assert!(
        !state.close_workflow_view(1),
        "a second Esc has nothing to close"
    );

    // The toggle opens the list and closes it again.
    state.toggle_workflow_view(2);
    assert!(state.workflow_view(2).is_some());
    state.toggle_workflow_view(2);
    assert!(state.workflow_view(2).is_none());

    // A closed pane forgets its view too.
    state.open_workflow_view(2, None);
    state.forget_pane(2);
    assert!(state.workflow_view(2).is_none());
}

#[test]
fn selecting_a_run_without_the_view_open_does_nothing() {
    let mut state = UiState::mock();
    assert!(!state.select_workflow_run(7, Some("run-1".to_string())));
    assert!(state.workflow_view(7).is_none());
}

/// Q2: the per-frame chat snapshot borrows the pane's transcript allocation
/// instead of cloning its message Vec; copy-on-write keeps an older snapshot
/// isolated when the pane's transcript later changes.
#[test]
fn transcript_snapshots_share_one_allocation_and_stay_copy_on_write() {
    let mut state = UiState::mock();
    state.ensure_pane_controls();
    state.active_pane_id = 1;
    state.sync_active_view();

    let runtime_shared = state.pane_runtime.get(&1).unwrap().messages.shared();
    assert!(
        state.chat_messages.same_shared(&runtime_shared),
        "sync_active_view shares the pane runtime's transcript instead of cloning it"
    );

    let snap_one = state.pane_chat_snapshot();
    let snap_two = state.pane_chat_snapshot();
    let one = snap_one.get(&1).expect("pane 1 snapshot");
    let two = snap_two.get(&1).expect("pane 1 snapshot");
    assert!(
        Rc::ptr_eq(&one.messages, &runtime_shared),
        "pane_chat_snapshot shares the pane's transcript allocation"
    );
    assert!(Rc::ptr_eq(&one.messages, &two.messages));
    assert_eq!(one.messages.len(), state.pane_runtime[&1].messages.len());
    assert_mode_same(&one.messages, &state.pane_runtime[&1].messages);

    // A later transcript mutation copies on write: the snapshots already
    // handed out keep their frame's text, and the runtime gets a new list.
    let before = one.messages.len();
    state
        .pane_runtime
        .get_mut(&1)
        .unwrap()
        .messages
        .push(ChatMessage::from_markdown(ChatRole::User, "next turn"));
    assert_eq!(snap_one[&1].messages.len(), before);
    assert_eq!(state.pane_runtime[&1].messages.len(), before + 1);
    assert!(
        !state.pane_runtime[&1].messages.same_shared(&runtime_shared),
        "mutating a shared transcript detaches it from the old snapshot"
    );
}

fn assert_mode_same(shared: &Rc<Vec<ChatMessage>>, runtime: &crate::state::SharedTranscript) {
    let roles: Vec<ChatRole> = shared.iter().map(|message| message.role).collect();
    let stored: Vec<ChatRole> = runtime.iter().map(|message| message.role).collect();
    assert_eq!(roles, stored);
}

