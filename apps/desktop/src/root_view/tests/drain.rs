use super::*;

use crate::state::PaneSession;
use crate::ui::{Pane, PaneKind, Space};

/// The acceptance for C1: a scripted sequence of live events leaves the one
/// accessor reporting exactly the work still in flight and nothing else.
#[test]
fn drain_events_leaves_the_live_accessor_reporting_what_is_in_flight() {
    let (mut root, bus, _dir) = root_with_bus();
    // Bind the active pane to a known conversation so the `chat:*` payloads
    // route to it.
    root.state_rc()
        .borrow_mut()
        .pane_sessions
        .get_mut(&1)
        .expect("the default pane session exists")
        .conversation_id = "conv-1".to_string();

    // A tool call starts, the turn it belonged to finishes, two worker
    // agents start (a1 then a2), a1 finishes, a2 reports its runtime state
    // and a tool result, and the executions page refreshes.
    bus.emit(
        "chat:tool",
        serde_json::json!({
            "chat_id": "conv-1",
            "id": "call_1",
            "name": "read_file",
            "arguments": {"path": "src/lib.rs"},
            "status": "running",
        }),
    );
    bus.emit(
        "chat:turn_finished",
        serde_json::json!({ "chat_id": "conv-1" }),
    );
    bus.emit(
        "agent:started",
        serde_json::json!({
            "worker_id": "worker-a",
            "trace_id": "trace-1",
            "agent_id": "agent-1",
            "started_at": "2026-09-11T10:00:00Z",
        }),
    );
    bus.emit(
        "agent:started",
        serde_json::json!({
            "worker_id": "worker-b",
            "trace_id": "trace-2",
            "agent_id": "agent-2",
            "started_at": "2026-09-11T10:00:01Z",
        }),
    );
    bus.emit(
        "agent:finished",
        serde_json::json!({
            "worker_id": "worker-a",
            "trace_id": "trace-1",
            "status": "Completed",
        }),
    );
    bus.emit(
        "agent:state_update",
        serde_json::json!({
            "worker_id": "worker-b",
            "trace_id": "trace-2",
            "state": {"version": 1, "checklist": [], "notes": ["working"], "self_feedback": []},
        }),
    );
    bus.emit(
        "agent:tool_result",
        serde_json::json!({
            "worker_id": "worker-b",
            "trace_id": "trace-2",
            "step_id": "step-1",
            "name": "run_command",
            "result": "ok",
        }),
    );
    bus.emit("executions:updated", serde_json::Value::Null);

    root.drain_events();

    let state = root.state_rc();
    let work = state.borrow().live_work();

    assert!(!work.turn_busy, "the finished turn is no longer busy");
    assert!(
        work.turn_started_at.is_none(),
        "a turn whose start was never observed reports no start time"
    );
    assert_eq!(
        work.tool_calls
            .iter()
            .map(|c| c.id.as_str())
            .collect::<Vec<_>>(),
        vec!["call_1"],
        "the running call with no terminal event is still in flight"
    );
    assert!(work.pending_approval.is_none());
    assert!(work.pending_question.is_none());

    assert_eq!(work.executions.len(), 1, "only trace-2 is still running");
    let execution = &work.executions[0];
    assert_eq!(execution.trace_id, "trace-2");
    assert_eq!(execution.agent_id, "agent-2");
    assert_eq!(execution.worker_id, "worker-b");
    assert_eq!(execution.status, "running");
    assert_eq!(
        execution.started_at, "2026-09-11T10:00:01Z",
        "the start time is the service's own, not the app's arrival time"
    );
    assert!(
        execution.runtime_state.is_some(),
        "agent:state_update reached the running execution"
    );
    assert!(
        execution.last_activity.is_some(),
        "agent:tool_result reached the running execution"
    );
}

/// A turn's events belong to the pane that started it, not to whichever
/// pane has focus when they arrive. Two panes each own a conversation; the
/// turn starts on A, the focus moves to B, and the events A's harness
/// reports must leave B untouched.
#[test]
fn chat_events_follow_the_pane_that_started_the_turn_after_focus_moves() {
    let (mut root, bus, _dir) = root_with_bus();
    let desktop = root.desktop.clone().expect("the root has a desktop");
    let conversation_a = desktop.create_chat("A", None, None).expect("create A");
    let conversation_b = desktop.create_chat("B", None, None).expect("create B");
    // The question is in the store, as the harness persists it, so the
    // refresh that follows its event keeps the card standing.
    desktop
        .store_clone()
        .insert_pending_ask(
            "ask-a",
            &conversation_a,
            None,
            "Deploy now?",
            r#"["yes","no"]"#,
            "pending",
            "2026-10-18T00:00:00Z",
            "2026-10-18T00:00:00Z",
        )
        .expect("persist the pending question");

    {
        let state = root.state_rc();
        let mut s = state.borrow_mut();
        s.spaces = vec![
            Space::new(
                "A",
                Pane::Leaf {
                    id: 1,
                    kind: PaneKind::Chat,
                },
            ),
            Space::new(
                "B",
                Pane::Leaf {
                    id: 2,
                    kind: PaneKind::Chat,
                },
            ),
        ];
        s.pane_sessions.insert(
            2,
            PaneSession {
                conversation_id: conversation_b.clone(),
                path: "/b".to_string(),
                ..Default::default()
            },
        );
        s.pane_sessions
            .get_mut(&1)
            .expect("pane A has a session")
            .conversation_id = conversation_a.clone();
        // The turn starts on A...
        s.begin_turn(1);
        // ...and the user moves the focus to B.
        s.pane_runtime.entry(2).or_default().agent_state = crate::state::PaneAgentState::Idle;
        s.active_space = 1;
        s.active_pane_id = 2;
    }

    bus.emit(
        "chat:command_proposed",
        serde_json::json!({
            "chat_id": conversation_a,
            "id": "call-a",
            "candidates": ["git status"],
            "cwd": "/workspace",
        }),
    );
    bus.emit(
        "chat:ask_user",
        serde_json::json!({
            "chat_id": conversation_a,
            "question": "Deploy now?",
            "quick_replies": ["yes", "no"],
        }),
    );
    bus.emit(
        "chat:turn_finished",
        serde_json::json!({ "chat_id": conversation_a, "status": "success" }),
    );

    root.drain_events();

    let state = root.state_rc();
    let s = state.borrow();
    assert_eq!(
        s.pane_id_for_conversation(&conversation_a),
        Some(1),
        "A's conversation is bound to A"
    );
    assert_eq!(
        s.pane_agent_state(1),
        crate::state::PaneAgentState::NeedsInput,
        "A is waiting on the approval and the question it reported"
    );
    let a = s.pane_runtime.get(&1).expect("A's runtime");
    assert!(a.pending_command.is_some(), "A holds its approval");
    assert!(a.pending_ask.is_some(), "A holds its question");
    assert!(!a.busy, "the finished turn settled on A");

    assert_eq!(
        s.pane_agent_state(2),
        crate::state::PaneAgentState::Idle,
        "B's state is exactly what it was before A's events arrived"
    );
    let b = s.pane_runtime.get(&2).expect("B's runtime");
    assert!(b.pending_command.is_none(), "B has no approval");
    assert!(b.pending_ask.is_none(), "B has no question");
    assert!(b.messages.is_empty(), "B's transcript is untouched");

    assert_eq!(
        s.inbox.len(),
        2,
        "the approval and the question were raised"
    );
    assert!(
        s.inbox.iter().all(|item| item.pane_id == 1),
        "both inbox items belong to A"
    );
    assert!(
        s.inbox
            .iter()
            .all(|item| item.conversation_id == conversation_a),
        "and both name A's conversation"
    );
}

/// A turn finishing sends the queue's head automatically, in order: the next
/// row stays queued for the turn that just started, and the card's count drops.
#[test]
fn a_finished_turn_starts_the_queues_head_and_keeps_the_rest_in_order() {
    let (moved, bus, _dir) = root_with_bus();
    let runtime = tokio::runtime::Runtime::new().expect("tokio runtime");
    let _guard = runtime.enter();
    let mut root = moved;
    let desktop = root.desktop.clone().expect("the root has a desktop");
    let conversation = desktop
        .create_chat("Queued", None, None)
        .expect("create chat");
    {
        let state = root.state_rc();
        let mut s = state.borrow_mut();
        s.settings_llm_provider = "mock".to_string();
        s.settings_llm_api_key = "test-key".to_string();
        s.pane_sessions
            .get_mut(&1)
            .expect("the default pane session exists")
            .conversation_id = conversation.clone();
        s.pane_runtime.entry(1).or_default().queued_prompts = vec![
            "first queued".to_string(),
            "second queued".to_string(),
            "third queued".to_string(),
        ];
    }

    bus.emit(
        "chat:turn_finished",
        serde_json::json!({ "chat_id": conversation, "status": "success" }),
    );
    root.drain_events();

    let state = root.state_rc();
    let s = state.borrow();
    assert_eq!(
        s.pane_runtime
            .get(&1)
            .map(|rt| rt.queued_prompts.clone())
            .unwrap_or_default(),
        vec!["second queued", "third queued"],
        "the head was sent and the remaining rows kept their order"
    );
}

/// Q1 streaming refresh scope: a streamed delta must not look like a full
/// refresh. The deterministic counters compare one full refresh against five
/// streamed deltas over three panes/conversations: only the event's own
/// chat/pane is read, its sidebar preview stays settled while live, its status
/// and recency ordering update live, the other panes are untouched, and
/// artifact scans are deferred until turn finish.
#[test]
fn a_streaming_delta_refreshes_only_its_chat_and_pane_and_gates_artifacts() {
    let (mut root, bus, dir) = root_with_bus();
    let desktop = root.desktop.clone().expect("the root has a desktop");
    let mut chats = Vec::new();
    let mut workspaces = Vec::new();
    for (index, title) in ["Alpha", "Beta", "Gamma"].iter().enumerate() {
        let workspace = dir.path().join(format!("workspace-{index}"));
        std::fs::create_dir_all(workspace.join(".goble")).expect("workspace .goble");
        let chat = desktop.create_chat(title, None, None).expect("create chat");
        desktop
            .set_chat_working_dir(&chat, workspace.to_str().expect("workspace path"))
            .expect("working dir");
        desktop
            .add_chat_message(&chat, "user", &format!("{title} prompt"))
            .expect("user prompt");
        desktop
            .add_chat_message(&chat, "assistant", &format!("{title} settled reply"))
            .expect("assistant reply");
        std::fs::write(
            workspace.join(".goble").join(format!("{title}.md")),
            format!("# {title} note\n\n{title} document body.\n"),
        )
        .expect("artifact document");
        chats.push(chat);
        workspaces.push(workspace);
    }
    {
        let state = root.state_rc();
        let mut s = state.borrow_mut();
        for (index, (chat, workspace)) in chats.iter().zip(&workspaces).enumerate() {
            let pane_id = (index as u64) + 1;
            s.pane_sessions.insert(
                pane_id,
                PaneSession {
                    conversation_id: chat.clone(),
                    path: workspace.to_string_lossy().into_owned(),
                    ..Default::default()
                },
            );
        }
    }

    // One full refresh is the baseline: every pane, every preview, every
    // artifact scan.
    let baseline = {
        let state = root.state_rc();
        let mut s = state.borrow_mut();
        s.reset_refresh_work();
        s.refresh_conversations(&desktop);
        s.refresh_work()
    };
    assert_eq!(baseline.full_conversation_refreshes, 1);
    assert_eq!(
        baseline.pane_refreshes, 3,
        "full refresh re-reads all panes"
    );
    assert_eq!(baseline.pane_page_reads, 3);
    let total_chats = desktop.list_chats().len();
    assert!(
        total_chats >= 4,
        "the startup conversation plus the three seeded ones"
    );
    assert_eq!(
        baseline.conversation_preview_reads, total_chats,
        "full refresh previews every settled conversation"
    );
    assert_eq!(
        baseline.artifact_refreshes, 3,
        "full refresh scans every pane's workspace"
    );

    // A live turn on pane 1 (Alpha), with an untouched out-of-band write to
    // Beta's store so a stray full refresh would be visible in pane 2.
    desktop
        .add_chat_message(&chats[1], "assistant", "Beta silent delta")
        .expect("out-of-band Beta delta");
    let beta_messages_before = {
        let state = root.state_rc();
        let s = state.borrow();
        let rt = s.pane_runtime.get(&2).expect("Beta runtime");
        rt.messages.len()
    };
    let alpha_preview_before = {
        let state = root.state_rc();
        let mut s = state.borrow_mut();
        s.begin_turn(1);
        s.reset_refresh_work();
        s.conversations
            .iter()
            .find(|entry| entry.id == chats[0])
            .expect("Alpha card")
            .last_response
            .clone()
    };
    assert_eq!(alpha_preview_before, "Alpha settled reply");

    for index in 0..5 {
        desktop
            .add_chat_message(
                &chats[0],
                "assistant",
                &format!("Alpha streamed delta {index}"),
            )
            .expect("streamed delta");
        bus.emit("chat:updated", serde_json::json!({ "chat_id": chats[0] }));
        root.drain_events();

        let state = root.state_rc();
        let s = state.borrow();
        let expected = format!("Alpha streamed delta {index}");
        let active_view = format!(
            "{:?}",
            s.chat_messages
                .last()
                .expect("active transcript tail")
                .fragments
        );
        assert!(
            active_view.contains(&expected),
            "the active pane updates live on delta {index}: {active_view}"
        );
        let alpha = s
            .conversations
            .iter()
            .find(|entry| entry.id == chats[0])
            .expect("Alpha card");
        assert_eq!(
            alpha.last_response, "Alpha settled reply",
            "a live card keeps its settled preview"
        );
        assert_eq!(
            alpha.status,
            goble_ui::elements::ConversationStatus::Running,
            "the live sidebar status is current"
        );
        let stored_updated_at = desktop
            .list_chats()
            .into_iter()
            .find(|chat| chat.id == chats[0])
            .expect("Alpha store row")
            .updated_at;
        assert_eq!(
            alpha.updated_at.as_deref(),
            Some(stored_updated_at.as_str()),
            "the card's recency stamp tracks the live store row for ordering"
        );
    }

    let delta = {
        let state = root.state_rc();
        let s = state.borrow();
        let beta_now = s.pane_runtime.get(&2).expect("Beta runtime").messages.len();
        assert_eq!(
            beta_now, beta_messages_before,
            "a streaming delta on Alpha does not re-read Beta's pane"
        );
        let beta_view = format!(
            "{:?}",
            s.pane_runtime
                .get(&2)
                .expect("Beta runtime")
                .messages
                .iter()
                .map(|message| &message.fragments)
                .collect::<Vec<_>>()
        );
        assert!(
            !beta_view.contains("Beta silent delta"),
            "Beta's transcript was left untouched by Alpha's streaming"
        );
        s.refresh_work()
    };
    assert_eq!(delta.full_conversation_refreshes, 0);
    assert_eq!(
        delta.scoped_conversation_refreshes, 5,
        "one scoped refresh per streamed delta"
    );
    assert_eq!(
        delta.pane_refreshes, 5,
        "one pane refresh per delta, not three"
    );
    assert_eq!(delta.pane_page_reads, 5);
    assert_eq!(
        delta.conversation_preview_reads, 0,
        "a live card does not re-read its transcript"
    );
    assert_eq!(
        delta.artifact_refreshes, 0,
        "streaming deltas never run artifact scans"
    );
    assert!(
        delta.pane_refreshes < baseline.pane_refreshes * 5,
        "five deltas ({}) do less pane work than five full refreshes ({})",
        delta.pane_refreshes,
        baseline.pane_refreshes * 5
    );
    assert!(
        delta.artifact_refreshes < baseline.artifact_refreshes * 5,
        "five deltas ({}) do less artifact work than five full refreshes ({})",
        delta.artifact_refreshes,
        baseline.artifact_refreshes * 5
    );

    // Turn finish is the artifact gate: only Alpha's pane and artifacts are
    // re-read, and its sidebar card settles onto the finished reply.
    {
        let state = root.state_rc();
        state.borrow_mut().reset_refresh_work();
    }
    bus.emit(
        "chat:turn_finished",
        serde_json::json!({ "chat_id": chats[0], "status": "success" }),
    );
    root.drain_events();
    let state = root.state_rc();
    let s = state.borrow();
    let finished = s.refresh_work();
    assert_eq!(finished.full_conversation_refreshes, 0);
    assert_eq!(finished.scoped_conversation_refreshes, 1);
    assert_eq!(finished.pane_refreshes, 1, "only Alpha's pane refreshes");
    assert_eq!(
        finished.artifact_refreshes, 1,
        "only Alpha's artifacts refresh"
    );
    let alpha = s
        .conversations
        .iter()
        .find(|entry| entry.id == chats[0])
        .expect("Alpha card");
    assert_eq!(
        alpha.last_response, "Alpha streamed delta 4",
        "the finished reply settles into the sidebar card"
    );
    assert_eq!(
        alpha.status,
        goble_ui::elements::ConversationStatus::Default,
        "the visible finished turn is read, not left unread-green"
    );
}

/// Q5: a burst of settings events in one drain re-reads the settings files
/// once, not once per event. The count is the coalesced refresh counter the
/// drain keeps for this acceptance.
#[test]
fn a_burst_of_settings_events_refreshes_the_files_once() {
    let (mut root, bus, _dir) = root_with_bus();
    assert_eq!(root.settings_refreshes, 0, "mounting emits no refresh");

    for file in ["config", "environment", "hosts"] {
        bus.emit(
            "settings:changed",
            serde_json::json!({
                "file": file,
                "revision": {"hash": file, "len": 1},
            }),
        );
    }
    bus.emit(
        "settings:file-changed",
        serde_json::json!({
            "file": "config",
            "path": "/tmp/config.toml",
            "revision": {"hash": "config", "len": 1},
            "external": true,
        }),
    );
    bus.emit(
        "settings:file-changed",
        serde_json::json!({
            "file": "hosts",
            "path": "/tmp/hosts.toml",
            "revision": {"hash": "hosts", "len": 1},
            "external": true,
        }),
    );

    root.drain_events();
    assert_eq!(
        root.settings_refreshes, 1,
        "five settings events in one batch share one refresh"
    );

    // A later batch still refreshes once per batch, not once per event.
    bus.emit(
        "settings:file-changed",
        serde_json::json!({
            "file": "config",
            "path": "/tmp/config.toml",
            "revision": {"hash": "config2", "len": 2},
            "external": true,
        }),
    );
    bus.emit(
        "settings:changed",
        serde_json::json!({
            "file": "config",
            "revision": {"hash": "config2", "len": 2},
        }),
    );
    root.drain_events();
    assert_eq!(root.settings_refreshes, 2);
}
