use super::*;
use crate::harness::*;
use crate::llm::{CompletionRequest, CompletionStreamEvent, LlmProvider, MockProvider};

use futures::StreamExt;
use std::pin::Pin;

#[tokio::test]
async fn test_harness_run_command_mock() {
    let (_store, chat_id, harness) = harness_with_tool(
        "run_command",
        serde_json::json!({
            "command": "echo",
            "args": ["hi"]
        }),
    );
    // The immediate path is the auto-approved one; approval suspension is
    // covered by the harness approval tests.
    let harness = harness.with_auto_approve(true);
    let events: Vec<_> = harness
        .run_turn(&chat_id, "run echo hi", "mock", "mock")
        .collect()
        .await;
    let finished = events.iter().any(|e| matches!(e, HarnessEvent::ToolCallFinished { result, .. } if result.contains("mock ran")));
    assert!(finished);
}

#[tokio::test]
async fn test_harness_unknown_command() {
    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    let llm = Arc::new(MockProvider::new(
        "mock",
        CompletionResponse {
            content: "ok".to_string(),
            tool_calls: vec![LlmToolCall {
                id: "tc3".to_string(),
                name: "not_a_tool".to_string(),
                arguments: serde_json::json!({}),
            }],
            usage: None,
        },
    ));
    let harness = Harness::new(store).with_llm(llm);
    let events: Vec<_> = harness
        .run_turn(&chat_id, "do it", "mock", "mock")
        .collect()
        .await;
    assert!(events
        .iter()
        .any(|e| matches!(e, HarnessEvent::ToolCallError { .. })));
}

/// A provider that answers main turns and Auto reviews from one ordered queue:
/// each request takes the next response. It also records every request, so a
/// test can prove the reviewer was called with the same provider/model.
struct ScriptedProvider {
    responses: std::sync::Mutex<std::collections::VecDeque<CompletionResponse>>,
    requests: std::sync::Mutex<Vec<CompletionRequest>>,
}

impl ScriptedProvider {
    fn new(responses: Vec<CompletionResponse>) -> Arc<Self> {
        Arc::new(Self {
            responses: std::sync::Mutex::new(responses.into()),
            requests: std::sync::Mutex::new(Vec::new()),
        })
    }

    fn next(&self, request: CompletionRequest) -> CompletionResponse {
        self.requests.lock().unwrap().push(request);
        self.responses
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| CompletionResponse::new("done", Vec::new()))
    }
}

#[async_trait::async_trait]
impl LlmProvider for ScriptedProvider {
    fn name(&self) -> &str {
        "scripted"
    }

    async fn complete(&self, request: CompletionRequest) -> anyhow::Result<CompletionResponse> {
        Ok(self.next(request))
    }

    async fn complete_stream(
        &self,
        request: CompletionRequest,
    ) -> anyhow::Result<Pin<Box<dyn futures::Stream<Item = CompletionStreamEvent> + Send>>> {
        let response = self.next(request);
        let events = vec![
            CompletionStreamEvent::AssistantDelta(response.content.clone()),
            CompletionStreamEvent::ToolCalls(response.tool_calls.clone()),
            CompletionStreamEvent::Done,
        ];
        Ok(Box::pin(futures::stream::iter(events)))
    }
}

fn tool_response(command: &str) -> CompletionResponse {
    CompletionResponse::new(
        "",
        vec![LlmToolCall {
            id: "tc1".to_string(),
            name: "run_command".to_string(),
            arguments: serde_json::json!({ "command": command }),
        }],
    )
}

fn review_response(decision: &str) -> CompletionResponse {
    CompletionResponse::new(format!("{{\"decision\":\"{decision}\"}}"), Vec::new())
}

async fn run_command_in_mode(
    _command: &str,
    mode: PermissionMode,
    llm: Arc<dyn LlmProvider>,
) -> Vec<HarnessEvent> {
    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    let harness = Harness::new(store)
        .with_llm(llm)
        .with_runner(Arc::new(MockCommandRunner))
        .with_permission_mode(mode);
    harness
        .run_turn(&chat_id, "run it", "mock", "mock")
        .collect()
        .await
}

#[tokio::test]
async fn default_runs_ordinary_commands_without_an_approval_card() {
    let events = run_command_in_mode(
        "cargo test",
        PermissionMode::Manual,
        Arc::new(MockProvider::new("mock", tool_response("cargo test"))),
    )
    .await;
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, HarnessEvent::CommandProposed { .. })),
        "Default only asks for sensitive commands: {events:?}"
    );
    assert!(events.iter().any(
        |event| matches!(event, HarnessEvent::ToolCallFinished { result, .. } if result.contains("cargo"))
    ));
}

#[tokio::test]
async fn default_asks_before_a_sensitive_or_external_command() {
    for command in ["git push origin main", "curl https://example.com"] {
        let events = run_command_in_mode(
            command,
            PermissionMode::Manual,
            Arc::new(MockProvider::new("mock", tool_response(command))),
        )
        .await;
        assert!(
            events
                .iter()
                .any(|event| matches!(event, HarnessEvent::CommandProposed { .. })),
            "Default must ask for `{command}`: {events:?}"
        );
    }
}

#[tokio::test]
async fn full_access_runs_sensitive_commands_without_suspension() {
    let events = run_command_in_mode(
        "git push origin main",
        PermissionMode::AlwaysApprove,
        Arc::new(MockProvider::new(
            "mock",
            tool_response("git push origin main"),
        )),
    )
    .await;
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, HarnessEvent::CommandProposed { .. })),
        "Full access never suspends: {events:?}"
    );
    assert!(events
        .iter()
        .any(|event| matches!(event, HarnessEvent::ToolCallFinished { .. })));
}

#[tokio::test]
async fn sensitive_commands_carry_the_auto_approved_flag_only_when_auto_run() {
    // Full access is auto approval: a sensitive command runs and is flagged.
    let events = run_command_in_mode(
        "git push origin main",
        PermissionMode::AlwaysApprove,
        Arc::new(MockProvider::new(
            "mock",
            tool_response("git push origin main"),
        )),
    )
    .await;
    assert!(
        events.iter().any(|event| matches!(
            event,
            HarnessEvent::ToolCallStarted {
                auto_approved_sensitive: true,
                ..
            }
        )),
        "a sensitive command auto-run under full access is flagged: {events:?}"
    );

    // An ordinary command under the same auto approval is not sensitive.
    let events = run_command_in_mode(
        "cargo test",
        PermissionMode::AlwaysApprove,
        Arc::new(MockProvider::new("mock", tool_response("cargo test"))),
    )
    .await;
    assert!(
        events.iter().any(|event| matches!(
            event,
            HarnessEvent::ToolCallStarted {
                auto_approved_sensitive: false,
                ..
            }
        )),
        "an ordinary command never carries the shield flag: {events:?}"
    );

    // Default mode asks before a sensitive command, so it is not auto-run.
    let events = run_command_in_mode(
        "git push origin main",
        PermissionMode::Manual,
        Arc::new(MockProvider::new(
            "mock",
            tool_response("git push origin main"),
        )),
    )
    .await;
    assert!(
        events
            .iter()
            .any(|event| matches!(event, HarnessEvent::CommandProposed { .. })),
        "the sensitive command waits for the user: {events:?}"
    );
    assert!(
        events.iter().all(|event| !matches!(
            event,
            HarnessEvent::ToolCallStarted {
                auto_approved_sensitive: true,
                ..
            }
        )),
        "a command waiting on the user is not auto-approved: {events:?}"
    );

    // Auto (Plan) mode's reviewer allowed a sensitive command: it auto-ran.
    let provider = ScriptedProvider::new(vec![
        tool_response("git push origin main"),
        review_response("allow"),
        CompletionResponse::new("pushed", Vec::new()),
    ]);
    let events = run_command_in_mode("git push origin main", PermissionMode::Plan, provider).await;
    assert!(
        events.iter().any(|event| matches!(
            event,
            HarnessEvent::ToolCallStarted {
                auto_approved_sensitive: true,
                ..
            }
        )),
        "a sensitive command the Auto reviewer allowed is flagged: {events:?}"
    );
}

#[tokio::test]
async fn requires_review_asks_before_every_command_even_an_ordinary_one() {
    let events = run_command_in_mode(
        "cargo test",
        PermissionMode::AutoReview,
        Arc::new(MockProvider::new("mock", tool_response("cargo test"))),
    )
    .await;
    assert!(
        events
            .iter()
            .any(|event| matches!(event, HarnessEvent::CommandProposed { .. })),
        "Requires review asks for every command: {events:?}"
    );
}

#[tokio::test]
async fn auto_lets_the_same_model_reviewer_allow_or_surface_a_command() {
    // Allowed: the reviewer answers allow, the command runs, the final answer
    // comes from the main loop.
    let provider = ScriptedProvider::new(vec![
        tool_response("git push origin main"),
        review_response("allow"),
        CompletionResponse::new("pushed", Vec::new()),
    ]);
    let events = run_command_in_mode(
        "git push origin main",
        PermissionMode::Plan,
        provider.clone(),
    )
    .await;
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, HarnessEvent::CommandProposed { .. })),
        "an allowed command does not ask: {events:?}"
    );
    assert!(events
        .iter()
        .any(|event| matches!(event, HarnessEvent::ToolCallFinished { .. })));
    let requests = provider.requests.lock().unwrap();
    assert!(
        requests.iter().any(|request| request
            .messages
            .iter()
            .any(|message| message.content.contains("Auto approval reviewer"))),
        "the same model received the reviewer prompt: {requests:?}"
    );

    // Denied: the reviewer refuses and the command surfaces to the user as an
    // approval card instead of running.
    let provider = ScriptedProvider::new(vec![
        tool_response("git push origin main"),
        review_response("deny"),
    ]);
    let events = run_command_in_mode("git push origin main", PermissionMode::Plan, provider).await;
    assert!(
        events
            .iter()
            .any(|event| matches!(event, HarnessEvent::CommandProposed { .. })),
        "a refused command goes to the user: {events:?}"
    );
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, HarnessEvent::ToolCallFinished { .. })),
        "the refused command did not run: {events:?}"
    );
}

/// Read-only inspection commands are classified as such: pipelines and shell
/// wrappers of inspection commands stay safe, output redirection or a mutation
/// does not, and their exit 1 ("no match"/"differences") is an answer rather
/// than a failed tool call.
#[test]
fn read_only_commands_are_classified_and_exit_one_is_an_answer() {
    for command in [
        "grep -rn missing src",
        "rg needle .",
        "git status",
        "git diff --stat",
        "git diff --stat | head -20",
        "ls -la && cat NOTES.md",
        "sh -c 'rg needle src'",
        "sed -n '1,20p' NOTES.md",
        "find src -type f -name '*.rs'",
    ] {
        assert!(
            command_is_read_only(command),
            "{command:?} only reads or inspects"
        );
        assert!(
            !command_is_sensitive_or_external(command),
            "a read-only pipeline needs no approval: {command:?}"
        );
    }
    for command in [
        "rm -rf /tmp/x",
        "git push origin main",
        "grep needle src > out.txt",
        "echo hi && rm x",
        "sh -c 'rm -rf /tmp/x'",
        "find src -delete",
        "sed -i 's/a/b/' file.txt",
    ] {
        assert!(
            !command_is_read_only(command),
            "{command:?} mutates or is not an inspection command"
        );
    }
    assert!(read_only_exit_is_success("rg needle src", Some(1)));
    assert!(read_only_exit_is_success("git diff --exit-code", Some(1)));
    assert!(!read_only_exit_is_success("rg needle src", Some(2)));
    assert!(!read_only_exit_is_success("rm -rf /tmp/x", Some(1)));
}
