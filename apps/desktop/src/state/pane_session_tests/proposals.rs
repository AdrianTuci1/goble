use super::*;

#[test]
fn a_command_proposal_holds_the_pane_and_finishing_frees_it() {
    let mut state = UiState::mock();
    state.active_pane_id = 1;
    if let Some(rt) = state.pane_runtime.get_mut(&1) {
        rt.busy = true;
    }
    let event = goble_desktop_service::CommandProposedEvent {
        chat_id: "c1".to_string(),
        id: "call-1".to_string(),
        candidates: vec!["git status".to_string()],
        cwd: "/workspace".to_string(),
    };
    state.apply_command_proposed(&event);

    let rt = state.pane_runtime.get(&1).unwrap();
    assert_eq!(
        rt.pending_command.as_ref().map(|p| p.id.as_str()),
        Some("call-1"),
        "the proposal is held on the pane"
    );
    assert!(rt.command_selection.is_some(), "the selection is app-owned");
    assert_eq!(
        rt.command_draft.borrow().as_str(),
        "git status",
        "the card opens on the first candidate, ready to run or edit"
    );
    assert_eq!(*rt.command_caret.borrow(), "git status".chars().count());
    assert!(rt.busy, "a suspended command does not free the pane");
    assert!(
        state
            .pane_chat_snapshot()
            .get(&1)
            .unwrap()
            .pending_command
            .is_some(),
        "the composer's snapshot carries the proposal"
    );

    // Submitting a decision clears the card; the turn settles separately.
    state.clear_command_proposal(1, "call-1");
    assert!(state
        .pane_runtime
        .get(&1)
        .unwrap()
        .pending_command
        .is_none());
    assert!(
        state
            .pane_runtime
            .get(&1)
            .unwrap()
            .command_draft
            .borrow()
            .is_empty(),
        "the settled proposal takes its draft with it"
    );

    // The finished turn frees the pane; a proposal still awaiting a
    // decision is not erased, and the pane keeps reporting NeedsInput.
    state.apply_command_proposed(&event);
    state.finish_turn(1, crate::state::TurnOutcome::Success);
    let rt = state.pane_runtime.get(&1).unwrap();
    assert!(!rt.busy, "the finished turn must not leave the pane busy");
    assert!(
        rt.pending_command.is_some(),
        "a pending approval survives the turn finish"
    );
    assert_eq!(
        rt.agent_state,
        crate::state::PaneAgentState::NeedsInput,
        "the pane still needs the user's decision"
    );

    // Once the decision is made the stale proposal can be dropped and a
    // later finish settles the pane normally.
    state.clear_command_proposal(1, "call-1");
    state.finish_turn(1, crate::state::TurnOutcome::Success);
    let rt = state.pane_runtime.get(&1).unwrap();
    assert!(rt.pending_command.is_none());
    assert_eq!(rt.agent_state, crate::state::PaneAgentState::Done);
}

#[test]
fn focusing_a_pane_that_waits_takes_the_keys_from_the_composer() {
    let mut state = UiState::mock();
    state.active_pane_id = 2;
    state.composer_focused = true;
    {
        let rt = state.pane_runtime.entry(1).or_default();
        rt.pending_command = Some(CommandProposalUi::new(
            "call-1".to_string(),
            vec!["git status".to_string()],
            "/workspace".to_string(),
        ));
    }

    state.focus_pane(1);

    assert!(
        !state.composer_focused,
        "the waiting card owns the keyboard, so the composer gives it up"
    );
}

#[test]
fn rebinding_without_a_store_drops_the_pending_approval() {
    let mut state = UiState::mock();
    state.active_pane_id = 1;
    {
        let rt = state.pane_runtime.entry(1).or_default();
        rt.messages
            .push(ChatMessage::from_markdown(ChatRole::User, "stale"));
        rt.pending_command = Some(CommandProposalUi::new(
            "call-1".to_string(),
            vec!["git status".to_string()],
            "/workspace".to_string(),
        ));
        rt.command_selection = Some(Rc::new(RefCell::new(0)));
    }

    state.bind_active_pane_conversation("c2".to_string(), None);

    let rt = state.pane_runtime.get(&1).unwrap();
    assert!(
        rt.messages.is_empty(),
        "the store-less rebind clears the transcript"
    );
    assert!(
        rt.pending_command.is_none(),
        "the store-less rebind drops the pending approval"
    );
    assert!(
        rt.command_selection.is_none(),
        "the store-less rebind drops the approval's selected candidate"
    );
}

#[test]
fn ensure_pane_sessions_adds_missing_chat_sessions() {
    let mut state = UiState::mock();
    state.spaces.push(Space::new(
        "S2",
        Pane::Leaf {
            id: 5,
            kind: PaneKind::Chat,
        },
    ));
    state.pane_sessions.remove(&5);
    state.ensure_pane_sessions(None);
    assert!(
        state.pane_sessions.contains_key(&5),
        "a chat pane gets a session even if it was missing"
    );
}

#[test]
fn set_active_pane_path_updates_pane_and_global() {
    let mut state = UiState::mock();
    state.active_pane_id = 1;
    state.set_active_pane_path("/workspace/proj".to_string());
    assert_eq!(state.pane_sessions.get(&1).unwrap().path, "/workspace/proj");
    assert_eq!(state.composer_path, "/workspace/proj");
}

fn allow_outcome(
    scope: goble_ui::elements::DecisionScope,
    command: &str,
) -> goble_ui::elements::DecisionOutcome {
    goble_ui::elements::DecisionOutcome {
        request_id: "call-1".to_string(),
        variant: goble_ui::elements::DecisionVariant::new(
            "allow",
            "Yes",
            scope,
            goble_ui::elements::DecisionKind::Allow,
        ),
        command: command.to_string(),
        follow_up: String::new(),
        dismissed: false,
    }
}

#[test]
fn conversation_and_global_scopes_write_the_policy_they_name() {
    let mut state = UiState::mock();
    state.active_pane_id = 1;

    let once = allow_outcome(goble_ui::elements::DecisionScope::Once, "echo one");
    state.apply_decision_scope(1, &once);
    assert!(
        state.approval_allowlist.is_empty() && state.pane_approval_allowlist.get(&1).is_none(),
        "a once decision grants nothing beyond itself"
    );

    let conversation = allow_outcome(goble_ui::elements::DecisionScope::Conversation, "echo two");
    state.apply_decision_scope(1, &conversation);
    assert_eq!(
        state.pane_approval_allowlist.get(&1).map(Vec::as_slice),
        Some(["echo".to_string()].as_slice()),
        "the conversation policy remembers the program"
    );
    assert!(
        state.approval_allowlist.is_empty(),
        "a conversation grant is not global"
    );
    assert_eq!(
        state.allowlisted_command("c1", "echo three").as_deref(),
        Some("echo three"),
        "the same program no longer raises the card on this conversation"
    );
    assert!(
        state.allowlisted_command("c1", "git status").is_none(),
        "a different program still asks"
    );

    let always = allow_outcome(goble_ui::elements::DecisionScope::Always, "echo four");
    state.apply_decision_scope(1, &always);
    assert_eq!(state.approval_allowlist, vec!["echo".to_string()]);
    assert_eq!(
        state.allowlisted_command("c1", "echo five").as_deref(),
        Some("echo five")
    );
}

#[test]
fn a_refusal_or_skip_never_writes_an_allow_scope() {
    let mut state = UiState::mock();
    let mut denied = allow_outcome(goble_ui::elements::DecisionScope::Always, "rm -rf build");
    denied.variant.kind = goble_ui::elements::DecisionKind::Deny;
    state.apply_decision_scope(1, &denied);
    assert!(state.approval_allowlist.is_empty());

    let mut skipped = allow_outcome(goble_ui::elements::DecisionScope::Always, "echo six");
    skipped.dismissed = true;
    state.apply_decision_scope(1, &skipped);
    assert!(state.approval_allowlist.is_empty());
}
