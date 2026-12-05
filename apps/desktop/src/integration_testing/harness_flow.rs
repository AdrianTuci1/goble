//! Integration tests for the harness chat-turn wiring: with a configured LLM,
//! sending a message drives the real harness — a deterministic `MockProvider`
//! in tests, so no network — which persists the user + assistant/tool messages
//! and emits `chat:updated` so the UI refreshes. The reply must come from the
//! provider, never from the no-key canned string.

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use goble_app::actions::make_actions;
use goble_app::media::MediaState;
use goble_app::state::UiState;
use goble_app::ui::UiActions;
use goble_desktop_service::DesktopState;
use goble_ui::platform::WindowControl;
use goble_ui::{ChatFragmentKind, ChatRole};

const MOCK_REPLY: &str = "No LLM provider configured or API key missing. Add one in Settings.";
const CANNED_REPLY: &str = "Am primit mesajul tău. Rulez acum comanda pentru „Say hi”.";

fn build(desktop: &std::sync::Arc<DesktopState>) -> (Rc<RefCell<UiState>>, UiActions) {
    let state = Rc::new(RefCell::new(UiState::from_desktop(desktop)));
    let media = Rc::new(RefCell::new(MediaState::mock()));
    let actions = make_actions(
        Rc::clone(&state),
        Some(std::sync::Arc::clone(desktop)),
        Rc::clone(&media),
        WindowControl::default(),
        Rc::new(RefCell::new(1.0)),
    );
    (state, actions)
}

/// Poll the store until `chat_id` has at least `expected` messages or time out.
fn wait_for_messages(desktop: &DesktopState, chat_id: &str, expected: usize) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        if let Ok(msgs) = desktop.list_chat_messages(chat_id) {
            if msgs.len() >= expected {
                return;
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for {expected} messages in {chat_id}"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Poll the event bus until `event` is emitted or time out. The turn's `TraceFinished`
/// is fanned to `chat:turn_finished` by the daemon translator, which runs on a
/// separate task, so the event can land just after the turn handle resolves.
fn wait_for_event(bus: &goble_desktop_service::CollectingEventBus, event: &str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        if bus.has_event(event) {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for {event}"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// A real, deterministic turn on a background task: provider "mock" resolves to
/// the `MockProvider`, so this hits no network. The reply is appended and the
/// UI would refresh via the `chat:updated` event.
#[test]
fn run_chat_turn_appends_mock_reply() {
    let (desktop, _dir) = common::desktop_state();
    let chat_id = desktop
        .create_chat("Demo", None, None)
        .expect("create chat");
    desktop
        .add_chat_message(&chat_id, "user", "Hello from test")
        .expect("add user");

    let rt = tokio::runtime::Runtime::new().expect("build runtime");
    let _guard = rt.enter();
    let handle = desktop
        .run_chat_turn(
            &chat_id, "Say hi", "mock", "", "local", "default", &chat_id, None, None,
        )
        .expect("run turn");
    rt.block_on(handle).expect("task completes");

    let messages = desktop.list_chat_messages(&chat_id).expect("list messages");
    let last = messages.last().expect("assistant reply appended");
    assert_eq!(last.role, "assistant");
    assert_eq!(
        last.content, MOCK_REPLY,
        "reply should come from the provider, not the canned string"
    );
}

/// The harness task emits a `chat:updated` event after it writes messages, so
/// the UI re-reads the transcript as the turn progresses (rather than waiting
/// for the caller to explicitly refresh).
#[test]
fn run_chat_turn_emits_chat_updated() {
    use goble_desktop_service::CollectingEventBus;
    use std::sync::Arc;

    let (desktop, _dir) = common::desktop_state();
    let concrete = Arc::new(CollectingEventBus::new());
    desktop.set_event_bus(concrete.clone());
    let chat_id = desktop
        .create_chat("Demo", None, None)
        .expect("create chat");

    let rt = tokio::runtime::Runtime::new().expect("build runtime");
    let _guard = rt.enter();
    let handle = desktop
        .run_chat_turn(
            &chat_id, "Say hi", "mock", "", "local", "default", &chat_id, None, None,
        )
        .expect("run turn");
    rt.block_on(handle).expect("task completes");

    wait_for_event(&concrete, "chat:updated");
}

/// Through the app's send action: with a configured (but mock) provider, the
/// assistant reply is the model output, not the canned message.
#[test]
fn send_with_config_provider_appends_model_reply() {
    let (desktop, _dir) = common::desktop_state();
    let chat_id = desktop
        .create_chat("Demo", None, None)
        .expect("create chat");
    let (state, actions) = build(&desktop);

    // Configure a (mock) provider with a non-empty key so the send path treats
    // the model as connected.
    {
        let mut s = state.borrow_mut();
        s.selected_id = Some(chat_id.clone());
        s.settings_llm_provider = "mock".to_string();
        s.settings_llm_api_key = "test-key".to_string();
    }

    let rt = tokio::runtime::Runtime::new().expect("build runtime");
    let _guard = rt.enter();
    (actions.on_composer_change.borrow_mut())("Say hi".to_string());
    (actions.on_send_message.borrow_mut())("Say hi".to_string());
    wait_for_messages(&desktop, &chat_id, 2);

    let messages = desktop.list_chat_messages(&chat_id).expect("list messages");
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0].role, "user");
    assert_eq!(messages[1].role, "assistant");
    assert_eq!(messages[1].content, MOCK_REPLY);
    assert_ne!(messages[1].content, CANNED_REPLY);

    // The banner path is not triggered once a provider is configured.
    assert!(!state.borrow().show_llm_key_banner);
}

/// The composer's model dropdown is populated from the configured provider and
/// the selected model defaults to the configured model (so the label matches
/// what the send path will actually use).
#[test]
fn model_dropdown_populates_and_selects() {
    let (desktop, _dir) = common::desktop_state();
    let chat_id = desktop
        .create_chat("Demo", None, None)
        .expect("create chat");
    desktop
        .set_llm_setting("openai", "test-key", None, "gpt-4o-mini", None)
        .expect("save llm setting");

    let (state, actions) = build(&desktop);

    // Configured model is promoted to the front of the dropdown and selected.
    {
        let s = state.borrow();
        assert_eq!(s.settings_llm_provider, "openai");
        assert_eq!(
            s.models.first().map(String::as_str),
            Some("gpt-4o-mini"),
            "configured model should lead the dropdown"
        );
        assert!(
            s.models.iter().any(|m| m == "gpt-4o"),
            "catalog has more models"
        );
        assert_eq!(
            s.selected_model, "gpt-4o-mini",
            "default selection is the configured model"
        );
    }

    // Picking another item updates the composer selection and closes the menu.
    let active_pane = state.borrow().active_pane_id;
    {
        let mut s = state.borrow_mut();
        let flag = s.pane_controls_mut(active_pane).model_menu_open.clone();
        *flag.borrow_mut() = true;
        *s.model_menu_open.borrow_mut() = true;
    }
    (actions.on_model_select.borrow_mut())(active_pane, "gpt-4o".to_string());
    {
        let s = state.borrow();
        assert_eq!(s.selected_model, "gpt-4o");
        assert!(
            !*s.model_menu_open.borrow(),
            "menu should close after selecting"
        );
        // The choice is recorded on the pane's own controls, not only globally.
        assert_eq!(s.pane_controls(active_pane).model, "gpt-4o");
        assert!(!*s.pane_controls(active_pane).model_menu_open.borrow());
    }

    // The selection survives a refresh (not overwritten back to the default).
    {
        let mut s = state.borrow_mut();
        s.selected_id = Some(chat_id.clone());
        s.refresh_settings_all(&desktop);
    }
    assert_eq!(state.borrow().selected_model, "gpt-4o");
}

/// Through the app's send action, the model that reaches the turn is the one
/// selected in the composer (falling back to the saved setting when empty).
/// With a mock provider this confirms the configured path still appends the
/// model reply (and not the canned string) once a composer model is picked.
#[test]
fn send_uses_composer_selected_model() {
    let (desktop, _dir) = common::desktop_state();
    let chat_id = desktop
        .create_chat("Demo", None, None)
        .expect("create chat");
    let (state, actions) = build(&desktop);

    {
        let mut s = state.borrow_mut();
        s.selected_id = Some(chat_id.clone());
        s.settings_llm_provider = "mock".to_string();
        s.settings_llm_api_key = "test-key".to_string();
        s.models = vec!["mock".to_string()];
        s.selected_model = "mock".to_string();
        s.refresh_settings_all(&desktop);
    }

    let rt = tokio::runtime::Runtime::new().expect("build runtime");
    let _guard = rt.enter();
    (actions.on_composer_change.borrow_mut())("Say hi".to_string());
    (actions.on_send_message.borrow_mut())("Say hi".to_string());
    wait_for_messages(&desktop, &chat_id, 2);

    let messages = desktop.list_chat_messages(&chat_id).expect("list messages");
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0].role, "user");
    assert_eq!(messages[1].role, "assistant");
    assert_eq!(messages[1].content, MOCK_REPLY);
    assert_ne!(messages[1].content, CANNED_REPLY);
    assert!(!state.borrow().show_llm_key_banner);
}

/// A configured send marks the agent busy (so the composer shows Stop) and
/// clearing it via Stop resets the flag. The mock turn runs on a background
/// task, so immediately after the send call the flag is still true.
#[test]
fn send_sets_agent_busy_and_stop_clears() {
    let (desktop, _dir) = common::desktop_state();
    let chat_id = desktop
        .create_chat("Demo", None, None)
        .expect("create chat");
    let (state, actions) = build(&desktop);

    {
        let mut s = state.borrow_mut();
        s.selected_id = Some(chat_id.clone());
        s.settings_llm_provider = "mock".to_string();
        s.settings_llm_api_key = "test-key".to_string();
        s.models = vec!["mock".to_string()];
        s.selected_model = "mock".to_string();
        s.refresh_settings_all(&desktop);
    }

    let rt = tokio::runtime::Runtime::new().expect("build runtime");
    let _guard = rt.enter();
    (actions.on_composer_change.borrow_mut())("Say hi".to_string());
    (actions.on_send_message.borrow_mut())("Say hi".to_string());
    assert!(
        state.borrow().agent_busy,
        "sending a configured turn should mark the agent busy"
    );

    (actions.on_stop.borrow_mut())();
    assert!(
        !state.borrow().agent_busy,
        "pressing Stop should clear the agent busy flag"
    );
}

/// A conversation opened from the sidebar's "New conversation" row starts under
/// the placeholder; the first prompt sent through the composer names it as the
/// turn starts — before the agent has replied — with the deterministic subject
/// (the topic, not the message), and the refresh the title write's
/// `chats:updated` triggers gives the sidebar row and the tab its name. With the
/// mock provider there is no model route, so the title pass asks for nothing and
/// the deterministic subject stands.
#[test]
fn a_sent_prompt_names_the_new_conversation_at_once() {
    let (desktop, _dir) = common::desktop_state();
    let (state, actions) = build(&desktop);
    {
        let mut s = state.borrow_mut();
        s.settings_llm_provider = "mock".to_string();
        s.settings_llm_api_key = "test-key".to_string();
        s.settings_llm_model = "mock".to_string();
        s.models = vec!["mock".to_string()];
        s.selected_model = "mock".to_string();
        s.show_llm_key_banner = false;
        s.show_workspace_choice = false;
    }

    // The create row's click: a tab of its own over a conversation created
    // under the placeholder.
    (actions.on_create_submit.borrow_mut())();
    let chat = {
        let s = state.borrow();
        s.pane_conversation_id(s.active_pane_id)
            .expect("the new tab's conversation")
    };
    assert_eq!(
        desktop.list_chats()[0].title,
        goble_app::state::NEW_CONVERSATION_TITLE,
        "a new conversation opens under the placeholder"
    );

    let rt = tokio::runtime::Runtime::new().expect("build runtime");
    let _guard = rt.enter();
    (actions.on_send_message.borrow_mut())("Arata un text colorat in chat".to_string());

    // The name is written as the turn starts: no reply is persisted yet, and
    // the title write has already reached the store. It is the prompt's topic,
    // not the prompt handed back.
    assert_eq!(
        desktop
            .list_chats()
            .into_iter()
            .find(|c| c.id == chat)
            .map(|c| c.title),
        Some("Text colorat in chat".to_string()),
        "the first prompt names the conversation before the turn replies"
    );
    assert_ne!(
        desktop
            .list_chats()
            .into_iter()
            .find(|c| c.id == chat)
            .map(|c| c.title),
        Some("Arata un text colorat in chat".to_string()),
        "the title is the subject, not the user's message"
    );

    // The `chats:updated` the write emits is drained into the sidebar list and
    // the tab label; the pane bar reads the same card.
    {
        let mut s = state.borrow_mut();
        s.refresh_conversations(&desktop);
        s.refresh_space_labels();
        let entry = s
            .conversations
            .iter()
            .find(|entry| entry.id == chat)
            .expect("the conversation's card");
        assert_eq!(entry.name, "Text colorat in chat");
        assert_eq!(
            s.spaces[s.active_space].name, "Text colorat in chat",
            "the tab label reads the subject the prompt named"
        );
    }
}

/// The harness turn emits a `chat:turn_finished` event when it completes, and
/// its cancel slot is removed so `cancel_chat_turn` reports no running turn.
#[test]
fn run_chat_turn_emits_turn_finished() {
    use goble_desktop_service::CollectingEventBus;
    use std::sync::Arc;

    let (desktop, _dir) = common::desktop_state();
    let concrete = Arc::new(CollectingEventBus::new());
    desktop.set_event_bus(concrete.clone());
    let chat_id = desktop
        .create_chat("Demo", None, None)
        .expect("create chat");

    let rt = tokio::runtime::Runtime::new().expect("build runtime");
    let _guard = rt.enter();
    let handle = desktop
        .run_chat_turn(
            &chat_id, "Say hi", "mock", "", "local", "default", &chat_id, None, None,
        )
        .expect("run turn");
    rt.block_on(handle).expect("task completes");

    wait_for_event(&concrete, "chat:turn_finished");

    // The turn has completed, so its cancel entry is removed: cancelling now
    // is a no-op that reports no turn in flight.
    assert!(
        !desktop.cancel_chat_turn(&chat_id),
        "cancel_chat_turn should report no running turn once the turn finished"
    );
}

/// `refresh_messages` folds a persisted tool row into the call it belongs to
/// and surfaces the assistant message's tool-call metadata, so the agent's call
/// and its output are one continuous row in its reply instead of a segment of
/// their own. A terminal block belongs to a command the *user* ran.
#[test]
fn refresh_messages_folds_tool_rows_into_their_call() {
    let (desktop, _dir) = common::desktop_state();
    let chat_id = desktop
        .create_chat("Demo", None, None)
        .expect("create chat");
    let now = "2026-08-25T00:00:00Z";

    let store = desktop.store_clone();
    store
        .insert_chat_message("m1", &chat_id, "user", "hello", None, now)
        .expect("insert user");
    store
        .insert_chat_message(
            "m2",
            &chat_id,
            "assistant",
            "Let me check.",
            Some(r#"[{"id":"call_1","name":"ls","arguments":{"path":"/tmp"}}]"#),
            now,
        )
        .expect("insert assistant with tool_calls");
    store
        .insert_chat_message("m3", &chat_id, "tool", "call_1\nfile.txt", None, now)
        .expect("insert tool result");

    let (state, _) = build(&desktop);
    {
        let mut s = state.borrow_mut();
        s.selected_id = Some(chat_id.clone());
        s.refresh_messages(&desktop);
    }

    let msgs = &state.borrow().chat_messages;
    assert_eq!(
        msgs.len(),
        2,
        "user + assistant rows: the tool result is not a row of its own"
    );
    assert_eq!(msgs[0].role, ChatRole::User);
    assert_eq!(msgs[1].role, ChatRole::Assistant);
    assert_eq!(
        msgs[1].tool_calls.len(),
        1,
        "assistant carries its tool-call metadata"
    );
    assert_eq!(msgs[1].tool_calls[0].name, "ls");
    assert_eq!(
        msgs[1].tool_calls[0].result.as_deref(),
        Some("file.txt"),
        "the result row's output is the call's result"
    );
    assert!(
        !msgs
            .iter()
            .flat_map(|message| message.fragments.iter())
            .any(|fragment| matches!(fragment.kind, ChatFragmentKind::Terminal(_))),
        "an agent's call builds no terminal block"
    );
}

/// The persisted tool-call carrier survives a re-read: a `running` call and a
/// `finished` call each surface their status (and the finished one its result),
/// while a row written by an older build still parses with defaults.
#[test]
fn refresh_messages_surfaces_tool_call_status() {
    use goble_core::harness::ToolCallStatus;

    let (desktop, _dir) = common::desktop_state();
    let chat_id = desktop
        .create_chat("Status", None, None)
        .expect("create chat");
    let store = desktop.store_clone();
    store
        .insert_chat_message(
            "s1",
            &chat_id,
            "assistant",
            "",
            Some(r#"[{"id":"c1","name":"ls","arguments":{},"status":"running"}]"#),
            "2026-08-25T00:00:00Z",
        )
        .expect("insert running call");
    store
        .insert_chat_message(
            "s2",
            &chat_id,
            "assistant",
            "",
            Some(
                r#"[{"id":"c2","name":"credentials","arguments":{},"status":"finished","result":"ok"}]"#,
            ),
            "2026-08-25T00:00:01Z",
        )
        .expect("insert finished call");
    store
        .insert_chat_message(
            "s3",
            &chat_id,
            "assistant",
            "",
            Some(r#"[{"id":"c3","name":"ls","arguments":{}}]"#),
            "2026-08-25T00:00:02Z",
        )
        .expect("insert legacy call");

    let (state, _) = build(&desktop);
    {
        let mut s = state.borrow_mut();
        s.selected_id = Some(chat_id.clone());
        s.refresh_messages(&desktop);
    }

    let msgs = &state.borrow().chat_messages;
    assert_eq!(msgs.len(), 3);
    assert_eq!(msgs[0].tool_calls[0].status, ToolCallStatus::Running);
    assert_eq!(msgs[0].tool_calls[0].id, "c1");
    assert_eq!(msgs[1].tool_calls[0].status, ToolCallStatus::Finished);
    assert_eq!(msgs[1].tool_calls[0].result.as_deref(), Some("ok"));
    assert_eq!(
        msgs[2].tool_calls[0].status,
        ToolCallStatus::Pending,
        "a row from an older build parses with the default status"
    );
}
