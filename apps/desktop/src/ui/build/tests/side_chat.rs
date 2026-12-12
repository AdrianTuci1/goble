use super::helpers::*;
use super::*;

/// FB/1235: the side question's context is assembled sequentially from the
/// main conversation's newest message backwards, and the budget stops the
/// walk instead of skipping to older turns.
#[test]
fn side_question_context_is_newest_first_and_budgeted() {
    let rows = vec![
        store_row("m1", "user", "oldest question"),
        store_row("m2", "assistant", "middle reply"),
        store_row("m3", "user", "newest question"),
        store_row("m4", "assistant", "newest reply"),
    ];
    let context = crate::state::side_question_context(&rows, 4_000);
    let newest_reply = context.find("newest reply").expect("the newest row");
    let newest_question = context.find("newest question").expect("its question");
    let middle = context.find("middle reply").expect("the older row");
    let oldest = context.find("oldest question").expect("the oldest row");
    assert!(
        newest_reply < newest_question && newest_question < middle && middle < oldest,
        "the context runs newest first: {context:?}"
    );

    // A budget that only holds the newest reply leaves older turns out
    // rather than starting at the top of the conversation.
    let limited = crate::state::side_question_context(&rows, 40);
    assert!(
        limited.contains("newest reply"),
        "the newest row is kept: {limited:?}"
    );
    assert!(
        !limited.contains("middle reply") && !limited.contains("oldest question"),
        "the budget stops before older rows: {limited:?}"
    );
}

/// FB/1235/1236: the first side send binds a hidden side conversation, gives
/// it the main context as a `context` row ahead of the question, and the
/// transcript draws the question but never the context block. The sidebar
/// listing has no row for the side question.
#[test]
fn a_side_question_is_bound_to_its_origin_with_hidden_context() {
    let (_root, state, _dir, desktop) = app_root_with_desktop();
    let main = desktop
        .create_chat("Main", None, None)
        .expect("create main conversation");
    for (role, body) in [
        ("user", "We are fixing the diff wrap bug."),
        ("assistant", "The runs now concatenate back to source."),
        ("user", "Then the preview should be exact."),
    ] {
        desktop
            .add_chat_message(&main, role, body)
            .expect("seed main row");
    }
    {
        let mut s = state.borrow_mut();
        s.bind_active_pane_conversation(main.clone(), Some(&desktop));
        s.right_sidebar_open = true;
        s.side_tabs = vec![SideTabKind::Agent];
        s.active_side_tab = 0;
        s.ensure_pane_controls();
        assert!(
            s.capture_side_question_origin(),
            "the main turn is captured"
        );
        s.bind_side_question_conversation(Some(&desktop));
        assert!(
            s.ensure_side_question_context(&desktop),
            "the first side turn gets the main context"
        );
    }
    let side = state.borrow().pane_sessions[&crate::state::SIDE_AGENT_PANE_ID]
        .conversation_id
        .clone();
    assert!(!side.is_empty(), "a real side conversation was created");
    desktop
        .add_chat_message(&side, "user", "What did we decide about the preview?")
        .expect("the side question");
    let rows = desktop.list_chat_messages(&side).expect("side rows");
    assert_eq!(rows[0].role, "context", "context precedes the question");
    let context = &rows[0].content;
    let newest = context.find("Then the preview should be exact.").unwrap();
    let reply = context
        .find("The runs now concatenate back to source.")
        .unwrap();
    let oldest = context.find("We are fixing the diff wrap bug.").unwrap();
    assert!(
        newest < reply && reply < oldest,
        "the model reads the recent main thread newest first: {context:?}"
    );
    assert_eq!(
        rows[1].role, "user",
        "the question follows the hidden context"
    );

    // The side transcript is parsed from those rows but hides the context
    // block: only the user question is drawn.
    state.borrow_mut().refresh_messages(&desktop);
    let drawn = state.borrow().pane_runtime[&crate::state::SIDE_AGENT_PANE_ID]
        .messages
        .clone();
    assert_eq!(drawn.len(), 1, "the hidden context is not a drawn turn");
    assert_eq!(drawn[0].role, ChatRole::User);

    // The side question never enters the sidebar/spotlight conversation
    // list even though its row exists in the store.
    state.borrow_mut().refresh_conversations(&desktop);
    assert!(
        state.borrow().conversations.iter().all(|c| c.id != side),
        "the sidebar lists no side question: {:?}",
        state.borrow().conversations
    );
    assert!(
        desktop.get_chat(&side).is_some(),
        "the side conversation is a real row, just not a listed one"
    );
}

/// FB/1237/1238: closing the panel and switching to another conversation
/// leaves the side question attached to its origin; returning restores it,
/// while the other conversation's panel never opens it.
#[test]
fn switching_conversations_keeps_the_side_question_with_its_origin() {
    let (_root, state, _dir, desktop) = app_root_with_desktop();
    let origin = desktop
        .create_chat("Origin", None, None)
        .expect("origin conversation");
    let other = desktop
        .create_chat("Other", None, None)
        .expect("other conversation");
    desktop
        .add_chat_message(&origin, "user", "The parser keeps the source order.")
        .expect("main row");
    let side = {
        let mut s = state.borrow_mut();
        s.bind_active_pane_conversation(origin.clone(), Some(&desktop));
        s.right_sidebar_open = true;
        s.side_tabs = vec![SideTabKind::Agent];
        s.active_side_tab = 0;
        s.ensure_pane_controls();
        s.capture_side_question_origin();
        s.bind_side_question_conversation(Some(&desktop));
        s.ensure_side_question_context(&desktop);
        s.pane_sessions[&crate::state::SIDE_AGENT_PANE_ID]
            .conversation_id
            .clone()
    };
    desktop
        .add_chat_message(&side, "user", "What does the parser preserve?")
        .expect("side question");
    desktop
        .add_chat_message(&side, "assistant", "The source order.")
        .expect("side answer");
    state.borrow_mut().refresh_messages(&desktop);

    // Closing the panel is only the open flag; the tab and its conversation
    // stay attached to the origin.
    state.borrow_mut().right_sidebar_open = false;

    // Switch away: the other conversation's panel is its own default, and
    // its Agent tab does not exist.
    state
        .borrow_mut()
        .bind_active_pane_conversation(other.clone(), Some(&desktop));
    {
        let s = state.borrow();
        assert_eq!(s.selected_id.as_deref(), Some(other.as_str()));
        assert!(
            s.pane_sessions[&crate::state::SIDE_AGENT_PANE_ID]
                .conversation_id
                .is_empty(),
            "the other conversation's side pane is empty"
        );
        assert!(
            !s.side_tabs.contains(&SideTabKind::Agent),
            "the other conversation does not open the origin's side question"
        );
    }

    // Return: the origin's panel and side conversation come back.
    state
        .borrow_mut()
        .bind_active_pane_conversation(origin.clone(), Some(&desktop));
    {
        let s = state.borrow();
        assert_eq!(s.selected_id.as_deref(), Some(origin.as_str()));
        assert_eq!(
            s.pane_sessions[&crate::state::SIDE_AGENT_PANE_ID].conversation_id,
            side,
            "the origin's side conversation is restored"
        );
        assert!(
            s.side_tabs.contains(&SideTabKind::Agent),
            "the origin's side-panel tab is restored: {:?}",
            s.side_tabs
        );
        let texts: Vec<String> = s.pane_runtime[&crate::state::SIDE_AGENT_PANE_ID]
            .messages
            .iter()
            .flat_map(|message| message.fragments.iter())
            .filter_map(|fragment| match &fragment.kind {
                goble_ui::elements::ChatFragmentKind::Text(text) => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(
            texts
                .iter()
                .any(|text| text.contains("What does the parser preserve?")),
            "the restored panel shows the side question: {texts:?}"
        );
    }
}

/// 721/724: the two actions appear only once the side question has a turn,
/// and the topbar keeps its shared height when they do.
#[test]
fn side_question_actions_appear_only_after_the_first_turn() {
    let app = AppContext::default();

    let (mut root, state, _dir, _desktop) = app_root_with_desktop();
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_tabs = vec![SideTabKind::Agent];
        s.active_side_tab = 0;
    }
    let empty = render_element(&mut root, window(), &app);
    assert!(
        side_topbar_icon(&empty, "new-conversation").is_none()
            && side_topbar_icon(&empty, "trash-02").is_none(),
        "an empty side question draws neither action"
    );

    let (mut root, state, _dir, desktop) = app_root_with_desktop();
    seed_side_question(
        &state,
        &desktop,
        &[("user", "What changed?"), ("assistant", "The diff panel.")],
    );
    let one_turn = render_element(&mut root, window(), &app);
    let continue_at = side_topbar_icon(&one_turn, "new-conversation")
        .expect("a side question with a turn draws Continue");
    let delete_at =
        side_topbar_icon(&one_turn, "trash-02").expect("a side question with a turn draws Delete");
    assert!(
        continue_at.x < delete_at.x,
        "Continue leads Delete at the trailing edge: {continue_at:?} {delete_at:?}"
    );
    let continue_hover = render_at(&mut root, &app, window(), continue_at);
    assert!(
        continue_hover.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. } if text == "Continue as a New Conversation"
        )),
        "the Continue button's tooltip carries its exact label"
    );
    let delete_hover = render_at(&mut root, &app, window(), delete_at);
    assert!(
        delete_hover.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. } if text == "Delete side question"
        )),
        "the Delete button's tooltip carries its exact label"
    );
}

/// 722/726: Continue copies the side transcript into a new normal
/// conversation, opens it in the main panel, and closes the side question.
#[test]
fn continuing_a_side_question_creates_a_normal_conversation() {
    let app = AppContext::default();
    let (mut root, state, _dir, desktop) = app_root_with_desktop();
    let source = seed_side_question(
        &state,
        &desktop,
        &[("user", "What changed?"), ("assistant", "The diff panel.")],
    );
    let before: Vec<String> = desktop
        .list_chats()
        .iter()
        .map(|chat| chat.id.clone())
        .collect();
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let at = side_topbar_icon(&commands, "new-conversation").expect("the Continue action is drawn");
    click(&mut root, &app, at);

    let chats = desktop.list_chats();
    assert_eq!(
        chats.len(),
        before.len() + 1,
        "one new conversation is created: {chats:?}"
    );
    let continued = chats
        .iter()
        .find(|chat| !before.contains(&chat.id))
        .expect("the new conversation");
    let copied = desktop
        .list_chat_messages(&continued.id)
        .expect("the copied transcript");
    assert_eq!(
        copied.len(),
        2,
        "the side transcript is copied into the new conversation"
    );
    assert_eq!(copied[0].content, "What changed?");
    assert_eq!(copied[1].content, "The diff panel.");

    let s = state.borrow();
    assert!(
        !s.side_tabs.contains(&SideTabKind::Agent),
        "Continue closes the side question tab: {:?}",
        s.side_tabs
    );
    assert!(
        s.pane_sessions[&crate::state::SIDE_AGENT_PANE_ID]
            .conversation_id
            .is_empty(),
        "the side pane is reset to a fresh question"
    );
    assert!(
        !s.pane_runtime
            .contains_key(&crate::state::SIDE_AGENT_PANE_ID),
        "the old side transcript is no longer shown"
    );
}

/// 723/726: Delete removes the side question's conversation, its messages
/// and its tab, leaving the panel on Overview when it had no other tab.
#[test]
fn deleting_a_side_question_removes_its_conversation_and_tab() {
    let app = AppContext::default();
    let (mut root, state, _dir, desktop) = app_root_with_desktop();
    let source = seed_side_question(
        &state,
        &desktop,
        &[("user", "What changed?"), ("assistant", "The diff panel.")],
    );
    let before = desktop.list_chats().len();
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let at = side_topbar_icon(&commands, "trash-02").expect("the Delete action is drawn");
    click(&mut root, &app, at);

    assert_eq!(
        desktop.list_chats().len(),
        before,
        "the sidebar's normal conversations are untouched"
    );
    assert!(
        desktop.get_chat(&source).is_none(),
        "the side question's own hidden conversation is gone from the store"
    );
    assert!(
        desktop
            .list_chat_messages(&source)
            .expect("the deleted conversation's messages")
            .is_empty(),
        "its messages are gone with it"
    );
    let s = state.borrow();
    assert!(
        s.side_questions().is_empty(),
        "the Overview no longer lists the deleted side question"
    );
    assert!(
        !s.side_tabs.contains(&SideTabKind::Agent),
        "the side question tab is closed: {:?}",
        s.side_tabs
    );
    assert_eq!(
        s.active_side_tab_kind(),
        SideTabKind::Overview,
        "with no other tab the panel returns to Overview"
    );
}

/// DC: the side question bubble leads with the main-conversation origin
/// and its Show action; Show reveals the main turn in the main tab.
#[test]
fn a_side_question_bubble_shows_its_origin_and_show_navigates_to_it() {
    let app = AppContext::default();
    let (mut root, state, _dir, desktop) = app_root_with_desktop();
    let main = desktop
        .create_chat("Main conversation", None, None)
        .expect("create main conversation");
    let main_message = desktop
        .add_chat_message(
            &main,
            "user",
            "poti sterge podul. Deci ai cum sa il stergi?",
        )
        .expect("seed main turn");
    {
        let mut s = state.borrow_mut();
        s.bind_active_pane_conversation(main.clone(), Some(&desktop));
    }
    let source = seed_side_question(
        &state,
        &desktop,
        &[
            ("user", "cat dureaza ppo?"),
            ("assistant", "Cateva minute."),
        ],
    );
    let origin_id = desktop
        .list_chat_messages(&main)
        .expect("main messages")
        .into_iter()
        .find(|message| message.content.starts_with("poti sterge"))
        .map(|message| message.id)
        .expect("main turn id");
    state.borrow_mut().side_question_origin = Some(crate::state::SideQuestionOrigin {
        conversation_id: main.clone(),
        message_id: origin_id.clone(),
        text: "poti sterge podul. Deci ai cum sa il stergi?".to_string(),
    });
    let _ = source;
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        texts
            .iter()
            .any(|text| text.starts_with("Started during “poti")),
        "the side bubble's header: {texts:?}"
    );
    let show = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "Show" => Some(*origin),
            _ => None,
        })
        .unwrap_or_else(|| panic!("the Show action in the side bubble: {texts:?}"));
    click(&mut root, &app, show + vec2f(6.0, 6.0));

    let s = state.borrow();
    assert_eq!(
        s.selected_id.as_deref(),
        Some(main.as_str()),
        "Show switches to the main conversation"
    );
    let reveal = s
        .reveal_request
        .as_ref()
        .expect("Show requests a reveal of the origin row");
    assert_eq!(
        reveal.reveal.message_id, origin_id,
        "the stored origin turn"
    );
    assert!(
        s.side_questions()
            .first()
            .and_then(|question| question.origin.as_ref())
            .is_some(),
        "the side question stores its origin with it"
    );
    let _ = main_message;
}

/// DC: Insert into main conversation queues the side question into the
/// MAIN composer as the blue chip; sending or dismissing clears it.
#[test]
fn inserting_a_side_question_queues_the_main_composer_chip() {
    let app = AppContext::default();
    let (mut root, state, _dir, desktop) = app_root_with_desktop();
    let main = desktop
        .create_chat("Main conversation", None, None)
        .expect("create main conversation");
    {
        let mut s = state.borrow_mut();
        s.bind_active_pane_conversation(main.clone(), Some(&desktop));
    }
    seed_side_question(
        &state,
        &desktop,
        &[
            ("user", "Durata PPO Si Generare Video"),
            (
                "assistant",
                "Analyzed train_v4_pipelin and the export path.",
            ),
        ],
    );
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let insert = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == "Insert into main conversation" =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the side footer's insert action");
    click(&mut root, &app, insert + vec2f(8.0, 6.0));

    {
        let s = state.borrow();
        let queued = s
            .side_inserts
            .get(&main)
            .expect("the chip is queued on the main conversation");
        assert_eq!(queued.title, "Durata PPO Si Generare Video");
        assert!(
            queued.prompt.starts_with("Durata PPO Si Generare Video"),
            "the side question's words are the inserted prompt: {queued:?}"
        );
    }

    // The very next frame draws the chip over the main composer.
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        texts
            .iter()
            .any(|text| *text == "Durata PPO Si Generare Video"),
        "the main composer's blue chip title: {texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|text| *text == "Analyzed train_v4_pipelin and the export path."),
        "the chip's muted continuation: {texts:?}"
    );

    // Sending prepends the side question and clears the chip.
    let sent = {
        let mut s = state.borrow_mut();
        let pane = s.active_pane_id;
        s.take_side_insert_for_send(pane, "and then?")
            .expect("the queued chip is taken by the send")
    };
    assert!(
        sent.starts_with("Durata PPO Si Generare Video") && sent.ends_with("and then?"),
        "the send carries the side question before the draft: {sent:?}"
    );
    assert!(
        !state.borrow().side_inserts.contains_key(&main),
        "the chip clears on send"
    );
}

/// DC: the chip is keyed by its main conversation, so an unrelated
/// conversation never draws it, and dismissing drops it.
#[test]
fn the_side_insert_chip_does_not_leak_across_conversations() {
    let app = AppContext::default();
    let (mut root, state, _dir, desktop) = app_root_with_desktop();
    let main = desktop
        .create_chat("Main", None, None)
        .expect("create main conversation");
    let other = desktop
        .create_chat("Unrelated", None, None)
        .expect("create other conversation");
    {
        let mut s = state.borrow_mut();
        s.bind_active_pane_conversation(main.clone(), Some(&desktop));
        s.side_inserts.insert(
            main.clone(),
            crate::state::SideInsert {
                conversation_id: main.clone(),
                title: "Side insert".to_string(),
                detail: "detail".to_string(),
                prompt: "prompt".to_string(),
            },
        );
    }
    // Dismiss drops the chip for the conversation that owns it.
    assert!(state.borrow_mut().dismiss_side_insert());
    assert!(!state.borrow().side_inserts.contains_key(&main));

    // Requeue, then switch to the unrelated conversation: its composer
    // never carries the chip, because the chip is not a draft.
    {
        let mut s = state.borrow_mut();
        s.side_inserts.insert(
            main.clone(),
            crate::state::SideInsert {
                conversation_id: main.clone(),
                title: "Side insert".to_string(),
                detail: "detail".to_string(),
                prompt: "prompt".to_string(),
            },
        );
        s.bind_active_pane_conversation(other.clone(), Some(&desktop));
    }
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        !texts.iter().any(|text| *text == "Side insert"),
        "an unrelated conversation draws no queued side question: {texts:?}"
    );
    assert!(
        state.borrow().side_inserts.contains_key(&main),
        "the main conversation's chip is still there for its own composer"
    );
}
