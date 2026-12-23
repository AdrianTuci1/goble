use super::*;

/// A persisted tool result is folded into the call it belongs to, not drawn
/// as a segment of its own. The agent's call and its output are one
/// continuous row in its reply; a terminal block — with its header, its copy
/// button and its filter — belongs to a command the *user* ran, which the
/// pane builds, and none is built here.
#[test]
fn a_persisted_tool_result_folds_into_the_call_it_belongs_to() {
    use goble_ui::elements::chat_content::ChatFragmentKind;

    let command = "printf '\\033[31mred\\033[0m\\n'";
    let output = "\u{1b}[31mred\u{1b}[0m";
    let arguments = serde_json::json!({ "command": command }).to_string();

    let assistant = goble_desktop_service::ChatMessage {
        id: "m1".into(),
        role: "assistant".into(),
        content: String::new(),
        tool_calls: Some(format!(
            r#"[{{"id":"call_1","name":"run_command","arguments":{arguments},"status":"finished"}}]"#
        )),
        created_at: "2026-09-10T00:00:00Z".into(),
    };
    let result = goble_desktop_service::ChatMessage {
        id: "m2".into(),
        role: "tool".into(),
        content: format!("call_1\n{output}"),
        tool_calls: None,
        created_at: "2026-09-10T00:00:01Z".into(),
    };

    let messages = MessageParseCache::default().resolve(&[assistant, result]);

    assert_eq!(
        messages.len(),
        1,
        "the result row is not a message of its own"
    );
    let calls = &messages[0].tool_calls;
    assert_eq!(calls.len(), 1, "the assistant row keeps its one call");
    assert_eq!(
        calls[0].result.as_deref(),
        Some(output),
        "the row's output is the call's result"
    );
    assert!(
        !messages
            .iter()
            .flat_map(|message| message.fragments.iter())
            .any(|fragment| matches!(fragment.kind, ChatFragmentKind::Terminal(_))),
        "no terminal block is built on the agent's path"
    );
}

/// An answered question is the `ask_user` call's result, rebuilt as the
/// questions card the pane draws: the stored answer becomes the card's one
/// muted line and the ask call leaves the tool rows. The real render is the
/// assertion here, because the row and the card are different elements: the
/// old prompt and the unselected choices must not survive anywhere.
#[test]
fn an_answered_question_rebuilds_as_the_question_card() {
    use goble_ui::elements::chat_content::ChatFragmentKind;
    use goble_ui::elements::{AppContext, Element};
    use goble_ui::geometry::vec2f;

    let answer = "Answer to question 'Which environment?': staging";
    let assistant = goble_desktop_service::ChatMessage {
        id: "m1".into(),
        role: "assistant".into(),
        content: String::new(),
        tool_calls: Some(
            r#"[{"id":"ask_1","name":"ask_user","arguments":{"question":"Which environment?","quick_replies":["staging","production"]},"status":"finished","result":"Answer to question 'Which environment?': staging"}]"#
                .to_string(),
        ),
        created_at: "2026-09-10T00:00:00Z".into(),
    };
    let result = goble_desktop_service::ChatMessage {
        id: "m2".into(),
        role: "tool".into(),
        content: format!("ask_1\n{answer}"),
        tool_calls: None,
        created_at: "2026-09-10T00:00:01Z".into(),
    };

    let messages = MessageParseCache::default().resolve(&[assistant, result]);

    assert_eq!(
        messages.len(),
        1,
        "the answer is the call's result, not a message of its own"
    );
    assert!(
        !messages
            .iter()
            .any(|message| message.role == ChatRole::User),
        "the reply is not a message the user sent"
    );
    let message = &messages[0];
    assert!(
        message.tool_calls.is_empty(),
        "the answered ask call leaves the tool rows, got {:?}",
        message.tool_calls
    );
    let card = message
        .fragments
        .iter()
        .find_map(|fragment| match &fragment.kind {
            ChatFragmentKind::Questions(card) => Some(card),
            _ => None,
        })
        .expect("the stored answer rebuilds as a questions card");
    assert_eq!(card.key, "ask-user:ask_1");
    assert_eq!(card.questions.len(), 1);
    assert_eq!(card.questions[0].question, "Which environment?");
    assert_eq!(card.questions[0].answer.as_deref(), Some("staging"));

    // The app's real render: header + the question it asked + exactly one
    // muted answer line, with no unselected quick reply. The answered card
    // restores the question itself (DSH's 951/952), so the transcript still
    // says what was asked.
    let mut bubble =
        goble_ui::elements::ChatMessageBubble::new(message.role, message.fragments.clone())
            .with_tool_calls(message.tool_calls.clone());
    let mut element: Box<dyn Element> = Box::new(bubble);
    let commands = goble_ui::test_util::render_element(
        &mut element,
        vec2f(520.0, 260.0),
        &AppContext::default(),
    );
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            goble_ui::render::RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        texts.contains(&"1 question"),
        "the answered card keeps its header, got {texts:?}"
    );
    assert_eq!(
        texts.iter().filter(|text| **text == "staging").count(),
        1,
        "the answer is drawn exactly once, got {texts:?}"
    );
    assert_eq!(
        texts.iter().filter(|text| **text == "Which environment?").count(),
        1,
        "the answered card restores its question exactly once, got {texts:?}"
    );
    assert!(
        !texts.contains(&"production"),
        "the answered card draws no unchosen option: {texts:?}"
    );
    let answer_color = commands.iter().find_map(|command| match command {
        goble_ui::render::RenderCommand::DrawText { text, color, .. } if text == "staging" => {
            Some(*color)
        }
        _ => None,
    });
    assert_eq!(
        answer_color,
        Some(
            AppContext::default()
                .theme
                .color(goble_ui::theme::ColorToken::Muted)
        ),
        "the answer line is the muted ink"
    );
}

/// A result row whose call the transcript does not carry still becomes a
/// message — the output is real and must be readable — but it is drawn as
/// the agent's own prose surface, never as a terminal block.
#[test]
fn an_orphan_tool_result_row_is_not_a_terminal_block() {
    use goble_ui::elements::chat_content::ChatFragmentKind;

    let orphan = goble_desktop_service::ChatMessage {
        id: "m9".into(),
        role: "tool".into(),
        content: "call_missing\nsome output".to_string(),
        tool_calls: None,
        created_at: "2026-09-10T00:00:00Z".into(),
    };

    let messages = MessageParseCache::default().resolve(&[orphan]);

    assert_eq!(messages.len(), 1);
    assert!(
        !matches!(messages[0].fragments[0].kind, ChatFragmentKind::Terminal(_)),
        "an orphan result row is not a terminal block, got {:?}",
        messages[0].fragments[0]
    );
    let ChatFragmentKind::CodeBlock { code, .. } = &messages[0].fragments[0].kind else {
        panic!(
            "an orphan result row draws its output, got {:?}",
            messages[0].fragments[0]
        );
    };
    assert_eq!(code, "some output", "the row's body is what it draws");
    assert!(
        !code.contains("call_missing"),
        "the call id line is not part of the body"
    );
}

/// A call whose result the store already carries keeps it: a result row that
/// arrives later (or repeats) does not overwrite what the call recorded.
#[test]
fn a_folded_result_never_overwrites_the_calls_own_result() {
    let assistant = goble_desktop_service::ChatMessage {
            id: "m1".into(),
            role: "assistant".into(),
            content: String::new(),
            tool_calls: Some(
                r#"[{"id":"call_1","name":"run_command","arguments":{"command":"ls"},"status":"finished","result":"from the call"}]"#
                    .to_string(),
            ),
            created_at: "2026-09-10T00:00:00Z".into(),
        };
    let result = goble_desktop_service::ChatMessage {
        id: "m2".into(),
        role: "tool".into(),
        content: "call_1\nfrom the result row".to_string(),
        tool_calls: None,
        created_at: "2026-09-10T00:00:01Z".into(),
    };

    let messages = MessageParseCache::default().resolve(&[assistant, result]);
    assert_eq!(messages.len(), 1);
    assert_eq!(
        messages[0].tool_calls[0].result.as_deref(),
        Some("from the call"),
        "the call's own recorded result wins"
    );
}

/// The harness writes one assistant row per execution step: the preamble
/// with its calls, then a tool-only row per step. Drawn row by row that is
/// one bubble per step; the chain merges into the reply that opened it, so
/// the run header counts the whole chain and the prose stays on top.
#[test]
fn chained_tool_steps_merge_into_the_reply_that_opened_them() {
    let call = |id: &str, path: &str| {
        format!(
            r#"{{"id":"{id}","name":"read_file","arguments":{{"path":"{path}"}},"status":"finished"}}"#
        )
    };
    let row = |id: &str, content: &str, calls: Option<String>| goble_desktop_service::ChatMessage {
        id: id.into(),
        role: "assistant".into(),
        content: content.into(),
        tool_calls: calls,
        created_at: "2026-09-10T00:00:00Z".into(),
    };
    let rows = vec![
        row(
            "m1",
            "Checking the module.",
            Some(format!("[{}]", call("call_1", "src/a.rs"))),
        ),
        row("m2", "", Some(format!("[{}]", call("call_2", "src/b.rs")))),
        row("m3", "", Some(format!("[{}]", call("call_3", "src/c.rs")))),
        row("m4", "All three are clean.", None),
    ];

    let messages = MessageParseCache::default().resolve(&rows);

    assert_eq!(
        messages.len(),
        2,
        "the tool-only steps are not bubbles of their own"
    );
    assert_eq!(
        messages[0].tool_calls.len(),
        3,
        "the chain's calls all belong to the reply that opened it"
    );
    assert!(
            messages[0]
                .fragments
                .iter()
                .any(|fragment| matches!(&fragment.kind, goble_ui::ChatFragmentKind::Text(text) if text.contains("Checking the module."))),
            "the opening prose leads the merged reply"
        );
    assert!(
            messages[1]
                .fragments
                .iter()
                .any(|fragment| matches!(&fragment.kind, goble_ui::ChatFragmentKind::Text(text) if text.contains("All three are clean."))),
            "the final answer stays its own message"
        );
}

/// A step that carries prose of its own starts a new reply: the next
/// paragraph is where grok-build's agent message ends the run too.
#[test]
fn a_step_with_its_own_prose_starts_a_new_reply() {
    let row = |id: &str, content: &str, call_id: &str| goble_desktop_service::ChatMessage {
        id: id.into(),
        role: "assistant".into(),
        content: content.into(),
        tool_calls: Some(format!(
            r#"[{{"id":"{call_id}","name":"read_file","arguments":{{"path":"src/a.rs"}},"status":"finished"}}]"#
        )),
        created_at: "2026-09-10T00:00:00Z".into(),
    };
    let rows = vec![
        row("m1", "First I read it.", "call_1"),
        row("m2", "Then I read it again.", "call_2"),
    ];

    let messages = MessageParseCache::default().resolve(&rows);

    assert_eq!(messages.len(), 2, "prose owns its own reply");
    assert_eq!(messages[1].tool_calls.len(), 1);
}

/// The thinking block belongs to the turn's start: the harness plans before
/// it executes, so the block sits right after the user's message instead of
/// riding the assistant reply down under the tools it drove.
#[test]
fn the_reasoning_block_sits_at_the_start_of_the_turn() {
    use crate::state::transcript::{overlay_reasoning, reasoning_row_key};

    let mut messages = vec![
        ChatMessage::new(ChatRole::User, vec![ChatFragment::text("fix the test")]),
        ChatMessage::new(ChatRole::Assistant, vec![ChatFragment::text("Done.")]),
    ];
    let rows = vec![ReasoningRow {
        chat_id: "c1".into(),
        step: 0,
        mode: "contemplating".into(),
        text: "weighing the options".into(),
        done: true,
    }];

    overlay_reasoning(&mut messages, "c1", &rows);

    assert_eq!(messages.len(), 3, "one block is added");
    assert_eq!(messages[0].role, ChatRole::User);
    assert!(
        crate::state::transcript::is_reasoning_overlay(&messages[1]),
        "the thinking block follows the user's message"
    );
    let expected = reasoning_row_key("c1", 0);
    assert!(
        matches!(
            &messages[1].fragments[0].kind,
            goble_ui::ChatFragmentKind::Reasoning { key, text, .. }
                if key == &expected && text == "weighing the options"
        ),
        "the block carries the app-owned key its fold is stored under"
    );
    assert!(
            messages[2]
                .fragments
                .iter()
                .any(|fragment| matches!(&fragment.kind, goble_ui::ChatFragmentKind::Text(text) if text.contains("Done."))),
            "the answer stays after the thinking"
        );
}

/// A step that said nothing draws nothing: the `started` before its first delta
/// and a planning reply that was all tool calls leave no block behind, so no
/// empty `Thought` sits under the user's message.
#[test]
fn a_reasoning_step_with_no_text_draws_no_block() {
    use crate::state::transcript::overlay_reasoning;

    let mut messages = vec![ChatMessage::new(
        ChatRole::User,
        vec![ChatFragment::text("fix the test")],
    )];
    let rows = vec![
        ReasoningRow {
            chat_id: "c1".into(),
            step: 0,
            mode: "contemplating".into(),
            text: String::new(),
            done: false,
        },
        ReasoningRow {
            chat_id: "c1".into(),
            step: 1,
            mode: "contemplating".into(),
            text: "  \n ".into(),
            done: true,
        },
    ];

    overlay_reasoning(&mut messages, "c1", &rows);

    assert_eq!(
        messages.len(),
        1,
        "a step with no text adds no synthetic block"
    );
}

/// A child's thinking is that child's own record: the pane holds both
/// conversations, so only the one on screen contributes a block.
#[test]
fn a_childs_reasoning_draws_no_block_in_the_parent() {
    use crate::state::transcript::overlay_reasoning;

    let mut messages = vec![ChatMessage::new(
        ChatRole::User,
        vec![ChatFragment::text("fix the test")],
    )];
    let rows = vec![ReasoningRow {
        chat_id: "conv-child-1".into(),
        step: 0,
        mode: "contemplating".into(),
        text: "weighing the options".into(),
        done: true,
    }];

    overlay_reasoning(&mut messages, "c1", &rows);

    assert_eq!(
        messages.len(),
        1,
        "the parent's transcript carries the parent's conversation only"
    );
}

#[test]
fn reasoning_events_feed_the_turn_without_rendering_content() {
    use goble_desktop_service::{ReasoningEvent, ReasoningPhase};
    use goble_ui::elements::AppContext;
    use goble_ui::render::RenderCommand;
    use goble_ui::test_util::render_element;
    use goble_ui::theme::ColorToken;
    use goble_ui::{ChatView, Element};

    let event = |phase, step, mode: &str, delta: &str, content: Option<&str>| ReasoningEvent {
        chat_id: "c1".into(),
        step,
        mode: mode.to_string(),
        delta: delta.to_string(),
        content: content.map(str::to_string),
        decision: None,
        phase,
    };

    let mut state = UiState::mock();
    state.apply_reasoning_event(&event(
        ReasoningPhase::Started,
        Some(0),
        "contemplating",
        "",
        None,
    ));
    state.apply_reasoning_event(&event(
        ReasoningPhase::Delta,
        None,
        "",
        "weighing options",
        None,
    ));
    state.apply_reasoning_event(&event(
        ReasoningPhase::Done,
        Some(0),
        "contemplating",
        "",
        Some("weighing options"),
    ));

    let rows = &state.pane_runtime.get(&1).unwrap().reasoning;
    assert_eq!(
        rows.len(),
        1,
        "the deltas accumulate into one reasoning step"
    );
    assert_eq!(rows[0].text, "weighing options");
    assert!(rows[0].done, "the done transition finalises the step");

    let messages = state.pane_runtime.get(&1).unwrap().messages.clone();
    assert!(
        messages
            .iter()
            .flat_map(|m| m.fragments.iter())
            .any(|f| matches!(
                &f.kind,
                goble_ui::ChatFragmentKind::Reasoning { text, .. } if text == "weighing options"
            )),
        "the reasoning step is overlaid on the transcript"
    );

    let app = AppContext::default();
    let render = |state: &UiState| -> Vec<RenderCommand> {
        let messages = state.pane_runtime.get(&1).unwrap().messages.clone();
        let mut view: Box<dyn goble_ui::Element> = ChatView::new()
            .with_shared_messages(messages.shared())
            .with_reasoning_expanded(state.reasoning_expanded.clone())
            .finish();
        render_element(&mut view, goble_ui::vec2f(600.0, 400.0), &app)
    };
    let has_text = |commands: &[RenderCommand], needle: &str| {
        commands
            .iter()
            .any(|c| matches!(c, RenderCommand::DrawText { text, .. } if text.contains(needle)))
    };

    // The reasoning state still drives the live turn phase, but its tokens
    // never reach the transcript: no Thought header, no body, no stream text.
    let collapsed = render(&state);
    assert!(
        !has_text(&collapsed, "Thought"),
        "no reasoning header is drawn"
    );
    assert!(
        !has_text(&collapsed, "weighing options"),
        "the thinking body never reaches the chat"
    );

    // Opening the app-owned row changes nothing: there is no reasoning body to
    // reveal.
    state
        .reasoning_expanded
        .borrow_mut()
        .insert(reasoning_row_key("c1", 0), true);
    let expanded = render(&state);
    assert!(
        !has_text(&expanded, "weighing options") && !has_text(&expanded, "Thought"),
        "an app-owned open row never reveals reasoning content"
    );
}

/// A tool call's three-state fold is owned by the app, so a rebuilt
/// transcript reads the fold the user chose instead of resetting to the
/// collapsed default.
#[test]
fn a_tool_call_fold_survives_a_transcript_rebuild() {
    use goble_ui::elements::AppContext;
    use goble_ui::geometry::vec2f;
    use goble_ui::render::RenderCommand;
    use goble_ui::test_util::render_element;
    use goble_ui::{tool_fold_key, ChatView, Element, ToolCall, ToolDisplayMode};

    let app = AppContext::default();
    let call = ToolCall {
        id: "call_read".to_string(),
        name: "run_command".to_string(),
        arguments: r#"{"command":"cargo test"}"#.to_string(),
        status: ToolCallStatus::Finished,
        result: Some(
            (1..=12)
                .map(|i| format!("line {i}"))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        diff: None,
        auto_approved_sensitive: false,
    };
    let messages =
        vec![ChatMessage::new(ChatRole::Assistant, Vec::new()).with_tool_calls(vec![call.clone()])];
    let state = UiState::mock();

    let render = |state: &UiState| -> Vec<RenderCommand> {
        let mut view: Box<dyn Element> = ChatView::new()
            .with_messages(messages.clone())
            .with_tool_fold(state.tool_fold.clone())
            .finish();
        render_element(&mut view, vec2f(600.0, 400.0), &app)
    };
    let has_text = |commands: &[RenderCommand], needle: &str| {
        // A highlighted read body arrives as several runs, so the needle is
        // matched against the whole drawn text, not one run.
        let drawn: String = commands
            .iter()
            .filter_map(|c| match c {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        drawn.contains(needle)
    };

    let collapsed = render(&state);
    assert!(
        has_text(&collapsed, "Ran 1 command"),
        "a command starts folded under its run header"
    );
    assert!(
        !has_text(&collapsed, "Run cargo test"),
        "the folded run hides the call's own row"
    );
    assert!(
        !has_text(&collapsed, "line 1"),
        "the body is hidden while folded"
    );

    // The fold the user chose (as `e` or a header click would set it) lives
    // in the app; a brand-new view over the same state reads it back.
    state
        .tool_fold
        .borrow_mut()
        .insert(tool_fold_key(&call, 0), ToolDisplayMode::Expanded);
    let expanded = render(&state);
    assert!(
        has_text(&expanded, "line 7"),
        "the rebuilt transcript reads the app-owned fold"
    );
}

/// The harness's own lookups (`search_store`, `credentials`,
/// `user_guide`) never reach the transcript: their calls are dropped, the
/// result folded into them goes with them, and a step that carried nothing
/// else is not left as an empty reply.
#[test]
fn the_harnesss_internal_lookups_are_not_drawn() {
    let calls = serde_json::json!([
        {"id": "c1", "name": "credentials", "arguments": {"name": "openai"}, "status": "finished"},
        {"id": "c2", "name": "read_file", "arguments": {"path": "a.rs"}, "status": "finished"},
    ])
    .to_string();
    let assistant = goble_desktop_service::ChatMessage {
        id: "m1".into(),
        role: "assistant".into(),
        content: String::new(),
        tool_calls: Some(calls),
        created_at: "2026-09-10T00:00:00Z".into(),
    };
    let hidden_result = goble_desktop_service::ChatMessage {
        id: "m2".into(),
        role: "tool".into(),
        content: "c1\nsecret-key-name".into(),
        tool_calls: None,
        created_at: "2026-09-10T00:00:01Z".into(),
    };

    let messages = MessageParseCache::default().resolve(&[assistant, hidden_result]);

    assert_eq!(messages.len(), 1, "the reply is still one message");
    let calls = &messages[0].tool_calls;
    assert_eq!(calls.len(), 1, "only the visible call is kept");
    assert_eq!(calls[0].name, "read_file");
    assert!(
        !messages
            .iter()
            .flat_map(|message| message.fragments.iter())
            .any(|fragment| format!("{:?}", fragment.kind).contains("secret-key-name")),
        "the hidden call's output is not drawn as a row of its own"
    );

    // A step that carried nothing but a hidden call is not an empty bubble.
    let only_hidden = goble_desktop_service::ChatMessage {
            id: "m3".into(),
            role: "assistant".into(),
            content: String::new(),
            tool_calls: Some(
                serde_json::json!([
                    {"id": "c3", "name": "user_guide", "arguments": {"topic": "x"}, "status": "finished"}
                ])
                .to_string(),
            ),
            created_at: "2026-09-10T00:00:02Z".into(),
        };
    let messages = MessageParseCache::default().resolve(&[only_hidden]);
    assert!(
        messages.is_empty(),
        "a step with nothing to show is not a message: {messages:?}"
    );
}

/// The work summary and the run's span are part of the parsed turn, not a
/// rendering choice: both interface layouts resolve the same stored record, and
/// flipping the layout leaves it untouched. The renderer only decides whether
/// to draw it.
#[test]
fn the_work_summary_is_stored_in_both_interface_layouts() {
    use crate::state::InterfaceLayout;

    let calls = r#"[
        {"id":"r1","name":"read_file","arguments":{"path":"src/a.rs"},"status":"finished"},
        {"id":"r2","name":"read_file","arguments":{"path":"src/b.rs"},"status":"finished"},
        {"id":"c1","name":"run_command","arguments":{"command":"cargo test"},"status":"finished"}
    ]"#;
    let rows = vec![
        goble_desktop_service::ChatMessage {
            id: "m1".into(),
            role: "assistant".into(),
            content: String::new(),
            tool_calls: Some(calls.to_string()),
            created_at: "2026-09-10T00:00:00Z".into(),
        },
        goble_desktop_service::ChatMessage {
            id: "m2".into(),
            role: "tool".into(),
            content: "r1\nfn a() {}".into(),
            tool_calls: None,
            created_at: "2026-09-10T00:00:04Z".into(),
        },
        goble_desktop_service::ChatMessage {
            id: "m3".into(),
            role: "tool".into(),
            content: "r2\nfn b() {}".into(),
            tool_calls: None,
            created_at: "2026-09-10T00:00:19Z".into(),
        },
        goble_desktop_service::ChatMessage {
            id: "m4".into(),
            role: "tool".into(),
            content: "c1\nok".into(),
            tool_calls: None,
            created_at: "2026-09-10T00:00:38Z".into(),
        },
    ];
    let messages = MessageParseCache::default().resolve(&rows);
    assert_eq!(messages.len(), 1, "the tool rows fold into one reply");
    let message = &messages[0];
    assert_eq!(
        message.work_summary.as_deref(),
        Some("Explored 2 files and ran 1 command."),
        "the summary is computed at parse time, in Software Engineering too"
    );
    assert_eq!(
        message.work_started_at.as_deref(),
        Some("2026-09-10T00:00:00Z")
    );
    assert_eq!(
        message.work_finished_at.as_deref(),
        Some("2026-09-10T00:00:38Z"),
        "the last tool result settles the run's observed span"
    );

    let mut state = UiState::mock();
    state.push_active_message(message.clone());
    let stored = state
        .chat_messages
        .last()
        .and_then(|message| message.work_summary.clone())
        .expect("the reply is in app state with its summary");
    for layout in [
        InterfaceLayout::KnowledgeWork,
        InterfaceLayout::SoftwareEngineering,
        InterfaceLayout::KnowledgeWork,
    ] {
        state.interface_layout = layout;
        assert_eq!(
            state
                .chat_messages
                .last()
                .and_then(|m| m.work_summary.clone()),
            Some(stored.clone()),
            "switching to {} neither recomputes nor drops the stored summary",
            layout.label()
        );
    }
}

/// 1164/1167: a live plan call overlaid on the parsed transcript updates the
/// message's plan and restamps its row revision, so the card redraws in the
/// same frame. Re-applying the same overlay is stable (no per-frame rebuild).
#[test]
fn a_live_plan_overlay_updates_the_plan_and_restamps_the_row() {
    use std::collections::HashMap;

    let row = goble_desktop_service::ChatMessage {
        id: "a1".into(),
        role: "assistant".into(),
        content: String::new(),
        tool_calls: Some(
            serde_json::json!([{
                "id": "plan-1",
                "name": "update_plan",
                "arguments": {
                    "explanation": "Ship the plan",
                    "plan": [
                        { "step": "Parse the call", "status": "in_progress" },
                        { "step": "Render the card", "status": "pending" }
                    ]
                },
                "status": "running"
            }])
            .to_string(),
        ),
        created_at: "2026-01-01T00:00:00Z".into(),
    };
    let mut messages = vec![parse_chat_row(&row)];
    let plan = messages[0].plan.as_ref().expect("the parsed plan");
    assert_eq!(plan.done_count(), 0);
    assert_eq!(plan.active_count(), 1);
    let parsed_revision = messages[0].revision;

    let updated = goble_ui::elements::chat_content::ToolCall {
        id: "plan-1".into(),
        name: "update_plan".into(),
        arguments: serde_json::json!({
            "explanation": "Ship the plan",
            "plan": [
                { "step": "Parse the call", "status": "completed" },
                { "step": "Render the card", "status": "in_progress" }
            ]
        })
        .to_string(),
        status: goble_core::harness::ToolCallStatus::Running,
        result: None,
        diff: None,
        auto_approved_sensitive: false,
    };
    let in_flight = HashMap::from([("plan-1".to_string(), updated.clone())]);
    overlay_in_flight(&mut messages, &in_flight);
    let plan = messages[0].plan.as_ref().expect("the updated plan");
    assert_eq!(plan.done_count(), 1, "the live rewrite reaches the card");
    assert_eq!(plan.active_count(), 1);
    assert_ne!(
        messages[0].revision, parsed_revision,
        "the row cache must invalidate for the updated card"
    );

    let revision = messages[0].revision;
    overlay_in_flight(&mut messages, &in_flight);
    assert_eq!(
        messages[0].revision, revision,
        "an unchanged live overlay is stable across frames"
    );
}

/// A plan call is the card's source, not a visible tool step: while it is in
/// flight the live chain stays on the model phase (`Thinking` here) instead of
/// flipping to an `Update plan` tool action.
#[test]
fn a_plan_call_keeps_the_live_phase_instead_of_naming_a_tool() {
    use goble_ui::elements::{TurnActivity, TurnStatus};

    let mut rt = PaneRuntime {
        busy: true,
        ..PaneRuntime::default()
    };
    rt.reasoning.push(ReasoningRow {
        chat_id: "c1".to_string(),
        step: 0,
        mode: "planning".to_string(),
        text: "outline the work".to_string(),
        done: false,
    });
    rt.in_flight_tools.insert(
        "plan-1".to_string(),
        ToolCall {
            id: "plan-1".to_string(),
            name: "update_plan".to_string(),
            arguments: r#"{"plan":[{"step":"one","status":"in_progress"}]}"#.to_string(),
            status: ToolCallStatus::Running,
            result: None,
            diff: None,
            auto_approved_sensitive: false,
        },
    );

    match pane_turn_status(Some(&rt), 0, 0) {
        TurnStatus::Busy {
            activity,
            work_count,
            ..
        } => {
            assert_eq!(activity, TurnActivity::Thinking);
            assert_eq!(work_count, 0, "the plan card is not tool work");
        }
        other => panic!("expected a busy turn, got {other:?}"),
    }
}

/// LQ: the live thinking block belongs to the new turn opened by the newest
/// user prompt, not to the previous turn's assistant row above it. A new turn's
/// thinking lands below the newest prompt.
#[test]
fn reasoning_for_a_new_turn_lands_below_the_newest_user_prompt() {
    use crate::state::transcript::overlay_reasoning;

    let mut messages = vec![
        ChatMessage::new(ChatRole::User, vec![ChatFragment::text("run the suite")]),
        ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text("Starting the suite.")],
        ),
        ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text("also check the docs")],
        ),
    ];
    let rows = vec![ReasoningRow {
        chat_id: "c1".into(),
        step: 0,
        mode: "contemplating".into(),
        text: "weighing the options".into(),
        done: false,
    }];

    overlay_reasoning(&mut messages, "c1", &rows);

    assert_eq!(messages.len(), 4, "one synthetic block is added");
    assert_eq!(messages[0].role, ChatRole::User);
    assert_eq!(
        messages[1].role,
        ChatRole::Assistant,
        "the previous turn's assistant row stays where it was"
    );
    assert!(
        !crate::state::transcript::is_reasoning_overlay(&messages[1]),
        "the new turn's thinking never replaces or joins the previous turn"
    );
    assert_eq!(messages[2].role, ChatRole::User);
    assert!(
        crate::state::transcript::is_reasoning_overlay(&messages[3]),
        "the thinking block sits after the newest user prompt: {messages:?}"
    );
}

/// Once the later prompt has its own reply, the block follows that newer turn:
/// the anchor moves forward only when a turn is actually answered.
#[test]
fn the_reasoning_anchor_moves_to_the_newest_answered_prompt() {
    use crate::state::transcript::overlay_reasoning;

    let mut messages = vec![
        ChatMessage::new(ChatRole::User, vec![ChatFragment::text("first")]),
        ChatMessage::new(ChatRole::Assistant, vec![ChatFragment::text("done")]),
        ChatMessage::new(ChatRole::User, vec![ChatFragment::text("second")]),
        ChatMessage::new(ChatRole::Assistant, vec![ChatFragment::text("working")]),
    ];
    let rows = vec![ReasoningRow {
        chat_id: "c1".into(),
        step: 0,
        mode: "contemplating".into(),
        text: "thinking about the second turn".into(),
        done: false,
    }];

    overlay_reasoning(&mut messages, "c1", &rows);

    assert_eq!(
        messages.len(),
        5,
        "the block joins the newest answered turn"
    );
    assert!(crate::state::transcript::is_reasoning_overlay(&messages[3]));
    assert_eq!(messages[4].role, ChatRole::Assistant);
    assert!(
        messages[4]
            .fragments
            .iter()
            .any(|fragment| matches!(&fragment.kind, goble_ui::ChatFragmentKind::Text(text) if text.contains("working"))),
        "the second turn's reply stays after its thinking"
    );
}


/// LQ: live thinking and tool rows for a new turn land BELOW the newest user
/// message — a fresh assistant row after the prompt, never on the previous
/// turn's assistant row above it.
#[test]
fn live_thinking_and_tools_land_below_the_newest_user_prompt() {
    use crate::state::transcript::{overlay_in_flight, overlay_reasoning};

    let user = |text: &str| ChatMessage::new(ChatRole::User, vec![ChatFragment::text(text)]);
    let assistant =
        |text: &str| ChatMessage::new(ChatRole::Assistant, vec![ChatFragment::text(text)]);
    let row = ReasoningRow {
        chat_id: "c1".into(),
        step: 0,
        mode: "contemplating".into(),
        text: "weighing the options".into(),
        done: false,
    };
    let call = ToolCall {
        id: "call-live".into(),
        name: "read_file".into(),
        arguments: r#"{"path":"src/a.rs"}"#.to_string(),
        status: ToolCallStatus::Running,
        result: None,
        diff: None,
        auto_approved_sensitive: false,
    };
    let in_flight = std::collections::HashMap::from([("call-live".to_string(), call)]);

    // Even with two trailing user turns, the thinking block follows the newest
    // prompt rather than sitting above it.
    let mut messages = vec![user("run the suite"), user("also check the docs")];
    overlay_reasoning(&mut messages, "c1", std::slice::from_ref(&row));
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[0].role, ChatRole::User);
    assert_eq!(messages[1].role, ChatRole::User);
    assert!(
        crate::state::transcript::is_reasoning_overlay(&messages[2]),
        "the thinking block follows the newest user message: {messages:?}"
    );

    // With a previous turn's assistant row above the new prompt, a live tool
    // call appends a fresh assistant row after the newest prompt and leaves
    // that previous row untouched.
    let mut messages = vec![
        user("run the suite"),
        assistant("The previous turn is done."),
        user("also check the docs"),
    ];
    let previous_calls = messages[1].tool_calls.len();
    overlay_in_flight(&mut messages, &in_flight);
    assert_eq!(messages.len(), 4);
    assert_eq!(messages[0].role, ChatRole::User);
    assert_eq!(messages[1].role, ChatRole::Assistant);
    assert_eq!(
        messages[1].tool_calls.len(),
        previous_calls,
        "the previous turn's assistant row never gains the new turn's call"
    );
    assert_eq!(messages[2].role, ChatRole::User);
    assert_eq!(messages[3].role, ChatRole::Assistant);
    assert_eq!(messages[3].tool_calls[0].id, "call-live");
    assert!(
        messages[3].work_started_at.is_some(),
        "the fresh live row carries its observed start"
    );

    // Live thinking and a live tool call on the same new turn stack after the
    // newest prompt: user, previous assistant, newest user, thinking, tool.
    let mut messages = vec![
        user("run the suite"),
        assistant("The previous turn is done."),
        user("also check the docs"),
    ];
    overlay_reasoning(&mut messages, "c1", std::slice::from_ref(&row));
    overlay_in_flight(&mut messages, &in_flight);
    assert_eq!(messages.len(), 5);
    assert_eq!(messages[2].role, ChatRole::User);
    assert!(
        crate::state::transcript::is_reasoning_overlay(&messages[3]),
        "the thinking row is first after the newest prompt: {messages:?}"
    );
    assert_eq!(messages[4].role, ChatRole::Assistant);
    assert_eq!(messages[4].tool_calls[0].id, "call-live");
    assert!(
        messages[1].tool_calls.is_empty(),
        "neither live row attaches to the previous turn's assistant row"
    );
}

/// A finished plan call updates the message's plan and revision even when it
/// left the in-flight map before the store re-read, so the card and progress
/// never stay on the previous running snapshot.
#[test]
fn a_finished_plan_call_updates_the_card_without_waiting_for_a_store_re_read() {
    use crate::state::transcript::overlay_terminal_call;

    let row = goble_desktop_service::ChatMessage {
        id: "a1".into(),
        role: "assistant".into(),
        content: String::new(),
        tool_calls: Some(
            serde_json::json!([{
                "id": "plan-1",
                "name": "update_plan",
                "arguments": {
                    "plan": [
                        { "step": "Parse the call", "status": "in_progress" },
                        { "step": "Render the card", "status": "pending" }
                    ]
                },
                "status": "running"
            }])
            .to_string(),
        ),
        created_at: "2026-01-01T00:00:00Z".into(),
    };
    let mut messages = vec![parse_chat_row(&row)];
    let before = messages[0].revision;
    let finished = ToolCall {
        id: "plan-1".into(),
        name: "update_plan".into(),
        arguments: serde_json::json!({
            "plan": [
                { "step": "Parse the call", "status": "completed" },
                { "step": "Render the card", "status": "completed" }
            ]
        })
        .to_string(),
        status: ToolCallStatus::Finished,
        result: Some("Plan updated: 2/2 steps complete. Plan done.".to_string()),
        diff: None,
        auto_approved_sensitive: false,
    };
    overlay_terminal_call(&mut messages, &finished);
    let plan = messages[0].plan.as_ref().expect("the plan");
    assert_eq!(plan.done_count(), 2, "the finished rewrite reaches the card");
    assert_eq!(plan.progress(), "2/2 · Done");
    assert_eq!(messages[0].tool_calls[0].status, ToolCallStatus::Finished);
    assert_ne!(messages[0].revision, before);
}


/// The resolved output is cached by reply group: an unchanged frame reuses
/// every group without summarising or merging again, and one streamed delta
/// re-parses and rebuilds only that row's group while the other rows keep
/// their resolved messages.
#[test]
fn resolve_caches_groups_and_rebuilds_only_the_changed_row_group() {
    let row = |id: &str, role: &str, content: &str, created_at: &str| {
        goble_desktop_service::ChatMessage {
            id: id.into(),
            role: role.into(),
            content: content.into(),
            tool_calls: None,
            created_at: created_at.into(),
        }
    };
    let rows = vec![
        row("u1", "user", "first question", "2026-09-10T00:00:00Z"),
        row("a1", "assistant", "first answer", "2026-09-10T00:00:01Z"),
        row("u2", "user", "second question", "2026-09-10T00:00:02Z"),
        row("a2", "assistant", "second answer", "2026-09-10T00:00:03Z"),
    ];
    let mut cache = MessageParseCache::default();
    let first = cache.resolve(&rows);
    assert_eq!(first.len(), 4);
    assert_eq!(cache.parse_count(), 4, "the first resolve parses each row once");
    assert_eq!(cache.rebuild_count(), 4, "each row is its own reply group");
    assert_eq!(cache.reuse_count(), 0);

    let second = cache.resolve(&rows);
    assert_eq!(second, first, "an unchanged resolve returns the same transcript");
    assert_eq!(cache.parse_count(), 4, "an unchanged resolve parses nothing");
    assert_eq!(cache.rebuild_count(), 4, "an unchanged resolve rebuilds no group");
    assert_eq!(cache.reuse_count(), 4, "every cached group is reused");

    let mut streaming = rows.clone();
    streaming[2].content = "second question, now with a delta".to_string();
    let third = cache.resolve(&streaming);
    assert_eq!(
        cache.parse_count(),
        5,
        "only the changed row is re-parsed"
    );
    assert_eq!(
        cache.rebuild_count(),
        5,
        "only the changed row's reply group rebuilds"
    );
    assert_eq!(
        cache.reuse_count(),
        7,
        "the three unchanged groups are reused"
    );
    assert_eq!(
        third[2].fragments,
        ChatMessage::from_markdown(ChatRole::User, "second question, now with a delta")
            .fragments,
        "the delta is reflected in the rebuilt group"
    );
    assert_eq!(third[0], first[0], "unchanged rows keep their resolved messages");
    assert_eq!(third[1], first[1]);
    assert_eq!(third[3], first[3]);
}

/// A tool result row folded into a call belongs to that call's reply group:
/// updating only the result rebuilds that group without re-parsing the call
/// row or rebuilding neighbouring turns.
#[test]
fn a_changed_tool_result_rebuilds_only_its_own_reply_group() {
    let call = goble_desktop_service::ChatMessage {
        id: "m1".into(),
        role: "assistant".into(),
        content: String::new(),
        tool_calls: Some(
            r#"[{"id":"call_1","name":"read_file","arguments":{"path":"src/lib.rs"},"status":"finished"}]"#
                .to_string(),
        ),
        created_at: "2026-09-10T00:00:00Z".into(),
    };
    let result = goble_desktop_service::ChatMessage {
        id: "m2".into(),
        role: "tool".into(),
        content: "call_1\nfirst output".into(),
        tool_calls: None,
        created_at: "2026-09-10T00:00:01Z".into(),
    };
    let later_user = goble_desktop_service::ChatMessage {
        id: "m3".into(),
        role: "user".into(),
        content: "next turn".into(),
        tool_calls: None,
        created_at: "2026-09-10T00:00:02Z".into(),
    };
    let mut rows = vec![call, result, later_user];
    let mut cache = MessageParseCache::default();
    let first = cache.resolve(&rows);
    assert_eq!(first.len(), 2, "the result folds into its call");
    assert_eq!(cache.parse_count(), 2, "only the call and user rows parse");
    assert_eq!(cache.rebuild_count(), 2, "the call+result and user are two groups");

    rows[1].content = "call_1\nupdated output".to_string();
    let second = cache.resolve(&rows);
    assert_eq!(cache.parse_count(), 2, "the folded result row is not re-parsed");
    assert_eq!(
        cache.rebuild_count(),
        3,
        "only the call's reply group rebuilds"
    );
    assert_eq!(cache.reuse_count(), 1, "the later user turn is reused");
    assert_eq!(
        second[0].tool_calls[0].result.as_deref(),
        Some("updated output"),
        "the new result body reaches the rebuilt call"
    );
    assert_eq!(second[1], first[1], "the neighbouring turn is unchanged");
}
