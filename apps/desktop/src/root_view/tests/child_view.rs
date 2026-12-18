use super::*;

/// S6's acceptance: entering from the pane's sub-agent strip shows the
/// child's own conversation with the messages the store holds under the
/// child's chat id, Esc returns to the parent's transcript, and the round
/// trip can be made twice. The click and the key go through the mounted
/// root, so the strip, the state and the rebuilt frame are the app's own.
#[test]
fn entering_a_sub_agent_row_shows_the_childs_conversation_and_esc_returns() {
    use crate::emulator::Emulator;
    use crate::terminal::TerminalSession;
    use goble_desktop_service::{SubAgentFinishedEvent, SubAgentProgressEvent};
    use goble_terminal::blocks::BlockView;
    use goble_ui::event::ModifiersState;
    use goble_ui::geometry::vec2f;
    use goble_ui::render::RenderCommand;
    use goble_ui::test_util::render_element;

    let dir = tempfile::tempdir().expect("temp thread-store dir");
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory().expect("in-memory store"),
        ThreadStore::new(dir.path()).expect("thread store"),
    ));
    // The parent's conversation: a line of its own, and the spawn call the
    // strip's row names.
    let parent = desktop
        .create_chat("Parent conversation", None, None)
        .expect("parent chat");
    desktop
        .add_chat_message(&parent, "user", "PARENT TRANSCRIPT MARKER")
        .expect("parent row");
    let store = desktop.store_clone();
    let now = "2026-09-11T10:00:00Z".to_string();
    store
            .insert_chat_message(
                "row-spawn",
                &parent,
                "assistant",
                "spawning a reviewer",
                Some(
                    r#"[{"id":"call_spawn","name":"spawn_subagent","arguments":{"subagent_type":"reviewer","description":"audit the migration"},"status":"finished","result":"the migration is safe"}]"#,
                ),
                &now,
            )
            .expect("spawn row");
    // The child's own conversation (S2): `parent_chat_id` set, and its rows
    // under its own id — one assistant line and one tool result, which the
    // transcript draws as a terminal block.
    store
        .insert_subagent_chat(
            "conv-child-1",
            "reviewer: audit the migration",
            &parent,
            None,
            None,
            &now,
            &now,
        )
        .expect("child chat");
    drop(store);
    desktop
        .add_chat_message("conv-child-1", "assistant", "CHILD CONVERSATION MARKER")
        .expect("child row");
    desktop
        .add_chat_message("conv-child-1", "tool", "call_child_1\nmigration is safe")
        .expect("child tool row");

    let root = RootView::new(&AppContext::default(), &desktop, None);
    let state = root.state_rc();
    {
        let mut s = state.borrow_mut();
        // No overlay may sit above the transcript and swallow the input.
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.right_sidebar_open = false;
        s.crons_open = false;
        s.pane_sessions
            .get_mut(&1)
            .expect("the default pane session exists")
            .conversation_id = parent.clone();
        // A live session (detached: no pty) so the child's card has a block
        // list to be pushed into, exactly as A7 requires.
        s.terminal
            .borrow_mut()
            .sessions
            .insert(1, TerminalSession::with_emulator(Emulator::new(80, 24)));
        s.apply_subagent_spawned(&goble_desktop_service::SubAgentSpawnedEvent {
            chat_id: parent.clone(),
            subagent_id: "conv-child-1".into(),
            subagent_type: "reviewer".into(),
            description: "audit the migration".into(),
            parent_call_id: "call_spawn".into(),
            run_in_background: true,
        });
        s.apply_subagent_progress(&SubAgentProgressEvent {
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
    }

    let app = AppContext::default();
    let mut root: Box<dyn Element> = Box::new(root);
    // The pane's own area: the sidebar names the parent conversation and
    // quotes its last response, so the transcript is only what is drawn to
    // the right of it.
    let pane_texts = |root: &mut Box<dyn Element>| -> Vec<String> {
        render_element(root, vec2f(1024.0, 768.0), &app)
            .iter()
            .filter_map(|c| match c {
                RenderCommand::DrawText { origin, text, .. }
                    if origin.x >= crate::ui::SIDEBAR_WIDTH =>
                {
                    Some(text.clone())
                }
                _ => None,
            })
            .collect()
    };
    let icon_position = |root: &mut Box<dyn Element>, name: &str, deepest: bool| {
        let commands = render_element(root, vec2f(1024.0, 768.0), &app);
        let positions: Vec<goble_ui::Vector2F> = commands
            .iter()
            .filter_map(|c| match c {
                RenderCommand::DrawIcon {
                    origin,
                    name: drawn,
                    size,
                    ..
                } if drawn == name && origin.x >= crate::ui::SIDEBAR_WIDTH => {
                    Some(*origin + vec2f(size / 2.0, size / 2.0))
                }
                _ => None,
            })
            .collect();
        if deepest {
            positions
                .into_iter()
                .max_by(|a, b| a.y.total_cmp(&b.y))
                .unwrap_or_else(|| panic!("the pane draws the {name:?} icon"))
        } else {
            positions
                .into_iter()
                .next()
                .unwrap_or_else(|| panic!("the pane draws the {name:?} icon"))
        }
    };
    let click_at = |root: &mut Box<dyn Element>, position: goble_ui::Vector2F| {
        let mut ctx = EventContext;
        for event in [
            DispatchedEvent::MouseDown {
                position,
                button: 0,
            },
            DispatchedEvent::MouseUp {
                position,
                button: 0,
            },
        ] {
            root.dispatch_event(&event, &mut ctx, &app);
        }
    };
    let press_escape = |root: &mut Box<dyn Element>| {
        let mut ctx = EventContext;
        root.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "Escape".to_string(),
                modifiers: ModifiersState::none(),
            },
            &mut ctx,
            &app,
        )
    };
    let side_child = |state: &std::cell::RefCell<UiState>| -> Option<String> {
        state
            .borrow()
            .side_sub_agent_view
            .as_ref()
            .map(|view| view.child_id.clone())
    };
    let sub_tabs = |state: &std::cell::RefCell<UiState>| -> usize {
        state
            .borrow()
            .side_tabs
            .iter()
            .filter(|tab| **tab == crate::state::SideTabKind::SubAgent)
            .count()
    };
    let open_child = |root: &mut Box<dyn Element>| {
        let card_open = icon_position(root, "arrow-up", true);
        click_at(root, card_open);
        // A committed open: the fixture never advances the animation clock.
        state.borrow_mut().side_panel_anim = None;
    };

    // The parent's transcript leads, and the child's rows are not in it.
    let texts = pane_texts(&mut root);
    assert!(
        texts.iter().any(|t| t.contains("PARENT TRANSCRIPT MARKER")),
        "the parent's transcript is on screen: {texts:?}"
    );
    assert!(
        !texts
            .iter()
            .any(|t| t.contains("CHILD CONVERSATION MARKER")),
        "the child's conversation is not on screen yet: {texts:?}"
    );

    // Trip one: the transcript card's open control enters the child in its own
    // side-panel tab. The main pane is left exactly as it was — no takeover.
    open_child(&mut root);
    assert_eq!(
        side_child(&state),
        Some("conv-child-1".to_string()),
        "the card enters the child it names"
    );
    assert_eq!(
        state.borrow().pane_view(1),
        BlockView::Terminal,
        "the child opens beside the pane, not in it"
    );
    assert_eq!(sub_tabs(&state), 1, "the child gets its own side tab");
    let texts = pane_texts(&mut root);
    assert!(
        texts
            .iter()
            .any(|t| t.contains("CHILD CONVERSATION MARKER")),
        "the child's persisted messages are drawn: {texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|t| t.contains("PARENT TRANSCRIPT MARKER")),
        "the parent stays on screen beside the child's tab: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("migration is safe")),
        "the child's tool output is drawn through the terminal block: {texts:?}"
    );
    // The framed title: the mark plus type and description, with no status word
    // or clock after it.
    assert!(
        texts.iter().any(|t| t == "reviewer · audit the migration"),
        "the title names the child's type and description: {texts:?}"
    );
    assert!(
        !texts
            .iter()
            .any(|t| t == "reading the schema" || t == "4.5s"),
        "the title carries no activity suffix or clock: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t == "Esc to return"),
        "the title says how to get back: {texts:?}"
    );
    assert_eq!(
        texts.iter().filter(|t| t.contains("Ask anything")).count(),
        1,
        "only the parent's composer is on screen; the child's view adds none: {texts:?}"
    );

    // Esc closes the side tab and leaves the parent transcript in the pane.
    assert!(press_escape(&mut root), "the child view takes Escape");
    assert_eq!(side_child(&state), None, "Escape closes the child's tab");
    assert_eq!(
        state.borrow().pane_view(1),
        BlockView::Terminal,
        "the pane never left its shell"
    );
    assert_eq!(sub_tabs(&state), 0, "the child's tab is gone");
    let texts = pane_texts(&mut root);
    assert!(
        texts.iter().any(|t| t.contains("PARENT TRANSCRIPT MARKER")),
        "the parent's transcript is back: {texts:?}"
    );
    assert!(
        !texts
            .iter()
            .any(|t| t.contains("CHILD CONVERSATION MARKER")),
        "the child's transcript leaves with its tab: {texts:?}"
    );

    // The child ends while the parent's turn is still in flight: its row
    // leaves the strip, whose rows are work in flight, and the card in the
    // transcript is the way back in. Trip two titles the view from the
    // finished record.
    state
        .borrow_mut()
        .apply_subagent_finished(&SubAgentFinishedEvent {
            chat_id: parent.clone(),
            subagent_id: "conv-child-1".into(),
            status: "completed".into(),
            output: Some("the migration is safe".into()),
            error: None,
            duration_ms: 12_000,
            turns: 3,
            tool_calls: 5,
            tokens: 2048,
        });
    state
        .borrow_mut()
        .pane_runtime
        .get_mut(&1)
        .expect("the pane runtime exists")
        .busy = true;

    // Trip two: the same round trip again, from the finished child's card.
    open_child(&mut root);
    assert_eq!(
        side_child(&state),
        Some("conv-child-1".to_string()),
        "the finished shell's card still enters the child"
    );
    assert_eq!(sub_tabs(&state), 1, "re-entry reuses the child's tab");
    let texts = pane_texts(&mut root);
    assert!(
        texts
            .iter()
            .any(|t| t.contains("CHILD CONVERSATION MARKER")),
        "the second trip shows the child's conversation again: {texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t.contains("completed in")),
        "the title carries no status word after a dot: {texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|t| t.contains("reviewer · audit the migration")),
        "the title still names the finished child: {texts:?}"
    );
    // The side-panel child view is read-only: grilling a finished child and
    // sending to it belongs to the pane takeover, which is no longer the
    // entry point.
    assert_eq!(
        texts.iter().filter(|t| t.contains("Ask anything")).count(),
        1,
        "the read-only child tab adds no composer beside the parent's: {texts:?}"
    );
    assert!(press_escape(&mut root), "the second trip takes Escape too");
    assert_eq!(side_child(&state), None);
    let texts = pane_texts(&mut root);
    assert!(
        texts.iter().any(|t| t.contains("PARENT TRANSCRIPT MARKER")),
        "and the parent's transcript is back again: {texts:?}"
    );

    // The parent's own reply carries the card too, under the dock: the card's
    // open control enters the child from the transcript, not only from the
    // strip. Esc closes the tab and leaves the reader where they were.
    open_child(&mut root);
    assert_eq!(
        side_child(&state),
        Some("conv-child-1".to_string()),
        "the transcript card enters the child it names"
    );
    assert_eq!(
        state.borrow().pane_view(1),
        BlockView::Terminal,
        "the card's handoff leaves the pane alone"
    );
    let texts = pane_texts(&mut root);
    assert!(
        texts
            .iter()
            .any(|t| t.contains("CHILD CONVERSATION MARKER")),
        "the card's handoff shows the child's conversation: {texts:?}"
    );
    assert!(press_escape(&mut root), "Escape closes the child's tab");
    assert_eq!(side_child(&state), None);
    assert_eq!(
        state.borrow().pane_view(1),
        BlockView::Terminal,
        "Escape leaves the pane it never left"
    );
    let texts = pane_texts(&mut root);
    assert!(
        texts.iter().any(|t| t.contains("PARENT TRANSCRIPT MARKER")),
        "the parent's transcript is back after the tab closes: {texts:?}"
    );
}
