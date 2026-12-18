use super::*;

/// S5's acceptance for the wire: the three `chat:subagent_*` events go
/// through the real drain path and land as the parent transcript's row —
/// the row's data is the live record, never the spawn call's arguments.
#[test]
fn sub_agent_events_reach_the_parents_transcript_row() {
    let (mut root, bus, _dir) = root_with_bus();
    root.state_rc()
        .borrow_mut()
        .pane_sessions
        .get_mut(&1)
        .expect("the default pane session exists")
        .conversation_id = "conv-1".to_string();

    bus.emit(
        "chat:subagent_spawned",
        serde_json::json!({
            "chat_id": "conv-1",
            "subagent_id": "conv-child-1",
            "subagent_type": "reviewer",
            "description": "audit the migration",
            "parent_call_id": "call_spawn",
            "run_in_background": true,
        }),
    );
    bus.emit(
        "chat:subagent_progress",
        serde_json::json!({
            "chat_id": "conv-1",
            "subagent_id": "conv-child-1",
            "status": "running",
            "activity": "reading the schema",
            "turns": 2,
            "tool_calls": 4,
            "tokens": 1234,
            "duration_ms": 4500,
        }),
    );
    root.drain_events();
    let snapshot = root.state_rc().borrow().pane_chat_snapshot();
    let running = snapshot[&1]
        .sub_agents
        .get("call_spawn")
        .expect("the spawn call carries its row")
        .clone();
    assert_eq!(
        (
            running.status,
            running.activity.as_str(),
            running.elapsed,
            running.description.as_str()
        ),
        (
            goble_ui::SubAgentRowStatus::Running,
            "reading the schema",
            std::time::Duration::from_millis(4500),
            "audit the migration"
        ),
        "the running row carries the activity and the elapsed time from the event"
    );
    assert_eq!(
        snapshot[&1]
            .work_dock
            .iter()
            .flat_map(|group| group.rows.iter())
            .filter(|row| row.kind == "Subagent")
            .count(),
        1,
        "a running child is listed in the pane's work dock"
    );

    bus.emit(
        "chat:subagent_finished",
        serde_json::json!({
            "chat_id": "conv-1",
            "subagent_id": "conv-child-1",
            "status": "completed",
            "output": "the migration is safe",
            "duration_ms": 43000,
            "turns": 3,
            "tool_calls": 5,
            "tokens": 2000,
        }),
    );
    root.drain_events();
    let snapshot = root.state_rc().borrow().pane_chat_snapshot();
    let finished = snapshot[&1]
        .sub_agents
        .get("call_spawn")
        .expect("the row survives the child finishing")
        .clone();
    assert_eq!(
        (
            finished.status,
            finished.elapsed,
            finished.outcome.as_deref()
        ),
        (
            goble_ui::SubAgentRowStatus::Completed,
            std::time::Duration::from_secs(43),
            Some("the migration is safe")
        ),
        "the finish settles the row's status, duration and outcome"
    );
    assert!(
        snapshot[&1]
            .work_dock
            .iter()
            .flat_map(|group| group.rows.iter())
            .all(|row| row.kind != "Subagent"),
        "an ended child leaves the dock once the pane's turn is over"
    );
}

/// 1835: a click on the parent transcript's `Started` row opens the child in
/// the side panel's Subagent tab. The main pane is left exactly where it was —
/// no takeover, no modal.
#[test]
fn clicking_the_started_row_opens_the_side_panel_tab() {
    use goble_ui::geometry::vec2f;
    use goble_ui::render::RenderCommand;
    use goble_ui::test_util::render_element;

    let dir = tempfile::tempdir().expect("temp thread-store dir");
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory().expect("in-memory store"),
        ThreadStore::new(dir.path()).expect("thread store"),
    ));
    let parent = desktop
        .create_chat("Parent conversation", None, None)
        .expect("parent chat");
    let now = "2026-09-11T10:00:00Z".to_string();
    {
        let store = desktop.store_clone();
        store
            .insert_chat_message(
                "row-spawn",
                &parent,
                "assistant",
                "Delegating the migration audit.",
                Some(
                    r#"[{"id":"call_spawn","name":"spawn_subagent","arguments":{"subagent_type":"reviewer","description":"audit the migration"},"status":"finished","result":"the migration is safe"}]"#,
                ),
                &now,
            )
            .expect("spawn row");
    }
    let root = RootView::new(&AppContext::default(), &desktop, None);
    let state = root.state_rc();
    let before = {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.right_sidebar_open = false;
        s.crons_open = false;
        s.pane_sessions
            .get_mut(&1)
            .expect("the default pane session exists")
            .conversation_id = parent.clone();
        s.terminal.borrow_mut().sessions.insert(
            1,
            crate::terminal::TerminalSession::with_emulator(crate::emulator::Emulator::new(80, 24)),
        );
        s.pane_controls_mut(1).model = "deepseek".to_string();
        let before = s.pane_view(1);
        s.apply_subagent_spawned(&goble_desktop_service::SubAgentSpawnedEvent {
            chat_id: parent.clone(),
            subagent_id: "conv-child-1".into(),
            subagent_type: "reviewer".into(),
            description: "audit the migration".into(),
            parent_call_id: "call_spawn".into(),
            run_in_background: true,
        });
        s.apply_subagent_progress(&goble_desktop_service::SubAgentProgressEvent {
            chat_id: parent.clone(),
            subagent_id: "conv-child-1".into(),
            status: "running".into(),
            activity: "reading the schema".into(),
            turns: 2,
            tool_calls: 4,
            tokens: 1234,
            duration_ms: 4500,
        });
        s.refresh_messages(&desktop);
        before
    };

    let app = AppContext::default();
    let mut root: Box<dyn Element> = Box::new(root);
    let commands = render_element(&mut root, vec2f(1280.0, 820.0), &app);
    println!(
        "TEXTS: {:?}",
        commands
            .iter()
            .filter_map(|c| match c {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    );
    let origin = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. } if text.starts_with("Started ") => {
                Some(*origin)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("the parent transcript draws the Started row"));
    let mut ctx = EventContext;
    for event in [
        DispatchedEvent::MouseDown {
            position: origin + vec2f(3.0, 4.0),
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: origin + vec2f(3.0, 4.0),
            button: 0,
        },
    ] {
        root.dispatch_event(&event, &mut ctx, &app);
    }

    let s = state.borrow();
    assert!(
        s.side_tabs.contains(&crate::state::SideTabKind::SubAgent),
        "the click adds the child's own side tab: {:?}",
        s.side_tabs
    );
    assert_eq!(
        s.active_side_tab_kind(),
        crate::state::SideTabKind::SubAgent,
        "the click selects the robot tab"
    );
    assert!(s.right_sidebar_open, "the panel is brought forward");
    assert_eq!(
        s.pane_view(1),
        before,
        "the main pane is not taken over by the child"
    );
}
