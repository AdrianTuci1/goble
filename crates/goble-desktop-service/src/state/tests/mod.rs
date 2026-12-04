//! Unit tests for the desktop service's state, grouped by the surface they cover.

use std::sync::Arc;

use goble_core::store::Store;

use super::*;

mod attach;
mod environment;
mod service;
mod session_menu;
mod turns;

fn tmp_state() -> (tempfile::TempDir, Arc<DesktopState>) {
    let dir = tempfile::tempdir().unwrap();
    let state = DesktopState::new(
        Store::open_in_memory().unwrap(),
        crate::thread_store::ThreadStore::new(dir.path()).unwrap(),
    );
    // The environment file is a temp file too, so no test reads or writes the
    // real `~/.goble`.
    state.set_environment_path(dir.path().join("environment.toml"));
    (dir, state)
}

/// A state with the store kept alongside it, for a test that has to seed the
/// store's `secret_groups` tables before the first read (the migration), and the
/// path of the environment file the state reads and writes.
fn tmp_state_with_environment_file() -> (
    tempfile::TempDir,
    Arc<DesktopState>,
    Store,
    std::path::PathBuf,
) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("environment.toml");
    let store = Store::open_in_memory().unwrap();
    let state = DesktopState::new(
        store.clone(),
        crate::thread_store::ThreadStore::new(dir.path()).unwrap(),
    );
    state.set_environment_path(&file);
    (dir, state, store, file)
}

/// A scripted internal harness whose first execution step plans one
/// `run_command` call, so the turn suspends on the approval gate. The
/// default runner is the harness's `MockCommandRunner`; pass a runner to
/// exercise a different outcome (e.g. an approved command that fails).
fn scripted_command_harness_with_runner(
    store: Store,
    runner: Option<Arc<dyn goble_core::harness::CommandRunner>>,
) -> Arc<goble_harness_internal::InternalHarness> {
    use goble_core::llm::{
        CompletionRequest, CompletionResponse, CompletionStreamEvent, LlmProvider, LlmToolCall,
    };

    /// Plan one command, then answer normally. A provider that repeats the
    /// command forever would propose it again after the resume, so the turn
    /// would never settle.
    struct CommandThenAnswer {
        first: std::sync::Mutex<Option<CompletionResponse>>,
        answer: CompletionResponse,
    }

    #[async_trait::async_trait]
    impl LlmProvider for CommandThenAnswer {
        fn name(&self) -> &str {
            "scripted"
        }

        async fn complete(
            &self,
            _request: CompletionRequest,
        ) -> anyhow::Result<CompletionResponse> {
            Ok(self.answer.clone())
        }

        async fn complete_stream(
            &self,
            _request: CompletionRequest,
        ) -> anyhow::Result<std::pin::Pin<Box<dyn futures::Stream<Item = CompletionStreamEvent> + Send>>>
        {
            let response = self
                .first
                .lock()
                .unwrap()
                .take()
                .unwrap_or_else(|| self.answer.clone());
            let events = vec![
                CompletionStreamEvent::AssistantDelta(response.content.clone()),
                CompletionStreamEvent::ToolCalls(response.tool_calls.clone()),
                CompletionStreamEvent::Done,
            ];
            Ok(Box::pin(futures::stream::iter(events)))
        }
    }

    let provider = CommandThenAnswer {
        first: std::sync::Mutex::new(Some(CompletionResponse {
            content: String::new(),
            tool_calls: vec![LlmToolCall {
                id: "call-1".to_string(),
                name: "run_command".to_string(),
                arguments: serde_json::json!({"command": "echo", "args": ["hi"]}),
            }],
            usage: None,
        })),
        answer: CompletionResponse::new("the command finished", Vec::new()),
    };
    let mut harness = goble_harness_internal::InternalHarness::new(store)
        .with_id(goble_harness_types::HarnessId::new("scripted"))
        .with_provider("mock")
        .with_model("mock")
        .with_llm(Arc::new(provider))
        // These tests exercise the suspension mechanics: Requires review is
        // the mode where every command asks.
        .with_permission_mode(goble_core::harness::PermissionMode::AutoReview);
    if let Some(runner) = runner {
        harness = harness.with_runner(runner);
    }
    Arc::new(harness)
}

fn wait_for_bus_event(bus: &crate::event_bus::CollectingEventBus, event: &str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while !bus.has_event(event) {
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for {event}"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// Run a command turn up to its approval suspension, returning the state,
/// the event bus, the chat id and the shared store. Callers hold an entered
/// runtime so the daemon tasks stay alive across the assertions.
fn command_suspension() -> (
    tempfile::TempDir,
    Arc<DesktopState>,
    Arc<crate::event_bus::CollectingEventBus>,
    String,
    Store,
) {
    command_suspension_with_runner(None)
}

fn command_suspension_with_runner(
    runner: Option<Arc<dyn goble_core::harness::CommandRunner>>,
) -> (
    tempfile::TempDir,
    Arc<DesktopState>,
    Arc<crate::event_bus::CollectingEventBus>,
    String,
    Store,
) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open_in_memory().unwrap();
    let state = DesktopState::new(
        store.clone(),
        crate::thread_store::ThreadStore::new(dir.path()).unwrap(),
    );
    let bus = Arc::new(crate::event_bus::CollectingEventBus::new());
    state.set_event_bus(bus.clone());
    let chat_id = state.create_chat("Demo", None, None).expect("create chat");
    // The compatibility run path reads the stored setting; the test wants the
    // mode whose policy asks for every command.
    state
        .set_approval_mode("auto-review")
        .expect("store the test's approval mode");
    state.register_harness(scripted_command_harness_with_runner(store.clone(), runner));

    let handle = state
        .run_chat_turn(
            &chat_id,
            "run echo hi",
            "mock",
            "",
            "local",
            "default",
            &chat_id,
            None,
            Some("scripted"),
        )
        .expect("run turn on the scripted harness");
    // The turn suspends on the proposal, so its TraceFinished never arrives
    // and the handle stays pending; drop it and wait on the wire event.
    drop(handle);
    wait_for_bus_event(&bus, "chat:command_proposed");
    assert!(
        !bus.has_event("chat:turn_finished"),
        "a suspended command must not finish the turn"
    );
    (dir, state, bus, chat_id, store)
}

fn tool_messages(store: &Store, chat_id: &str) -> Vec<String> {
    store
        .list_chat_messages(chat_id)
        .unwrap()
        .into_iter()
        .filter(|m| m.1 == "tool")
        .map(|m| m.2)
        .collect()
}

/// The sidebar lists what the store holds: a conversation removed out of band
/// (a database cleanup, or another process) leaves the list at once, without an
/// app restart. The rows the app owns are untouched.
#[test]
fn a_chat_deleted_out_of_band_leaves_the_list() {
    let (_dir, state) = tmp_state();
    let kept = state.create_chat("Kept", None, None).expect("create chat");
    let removed = state
        .create_chat("Removed", None, None)
        .expect("create chat");
    assert_eq!(state.list_chats().len(), 2);

    state
        .store_clone()
        .delete_chat(&removed)
        .expect("delete chat out of band");

    let chats = state.list_chats();
    assert_eq!(
        chats.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
        vec![kept.as_str()],
        "the deleted conversation is gone from the list"
    );
    assert!(state.store_clone().list_chats().unwrap().len() == 1);
}

/// The sidebar's list is newest first, by the store's own stamp: a turn the
/// harness writes straight to the store moves its conversation to the top even
/// though the in-memory cache never saw the write.
#[test]
fn a_conversation_is_listed_by_its_last_message() {
    let (_dir, state) = tmp_state();
    let first = state.create_chat("First", None, None).expect("create chat");
    let second = state.create_chat("Second", None, None).expect("create chat");

    let listed = state.list_chats();
    assert_eq!(
        listed.first().map(|chat| chat.id.as_str()),
        Some(second.as_str()),
        "creation order puts the newest conversation first"
    );

    state
        .store_clone()
        .insert_chat_message(
            "m1",
            &first,
            "assistant",
            "answered later",
            None,
            "2099-01-01T00:00:00Z",
        )
        .expect("write a message straight to the store");

    let listed = state.list_chats();
    assert_eq!(
        listed.first().map(|chat| chat.id.as_str()),
        Some(first.as_str()),
        "the conversation last said in is listed first"
    );
    assert_eq!(
        listed[0].updated_at, "2099-01-01T00:00:00Z",
        "the age label reads the store's stamp, not the cache's"
    );
}
