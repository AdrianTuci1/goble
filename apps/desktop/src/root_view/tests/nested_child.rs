use super::*;

/// S6's nested case: a child that spawned a child of its own. The pane's
/// strip enters the first child; the child view carries no strip of its
/// own, so the nested child is entered from the conversation it was spawned
/// in. Leaving the nested view lands back on the conversation the strip
/// opened first, so no conversation is stranded. Clicks and the key go
/// through the mounted root.
#[test]
fn a_nested_child_is_entered_from_its_parent_and_esc_returns_to_the_pane() {
    use crate::emulator::Emulator;
    use crate::terminal::TerminalSession;
    use goble_terminal::blocks::BlockView;
    use goble_ui::geometry::vec2f;
    use goble_ui::render::RenderCommand;
    use goble_ui::test_util::render_element;

    let dir = tempfile::tempdir().expect("temp thread-store dir");
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory().expect("in-memory store"),
        ThreadStore::new(dir.path()).expect("thread store"),
    ));
    let now = "2026-09-11T10:00:00Z".to_string();
    let parent = desktop
        .create_chat("Parent conversation", None, None)
        .expect("parent chat");
    desktop
        .add_chat_message(&parent, "user", "PARENT TRANSCRIPT MARKER")
        .expect("parent row");
    // The parent's transcript carries the spawn call whose row is clicked
    // first, and the child's own transcript carries a spawn call of its own.
    {
        let store = desktop.store_clone();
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
                .expect("parent spawn row");
        store
                .insert_chat_message(
                    "row-nested-spawn",
                    "conv-child-1",
                    "assistant",
                    "delegating a check",
                    Some(
                        r#"[{"id":"call_nested","name":"spawn_subagent","arguments":{"subagent_type":"explorer","description":"check the schema"},"status":"finished","result":"the schema checks out"}]"#,
                    ),
                    &now,
                )
                .expect("nested spawn row");
        // Two generations of children, each with its own conversation under
        // its own id (`S2`): the first owned by the parent, the second by
        // the first.
        for (id, title, parent_chat) in [
            (
                "conv-child-1",
                "reviewer: audit the migration",
                parent.as_str(),
            ),
            ("conv-child-2", "explorer: check the schema", "conv-child-1"),
        ] {
            store
                .insert_subagent_chat(id, title, parent_chat, None, None, &now, &now)
                .expect("child chat");
        }
    }
    desktop
        .add_chat_message("conv-child-1", "assistant", "CHILD CONVERSATION MARKER")
        .expect("child row");
    desktop
        .add_chat_message("conv-child-2", "assistant", "NESTED CONVERSATION MARKER")
        .expect("nested child row");

    let root = RootView::new(&AppContext::default(), &desktop, None);
    let state = root.state_rc();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.right_sidebar_open = false;
        s.crons_open = false;
        s.pane_sessions
            .get_mut(&1)
            .expect("the default pane session exists")
            .conversation_id = parent.clone();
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
        s.apply_subagent_spawned(&goble_desktop_service::SubAgentSpawnedEvent {
            chat_id: "conv-child-1".into(),
            subagent_id: "conv-child-2".into(),
            subagent_type: "explorer".into(),
            description: "check the schema".into(),
            parent_call_id: "call_nested".into(),
            run_in_background: true,
        });
        s.refresh_messages(&desktop);
    }

    let app = AppContext::default();
    let mut root: Box<dyn Element> = Box::new(root);
    // Everything the pane draws, excluding the sidebar (which quotes the
    // selected conversation's last response).
    fn pane_texts(root: &mut Box<dyn Element>, app: &AppContext) -> Vec<String> {
        render_element(root, vec2f(1024.0, 768.0), app)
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
    }
    fn click_icon(root: &mut Box<dyn Element>, app: &AppContext, name: &str) {
        let commands = render_element(root, vec2f(1024.0, 768.0), app);
        // The child view sits in the side panel, to the right of the pane's own
        // card; the rightmost open control is the one inside that view when it
        // is open, and the pane's card otherwise.
        let position = commands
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
            .max_by(|a, b| a.x.total_cmp(&b.x))
            .unwrap_or_else(|| panic!("the pane draws the {name:?} icon"));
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
            root.dispatch_event(&event, &mut ctx, app);
        }
    }
    fn press_escape(root: &mut Box<dyn Element>, app: &AppContext) -> bool {
        let mut ctx = EventContext;
        root.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "Escape".to_string(),
                modifiers: goble_ui::event::ModifiersState::none(),
            },
            &mut ctx,
            app,
        )
    }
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
    let pane_is_shell = |state: &std::cell::RefCell<UiState>| state.borrow().pane_view(1);

    // A spawn call draws its own row, so the parent's row — and the card's open
    // control — is on screen without opening anything.

    // Trip one: the parent's card opens its child in the side panel's own
    // SubAgent tab. The main pane keeps its shell; there is no takeover.
    click_icon(&mut root, &app, "arrow-up");
    state.borrow_mut().side_panel_anim = None;
    assert_eq!(
        side_child(&state),
        Some("conv-child-1".to_string()),
        "the card opens the first child in its tab"
    );
    assert_eq!(
        sub_tabs(&state),
        1,
        "the child gets its own side-panel tab"
    );
    assert_eq!(
        pane_is_shell(&state),
        BlockView::Terminal,
        "the main pane never switches to the child"
    );
    let texts = pane_texts(&mut root, &app);
    assert!(
        texts
            .iter()
            .any(|t| t.contains("CHILD CONVERSATION MARKER")),
        "the first child's conversation is drawn: {texts:?}"
    );
    // The nested spawn call draws its own row in the child's transcript, but
    // the child view carries no strip of its own: the delegation chrome
    // belongs to the pane's own agent surface, so the nested row is a status
    // line here rather than another set of controls.
    assert!(
        texts.iter().any(|t| t.contains("check the schema")),
        "the child's own sub-agent row is drawn: {texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t == "Subagents"),
        "the child view draws no strip of its own: {texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t == "open child"),
        "the nested row carries no text open control in the child view: {texts:?}"
    );

    // Trip two: entering the nested child from the conversation it was spawned
    // in, through the child view's own row. The tab is reused rather than
    // stacking a second one.
    click_icon(&mut root, &app, "arrow-up");
    state.borrow_mut().side_panel_anim = None;
    assert_eq!(
        side_child(&state),
        Some("conv-child-2".to_string()),
        "the nested row enters the nested child"
    );
    assert_eq!(sub_tabs(&state), 1, "the nested child reuses the tab");
    assert_eq!(
        pane_is_shell(&state),
        BlockView::Terminal,
        "the pane stays on its shell through the nested trip"
    );
    let texts = pane_texts(&mut root, &app);
    assert!(
        texts
            .iter()
            .any(|t| t.contains("NESTED CONVERSATION MARKER")),
        "the nested child's persisted messages are drawn: {texts:?}"
    );
    assert!(
        !texts
            .iter()
            .any(|t| t.contains("CHILD CONVERSATION MARKER")),
        "the first child's transcript leaves when the nested one replaces it: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t == "explorer · check the schema"),
        "the title names the nested child: {texts:?}"
    );

    // Esc closes the child's tab and leaves the parent's pane exactly where it
    // was: the parent transcript, still on its shell.
    assert!(
        press_escape(&mut root, &app),
        "the nested child view takes Escape"
    );
    assert_eq!(side_child(&state), None, "Escape closes the child's tab");
    assert_eq!(sub_tabs(&state), 0);
    assert_eq!(
        pane_is_shell(&state),
        BlockView::Terminal,
        "the pane's filter is back where the round trip started"
    );
    let texts = pane_texts(&mut root, &app);
    assert!(
        texts.iter().any(|t| t.contains("PARENT TRANSCRIPT MARKER")),
        "the parent's transcript is back: {texts:?}"
    );
    assert!(
        !texts
            .iter()
            .any(|t| t.contains("NESTED CONVERSATION MARKER")),
        "and the nested child's transcript left with its tab: {texts:?}"
    );
}
