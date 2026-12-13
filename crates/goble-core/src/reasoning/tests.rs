use super::history::{build_history, stored_history};
use super::*;
use crate::harness::Harness;
use crate::llm::{CompletionResponse, MockProvider};
use futures::{Stream, StreamExt};
use std::pin::Pin;
use std::sync::Arc;

use chrono::Utc;

use crate::harness::{
    ChatToolCall, CommandDecision, HarnessEvent, PermissionMode, ThinkingMode, ToolCallStatus,
};
use crate::llm::{
    CompletionRequest, CompletionStreamEvent, LlmProvider, LlmToolCall, Message, Role,
};
use crate::store::Store;

fn chat(store: &Store) -> String {
    let id = uuid::Uuid::new_v4().to_string();
    let now = Utc::now().to_rfc3339();
    store
        .insert_chat(&id, "test", None, None, &now, &now)
        .unwrap();
    id
}

fn llm_with_reasoning_tools(
    content: impl Into<String>,
    tool_calls: Vec<LlmToolCall>,
) -> Arc<dyn LlmProvider> {
    Arc::new(MockProvider::new(
        "mock",
        CompletionResponse {
            content: content.into(),
            tool_calls,
            usage: None,
        },
    ))
}

/// A Side Question's hidden `context` row is request material, not a user
/// turn: the harness reads it as a system message ahead of the question, which
/// is what makes the answer use the main conversation's recent turns.
#[tokio::test]
async fn a_side_questions_hidden_context_is_system_material_before_the_question() {
    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    let now = Utc::now().to_rfc3339();
    store
        .insert_chat_message(
            "ctx",
            &chat_id,
            "context",
            "[user]\nWhat changed in the parser?\n\n[assistant]\nThe runs are stable.",
            None,
            &now,
        )
        .unwrap();
    store
        .insert_chat_message("q", &chat_id, "user", "Why did that matter?", None, &now)
        .unwrap();

    let history = stored_history(&store, &chat_id).await;
    assert_eq!(
        history.len(),
        2,
        "the hidden row and the question: {history:?}"
    );
    assert_eq!(history[0].role, Role::System);
    assert!(
        history[0].content.contains("What changed in the parser?"),
        "the main context reaches the model: {history:?}"
    );
    assert_eq!(history[1].role, Role::User);
    assert_eq!(history[1].content, "Why did that matter?");
}

#[tokio::test]
async fn test_reasoning_mode_switch_and_execute() {
    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    let llm = llm_with_reasoning_tools(
        "I will switch to planning and execute.",
        vec![
            LlmToolCall {
                id: "tc1".to_string(),
                name: "set_thinking_mode".to_string(),
                arguments: serde_json::json!({"mode": "planning"}),
            },
            LlmToolCall {
                id: "tc2".to_string(),
                name: "execute".to_string(),
                arguments: serde_json::json!({}),
            },
        ],
    );
    let harness = Harness::new(store).with_llm(llm).with_reasoning(true);
    let events: Vec<_> = harness
        .run_turn(&chat_id, "build a daily report workflow", "mock", "mock")
        .collect()
        .await;
    assert!(events
        .iter()
        .any(|e| matches!(e, HarnessEvent::ReasoningStarted { mode, .. } if mode == "direct")));
    assert!(events.iter().any(
        |e| matches!(e, HarnessEvent::ReasoningDone { decision, .. } if decision == "\"execute\"")
    ));
}

/// A planning reply that calls no decision tool is the model's answer: the turn
/// executes with it. Reading it as "keep thinking" asked the same planner again
/// for every step, so the conversation sat silent until the step cap.
#[tokio::test]
async fn a_reasoning_reply_without_a_decision_tool_executes_instead_of_looping() {
    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    let llm = llm_with_reasoning_tools("Here is the plan: ship it.", Vec::new());
    let harness = Harness::new(store).with_llm(llm).with_reasoning(true);
    let events: Vec<_> = harness
        .run_turn(&chat_id, "build a daily report workflow", "mock", "mock")
        .collect()
        .await;
    let planning_rounds = events
        .iter()
        .filter(|event| matches!(event, HarnessEvent::ReasoningStarted { .. }))
        .count();
    assert_eq!(
        planning_rounds, 1,
        "one planning round, not a loop: {events:?}"
    );
    assert!(events.iter().any(
        |event| matches!(event, HarnessEvent::ReasoningDone { decision, .. } if decision == "\"execute\"")
    ));
    assert!(events
        .iter()
        .any(|event| matches!(event, HarnessEvent::Done)));
}

#[tokio::test]
async fn test_ask_user_suspends_and_creates_pending_ask() {
    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    let llm = llm_with_reasoning_tools(
        "Need more info.",
        vec![LlmToolCall {
            id: "tc3".to_string(),
            name: "ask_user".to_string(),
            arguments: serde_json::json!({
                "question": "Which database should I query?",
                "quick_replies": ["postgres", "mysql"]
            }),
        }],
    );
    let harness = Harness::new(store.clone())
        .with_llm(llm)
        .with_reasoning(true);
    let events: Vec<_> = harness
        .run_turn(&chat_id, "automate reports", "mock", "mock")
        .collect()
        .await;
    assert!(events.iter().any(|e| matches!(e, HarnessEvent::AskUser { question, .. } if question == "Which database should I query?")));
    assert!(store.get_pending_ask(&chat_id).unwrap().is_some());

    let llm2 = llm_with_reasoning_tools(
        "Got it, executing now.",
        vec![LlmToolCall {
            id: "tc4".to_string(),
            name: "execute".to_string(),
            arguments: serde_json::json!({}),
        }],
    );
    let harness2 = Harness::new(store.clone()).with_llm(llm2);
    let events2: Vec<_> = harness2
        .resume_turn(&chat_id, "postgres", None, "mock", "mock")
        .collect()
        .await;
    assert!(events2
        .iter()
        .any(|e| matches!(e, HarnessEvent::ReasoningDone { .. })));
    assert!(store.get_pending_ask(&chat_id).unwrap().is_none());
}

/// A turn that never enters reasoning — a plain "give me a quiz" — still gets
/// the question tool in its execution set. The call suspends the turn with the
/// pending ask and the panel's event, and it never reaches the tool dispatcher,
/// which has no `ask_user`.
#[tokio::test]
async fn an_execution_only_turn_can_ask_with_options() {
    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    let llm = llm_with_reasoning_tools(
        "",
        vec![LlmToolCall {
            id: "tc_ask".to_string(),
            name: "ask_user".to_string(),
            arguments: serde_json::json!({
                "question": "Care este capitala Australiei?",
                "quick_replies": ["Canberra", "Sydney", "Melbourne", "Perth"]
            }),
        }],
    );
    let harness = Harness::new(store.clone()).with_llm(llm);
    let events: Vec<_> = harness
        .run_turn(
            &chat_id,
            "give me a quiz question with four options",
            "mock",
            "mock",
        )
        .collect()
        .await;

    assert!(
        events.iter().any(|e| matches!(
            e,
            HarnessEvent::AskUser { question, quick_replies }
                if question == "Care este capitala Australiei?" && quick_replies.len() == 4
        )),
        "the execution turn suspends on the question: {events:?}"
    );
    assert!(
        !events.iter().any(|e| matches!(
            e,
            HarnessEvent::ToolCallError { message, .. } if message.contains("unknown tool")
        )),
        "the call is handled before dispatch: {events:?}"
    );
    let pending = store
        .get_pending_ask(&chat_id)
        .unwrap()
        .expect("the question waits on the user");
    assert_eq!(pending.3, "Care este capitala Australiei?");
    assert!(pending.4.contains("Canberra"), "the options persist");

    // The answer resumes the same mission and settles the question.
    let llm2 = llm_with_reasoning_tools("Canberra este capitala Australiei.", vec![]);
    let harness2 = Harness::new(store.clone()).with_llm(llm2);
    let _: Vec<_> = harness2
        .resume_turn(&chat_id, "Canberra", None, "mock", "mock")
        .collect()
        .await;
    assert!(store.get_pending_ask(&chat_id).unwrap().is_none());
    // The answer came back as the call's result, so the transcript draws the
    // agent's tool row instead of a message attributed to the user.
    let rows = store.list_chat_messages(&chat_id).unwrap();
    assert!(
        !rows
            .iter()
            .any(|(_, role, content, _, _)| role == "user" && content.contains("Canberra")),
        "the answer is not a user message: {rows:?}"
    );
    assert!(
        rows.iter()
            .any(|(_, role, content, _, _)| role == "tool" && content.contains("Canberra")),
        "the answer is the ask_user result row: {rows:?}"
    );
}

#[tokio::test]
async fn test_resume_stores_credential_by_name_not_value() {
    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    let llm = llm_with_reasoning_tools(
        "Need a token.",
        vec![LlmToolCall {
            id: "tc3".to_string(),
            name: "ask_user".to_string(),
            arguments: serde_json::json!({
                "question": "What's the GitHub token?",
                "quick_replies": []
            }),
        }],
    );
    let harness = Harness::new(store.clone())
        .with_llm(llm)
        .with_reasoning(true);
    let _: Vec<_> = harness
        .run_turn(&chat_id, "set up a deploy", "mock", "mock")
        .collect()
        .await;

    let llm2 = llm_with_reasoning_tools(
        "Got it.",
        vec![LlmToolCall {
            id: "tc4".to_string(),
            name: "execute".to_string(),
            arguments: serde_json::json!({}),
        }],
    );
    let harness2 = Harness::new(store.clone()).with_llm(llm2);
    let _: Vec<_> = harness2
        .resume_turn(
            &chat_id,
            "here you go",
            Some(("github_token".to_string(), "ghs_secret".to_string())),
            "mock",
            "mock",
        )
        .collect()
        .await;

    // The secret is stored by name and only the name enters the transcript.
    assert_eq!(
        store.get_credential("github_token").unwrap(),
        Some("ghs_secret".to_string())
    );
    let rows = store.list_chat_messages(&chat_id).unwrap();
    assert!(
        !rows
            .iter()
            .any(|(_, role, content, _, _)| role == "user" && content.contains("Answer to")),
        "the answer is not a message the user sent: {rows:?}"
    );
    let tool_turn = rows
        .iter()
        .filter(|(_, role, _, _, _)| role == "tool")
        .map(|(_, _, content, _, _)| content.clone())
        .find(|c| c.contains("Credential stored as github_token"))
        .expect("the ask_user result row carries the stored credential's name");
    assert!(tool_turn.contains("{{credential:github_token}}"));
    assert!(!tool_turn.contains("ghs_secret"));
    // The answer is the call's result, so the transcript draws the tool the
    // agent ran rather than a user bubble.
    let calls: Vec<ChatToolCall> = rows
        .iter()
        .filter(|(_, role, _, tool_calls, _)| role == "assistant" && tool_calls.is_some())
        .flat_map(|(_, _, _, tool_calls, _)| {
            serde_json::from_str::<Vec<ChatToolCall>>(tool_calls.as_deref().unwrap_or("[]"))
                .unwrap_or_default()
        })
        .collect();
    assert!(
        calls.iter().any(|call| call.name == "ask_user"
            && call.status == ToolCallStatus::Finished
            && call.result.as_deref() == Some(tool_turn_body(&tool_turn))),
        "the answered question is a finished ask_user call: {calls:?}"
    );
}

/// What a `role="tool"` row holds past its call id: the result body.
fn tool_turn_body(row: &str) -> &str {
    row.split_once('\n').map(|(_, body)| body).unwrap_or(row)
}

#[tokio::test]
async fn test_auto_approve_still_suspends_on_ask_user() {
    // Auto-approve opens the command gate; it never answers for the user. A
    // question suspends the turn and is recorded as pending even with it on.
    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    let llm = llm_with_reasoning_tools(
        "Need more info.",
        vec![LlmToolCall {
            id: "tc5".to_string(),
            name: "ask_user".to_string(),
            arguments: serde_json::json!({
                "question": "Which database should I query?",
                "quick_replies": ["postgres"]
            }),
        }],
    );
    let harness = Harness::new(store.clone())
        .with_llm(llm)
        .with_reasoning(true)
        .with_auto_approve(true);
    let events: Vec<_> = harness
        .run_turn(&chat_id, "automate reports", "mock", "mock")
        .collect()
        .await;
    assert!(events.iter().any(
        |e| matches!(e, HarnessEvent::AskUser { question, .. } if question == "Which database should I query?")
    ));
    let pending = store
        .get_pending_ask(&chat_id)
        .unwrap()
        .expect("the question is recorded as pending");
    assert_eq!(pending.3, "Which database should I query?");
    // Nothing stands in for the user's answer, and the turn does not finish.
    let messages = store.list_chat_messages(&chat_id).unwrap();
    assert!(
        !messages
            .iter()
            .any(|(_, role, content, _, _)| role == "user" && content.contains("auto-approved")),
        "no synthetic answer is recorded: {messages:?}"
    );
    assert!(!events.iter().any(|e| matches!(e, HarnessEvent::Done)));

    // The user's answer resumes the same mission under the same setting.
    let llm2 = llm_with_reasoning_tools(
        "Got it, executing now.",
        vec![LlmToolCall {
            id: "tc6".to_string(),
            name: "execute".to_string(),
            arguments: serde_json::json!({}),
        }],
    );
    let harness2 = Harness::new(store.clone())
        .with_llm(llm2)
        .with_auto_approve(true);
    let events2: Vec<_> = harness2
        .resume_turn(&chat_id, "postgres", None, "mock", "mock")
        .collect()
        .await;
    assert!(events2
        .iter()
        .any(|e| matches!(e, HarnessEvent::ReasoningDone { .. })));
    assert!(store.get_pending_ask(&chat_id).unwrap().is_none());
}

/// The reasoning phase offers only its own planning tools, and an agent asked
/// to delegate work used to answer that it had no delegation tool at all. The
/// prompt must name the harness tools it executes with, `spawn_subagent`
/// included, and must not read as the whole of what the agent can do.
#[test]
fn reasoning_prompt_names_spawn_subagent_and_does_not_deny_delegation() {
    let prompt =
        super::prompts::build_reasoning_prompt(ThinkingMode::Planning, "split the task", &[]);
    assert!(
        prompt.contains("spawn_subagent"),
        "the reasoning prompt names the delegation tool: {prompt}"
    );
    assert!(
        prompt.contains("run_in_background"),
        "it says how a sub-agent is spawned: {prompt}"
    );
    assert!(
        prompt.contains("after execute"),
        "it places the delegation after execute: {prompt}"
    );
    let lower = prompt.to_lowercase();
    for denial in [
        "no delegation",
        "cannot delegate",
        "only reasoning tools",
        "do not have",
    ] {
        assert!(
            !lower.contains(denial),
            "the prompt denies a capability the agent has (`{denial}`): {prompt}"
        );
    }

    let execution = super::prompts::build_execution_prompt("split the task", &[]);
    assert!(
        execution.contains("spawn_subagent"),
        "the execution prompt names the delegation tool: {execution}"
    );
    assert!(
        execution.contains("ask_user") && execution.contains("quick_replies"),
        "the execution prompt says how to ask with options: {execution}"
    );
}

/// Records each command line the harness runs, so the approval tests assert
/// exactly what a decision executed.
struct RecordingRunner {
    runs: std::sync::Mutex<Vec<String>>,
}

impl RecordingRunner {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            runs: std::sync::Mutex::new(Vec::new()),
        })
    }

    fn lines(&self) -> Vec<String> {
        self.runs.lock().unwrap().clone()
    }
}

#[async_trait::async_trait]
impl crate::harness::CommandRunner for RecordingRunner {
    async fn run(&self, command: &str, args: &[String]) -> anyhow::Result<String> {
        let line = if args.is_empty() {
            command.to_string()
        } else {
            format!("{command} {}", args.join(" "))
        };
        self.runs.lock().unwrap().push(line.clone());
        Ok(format!("ran: {line}"))
    }
}

/// Drive a turn until its `run_command` call suspends on approval, returning
/// the store, chat id, recording runner and the events observed so far.
async fn turn_suspends_on_command() -> (Store, String, Arc<RecordingRunner>, Vec<HarnessEvent>) {
    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    let llm = llm_with_reasoning_tools(
        "",
        vec![LlmToolCall {
            id: "tc_cmd".to_string(),
            name: "run_command".to_string(),
            arguments: serde_json::json!({"command": "echo", "args": ["hi"]}),
        }],
    );
    let runner = RecordingRunner::new();
    let harness = Harness::new(store.clone())
        .with_llm(llm)
        .with_runner(runner.clone())
        .with_workspace_dir("/tmp/workspace")
        // These tests exercise the suspension mechanics; Requires review is
        // the mode where every command asks.
        .with_permission_mode(PermissionMode::AutoReview);
    let events: Vec<_> = harness
        .run_turn(&chat_id, "run echo hi", "mock", "mock")
        .collect()
        .await;
    (store, chat_id, runner, events)
}

/// A `run_command` call suspends before it runs: the harness emits a
/// `CommandProposed` with the candidate line and the cwd, persists the
/// proposal, and leaves the call running until a decision arrives.
#[tokio::test]
async fn test_command_suspends_before_it_runs() {
    let (store, chat_id, runner, events) = turn_suspends_on_command().await;
    let (id, candidates, cwd) = events
        .iter()
        .find_map(|e| match e {
            HarnessEvent::CommandProposed {
                id,
                candidates,
                cwd,
            } => Some((id.clone(), candidates.clone(), cwd.clone())),
            _ => None,
        })
        .expect("a command tool must suspend on a proposal");
    assert_eq!(id, "tc_cmd");
    assert_eq!(candidates, vec!["echo hi".to_string()]);
    assert_eq!(cwd, "/tmp/workspace");
    assert!(runner.lines().is_empty(), "nothing runs while suspended");
    assert!(store.get_pending_command(&chat_id).unwrap().is_some());
    assert_eq!(
        tool_call_records(&store, &chat_id)[0].status,
        ToolCallStatus::Running
    );
    assert!(!events.iter().any(|e| matches!(e, HarnessEvent::Done)));
}

/// Approving runs the chosen command text verbatim.
#[tokio::test]
async fn test_approve_runs_chosen_command() {
    let (store, chat_id, runner, _) = turn_suspends_on_command().await;
    let events: Vec<_> = Harness::new(store.clone())
        .with_runner(runner.clone())
        .resume_command(
            &chat_id,
            CommandDecision::Approve("echo hi".to_string()),
            "mock",
            "mock",
        )
        .collect()
        .await;
    assert_eq!(runner.lines(), vec!["echo hi".to_string()]);
    assert!(events.iter().any(
        |e| matches!(e, HarnessEvent::ToolCallFinished { id, result } if id == "tc_cmd" && result == "ran: echo hi")
    ));
    assert!(
        events.iter().any(|e| matches!(e, HarnessEvent::Done)),
        "the resumed turn finishes after the approved command runs"
    );
    assert!(store.get_pending_command(&chat_id).unwrap().is_none());
    let records = tool_call_records(&store, &chat_id);
    assert_eq!(records[0].status, ToolCallStatus::Finished);
    assert_eq!(records[0].result.as_deref(), Some("ran: echo hi"));

    // The result goes back to the model: the resumed turn does not end on the
    // command, it carries on and writes the reply the user asked for.
    let messages = store.list_chat_messages(&chat_id).unwrap();
    let tool_at = messages
        .iter()
        .position(|(_, role, content, _, _)| role == "tool" && content.contains("ran: echo hi"))
        .expect("the approved command's result is in the transcript");
    assert!(
        messages[tool_at + 1..]
            .iter()
            .any(|(_, role, content, _, _)| role == "assistant"
                && content.contains("I can help with that.")),
        "the model answers after reading the command's output: {messages:?}"
    );
}

/// Editing runs the edited text instead of the proposal.
#[tokio::test]
async fn test_edit_runs_edited_command() {
    let (store, chat_id, runner, _) = turn_suspends_on_command().await;
    let events: Vec<_> = Harness::new(store.clone())
        .with_runner(runner.clone())
        .resume_command(
            &chat_id,
            CommandDecision::Edit("echo edited".to_string()),
            "mock",
            "mock",
        )
        .collect()
        .await;
    assert_eq!(runner.lines(), vec!["echo edited".to_string()]);
    assert!(events.iter().any(
        |e| matches!(e, HarnessEvent::ToolCallFinished { id, result } if id == "tc_cmd" && result == "ran: echo edited")
    ));
}

/// Rejecting never runs the command; the tool call fails instead.
#[tokio::test]
async fn test_reject_errors() {
    let (store, chat_id, runner, _) = turn_suspends_on_command().await;
    let events: Vec<_> = Harness::new(store.clone())
        .with_runner(runner.clone())
        .resume_command(
            &chat_id,
            CommandDecision::Reject("too risky".to_string()),
            "mock",
            "mock",
        )
        .collect()
        .await;
    assert!(runner.lines().is_empty(), "a rejected command never runs");
    assert!(events.iter().any(
        |e| matches!(e, HarnessEvent::ToolCallError { id, message } if id == "tc_cmd" && message.contains("rejected by user: too risky"))
    ));
    assert!(
        events.iter().any(|e| matches!(e, HarnessEvent::Done)),
        "a rejected command still finishes the turn"
    );
    assert_eq!(
        tool_call_records(&store, &chat_id)[0].status,
        ToolCallStatus::Error
    );
    let tool_rows: Vec<String> = store
        .list_chat_messages(&chat_id)
        .unwrap()
        .into_iter()
        .filter(|(_, role, _, _, _)| role == "tool")
        .map(|(_, _, content, _, _)| content)
        .collect();
    assert!(
        tool_rows
            .iter()
            .any(|c| c.contains("rejected by user: too risky")),
        "the rejection is the result body: {tool_rows:?}"
    );
    assert!(
        tool_rows.iter().all(|c| !c.contains("ERROR:")),
        "the resumed path carries the status as data too: {tool_rows:?}"
    );
}

/// The execution phase streams assistant deltas into a single message row as
/// they arrive (so the renderer can show the reply progressively), and the
/// final content is the full concatenation.
#[tokio::test]
async fn test_execution_streams_assistant_deltas_into_one_message() {
    use crate::llm::CompletionResponse;
    use futures::Stream;
    use std::pin::Pin;

    struct SplitProvider;
    #[async_trait::async_trait]
    impl LlmProvider for SplitProvider {
        fn name(&self) -> &str {
            "split"
        }
        async fn complete(&self, _req: CompletionRequest) -> anyhow::Result<CompletionResponse> {
            Ok(CompletionResponse {
                content: "Hello world".to_string(),
                tool_calls: Vec::new(),
                usage: None,
            })
        }
        async fn complete_stream(
            &self,
            _req: CompletionRequest,
        ) -> anyhow::Result<Pin<Box<dyn Stream<Item = CompletionStreamEvent> + Send>>> {
            let events = vec![
                CompletionStreamEvent::AssistantDelta("Hello ".to_string()),
                CompletionStreamEvent::AssistantDelta("world".to_string()),
                CompletionStreamEvent::Done,
            ];
            Ok(Box::pin(futures::stream::iter(events)))
        }
    }

    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    let harness = Harness::new(store.clone()).with_llm(Arc::new(SplitProvider));
    let events: Vec<_> = harness
        .run_turn(&chat_id, "hi", "mock", "mock")
        .collect()
        .await;
    assert!(events
        .iter()
        .any(|e| matches!(e, HarnessEvent::AssistantDelta(d) if d == "Hello ")));
    assert!(events
        .iter()
        .any(|e| matches!(e, HarnessEvent::AssistantDelta(d) if d == "world")));

    let msgs = store.list_chat_messages(&chat_id).unwrap();
    let assistant = msgs.into_iter().find(|m| m.1 == "assistant").unwrap();
    assert_eq!(
        assistant.2, "Hello world",
        "deltas should be concatenated into one assistant message"
    );
}

/// A thinking model's chain of thought is stored with the assistant turn and
/// replayed on the next request. DeepSeek rejects the iteration after a
/// tool-call turn when that turn's `reasoning_content` is missing, so this is
/// the regression that bricks a whole conversation.
#[tokio::test]
async fn a_thinking_models_reasoning_is_stored_and_replayed() {
    use std::pin::Pin;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    use futures::Stream;

    struct ThinkingProvider {
        calls: AtomicUsize,
        second: Mutex<Option<CompletionRequest>>,
    }

    #[async_trait::async_trait]
    impl LlmProvider for ThinkingProvider {
        fn name(&self) -> &str {
            "deepseek"
        }

        async fn complete(&self, _req: CompletionRequest) -> anyhow::Result<CompletionResponse> {
            unreachable!("the harness streams")
        }

        async fn complete_stream(
            &self,
            req: CompletionRequest,
        ) -> anyhow::Result<Pin<Box<dyn Stream<Item = CompletionStreamEvent> + Send>>> {
            let call = self.calls.fetch_add(1, Ordering::SeqCst);
            let events = if call == 0 {
                vec![
                    CompletionStreamEvent::ReasoningDelta("I should read the file.".to_string()),
                    CompletionStreamEvent::AssistantDelta("Checking.".to_string()),
                    CompletionStreamEvent::ToolCalls(vec![LlmToolCall {
                        id: "call_1".to_string(),
                        name: "read_file".to_string(),
                        arguments: serde_json::json!({
                            "path": format!("{}/Cargo.toml", env!("CARGO_MANIFEST_DIR")),
                        }),
                    }]),
                    CompletionStreamEvent::Done,
                ]
            } else {
                *self.second.lock().unwrap() = Some(req);
                vec![
                    CompletionStreamEvent::ReasoningDelta("All clear.".to_string()),
                    CompletionStreamEvent::AssistantDelta("The file is clean.".to_string()),
                    CompletionStreamEvent::Done,
                ]
            };
            Ok(Box::pin(futures::stream::iter(events)))
        }
    }

    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    let provider = Arc::new(ThinkingProvider {
        calls: AtomicUsize::new(0),
        second: Mutex::new(None),
    });
    let harness = Harness::new(store.clone()).with_llm(provider.clone());

    let _: Vec<_> = harness
        .run_turn(&chat_id, "check the manifest", "deepseek", "deepseek-flash")
        .collect()
        .await;

    let reasoning = store.list_chat_message_reasoning(&chat_id).unwrap();
    assert!(
        reasoning
            .values()
            .any(|text| text == "I should read the file."),
        "the chain of thought is stored on the tool-call turn: {reasoning:?}"
    );
    assert!(
        reasoning.values().any(|text| text == "All clear."),
        "the answer's thinking is stored too: {reasoning:?}"
    );

    let second = provider
        .second
        .lock()
        .unwrap()
        .clone()
        .expect("the tool result drove a second request");
    let assistant = second
        .messages
        .iter()
        .find(|message| {
            message.role == Role::Assistant
                && message
                    .tool_calls
                    .as_ref()
                    .is_some_and(|calls| !calls.is_empty())
        })
        .expect("the tool-call turn is replayed");
    assert_eq!(
        assistant.reasoning_content.as_deref(),
        Some("I should read the file."),
        "the next request carries the thinking back to the provider"
    );
}

/// The token counts a provider reports are durable: each call's usage is folded
/// into the conversation's own row as it arrives, so a conversation that is
/// reopened later still knows what it spent. A chat whose provider reports
/// nothing keeps reporting nothing rather than a zero.
#[tokio::test]
async fn test_reported_usage_is_persisted_on_the_chat() {
    use crate::llm::CompletionResponse;
    use futures::Stream;
    use std::pin::Pin;

    struct ReportingProvider;
    #[async_trait::async_trait]
    impl LlmProvider for ReportingProvider {
        fn name(&self) -> &str {
            "reporting"
        }
        async fn complete(&self, _req: CompletionRequest) -> anyhow::Result<CompletionResponse> {
            Ok(CompletionResponse {
                content: String::new(),
                tool_calls: Vec::new(),
                usage: None,
            })
        }
        async fn complete_stream(
            &self,
            _req: CompletionRequest,
        ) -> anyhow::Result<Pin<Box<dyn Stream<Item = CompletionStreamEvent> + Send>>> {
            let events = vec![
                CompletionStreamEvent::AssistantDelta("hi".to_string()),
                CompletionStreamEvent::Usage(crate::llm::TokenUsage {
                    input: 1_200,
                    cached: Some(900),
                    output: 80,
                }),
                CompletionStreamEvent::Done,
            ];
            Ok(Box::pin(futures::stream::iter(events)))
        }
    }

    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    assert!(
        store.chat_usage(&chat_id).unwrap().is_none(),
        "a chat that reported nothing has no total"
    );

    let harness = Harness::new(store.clone()).with_llm(Arc::new(ReportingProvider));
    let _: Vec<_> = harness
        .run_turn(&chat_id, "hi", "mock", "mock")
        .collect()
        .await;

    let usage = store
        .chat_usage(&chat_id)
        .unwrap()
        .expect("the reported counts are on the chat");
    assert_eq!(usage.input, 1_200);
    assert_eq!(usage.cached, Some(900));
    assert_eq!(usage.output, 80);
    assert_eq!(usage.total(), 1_280);
}

/// Collect the persisted tool-call records from every row of a chat.
fn tool_call_records(store: &Store, chat_id: &str) -> Vec<ChatToolCall> {
    store
        .list_chat_messages(chat_id)
        .unwrap()
        .into_iter()
        .filter_map(|(_, _, _, tool_calls, _)| tool_calls)
        .flat_map(|json| serde_json::from_str::<Vec<ChatToolCall>>(&json).unwrap_or_default())
        .collect()
}

/// A started call is readable from the store while the turn is still running,
/// and the same row carries the outcome once it finishes.
#[tokio::test]
async fn test_tool_call_is_running_in_store_before_turn_ends() {
    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    let llm = llm_with_reasoning_tools(
        "",
        vec![LlmToolCall {
            id: "tc_live".to_string(),
            name: "credentials".to_string(),
            arguments: serde_json::json!({}),
        }],
    );
    let harness = Harness::new(store.clone()).with_llm(llm);
    let mut events = harness.run_turn(&chat_id, "list credentials", "mock", "mock");

    // Drive the turn only up to the start event: the call must already be
    // persisted as running, well before the turn ends.
    let mut saw_started = false;
    while let Some(event) = events.next().await {
        if matches!(event, HarnessEvent::ToolCallStarted { .. }) {
            saw_started = true;
            break;
        }
    }
    assert!(saw_started, "the turn should have started a tool call");

    let records = tool_call_records(&store, &chat_id);
    assert_eq!(records.len(), 1, "the started call is persisted");
    assert_eq!(records[0].id, "tc_live");
    assert_eq!(records[0].status, ToolCallStatus::Running);
    assert_eq!(records[0].result, None, "a running call has no result yet");

    // Finish the turn; the same row now carries the terminal state.
    let rest: Vec<_> = events.collect().await;
    assert!(rest.iter().any(|e| matches!(e, HarnessEvent::Done)));

    let records = tool_call_records(&store, &chat_id);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].status, ToolCallStatus::Finished);
    assert!(
        records[0].result.is_some(),
        "a finished call keeps its result"
    );
}

/// A call that fails is persisted with the error state and the message.
#[tokio::test]
async fn test_failed_tool_call_is_persisted_as_error() {
    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    let llm = llm_with_reasoning_tools(
        "",
        vec![LlmToolCall {
            id: "tc_bad".to_string(),
            name: "no_such_tool".to_string(),
            arguments: serde_json::json!({}),
        }],
    );
    let harness = Harness::new(store.clone()).with_llm(llm);
    let events: Vec<_> = harness
        .run_turn(&chat_id, "do the impossible", "mock", "mock")
        .collect()
        .await;
    assert!(events
        .iter()
        .any(|e| matches!(e, HarnessEvent::ToolCallError { .. })));

    let records = tool_call_records(&store, &chat_id);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].status, ToolCallStatus::Error);
    assert!(records[0]
        .result
        .as_deref()
        .unwrap_or_default()
        .contains("unknown tool"));
}

/// A failed result is a `role="tool"` row of `<call_id>\n<message>`, not a
/// status encoded as an `ERROR: ` prefix; the outcome is the call's
/// persisted `status`, which the renderer reads.
#[tokio::test]
async fn test_failed_tool_result_row_does_not_encode_status_as_text() {
    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    let llm = llm_with_reasoning_tools(
        "",
        vec![LlmToolCall {
            id: "tc_bad".to_string(),
            name: "no_such_tool".to_string(),
            arguments: serde_json::json!({}),
        }],
    );
    let harness = Harness::new(store.clone()).with_llm(llm);
    let _: Vec<_> = harness
        .run_turn(&chat_id, "do the impossible", "mock", "mock")
        .collect()
        .await;

    let tool_rows: Vec<String> = store
        .list_chat_messages(&chat_id)
        .unwrap()
        .into_iter()
        .filter(|(_, role, _, _, _)| role == "tool")
        .map(|(_, _, content, _, _)| content)
        .collect();
    assert_eq!(tool_rows.len(), 1, "one result row per failed call");
    assert!(
        tool_rows[0].starts_with("tc_bad\n"),
        "the result row names the call it belongs to"
    );
    assert!(
        !tool_rows[0].contains("ERROR:"),
        "the status must not travel as a text prefix: {tool_rows:?}"
    );
    assert_eq!(
        tool_call_records(&store, &chat_id)[0].status,
        ToolCallStatus::Error,
        "the outcome is on the call record the renderer reads"
    );
}

/// The persisted row stays `<call_id>\n<body>`, but the message the model
/// reads carries the outcome: a failed call is a `Role::Tool` message whose
/// `tool_status` is `Error`, so the model does not read a failure as an
/// ordinary result.
#[tokio::test]
async fn test_failed_tool_call_is_failed_in_the_llm_history() {
    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    let llm = llm_with_reasoning_tools(
        "",
        vec![LlmToolCall {
            id: "tc_bad".to_string(),
            name: "no_such_tool".to_string(),
            arguments: serde_json::json!({}),
        }],
    );
    let harness = Harness::new(store.clone()).with_llm(llm);
    let _: Vec<_> = harness
        .run_turn(&chat_id, "do the impossible", "mock", "mock")
        .collect()
        .await;

    let mission = MissionState {
        id: "mission-1".to_string(),
        chat_id: chat_id.clone(),
        goal: "do the impossible".to_string(),
        status: "running".to_string(),
        plan: None,
        workflow_id: None,
        reasoning_steps: Vec::new(),
        pending_ask: None,
    };
    let history = build_history(&store, &chat_id, &mission, &[], &[], ThinkingMode::Direct).await;
    let tool_message = history
        .iter()
        .find(|m| m.role == Role::Tool)
        .expect("a failed call leaves a tool message in the history");
    assert_eq!(tool_message.tool_call_id.as_deref(), Some("tc_bad"));
    assert_eq!(
        tool_message.tool_status,
        Some(ToolCallStatus::Error),
        "the model must be able to read the call as failed"
    );
    assert!(
        tool_message.content.contains("unknown tool"),
        "the result body is still what the model reads: {:?}",
        tool_message.content
    );
    assert!(
        !tool_message.content.starts_with("tc_bad"),
        "the call id belongs on tool_call_id, not in the content"
    );
}

/// A batch of calls that suspends on its first command keeps only the call it
/// stopped on: the ones after it never ran, and a history that promised their
/// results would be rejected by the provider outright.
#[tokio::test]
async fn test_a_suspended_batch_keeps_only_the_call_it_stopped_on() {
    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    let llm = llm_with_reasoning_tools(
        "",
        vec![
            LlmToolCall {
                id: "tc_cmd".to_string(),
                name: "run_command".to_string(),
                arguments: serde_json::json!({"command": "pwd"}),
            },
            LlmToolCall {
                id: "tc_status".to_string(),
                name: "git_status".to_string(),
                arguments: serde_json::json!({}),
            },
        ],
    );
    let harness = Harness::new(store.clone())
        .with_llm(llm)
        .with_permission_mode(PermissionMode::AutoReview);
    let events: Vec<_> = harness
        .run_turn(&chat_id, "where am I?", "mock", "mock")
        .collect()
        .await;

    assert!(events
        .iter()
        .any(|e| matches!(e, HarnessEvent::CommandProposed { id, .. } if id == "tc_cmd")));
    let records = tool_call_records(&store, &chat_id);
    assert_eq!(
        records.len(),
        1,
        "the call the turn never reached is not part of the message: {records:?}"
    );
    assert_eq!(records[0].id, "tc_cmd");
}

/// The history never promises a call without a result, even when an older row
/// says otherwise: the provider rejects that history, and one suspended batch
/// would otherwise poison every later turn in the conversation.
#[tokio::test]
async fn test_history_drops_a_planned_call_with_no_result() {
    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    let now = Utc::now().to_rfc3339();
    store
        .insert_chat_message(
            &uuid::Uuid::new_v4().to_string(),
            &chat_id,
            "user",
            "where am I?",
            None,
            &now,
        )
        .unwrap();
    let records = vec![
        ChatToolCall::planned(&LlmToolCall {
            id: "tc_cmd".to_string(),
            name: "run_command".to_string(),
            arguments: serde_json::json!({"command": "pwd"}),
        }),
        ChatToolCall::planned(&LlmToolCall {
            id: "tc_status".to_string(),
            name: "git_status".to_string(),
            arguments: serde_json::json!({}),
        }),
    ];
    store
        .insert_chat_message(
            "assistant-1",
            &chat_id,
            "assistant",
            "Working on it.",
            Some(&serde_json::to_string(&records).unwrap()),
            &now,
        )
        .unwrap();
    store
        .insert_chat_message("tool-1", &chat_id, "tool", "tc_cmd\ngoble", None, &now)
        .unwrap();

    let mission = MissionState {
        id: "mission-1".to_string(),
        chat_id: chat_id.clone(),
        goal: "where am I?".to_string(),
        status: "clarifying".to_string(),
        plan: None,
        workflow_id: None,
        reasoning_steps: Vec::new(),
        pending_ask: None,
    };
    let history = build_history(&store, &chat_id, &mission, &[], &[], ThinkingMode::Direct).await;
    let assistant = history
        .iter()
        .find(|m| m.role == Role::Assistant && m.tool_calls.is_some())
        .expect("the assistant message still carries the answered call");
    let calls = assistant.tool_calls.as_ref().unwrap();
    assert_eq!(calls.len(), 1, "only the answered call survives: {calls:?}");
    assert_eq!(calls[0].id, "tc_cmd");
    assert_eq!(
        history.iter().filter(|m| m.role == Role::Tool).count(),
        1,
        "the result row for the dropped call is gone with it"
    );
}

/// A `tool_calls` row written by an older build carries only
/// `id`/`name`/`arguments`; the new fields must default rather than fail.
#[test]
fn test_tool_call_row_from_older_build_still_parses() {
    let old = r#"[{"id":"call_1","name":"ls","arguments":{"path":"/tmp"}}]"#;
    let records: Vec<ChatToolCall> = serde_json::from_str(old).expect("old row must parse");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].name, "ls");
    assert_eq!(records[0].status, ToolCallStatus::Pending);
    assert_eq!(records[0].result, None);
}

/// A provider that asks for the same call every time and records the requests
/// it was given, so a test can read what the stuck turn was told.
#[derive(Clone)]
struct RepeatingProvider {
    name: String,
    seen: Arc<std::sync::Mutex<Vec<Vec<crate::llm::Message>>>>,
}

#[async_trait::async_trait]
impl LlmProvider for RepeatingProvider {
    fn name(&self) -> &str {
        &self.name
    }

    async fn complete(&self, _req: CompletionRequest) -> anyhow::Result<CompletionResponse> {
        Ok(CompletionResponse {
            content: "trying again".to_string(),
            tool_calls: vec![LlmToolCall {
                id: "tc_same".to_string(),
                name: "bash".to_string(),
                arguments: serde_json::json!({"command": "ls"}),
            }],
            usage: None,
        })
    }

    async fn complete_stream(
        &self,
        req: CompletionRequest,
    ) -> anyhow::Result<std::pin::Pin<Box<dyn futures::Stream<Item = CompletionStreamEvent> + Send>>>
    {
        self.seen.lock().unwrap().push(req.messages.clone());
        let events = vec![
            CompletionStreamEvent::AssistantDelta("trying again".to_string()),
            CompletionStreamEvent::ToolCalls(vec![LlmToolCall {
                id: "tc_same".to_string(),
                name: "bash".to_string(),
                arguments: serde_json::json!({"command": "ls"}),
            }]),
            CompletionStreamEvent::Done,
        ];
        Ok(Box::pin(futures::stream::iter(events)))
    }
}

/// A model that keeps asking for the same unknown `bash` call is stopped after
/// a few rounds with a reason the user can read, instead of running into the
/// execution-iteration cap ("too many execution iterations") with no
/// explanation.
#[tokio::test]
async fn a_model_stuck_on_one_tool_call_is_stopped_with_a_readable_error() {
    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let llm = Arc::new(RepeatingProvider {
        name: "repeating".to_string(),
        seen: Arc::clone(&seen),
    });
    let harness = Harness::new(store.clone())
        .with_llm(llm)
        .with_reasoning(false);

    let events: Vec<_> = harness
        .run_turn(&chat_id, "check the folder", "mock", "mock")
        .collect()
        .await;

    let stopped = events.iter().find_map(|event| match event {
        HarnessEvent::Error(message) if message.contains("repeated the same tool call") => {
            Some(message.clone())
        }
        _ => None,
    });
    let stopped = stopped.expect("the turn ends with the stationarity error");
    assert!(stopped.contains("bash"), "{stopped}");
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, HarnessEvent::Error(message) if message.contains("too many execution iterations"))),
        "the stationarity guard stops the turn before the iteration cap"
    );

    // The reminder reaches the model before the stop: one of the requests
    // carries the nudge.
    let nudged = seen.lock().unwrap().iter().any(|messages| {
        messages
            .iter()
            .any(|message| message.content.contains("appear to be stuck"))
    });
    assert!(nudged, "a stuck turn is reminded before it is stopped");

    // The stuck call ran a bounded number of times, not the whole budget.
    let records = tool_call_records(&store, &chat_id);
    assert!(
        records.len() < 4,
        "the same call is not replayed to the iteration cap, got {} records",
        records.len()
    );
}

/// A stored assistant row that carries neither text nor calls is not sent back
/// to the provider: the request shape would be rejected outright ("content or
/// tool_calls must be set"), which is what failed a real conversation.
#[tokio::test]
async fn an_empty_assistant_row_is_not_sent_back() {
    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    let now = Utc::now().to_rfc3339();
    store
        .insert_chat_message(
            &uuid::Uuid::new_v4().to_string(),
            &chat_id,
            "user",
            "hello",
            None,
            &now,
        )
        .unwrap();
    store
        .insert_chat_message(
            &uuid::Uuid::new_v4().to_string(),
            &chat_id,
            "assistant",
            "",
            None,
            &now,
        )
        .unwrap();
    store
        .insert_chat_message(
            &uuid::Uuid::new_v4().to_string(),
            &chat_id,
            "assistant",
            "hi",
            None,
            &now,
        )
        .unwrap();

    let mission = MissionState {
        id: "mission-1".to_string(),
        chat_id: chat_id.clone(),
        goal: "hello".to_string(),
        status: "running".to_string(),
        plan: None,
        workflow_id: None,
        reasoning_steps: Vec::new(),
        pending_ask: None,
    };
    let history = build_history(&store, &chat_id, &mission, &[], &[], ThinkingMode::Direct).await;

    assert!(
        !history.iter().any(|message| {
            (message.role == Role::Assistant)
                && message.content.trim().is_empty()
                && message.tool_calls.as_ref().is_none_or(Vec::is_empty)
        }),
        "an assistant row with no text and no calls never reaches the provider: {history:?}"
    );
    assert!(
        history.iter().any(|message| message.content == "hi"),
        "the reply that has text is kept"
    );
}

/// The summary the caps below return, as the compaction prompt's JSON.
const CAP_SUMMARY: &str = r#"{"session_id":"c","summary":"The earlier turns.","facts":[],"decisions":[],"goals_completed":[],"new_goals":[],"milestones_completed":[],"next_steps":[],"message_count":2}"#;

/// A provider for the body cap: the summariser's plain call gets a summary,
/// every streamed request is kept so a test can read what was sent, and the
/// first `refusals` streamed calls fail the way the endpoint refused the real
/// conversation — 413 with openresty's own page.
struct CapProvider {
    refusals: std::sync::Mutex<usize>,
    seen: std::sync::Mutex<Vec<Vec<Message>>>,
    calls: std::sync::atomic::AtomicUsize,
}

impl CapProvider {
    fn new(refusals: usize) -> Self {
        Self {
            refusals: std::sync::Mutex::new(refusals),
            seen: std::sync::Mutex::new(Vec::new()),
            calls: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    fn stream_calls(&self) -> usize {
        self.calls.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn requests(&self) -> Vec<Vec<Message>> {
        self.seen.lock().unwrap().clone()
    }
}

#[async_trait::async_trait]
impl LlmProvider for CapProvider {
    fn name(&self) -> &str {
        "cap"
    }

    async fn complete(&self, _request: CompletionRequest) -> anyhow::Result<CompletionResponse> {
        Ok(CompletionResponse::new(CAP_SUMMARY, Vec::new()))
    }

    async fn complete_stream(
        &self,
        request: CompletionRequest,
    ) -> anyhow::Result<Pin<Box<dyn Stream<Item = CompletionStreamEvent> + Send>>> {
        self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.seen.lock().unwrap().push(request.messages.clone());
        let mut refusals = self.refusals.lock().unwrap();
        if *refusals > 0 {
            *refusals -= 1;
            anyhow::bail!(
                "LLM request failed: 413 Request Entity Too Large <html>\n<head><title>413 Request Entity Too Large</title></head>\n<body><center><h1>413 Request Entity Too Large</h1></center>\n<hr><center>openresty</center></body>\n</html>"
            );
        }
        drop(refusals);
        Ok(Box::pin(futures::stream::iter(vec![
            CompletionStreamEvent::AssistantDelta("The answer.".to_string()),
            CompletionStreamEvent::Done,
        ])))
    }
}

/// Two turns before the prompt, together well past the request cap while the
/// token count stays low: the shape a conversation with a couple of large tool
/// results has.
fn seed_turns_before_the_prompt(store: &Store, chat_id: &str) {
    let now = Utc::now().to_rfc3339();
    let big = "x".repeat(500_000);
    for (role, content) in [
        ("user", "the first goal".to_string()),
        ("assistant", big.clone()),
        ("user", format!("an older prompt {big}")),
    ] {
        store
            .insert_chat_message(
                &uuid::Uuid::new_v4().to_string(),
                chat_id,
                role,
                &content,
                None,
                &now,
            )
            .unwrap();
    }
}

/// The request a turn sends has a body cap of its own, below the token window
/// the compaction trigger watches: the provider refuses the whole request with
/// 413 long before its tokens fill the window. The body is measured before it
/// is sent, and the following request carries the summary instead of the oldest
/// rows.
#[tokio::test]
async fn a_request_over_the_body_cap_is_compacted_before_it_is_sent() {
    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    seed_turns_before_the_prompt(&store, &chat_id);

    let provider = Arc::new(CapProvider::new(0));
    let harness = Harness::new(store.clone()).with_llm(provider.clone());
    let events: Vec<_> = harness
        .run_turn(&chat_id, "the current prompt", "mock", "mock")
        .collect()
        .await;

    assert!(
        events.iter().any(|event| matches!(
            event,
            HarnessEvent::ContextCompaction { phase, .. } if phase == "completed"
        )),
        "the body's size compacted the conversation: {events:?}"
    );
    let requests = provider.requests();
    assert_eq!(requests.len(), 1, "one request, sent after the compaction");
    let messages = &requests[0];
    // The harness's own prompt comes first, then the summary of the turns the
    // compaction replaced; both stand in front of what the conversation still
    // carries.
    let summary_at = messages
        .iter()
        .position(|message| message.content.contains("The earlier turns."))
        .unwrap_or_else(|| panic!("the request carries the summary: {messages:?}"));
    assert!(
        messages[..summary_at]
            .iter()
            .all(|message| message.role == Role::System),
        "the summary stands in front of the turns: {messages:?}"
    );
    assert!(messages.iter().any(|m| m.content == "the current prompt"));
    assert!(
        !messages
            .iter()
            .any(|m| m.content.contains("the first goal")),
        "the oldest rows left the request: {messages:?}"
    );

    // The transcript keeps every row and says what happened, in place.
    let rows = store.list_chat_messages(&chat_id).unwrap();
    let notice = rows
        .iter()
        .find(|(_, role, ..)| role == "notice")
        .expect("the compaction leaves its notice row");
    assert!(
        notice.2.contains("Context compacted:") && notice.2.contains("against the 900 KB cap"),
        "the notice names the cap it passed and its outcome: {:?}",
        notice.2
    );
}

/// A provider that refuses by size once is recovered from: the conversation is
/// compacted, the request rebuilt from the shortened history, and sent again
/// exactly once. The turn finishes, and the transcript carries the notice.
#[tokio::test]
async fn a_refused_body_is_compacted_and_the_request_retried_once() {
    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    let now = Utc::now().to_rfc3339();
    for (role, content) in [("user", "the first goal"), ("assistant", "the first reply")] {
        store
            .insert_chat_message(
                &uuid::Uuid::new_v4().to_string(),
                &chat_id,
                role,
                content,
                None,
                &now,
            )
            .unwrap();
    }

    let provider = Arc::new(CapProvider::new(1));
    let harness = Harness::new(store.clone()).with_llm(provider.clone());
    let events: Vec<_> = harness
        .run_turn(&chat_id, "the current prompt", "mock", "mock")
        .collect()
        .await;

    assert!(
        events
            .iter()
            .any(|event| matches!(event, HarnessEvent::Done)),
        "the retried turn finishes: {events:?}"
    );
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, HarnessEvent::Error(_))),
        "the refusal is recovered from, not reported: {events:?}"
    );
    assert_eq!(
        provider.stream_calls(),
        2,
        "the request is sent again exactly once"
    );
    let requests = provider.requests();
    let retry = requests.last().expect("the retry is recorded");
    let summary_at = retry
        .iter()
        .position(|message| message.content.contains("The earlier turns."))
        .unwrap_or_else(|| panic!("the retry carries the summary: {retry:?}"));
    assert!(
        retry[..summary_at]
            .iter()
            .all(|message| message.role == Role::System),
        "the retry stands its summary in front of the turns: {retry:?}"
    );
    assert!(
        !retry.iter().any(|m| m.content == "the first goal"),
        "the retry carries the shortened history: {retry:?}"
    );

    let rows = store.list_chat_messages(&chat_id).unwrap();
    assert!(
        rows.iter().any(
            |(_, role, content, ..)| role == "notice" && content.contains("Context compacted:")
        ),
        "the transcript says what happened: {rows:?}"
    );
}

/// A provider that refuses twice is not retried in a loop: the turn ends with
/// that one error, as it did before the recovery existed.
#[tokio::test]
async fn a_second_refusal_ends_the_turn_without_looping() {
    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    let now = Utc::now().to_rfc3339();
    for (role, content) in [("user", "the first goal"), ("assistant", "the first reply")] {
        store
            .insert_chat_message(
                &uuid::Uuid::new_v4().to_string(),
                &chat_id,
                role,
                content,
                None,
                &now,
            )
            .unwrap();
    }

    let provider = Arc::new(CapProvider::new(usize::MAX));
    let harness = Harness::new(store.clone()).with_llm(provider.clone());
    let events: Vec<_> = harness
        .run_turn(&chat_id, "the current prompt", "mock", "mock")
        .collect()
        .await;

    let errors: Vec<&String> = events
        .iter()
        .filter_map(|event| match event {
            HarnessEvent::Error(message) => Some(message),
            _ => None,
        })
        .collect();
    assert_eq!(
        errors.len(),
        1,
        "the turn fails once, with one error: {events:?}"
    );
    assert!(errors[0].contains("413"), "{:?}", errors[0]);
    assert_eq!(
        provider.stream_calls(),
        2,
        "the request is retried exactly once, never in a loop"
    );
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, HarnessEvent::Done)),
        "the turn does not finish on a refused body"
    );
    let rows = store.list_chat_messages(&chat_id).unwrap();
    let notices = rows.iter().filter(|(_, role, ..)| role == "notice").count();
    assert_eq!(notices, 1, "one compaction attempt, not one per retry");
}

/// IV: Plugins → Agent Loop bounds a step made of independent calls. Three
/// `update_plan` calls with a cap of two run as one two-call chunk and then the
/// third, and every result still lands in the model's call order.
#[tokio::test]
async fn parallel_tool_calls_run_in_bounded_chunks_and_finish_in_order() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct BatchProvider {
        calls: AtomicUsize,
    }

    #[async_trait::async_trait]
    impl LlmProvider for BatchProvider {
        fn name(&self) -> &str {
            "batch"
        }

        async fn complete(&self, _req: CompletionRequest) -> anyhow::Result<CompletionResponse> {
            unreachable!("the harness streams")
        }

        async fn complete_stream(
            &self,
            _req: CompletionRequest,
        ) -> anyhow::Result<Pin<Box<dyn Stream<Item = CompletionStreamEvent> + Send>>> {
            let call = self.calls.fetch_add(1, Ordering::SeqCst);
            let events = if call == 0 {
                vec![CompletionStreamEvent::ToolCalls(
                    (1..=3)
                        .map(|n| LlmToolCall {
                            id: format!("plan-{n}"),
                            name: "update_plan".to_string(),
                            arguments: serde_json::json!({
                                "plan": [{ "step": format!("step {n}"), "status": "pending" }]
                            }),
                        })
                        .collect(),
                )]
            } else {
                vec![
                    CompletionStreamEvent::AssistantDelta("done".to_string()),
                    CompletionStreamEvent::Done,
                ]
            };
            Ok(Box::pin(futures::stream::iter(events)))
        }
    }

    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    let provider = Arc::new(BatchProvider {
        calls: AtomicUsize::new(0),
    });
    let harness = Harness::new(store)
        .with_llm(provider)
        .with_parallel_tool_calls(2);
    let events: Vec<_> = harness
        .run_turn(&chat_id, "make a plan", "mock", "mock")
        .collect()
        .await;

    let mut order: Vec<String> = Vec::new();
    for event in &events {
        match event {
            HarnessEvent::ToolCallStarted { id, .. } => order.push(format!("start {id}")),
            HarnessEvent::ToolCallFinished { id, .. } => order.push(format!("finish {id}")),
            HarnessEvent::ToolCallError { id, message } => {
                panic!("{id} failed: {message}")
            }
            _ => {}
        }
    }
    assert_eq!(
        order,
        [
            "start plan-1",
            "start plan-2",
            "finish plan-1",
            "finish plan-2",
            "start plan-3",
            "finish plan-3",
        ],
        "the cap bounds the in-flight chunk and results keep call order"
    );
}
