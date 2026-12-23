use super::*;

#[test]
fn live_tool_event_fills_and_clears_the_pane_in_flight_map() {
    let mut state = UiState::mock();
    let running = goble_desktop_service::ToolCallEvent {
        chat_id: "c1".into(),
        id: "t1".into(),
        name: "read_file".into(),
        arguments: serde_json::json!({"path": "src/lib.rs"}),
        status: ToolCallStatus::Running,
        result: None,
        auto_approved_sensitive: false,
    };
    state.apply_tool_event(&running);
    assert_eq!(
        state.live_work().tool_calls.len(),
        1,
        "a started call gains an in-flight entry for its pane"
    );
    let overlaid = state.pane_runtime.get(&1).and_then(|rt| {
        rt.messages
            .iter()
            .flat_map(|m| m.tool_calls.iter())
            .find(|c| c.id == "t1")
    });
    assert!(
        overlaid.is_some_and(|c| c.status == ToolCallStatus::Running),
        "the running call is overlaid on the transcript without a store re-read"
    );

    // A second call is tracked independently.
    state.apply_tool_event(&goble_desktop_service::ToolCallEvent {
        id: "t2".into(),
        name: "run_command".into(),
        ..running.clone()
        });
    assert_eq!(state.live_work().tool_calls.len(), 2);

    let finished = goble_desktop_service::ToolCallEvent {
        status: ToolCallStatus::Finished,
        result: Some("ok".into()),
        ..running.clone()
        };
    state.apply_tool_event(&finished);
    assert_eq!(
        state.live_work().tool_calls.len(),
        1,
        "a finished call clears its in-flight entry"
    );

    state.apply_tool_event(&goble_desktop_service::ToolCallEvent {
        status: ToolCallStatus::Error,
        result: Some("boom".into()),
        ..goble_desktop_service::ToolCallEvent {
            id: "t2".into(),
            ..running
        }
    });
    assert_eq!(
        state.live_work().tool_calls.len(),
        0,
        "an errored call clears its in-flight entry too"
    );
}

/// IC: a finished tool call keeps a task row with its output and measured
/// time after it leaves the in-flight map, so the terminal rail can show the
/// run that has already happened. A restarted call id replaces the old row
/// instead of listing the same task twice.
#[test]
fn finished_tool_calls_stay_in_the_background_task_history() {
    let mut state = UiState::mock();
    let running = goble_desktop_service::ToolCallEvent {
        chat_id: "c1".into(),
        id: "task-1".into(),
        name: "Shell".into(),
        arguments: serde_json::json!({"command": "cargo test --lib", "run_in_background": true}),
        status: ToolCallStatus::Running,
        result: None,
        auto_approved_sensitive: false,
    };
    state.apply_tool_event(&running);
    let live = state.pane_background_tasks(1);
    assert_eq!(live.len(), 1);
    assert!(live[0].is_running());
    assert_eq!(live[0].command, "cargo test --lib");
    assert!(live[0].elapsed.is_some(), "a running task states its clock");

    state.apply_tool_event(&goble_desktop_service::ToolCallEvent {
        status: ToolCallStatus::Finished,
        result: Some("test result: ok. 24 passed".into()),
        ..running.clone()
        });
    let tasks = state.pane_background_tasks(1);
    assert_eq!(tasks.len(), 1, "the finished task stays one row");
    assert_eq!(
        tasks[0].status,
        ToolCallStatus::Finished,
        "the row reports the finished state"
    );
    assert_eq!(tasks[0].description, "Run cargo test --lib");
    assert_eq!(
        tasks[0].command, "cargo test --lib",
        "the record keeps the exact command the row title paraphrases"
    );
    assert_eq!(tasks[0].output, "test result: ok. 24 passed");
    assert!(
        tasks[0].elapsed.is_some(),
        "the row keeps its measured time"
    );
    assert_eq!(
        state
            .selected_background_task(1)
            .map(|task| task.id)
            .as_deref(),
        Some("task-1"),
        "the output tab follows the finished task"
    );

    // The same id starting again is one live row, not a live row beside its
    // old finished copy.
    state.apply_tool_event(&goble_desktop_service::ToolCallEvent {
        status: ToolCallStatus::Running,
        result: None,
        ..running
        });
    let tasks = state.pane_background_tasks(1);
    assert_eq!(tasks.len(), 1);
    assert!(tasks[0].is_running());
}

/// IZ2: the task detail states the exact line the harness runs, arguments and
/// their quoting included, not only the bare command word.
#[test]
fn background_task_keeps_the_commands_arguments_as_one_exact_line() {
    let mut state = UiState::mock();
    state.apply_tool_event(&goble_desktop_service::ToolCallEvent {
        chat_id: "c1".into(),
        id: "task-args".into(),
        name: "run_command".into(),
        arguments: serde_json::json!({
            "command": "cargo",
            "args": ["test", "--lib", "--", "side panel"],
            "run_in_background": true,
        }),
        status: ToolCallStatus::Running,
        result: None,
        auto_approved_sensitive: false,
    });
    let tasks = state.pane_background_tasks(1);
    assert_eq!(
        tasks[0].command, "cargo test --lib -- 'side panel'",
        "the stored command is the same quoted line the approval card showed"
    );
}

/// JM: only a call DSH classifies as background is a background task. A
/// foreground shell command (even a long-running one), a timer/schedule call,
/// a lookup and a plan call never appear in the rail or task history.
#[test]
fn foreground_shell_timer_and_plan_calls_are_not_background_tasks() {
    let mut state = UiState::mock();
    let events = [
        (
            "fg-shell",
            "Shell",
            serde_json::json!({"command": "cargo test --lib"}),
        ),
        (
            "fg-run-command",
            "run_command",
            serde_json::json!({"command": "cargo", "args": ["build"]}),
        ),
        (
            "fg-bash-false",
            "bash",
            serde_json::json!({"command": "sleep 300", "description": "Long command", "run_in_background": false}),
        ),
        (
            "timer",
            "timer",
            serde_json::json!({"seconds": 30}),
        ),
        (
            "schedule",
            "schedule_create",
            serde_json::json!({"title": "Later", "rrule": "FREQ=DAILY"}),
        ),
        (
            "plan",
            "update_plan",
            serde_json::json!({"plan": [{"step": "Read", "status": "in_progress"}]}),
        ),
    ];
    for (id, name, arguments) in &events {
        state.apply_tool_event(&goble_desktop_service::ToolCallEvent {
            chat_id: "c1".into(),
            id: (*id).into(),
            name: (*name).into(),
            arguments: arguments.clone(),
            status: ToolCallStatus::Running,
            result: None,
            auto_approved_sensitive: false,
        });
    }
    // A foreground command may run for a long time; duration alone never
    // makes it a background task.
    state
        .pane_runtime
        .get_mut(&1)
        .unwrap()
        .in_flight_since
        .insert("fg-shell".into(), std::time::Instant::now() - std::time::Duration::from_secs(90));
    assert!(
        state.pane_background_tasks(1).is_empty(),
        "no foreground command/timer/plan is a background task: {:?}",
        state.pane_background_tasks(1)
    );
    assert!(
        state.selected_background_task(1).is_none(),
        "nothing opens a Background Task Output detail"
    );

    // Their finish events leave no task history either.
    for (id, name, arguments) in &events {
        state.apply_tool_event(&goble_desktop_service::ToolCallEvent {
            chat_id: "c1".into(),
            id: (*id).into(),
            name: (*name).into(),
            arguments: arguments.clone(),
            status: ToolCallStatus::Finished,
            result: Some("ok".into()),
            auto_approved_sensitive: false,
        });
    }
    assert!(
        state.pane_background_tasks(1).is_empty(),
        "finished foreground calls stay out of Background Tasks: {:?}",
        state.pane_background_tasks(1)
    );
    assert!(
        state.pane_runtime[&1].task_history.is_empty(),
        "foreground work is not stored as background history"
    );
}

/// JM: a true DSH background task is recognized: a shell/terminal/workflow
/// started with `run_in_background: true`, or a foreground shell promoted to a
/// background job on timeout. Invalid/string flags do not qualify.
#[test]
fn true_background_tasks_are_recognized_with_dsh_criteria() {
    let mut state = UiState::mock();
    let background = [
        (
            "bg-shell",
            "bash",
            serde_json::json!({"command": "sleep 60", "description": "Wait", "run_in_background": true}),
        ),
        (
            "bg-terminal",
            "terminal_send",
            serde_json::json!({"sessionId": "pty-1", "text": "make", "run_in_background": true}),
        ),
        (
            "bg-workflow",
            "workflow",
            serde_json::json!({"script": "return 1", "run_in_background": true}),
        ),
    ];
    for (id, name, arguments) in &background {
        state.apply_tool_event(&goble_desktop_service::ToolCallEvent {
            chat_id: "c1".into(),
            id: (*id).into(),
            name: (*name).into(),
            arguments: arguments.clone(),
            status: ToolCallStatus::Running,
            result: None,
            auto_approved_sensitive: false,
        });
    }
    let tasks = state.pane_background_tasks(1);
    let ids: Vec<&str> = tasks.iter().map(|task| task.id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["bg-shell", "bg-terminal", "bg-workflow"],
        "explicit background calls are the background tasks"
    );
    assert_eq!(tasks[0].command, "sleep 60");

    // Non-boolean or false flags are not background; DSH validates the flag.
    state.apply_tool_event(&goble_desktop_service::ToolCallEvent {
        chat_id: "c1".into(),
        id: "bad-flag".into(),
        name: "bash".into(),
        arguments: serde_json::json!({"command": "echo x", "description": "Bad", "run_in_background": "yes"}),
        status: ToolCallStatus::Running,
        result: None,
            auto_approved_sensitive: false,
        });
    assert!(
        state
            .pane_background_tasks(1)
            .iter()
            .all(|task| task.id != "bad-flag"),
        "a non-boolean run_in_background is not background"
    );

    // Finishing keeps the true background task in history with its output.
    state.apply_tool_event(&goble_desktop_service::ToolCallEvent {
        chat_id: "c1".into(),
        id: "bg-shell".into(),
        name: "bash".into(),
        arguments: serde_json::json!({"command": "sleep 60", "description": "Wait", "run_in_background": true}),
        status: ToolCallStatus::Finished,
        result: Some("started background job bash-1".into()),
            auto_approved_sensitive: false,
        });
    let tasks = state.pane_background_tasks(1);
    assert!(tasks.iter().any(|task| task.id == "bg-shell"
        && task.status == ToolCallStatus::Finished
        && task.output == "started background job bash-1"));

    // A foreground shell promoted after its timeout is a background job too.
    state.apply_tool_event(&goble_desktop_service::ToolCallEvent {
        chat_id: "c1".into(),
        id: "promoted".into(),
        name: "bash".into(),
        arguments: serde_json::json!({"command": "sleep 120", "description": "Long foreground"}),
        status: ToolCallStatus::Running,
        result: None,
            auto_approved_sensitive: false,
        });
    state.apply_tool_event(&goble_desktop_service::ToolCallEvent {
        chat_id: "c1".into(),
        id: "promoted".into(),
        name: "bash".into(),
        arguments: serde_json::json!({"command": "sleep 120", "description": "Long foreground"}),
        status: ToolCallStatus::Finished,
        result: Some("output\n[still running after 60000ms; moved to background job bash-2]".into()),
            auto_approved_sensitive: false,
        });
    assert!(
        state
            .pane_background_tasks(1)
            .iter()
            .any(|task| task.id == "promoted"),
        "a timeout-promoted foreground command becomes a background task"
    );
}

/// S5's row data: the live `chat:subagent_*` events open the child's record
/// and move it, keyed by the parent tool call the transcript's row carries.
#[test]
fn sub_agent_events_feed_the_parents_rows() {
    let mut state = UiState::mock();
    state.apply_subagent_spawned(&goble_desktop_service::SubAgentSpawnedEvent {
        chat_id: "c1".into(),
        subagent_id: "conv-child-1".into(),
        subagent_type: "reviewer".into(),
        description: "audit the migration".into(),
        parent_call_id: "call_spawn".into(),
        run_in_background: true,
    });
    let rows = state.sub_agent_rows(1);
    assert_eq!(
        rows.get("call_spawn"),
        Some(&SubAgentRow {
            child_id: "conv-child-1".into(),
            subagent_type: "reviewer".into(),
            description: "audit the migration".into(),
            status: SubAgentRowStatus::Running,
            activity: String::new(),
            elapsed: Duration::ZERO,
            turns: 0,
            tool_calls: 0,
            tokens: 0,
            outcome: None,
            background: true,
        }),
        "the spawn opens the row the parent call's id resolves to"
    );

    state.apply_subagent_progress(&goble_desktop_service::SubAgentProgressEvent {
        chat_id: "c1".into(),
        subagent_id: "conv-child-1".into(),
        status: "running".into(),
        activity: "reading the schema".into(),
        turns: 2,
        tool_calls: 4,
        tokens: 1234,
        duration_ms: 4500,
    });
    let row = state.sub_agent_rows(1).remove("call_spawn").unwrap();
    assert_eq!(
        (
            row.status,
            row.activity.as_str(),
            row.elapsed,
            row.turns,
            row.tool_calls,
            row.tokens
        ),
        (
            SubAgentRowStatus::Running,
            "reading the schema",
            Duration::from_millis(4500),
            2,
            4,
            1234
        ),
        "progress moves the row's activity, counters and ticking elapsed time"
    );
    assert_eq!(
        state.pane_chat_snapshot()[&1]
            .sub_agents
            .get("call_spawn")
            .map(|r| r.activity.clone()),
        Some("reading the schema".to_string()),
        "the pane's snapshot carries the row to the transcript"
    );

    state.apply_subagent_finished(&goble_desktop_service::SubAgentFinishedEvent {
        chat_id: "c1".into(),
        subagent_id: "conv-child-1".into(),
        status: "failed".into(),
        output: None,
        error: Some("child turn failed".into()),
        duration_ms: 12000,
        turns: 3,
        tool_calls: 5,
        tokens: 2000,
    });
    let row = state.sub_agent_rows(1).remove("call_spawn").unwrap();
    assert_eq!(
        row.status,
        SubAgentRowStatus::Failed,
        "the finish settles the row's status"
    );
    assert_eq!(
        row.elapsed,
        Duration::from_secs(12),
        "the finish replaces the ticking clock with the child's duration"
    );
    assert_eq!(
        (row.outcome.as_deref(), row.activity.as_str()),
        (Some("child turn failed"), ""),
        "the finish carries the error and drops the activity label"
    );

    // The click's slot opens the child's own conversation in the pane (S6).
    state.open_sub_agent(1, "conv-child-1", None);
    let view = state
        .sub_agent_view(1)
        .expect("the row's open action enters the child view");
    assert_eq!(view.child_id, "conv-child-1");
    assert_eq!(
        view.row.as_ref().map(|r| r.status_line()),
        Some("failed in 12s · child turn failed".to_string()),
        "the child view carries the live record's row for its title"
    );
    assert!(state.close_sub_agent_view(1), "Esc leaves the child view");
    assert!(
        state.sub_agent_view(1).is_none(),
        "and the pane is back on its own conversation"
    );
}

/// The turn start is observed only when the app issues the turn, and it is
/// dropped when the turn settles.
#[test]
fn begin_turn_records_the_start_and_finish_clears_it() {
    let mut state = UiState::mock();
    state.begin_turn(1);
    let work = state.live_work();
    assert!(work.turn_busy, "issuing a turn marks the pane busy");
    assert!(
        work.turn_started_at.is_some(),
        "the app observes the turn start it issued"
    );

    state.finish_turn(1, crate::state::TurnOutcome::Success);
    let work = state.live_work();
    assert!(!work.turn_busy, "a finished turn is no longer busy");
    assert!(
        work.turn_started_at.is_none(),
        "a finished turn keeps no start time"
    );
}

/// The accessor carries the pending approval and question so the chrome can
/// say what the pane is waiting on, not only that it is busy.
#[test]
fn live_work_reports_pending_approvals_and_questions() {
    let mut state = UiState::mock();
    assert!(state.live_work().pending_approval.is_none());
    assert!(state.live_work().pending_question.is_none());

    state.apply_command_proposed(&goble_desktop_service::CommandProposedEvent {
        chat_id: "c1".into(),
        id: "call-9".into(),
        candidates: vec!["git status".into()],
        cwd: "/workspace".into(),
    });
    assert_eq!(
        state.live_work().pending_approval.as_deref(),
        Some("call-9")
    );

    if let Some(rt) = state.pane_runtime.get_mut(&1) {
        rt.pending_ask = Some(goble_ui::AskUserUi::new("Deploy?", vec![]));
    }
    assert_eq!(
        state.live_work().pending_question.as_deref(),
        Some("Deploy?")
    );
}

/// The question panel is the pane's typing surface while it is up: its digits
/// pick an answer and Enter submits it, so the composer gives up the keyboard
/// when the question arrives and the pane reports that it needs input.
#[test]
fn a_question_takes_the_keyboard_from_the_composer() {
    let mut state = UiState::mock();
    state.composer_focused = true;

    state.apply_ask_user("c1", "Deploy?", vec!["yes".into(), "no".into()]);

    assert!(!state.composer_focused, "the panel holds the keys");
    assert_eq!(
        state
            .pane_runtime
            .get(&1)
            .and_then(|rt| rt.pending_ask.as_ref())
            .map(|ask| ask.question.as_str()),
        Some("Deploy?"),
        "the question is held on the pane"
    );
    assert_eq!(
        state.live_work().pending_question.as_deref(),
        Some("Deploy?")
    );
}

/// The footer's busy state reads the activity and the elapsed time from the
/// pane's real live state: a running tool names its command, a pending
/// approval names the wait, and the elapsed time comes from the observed
/// turn start.
#[test]
fn the_footer_reads_the_panes_live_turn_status() {
    let mut state = UiState::mock();
    state.apply_tool_event(&goble_desktop_service::ToolCallEvent {
        chat_id: "c1".into(),
        id: "t1".into(),
        name: "run_command".into(),
        arguments: serde_json::json!({ "command": "cargo test" }),
        status: ToolCallStatus::Running,
        result: None,
        auto_approved_sensitive: false,
    });
    state.begin_turn(1);

    let status = state
        .pane_chat_snapshot()
        .get(&1)
        .unwrap()
        .turn_status
        .clone();
    match status {
        TurnStatus::Busy {
            activity,
            elapsed,
            work_count,
        } => {
            assert_eq!(
                activity,
                TurnActivity::Tool {
                    name: "run_command".into(),
                    arguments: serde_json::json!({ "command": "cargo test" }).to_string(),
                },
                "a running tool is drawn as the row its family gives it"
            );
            assert!(
                elapsed.is_some(),
                "the observed turn start gives a real elapsed time"
            );
            assert_eq!(work_count, 1, "the running tool is the in-flight count");
        }
        other => panic!("a busy turn is Busy, got {other:?}"),
    }

    // A pending approval names the wait instead of the tool.
    state.apply_command_proposed(&goble_desktop_service::CommandProposedEvent {
        chat_id: "c1".into(),
        id: "call-9".into(),
        candidates: vec!["git status".into()],
        cwd: "/workspace".into(),
    });
    assert!(matches!(
        state.pane_chat_snapshot().get(&1).unwrap().turn_status,
        TurnStatus::Busy {
            activity: TurnActivity::WaitingOnApproval,
            ..
        }
    ));
}

/// The footer's idle state names each kind of work still in flight (the
/// pane's calls and the workspace's running executions) and collapses to
/// zero height when there is none.
#[test]
fn the_footer_names_the_kinds_still_running() {
    let mut state = UiState::mock();
    assert_eq!(
        state.pane_chat_snapshot().get(&1).unwrap().turn_status,
        TurnStatus::Idle,
        "nothing in flight is the zero-height state"
    );

    state.apply_agent_started("worker-a", "trace-1", "agent-1", "2026-09-11T10:00:00Z");
    assert_eq!(
        state.pane_chat_snapshot().get(&1).unwrap().turn_status,
        TurnStatus::StillRunning {
            kinds: vec![WorkKindCount {
                kind: WorkKind::Execution,
                count: 1,
            }]
        },
        "a running execution is named while the turn is idle"
    );

    state.apply_tool_event(&goble_desktop_service::ToolCallEvent {
        chat_id: "c1".into(),
        id: "t1".into(),
        name: "run_command".into(),
        arguments: serde_json::json!({ "command": "cargo test" }),
        status: ToolCallStatus::Running,
        result: None,
        auto_approved_sensitive: false,
    });
    assert_eq!(
        state.pane_chat_snapshot().get(&1).unwrap().turn_status,
        TurnStatus::StillRunning {
            kinds: vec![
                WorkKindCount {
                    kind: WorkKind::Command,
                    count: 1,
                },
                WorkKindCount {
                    kind: WorkKind::Execution,
                    count: 1,
                },
            ]
        },
        "each kind is counted"
    );
}

/// The text the live footer draws for `status`, through the widget the app
/// mounts with it.
fn drawn_footer_texts(status: TurnStatus) -> Vec<String> {
    use goble_ui::elements::AppContext;
    use goble_ui::render::RenderCommand;
    use goble_ui::test_util::render_element;
    use goble_ui::{Element, TurnStatusFooter};

    let mut element: Box<dyn Element> = TurnStatusFooter::new(status).finish();
    render_element(
        &mut element,
        goble_ui::vec2f(600.0, 40.0),
        &AppContext::default(),
    )
    .into_iter()
    .filter_map(|c| match c {
        RenderCommand::DrawText { text, .. } => Some(text),
        _ => None,
    })
    .collect()
}

/// A busy turn whose prompt has been sent and whose model has not started
/// streaming yet is waiting for the response — "Waiting for response…" on
/// the line, not a Thinking the model is not doing.
#[test]
fn the_footer_waits_for_the_response_until_the_model_streams() {
    let mut state = UiState::mock();
    state.begin_turn(1);
    assert!(
        state.pane_runtime.get(&1).unwrap().reasoning.is_empty(),
        "the turn has produced no reasoning row yet"
    );

    let status = state
        .pane_chat_snapshot()
        .get(&1)
        .unwrap()
        .turn_status
        .clone();
    assert!(
        matches!(
            status,
            TurnStatus::Busy {
                activity: TurnActivity::WaitingForResponse,
                ..
            }
        ),
        "no reasoning row yet is the wait for the response: {status:?}"
    );
    assert!(
        drawn_footer_texts(status)
            .iter()
            .any(|t| t == "Waiting for response…"),
        "the footer draws the wait for the response"
    );
}

/// The model's own phase is read from the reasoning rows this turn has
/// produced: an open newest row is thinking, a closed one is the model
/// writing its answer.
#[test]
fn the_footer_reads_thinking_and_responding_from_the_reasoning_rows() {
    use goble_desktop_service::{ReasoningEvent, ReasoningPhase};

    let event = |phase, step, mode: &str, delta: &str, content: Option<&str>| ReasoningEvent {
        chat_id: "c1".into(),
        step,
        mode: mode.to_string(),
        delta: delta.to_string(),
        content: content.map(str::to_string),
        decision: None,
        phase,
    };
    let activity = |state: &UiState| match state
        .pane_chat_snapshot()
        .get(&1)
        .unwrap()
        .turn_status
        .clone()
    {
        TurnStatus::Busy { activity, .. } => activity,
        other => panic!("a busy turn is Busy, got {other:?}"),
    };

    let mut state = UiState::mock();
    state.begin_turn(1);

    state.apply_reasoning_event(&event(
        ReasoningPhase::Started,
        Some(0),
        "contemplating",
        "",
        None,
    ));
    assert_eq!(
        activity(&state),
        TurnActivity::Thinking,
        "an open reasoning row is the model thinking"
    );

    state.apply_reasoning_event(&event(
        ReasoningPhase::Done,
        Some(0),
        "contemplating",
        "",
        Some("weighing options"),
    ));
    assert_eq!(
        activity(&state),
        TurnActivity::Responding,
        "the closed row means the model is writing its answer"
    );

    state.apply_reasoning_event(&event(
        ReasoningPhase::Started,
        Some(1),
        "contemplating",
        "",
        None,
    ));
    assert_eq!(
        activity(&state),
        TurnActivity::Thinking,
        "the newest row's state is the one the footer reports"
    );
}

/// A conversation's thinking stays its own: the pane holds the parent's turn
/// and a child's at once, so the child's step 0 must not erase the parent's
/// rows, and its deltas must not append to them.
#[test]
fn a_childs_reasoning_stays_out_of_the_parents_rows() {
    use goble_desktop_service::{ReasoningEvent, ReasoningPhase};

    let event = |chat_id: &str, phase, step, mode: &str, delta: &str, content: Option<&str>| {
        ReasoningEvent {
            chat_id: chat_id.to_string(),
            step,
            mode: mode.to_string(),
            delta: delta.to_string(),
            content: content.map(str::to_string),
            decision: None,
            phase,
        }
    };

    let mut state = UiState::mock();
    // The child is registered as this pane's spawn, which is how a child's
    // chat event reaches the pane that owns it.
    state.apply_subagent_spawned(&goble_desktop_service::SubAgentSpawnedEvent {
        chat_id: "c1".into(),
        subagent_id: "conv-child-1".into(),
        subagent_type: "reviewer".into(),
        description: "audit the migration".into(),
        parent_call_id: "call_spawn".into(),
        run_in_background: true,
    });
    state.apply_reasoning_event(&event(
        "c1",
        ReasoningPhase::Delta,
        None,
        "",
        "weighing options",
        None,
    ));
    // The child begins its own turn in the same pane: step 0 of its own
    // conversation, then a delta.
    state.apply_reasoning_event(&event(
        "conv-child-1",
        ReasoningPhase::Started,
        Some(0),
        "contemplating",
        "",
        None,
    ));
    state.apply_reasoning_event(&event(
        "conv-child-1",
        ReasoningPhase::Delta,
        None,
        "",
        "auditing the schema",
        None,
    ));

    let rows = &state.pane_runtime.get(&1).unwrap().reasoning;
    assert_eq!(rows.len(), 2, "each conversation keeps its own step");
    assert_eq!(
        (rows[0].chat_id.as_str(), rows[0].text.as_str()),
        ("c1", "weighing options"),
        "the child's step 0 left the parent's row alone"
    );
    assert_eq!(
        (rows[1].chat_id.as_str(), rows[1].text.as_str()),
        ("conv-child-1", "auditing the schema"),
        "the child's delta landed on the child's row"
    );
}

/// A new turn starts with no thinking block: the previous turn's rows are that
/// turn's record, and the overlay would otherwise carry them under the message
/// the user just sent. A child's live rows stay with the child.
#[test]
fn a_new_turn_drops_the_previous_turns_reasoning() {
    use goble_desktop_service::{ReasoningEvent, ReasoningPhase};

    let event = |chat_id: &str, phase, delta: &str| ReasoningEvent {
        chat_id: chat_id.to_string(),
        step: None,
        mode: String::new(),
        delta: delta.to_string(),
        content: None,
        decision: None,
        phase,
    };

    let mut state = UiState::mock();
    state.apply_subagent_spawned(&goble_desktop_service::SubAgentSpawnedEvent {
        chat_id: "c1".into(),
        subagent_id: "conv-child-1".into(),
        subagent_type: "reviewer".into(),
        description: "audit the migration".into(),
        parent_call_id: "call_spawn".into(),
        run_in_background: true,
    });
    state.apply_reasoning_event(&event("c1", ReasoningPhase::Delta, "weighing options"));
    state.apply_reasoning_event(&event(
        "conv-child-1",
        ReasoningPhase::Delta,
        "auditing the schema",
    ));

    state.begin_turn(1);

    let rows = &state.pane_runtime.get(&1).unwrap().reasoning;
    assert!(
        rows.iter().all(|row| row.chat_id != "c1"),
        "the pane's own previous step leaves with its turn: {rows:?}"
    );
    assert!(
        rows.iter().any(|row| row.chat_id == "conv-child-1"),
        "the child's live step stays with the child: {rows:?}"
    );
}

/// A turn that spawned a child and is awaiting it names the child, not the
/// spawn call: the call's own row would read `create_agent`, which says
/// nothing about what the pane is waiting on.
#[test]
fn the_footer_waits_on_the_child_the_spawn_call_is_awaiting() {
    let spawned = |run_in_background: bool| goble_desktop_service::SubAgentSpawnedEvent {
        chat_id: "c1".into(),
        subagent_id: "conv-child-1".into(),
        subagent_type: "reviewer".into(),
        description: "audit the migration".into(),
        parent_call_id: "call_spawn_1".into(),
        run_in_background,
    };
    let awaiting = |state: &UiState| {
        let status = state
            .pane_chat_snapshot()
            .get(&1)
            .unwrap()
            .turn_status
            .clone();
        match status {
            TurnStatus::Busy { activity, .. } => activity,
            other => panic!("a busy turn is Busy, got {other:?}"),
        }
    };

    let mut state = UiState::mock();
    state.apply_tool_event(&goble_desktop_service::ToolCallEvent {
        chat_id: "c1".into(),
        id: "call_spawn_1".into(),
        name: "create_agent".into(),
        arguments: serde_json::json!({ "description": "audit the migration" }),
        status: ToolCallStatus::Running,
        result: None,
        auto_approved_sensitive: false,
    });
    state.begin_turn(1);

    // The call is in flight before the child reports itself: the wait is
    // named without a record to read it from.
    assert_eq!(
        awaiting(&state),
        TurnActivity::WaitingOnSubAgent {
            description: None,
            activity: None,
        },
        "a spawn call awaiting a child that has not reported is the plain wait"
    );

    state.apply_subagent_spawned(&spawned(false));
    let activity = awaiting(&state);
    assert_eq!(
        activity,
        TurnActivity::WaitingOnSubAgent {
            description: Some("audit the migration".into()),
            activity: Some("initializing".into()),
        },
        "the child's own record names the wait once it exists"
    );
    assert!(
        drawn_footer_texts(
            state
                .pane_chat_snapshot()
                .get(&1)
                .unwrap()
                .turn_status
                .clone()
        )
        .iter()
        .any(|t| t == "audit the migration: initializing…"),
        "the footer draws the child and what it is doing"
    );
}

/// The still-running line counts the pane's live sub-agent children beside
/// its commands and the workspace's executions; a child that has ended is
/// not work in flight and does not appear.
#[test]
fn the_footer_names_a_running_sub_agent_and_ignores_an_ended_one() {
    let spawned =
        |child_id: &str, parent_call_id: &str| goble_desktop_service::SubAgentSpawnedEvent {
            chat_id: "c1".into(),
            subagent_id: child_id.into(),
            subagent_type: "reviewer".into(),
            description: "audit the migration".into(),
            parent_call_id: parent_call_id.into(),
            run_in_background: true,
        };
    let finished = |child_id: &str| goble_desktop_service::SubAgentFinishedEvent {
        chat_id: "c1".into(),
        subagent_id: child_id.into(),
        status: "completed".into(),
        output: Some("audit clean".into()),
        error: None,
        duration_ms: 12000,
        turns: 3,
        tool_calls: 5,
        tokens: 2000,
    };

    let mut state = UiState::mock();
    for (id, name) in [("t1", "run_command"), ("t2", "read_file")] {
        state.apply_tool_event(&goble_desktop_service::ToolCallEvent {
            chat_id: "c1".into(),
            id: id.into(),
            name: name.into(),
            arguments: serde_json::json!({ "command": "cargo test" }),
            status: ToolCallStatus::Running,
            result: None,
            auto_approved_sensitive: false,
        });
    }
    state.apply_agent_started("worker-a", "trace-1", "agent-1", "2026-09-11T10:00:00Z");
    state.apply_subagent_spawned(&spawned("conv-child-1", "call_spawn_1"));
    state.apply_subagent_spawned(&spawned("conv-child-2", "call_spawn_2"));
    state.apply_subagent_finished(&finished("conv-child-2"));

    let status = state
        .pane_chat_snapshot()
        .get(&1)
        .unwrap()
        .turn_status
        .clone();
    assert_eq!(
        status,
        TurnStatus::StillRunning {
            kinds: vec![
                WorkKindCount {
                    kind: WorkKind::Command,
                    count: 2,
                },
                WorkKindCount {
                    kind: WorkKind::Execution,
                    count: 1,
                },
                WorkKindCount {
                    kind: WorkKind::SubAgent,
                    count: 1,
                },
            ]
        },
        "the kinds read Command, Execution, SubAgent, and the ended child is not one"
    );
    let line = drawn_footer_texts(status)
        .into_iter()
        .find(|t| t.contains("still running"))
        .expect("the still-running line is drawn");
    assert_eq!(
        line,
        "2 commands still running · 1 execution still running · 1 sub-agent still running"
    );

    // A pane whose only child has ended has nothing in flight.
    let mut ended = UiState::mock();
    ended.apply_subagent_spawned(&spawned("conv-child-1", "call_spawn_1"));
    ended.apply_subagent_finished(&finished("conv-child-1"));
    assert_eq!(
        ended.pane_chat_snapshot().get(&1).unwrap().turn_status,
        TurnStatus::Idle,
        "a completed child leaves the footer at zero height"
    );
}

/// A tool result's status is its call's persisted status, not a prefix in
/// the result text: an errored call keeps its error, and a finished call
/// whose printed text happens to say `ERROR:` is not turned into one. The
/// status is read where the row is drawn — the mark's colour on the call's
/// own row — and never inferred from the output.
#[test]
fn a_tool_result_reads_its_status_from_the_call_record() {
    use goble_core::harness::ToolCallStatus;

    let assistant = |status: &str| goble_desktop_service::ChatMessage {
        id: "m1".into(),
        role: "assistant".into(),
        content: String::new(),
        tool_calls: Some(format!(
            r#"[{{"id":"call_1","name":"run_command","arguments":{{}},"status":"{status}"}}]"#
        )),
        created_at: "2026-09-10T00:00:00Z".into(),
    };
    let result = goble_desktop_service::ChatMessage {
        id: "m2".into(),
        role: "tool".into(),
        // The row names its call and carries the body; `ERROR:` here is
        // output text, not a status carrier.
        content: "call_1\nboom: ERROR: not found".into(),
        tool_calls: None,
        created_at: "2026-09-10T00:00:01Z".into(),
    };

    let status_of = |rows: &[goble_desktop_service::ChatMessage]| {
        let messages = MessageParseCache::default().resolve(rows);
        assert_eq!(messages.len(), 1, "the result row folds into its call");
        messages[0].tool_calls[0].status
    };

    assert_eq!(
        status_of(&[assistant("error"), result.clone()]),
        ToolCallStatus::Error,
        "the error status is read from the call record"
    );
    assert_eq!(
        status_of(&[assistant("finished"), result.clone()]),
        ToolCallStatus::Finished,
        "a finished call is not turned into an error by its result text"
    );

    // The folded body is the result row's, and it keeps the text verbatim:
    // nothing here reads the status out of it.
    let messages = MessageParseCache::default().resolve(&[assistant("finished"), result]);
    assert_eq!(
        messages[0].tool_calls[0].result.as_deref(),
        Some("boom: ERROR: not found"),
        "the row's body is folded in verbatim"
    );
}

/// The topbar's cue, the pane header's chip and the footer's count read the
/// same pane, so they must agree: a running tool, a running background
/// child and a foreground spawn in flight each read as one item everywhere.
#[test]
fn the_topbar_chip_and_footer_count_the_same_live_work() {
    fn footer_count(status: &TurnStatus) -> usize {
        match status {
            TurnStatus::Busy { work_count, .. } => *work_count,
            TurnStatus::StillRunning { kinds } => kinds.iter().map(|kind| kind.count).sum(),
            TurnStatus::Idle => 0,
        }
    }
    fn counts(state: &UiState) -> (usize, usize, usize) {
        let status = state
            .pane_chat_snapshot()
            .get(&1)
            .expect("the mock pane")
            .turn_status
            .clone();
        (
            state.live_work().work_count(),
            state.pane_live_work(1).len(),
            footer_count(&status),
        )
    }
    let tool = |id: &str, name: &str| goble_desktop_service::ToolCallEvent {
        chat_id: "c1".into(),
        id: id.into(),
        name: name.into(),
        arguments: serde_json::json!({ "command": "cargo test" }),
        status: ToolCallStatus::Running,
        result: None,
        auto_approved_sensitive: false,
    };
    let spawned = |background: bool| goble_desktop_service::SubAgentSpawnedEvent {
        chat_id: "c1".into(),
        subagent_id: "conv-child-1".into(),
        subagent_type: "reviewer".into(),
        description: "audit the migration".into(),
        parent_call_id: "call_spawn_1".into(),
        run_in_background: background,
    };

    let mut state = UiState::mock();
    state.begin_turn(1);
    state.apply_tool_event(&tool("call-1", "run_command"));
    assert_eq!(counts(&state), (1, 1, 1), "one running foreground tool");

    let mut state = UiState::mock();
    state.apply_subagent_spawned(&spawned(true));
    assert_eq!(counts(&state), (1, 1, 1), "one running background child");

    // A foreground spawn is one unit: the call and the child it awaits are
    // the same work, so no surface counts them twice.
    let mut state = UiState::mock();
    state.begin_turn(1);
    state.apply_tool_event(&tool("call_spawn_1", "spawn_subagent"));
    state.apply_subagent_spawned(&spawned(false));
    assert_eq!(counts(&state), (1, 1, 1), "a foreground spawn in flight");
}

/// The harness's own lookups are not work the user sees: the topbar, the
/// pane chip and the footer leave a hidden call out together.
#[test]
fn hidden_tool_calls_are_counted_by_no_surface() {
    let mut state = UiState::mock();
    state.begin_turn(1);
    state.apply_tool_event(&goble_desktop_service::ToolCallEvent {
        chat_id: "c1".into(),
        id: "hidden-1".into(),
        name: "search_store".into(),
        arguments: serde_json::json!({ "query": "deploy" }),
        status: ToolCallStatus::Running,
        result: None,
        auto_approved_sensitive: false,
    });
    assert_eq!(
        state.live_work().work_count(),
        0,
        "the topbar does not count a hidden lookup"
    );
    assert!(
        state.pane_live_work(1).is_empty(),
        "the chip does not list a hidden lookup"
    );
    assert!(
        matches!(
            state.pane_chat_snapshot().get(&1).unwrap().turn_status,
            TurnStatus::Busy { work_count: 0, .. }
        ),
        "the footer does not count a hidden lookup either"
    );
}

/// The closing footer's running-work summary reads the same live work the pane's
/// dock holds: its in-flight tasks and its running children, with the names and
/// status the popover cards state.
#[test]
fn the_running_work_summary_names_the_panes_tasks_and_children() {
    let mut state = UiState::mock();
    state.begin_turn(1);
    state.apply_tool_event(&goble_desktop_service::ToolCallEvent {
        chat_id: "c1".into(),
        id: "call-task".into(),
        name: "run_command".into(),
        arguments: serde_json::json!({ "command": "cargo test -p goble-ui" }),
        status: ToolCallStatus::Running,
        result: None,
        auto_approved_sensitive: false,
    });
    state.apply_subagent_spawned(&goble_desktop_service::SubAgentSpawnedEvent {
        chat_id: "c1".into(),
        subagent_id: "conv-child-1".into(),
        subagent_type: "reviewer".into(),
        description: "audit the migration".into(),
        parent_call_id: "call-spawn".into(),
        run_in_background: true,
    });
    state.apply_subagent_progress(&goble_desktop_service::SubAgentProgressEvent {
        chat_id: "c1".into(),
        subagent_id: "conv-child-1".into(),
        status: "running".into(),
        activity: "reading the schema".into(),
        turns: 1,
        tool_calls: 2,
        tokens: 300,
        duration_ms: 4_200,
    });

    let items = state.running_work_items(1);
    assert_eq!(items.len(), 2, "one task and one child: {items:?}");
    assert_eq!(items[0].kind, goble_ui::RunningWorkKind::Task);
    assert!(
        items[0].name.contains("cargo test"),
        "the task is named by its family's row: {:?}",
        items[0].name
    );
    assert!(
        items[0].status.starts_with("running"),
        "a task states that it runs: {:?}",
        items[0].status
    );
    assert_eq!(items[1].kind, goble_ui::RunningWorkKind::SubAgent);
    assert_eq!(items[1].name, "audit the migration");
    assert!(
        items[1].status.starts_with("reading the schema"),
        "the child names its own activity: {:?}",
        items[1].status
    );
    assert_eq!(
        goble_ui::elements::chat_content::summary_label(&items).as_deref(),
        Some("1 task and 1 subagent running")
    );

    // Ending the child (the app's own stop path) leaves the task's count alone;
    // ending the task through the popover's action clears the pane's work and
    // settles the turn, so the next frame draws no summary.
    state.cancel_sub_agent(1, "conv-child-1");
    assert_eq!(state.running_work_items(1).len(), 1);
    assert_eq!(
        goble_ui::elements::chat_content::summary_label(&state.running_work_items(1)).as_deref(),
        Some("1 task running")
    );

    let state = std::rc::Rc::new(std::cell::RefCell::new(state));
    let actions = crate::actions::make_actions(
        std::rc::Rc::clone(&state),
        None,
        std::rc::Rc::new(std::cell::RefCell::new(crate::media::MediaState::mock())),
        goble_ui::platform::WindowControl::default(),
        std::rc::Rc::new(std::cell::RefCell::new(1.0)),
    );
    (actions.on_stop_running_work.borrow_mut())(
        1,
        goble_ui::RunningWorkKind::Task,
        "call-task".into(),
    );
    {
        let state = state.borrow();
        assert!(
            state.running_work_items(1).is_empty(),
            "the stopped task is gone from the summary"
        );
        let snapshot = state.pane_chat_snapshot();
        let pane = snapshot.get(&1).expect("the mock pane");
        assert!(!pane.agent_busy, "stopping the task settles the turn");
        assert!(
            pane.running_work.is_empty(),
            "the next frame the transcript reads draws no summary"
        );
    }
}

/// A child's own Stop cancels only that child: the parent's task stays running,
/// and the summary the next frame counts still names it.
#[test]
fn the_summaries_subagent_stop_leaves_the_parents_task_alone() {
    let mut state = UiState::mock();
    state.begin_turn(1);
    state.apply_tool_event(&goble_desktop_service::ToolCallEvent {
        chat_id: "c1".into(),
        id: "call-task".into(),
        name: "run_command".into(),
        arguments: serde_json::json!({ "command": "cargo test" }),
        status: ToolCallStatus::Running,
        result: None,
        auto_approved_sensitive: false,
    });
    state.apply_subagent_spawned(&goble_desktop_service::SubAgentSpawnedEvent {
        chat_id: "c1".into(),
        subagent_id: "conv-child-1".into(),
        subagent_type: "reviewer".into(),
        description: "audit the migration".into(),
        parent_call_id: "call-spawn".into(),
        run_in_background: true,
    });

    let state = std::rc::Rc::new(std::cell::RefCell::new(state));
    let actions = crate::actions::make_actions(
        std::rc::Rc::clone(&state),
        None,
        std::rc::Rc::new(std::cell::RefCell::new(crate::media::MediaState::mock())),
        goble_ui::platform::WindowControl::default(),
        std::rc::Rc::new(std::cell::RefCell::new(1.0)),
    );
    (actions.on_stop_running_work.borrow_mut())(
        1,
        goble_ui::RunningWorkKind::SubAgent,
        "conv-child-1".into(),
    );
    let items = state.borrow().running_work_items(1);
    assert_eq!(items.len(), 1, "the parent task is still live: {items:?}");
    assert_eq!(items[0].kind, goble_ui::RunningWorkKind::Task);
}

/// 1225/1226: the app marks the turn busy the moment it issues the prompt, so
/// the transcript draws the live `Working…` row before any tool exists. The
/// first live tool event replaces that row with the tool row.
#[test]
fn a_sent_prompt_draws_working_before_the_first_tool_and_the_tool_replaces_it() {
    use crate::state::ChatRole;
    use goble_ui::elements::AppContext;
    use goble_ui::render::RenderCommand;
    use goble_ui::test_util::render_element;
    use goble_ui::{ChatFragment, ChatMessage, ChatView, Element};

    fn texts(messages: std::rc::Rc<Vec<ChatMessage>>, status: goble_ui::TurnStatus) -> Vec<String> {
        let mut view: Box<dyn Element> = ChatView::new()
            .without_composer()
            .with_shared_messages(messages)
            .with_turn_status(status)
            .finish();
        render_element(
            &mut view,
            goble_ui::vec2f(720.0, 700.0),
            &AppContext::default(),
        )
        .into_iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text),
            _ => None,
        })
        .collect()
    }

    let mut state = UiState::mock();
    if let Some(rt) = state.pane_runtime.get_mut(&1) {
        rt.messages = vec![ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text("Run the suite and tell me what broke.")],
        )]
        .into();
    }
    state.begin_turn(1);

    let snapshot = state.pane_chat_snapshot().get(&1).unwrap().clone();
    assert!(
        matches!(snapshot.turn_status, goble_ui::TurnStatus::Busy { .. }),
        "issuing the turn marks it busy at once: {:?}",
        snapshot.turn_status
    );
    let before = texts(snapshot.messages, snapshot.turn_status);
    assert!(
        before.iter().any(|text| text.starts_with("Thinking ")),
        "the prompt is acknowledged with the live thinking phase: {before:?}"
    );
    assert!(
        before.iter().any(|text| text.ends_with('s')),
        "the row carries the observed elapsed time: {before:?}"
    );

    // The first live tool call arrives and overrides the transcript right away.
    state.apply_tool_event(&goble_desktop_service::ToolCallEvent {
        chat_id: "c1".into(),
        id: "t1".into(),
        name: "run_command".into(),
        arguments: serde_json::json!({ "command": "cargo test" }),
        status: ToolCallStatus::Running,
        result: None,
        auto_approved_sensitive: false,
    });
    let snapshot = state.pane_chat_snapshot().get(&1).unwrap().clone();
    let after = texts(snapshot.messages, snapshot.turn_status);
    assert!(
        !after.iter().any(|text| text.starts_with("Thinking ")),
        "the first tool replaces the thinking placeholder: {after:?}"
    );
    assert!(
        after.iter().any(|text| text.starts_with("Running tests ")),
        "the tool chain replaces the placeholder: {after:?}"
    );
}


/// JM/1400: a multi-step planner's live updates rewrite the card in place:
/// same plan, no duplicate, no stale steps after a finish, and NO artifact.
#[test]
fn planner_updates_progress_live_without_creating_an_artifact() {
    let plan_args = |statuses: [&str; 3]| {
        serde_json::json!({
            "explanation": "Ship the work",
            "plan": [
                { "step": "Parse the call", "status": statuses[0] },
                { "step": "Render the card", "status": statuses[1] },
                { "step": "Add tests", "status": statuses[2] }
            ]
        })
    };
    let mut state = UiState::mock();
    let initial = ToolCall {
        id: "plan-1".into(),
        name: "update_plan".into(),
        arguments: plan_args(["pending", "pending", "pending"]).to_string(),
        status: ToolCallStatus::Running,
        result: None,
        diff: None,
        auto_approved_sensitive: false,
    };
    let message = ChatMessage::new(ChatRole::Assistant, Vec::new()).with_tool_calls(vec![initial]);
    state.pane_runtime.entry(1).or_default().messages = vec![message].into();
    let event = |id: &str, status: ToolCallStatus, statuses: [&str; 3], result: Option<&str>| {
        goble_desktop_service::ToolCallEvent {
            chat_id: "c1".into(),
            id: id.into(),
            name: "update_plan".into(),
            arguments: plan_args(statuses),
            status,
            result: result.map(str::to_string),
            auto_approved_sensitive: false,
        }
    };

    state.apply_tool_event(&event(
        "plan-1",
        ToolCallStatus::Running,
        ["completed", "in_progress", "pending"],
        None,
    ));
    let plan = state.pane_runtime[&1].messages[0]
        .plan
        .as_ref()
        .expect("the live plan");
    assert_eq!(plan.done_count(), 1);
    assert_eq!(plan.active_count(), 1);
    assert!(
        state.artifacts().is_empty()
            && state
                .conversation_artifacts
                .get("c1")
                .is_none_or(|records| records.is_empty()),
        "a plan tool call creates no artifact"
    );

    // The same call rewrites the checklist while running: the chat card
    // updates in place and still creates no artifact.
    state.apply_tool_event(&event(
        "plan-1",
        ToolCallStatus::Running,
        ["completed", "completed", "in_progress"],
        None,
    ));
    let plan = state.pane_runtime[&1].messages[0]
        .plan
        .as_ref()
        .expect("the live plan");
    assert_eq!(plan.done_count(), 2);
    assert!(
        state
            .conversation_artifacts
            .get("c1")
            .is_none_or(|records| records.is_empty()),
        "the live rewrite creates no synthetic plan artifact"
    );

    // The finish arrives after the call left the in-flight map: the card still
    // shows the final 3/3 immediately, and the artifact list stays empty.
    state.apply_tool_event(&event(
        "plan-1",
        ToolCallStatus::Finished,
        ["completed", "completed", "completed"],
        Some("Plan updated: 3/3 steps complete. Plan done."),
    ));
    let message = &state.pane_runtime[&1].messages[0];
    let plan = message.plan.as_ref().expect("the settled plan");
    assert_eq!(plan.done_count(), 3);
    assert_eq!(plan.progress(), "3/3 · Done");
    assert_eq!(message.tool_calls[0].status, ToolCallStatus::Finished);
    assert!(
        state
            .conversation_artifacts
            .get("c1")
            .is_none_or(|records| records.is_empty()),
        "finishing the plan creates no artifact"
    );

    // A newer plan tool call (new call id, as DSH's todo_write uses) rewrites
    // the card; still no artifact and no synthetic plan:<id> path.
    state.apply_tool_event(&goble_desktop_service::ToolCallEvent {
        chat_id: "c1".into(),
        id: "plan-2".into(),
        name: "todo_write".into(),
        arguments: serde_json::json!({
            "todos": [
                { "content": "Rewrite the list", "status": "completed" },
                { "content": "Verify live", "status": "in_progress" }
            ]
        }),
        status: ToolCallStatus::Running,
        result: None,
        auto_approved_sensitive: false,
    });
    let plan = state.pane_runtime[&1].messages[0]
        .plan
        .as_ref()
        .expect("the newest plan");
    assert_eq!(plan.total(), 2);
    assert_eq!(plan.done_count(), 1);
    assert!(
        state
            .conversation_artifacts
            .get("c1")
            .is_none_or(|records| records.is_empty()),
        "no synthetic plan:<id> artifact is ever recorded"
    );
}

/// JL: the live tool event carries the sensitive auto-run flag through to the
/// overlaid ToolCall row, and a finished event that keeps the same event
/// preserves it on the settled row.
#[test]
fn live_tool_event_carries_the_sensitive_auto_run_flag() {
    let mut state = UiState::mock();
    let running = goble_desktop_service::ToolCallEvent {
        chat_id: "c1".into(),
        id: "shield-live".into(),
        name: "run_command".into(),
        arguments: serde_json::json!({"command": "git push origin main"}),
        status: ToolCallStatus::Running,
        result: None,
        auto_approved_sensitive: true,
    };
    state.apply_tool_event(&running);
    let overlaid = state.pane_runtime[&1]
        .messages
        .iter()
        .flat_map(|message| message.tool_calls.iter())
        .find(|call| call.id == "shield-live")
        .expect("the running sensitive call is overlaid");
    assert!(
        overlaid.auto_approved_sensitive,
        "the shield flag reaches the live tool row"
    );

    state.apply_tool_event(&goble_desktop_service::ToolCallEvent {
        status: ToolCallStatus::Finished,
        result: Some("up-to-date".into()),
        ..running
        });
    let settled = state.pane_runtime[&1]
        .messages
        .iter()
        .flat_map(|message| message.tool_calls.iter())
        .find(|call| call.id == "shield-live")
        .expect("the settled sensitive call stays in the transcript");
    assert_eq!(settled.status, ToolCallStatus::Finished);
    assert!(
        settled.auto_approved_sensitive,
        "the settled row keeps its shield after the call finishes"
    );
}
