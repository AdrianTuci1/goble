use crate::harness::ToolCallStatus;

use super::*;

use futures::StreamExt;

use crate::llm::openai::{
    flush_tool_call_buffer, into_openai_messages, OpenAiStreamChunk, OpenAiStreamFunctionCall,
    OpenAiStreamToolCall,
};

/// A prompt set on the builder survives the history appended after it. The
/// reasoning and execution loops both name a system prompt and then the turns;
/// a history that replaced the list dropped the prompt from every request.
#[test]
fn a_system_prompt_stays_in_front_of_the_history() {
    let request = CompletionRequest::new("provider", "model")
        .with_system("be brief")
        .with_messages(vec![Message {
            role: Role::User,
            content: "hello".to_string(),
            tool_calls: None,
            tool_call_id: None,
            tool_status: None,
            reasoning_content: None,
            images: Vec::new(),
        }]);
    assert_eq!(request.messages.len(), 2);
    assert_eq!(request.messages[0].role, Role::System);
    assert_eq!(request.messages[0].content, "be brief");
    assert_eq!(request.messages[1].role, Role::User);
}

#[tokio::test]
async fn test_mock_provider() {
    let provider = MockProvider::new(
        "mock",
        CompletionResponse {
            content: "hello".to_string(),
            tool_calls: Vec::new(),
            usage: None,
        },
    );
    let result = provider
        .complete(CompletionRequest::new("mock", "m"))
        .await
        .unwrap();
    assert_eq!(result.content, "hello");
}

#[tokio::test]
async fn test_mock_provider_stream() {
    let provider = MockProvider::new(
        "mock",
        CompletionResponse {
            content: "hello".to_string(),
            tool_calls: Vec::new(),
            usage: None,
        },
    );
    let mut stream = provider
        .complete_stream(CompletionRequest::new("mock", "m"))
        .await
        .unwrap();
    let mut out = String::new();
    while let Some(event) = stream.next().await {
        match event {
            CompletionStreamEvent::AssistantDelta(delta) => out.push_str(&delta),
            CompletionStreamEvent::Done => break,
            _ => {}
        }
    }
    assert_eq!(out, "hello");
}

#[tokio::test]
async fn test_mock_provider_tool_calls() {
    let provider = MockProvider::new(
        "mock",
        CompletionResponse {
            content: "done".to_string(),
            tool_calls: vec![LlmToolCall {
                id: "c1".to_string(),
                name: "create_agent".to_string(),
                arguments: serde_json::json!({"name": "a"}),
            }],
            usage: None,
        },
    );
    let result = provider
        .complete(CompletionRequest::new("mock", "m"))
        .await
        .unwrap();
    assert_eq!(result.tool_calls.len(), 1);
    assert_eq!(result.tool_calls[0].name, "create_agent");
}

#[test]
fn test_request_builder() {
    let request = CompletionRequest::new("openai", "gpt-4o-mini")
        .with_system("sys")
        .with_user("hi")
        .with_tool(ToolDefinition {
            name: "x".to_string(),
            description: "y".to_string(),
            parameters: serde_json::json!({}),
        });
    assert_eq!(request.messages.len(), 2);
    assert_eq!(request.tools.len(), 1);
}

/// A short auxiliary call (a conversation title, say) bounds its own output and
/// sets its own temperature; a conversational request leaves the cap unset so
/// the endpoint's own default applies.
#[test]
fn an_auxiliary_request_carries_its_own_token_cap() {
    let request = CompletionRequest::new("openai", "gpt-4o-mini")
        .with_temperature(Some(0.2))
        .with_max_tokens(48);
    assert_eq!(request.max_tokens, Some(48));
    assert_eq!(request.temperature, Some(0.2));
    let turn = CompletionRequest::new("openai", "gpt-4o-mini");
    assert_eq!(turn.max_tokens, None, "a turn keeps the endpoint's default");
}

#[test]
fn test_stream_chunk_deserialization() {
    let json = serde_json::json!({
        "choices": [{"delta": {"content": "hi"}, "finish_reason": null}]
    });
    let chunk: OpenAiStreamChunk = serde_json::from_value(json).unwrap();
    assert_eq!(chunk.choices[0].delta.content, Some("hi".to_string()));
}

#[test]
fn test_parse_sse_lines() {
    let raw = r#"data: {"choices":[{"delta":{"content":"hello "}}]}

data: {"choices":[{"delta":{"content":"world"}}]}

data: [DONE]

"#;
    let mut contents = Vec::new();
    for line in raw.lines() {
        if line.starts_with("data: ") {
            let data = &line[6..];
            if data == "[DONE]" {
                break;
            }
            let chunk: OpenAiStreamChunk = serde_json::from_str(data).unwrap();
            if let Some(c) = chunk.choices.get(0).and_then(|c| c.delta.content.clone()) {
                contents.push(c);
            }
        }
    }
    assert_eq!(contents, vec!["hello ".to_string(), "world".to_string()]);
}

#[test]
fn test_stream_tool_call_buffer_flush() {
    let buffer = vec![Some(OpenAiStreamToolCall {
        index: 0,
        id: Some("call_1".to_string()),
        tool_type: Some("function".to_string()),
        function: Some(OpenAiStreamFunctionCall {
            name: Some("create_agent".to_string()),
            arguments: Some(r#"{"name":"Agent"}"#.to_string()),
        }),
    })];
    let calls = flush_tool_call_buffer(&buffer);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].id, "call_1");
    assert_eq!(calls[0].name, "create_agent");
}

#[test]
fn test_provider_factory_unknown() {
    let provider = create_provider("unknown", "", None);
    assert_eq!(provider.name(), "unknown");
}

#[test]
fn test_provider_factory_openai() {
    let provider = create_provider("openai", "key", None);
    assert_eq!(provider.name(), "openai");
}

/// The provider protocols have no status slot on a tool message, so a failed
/// call carries an explicit marker in the content the model reads.
#[test]
fn failed_tool_message_carries_a_failure_marker_on_the_wire() {
    let message = Message {
        role: Role::Tool,
        content: "unknown tool".to_string(),
        tool_calls: None,
        tool_call_id: Some("call_1".to_string()),
        tool_status: Some(ToolCallStatus::Error),
        reasoning_content: None,
        images: Vec::new(),
    };
    let wire = into_openai_messages(vec![message], false);
    assert_eq!(
        wire[0].content.as_deref(),
        Some("[tool call failed]\nunknown tool")
    );
    assert_eq!(wire[0].tool_call_id.as_deref(), Some("call_1"));
}

#[test]
fn a_successful_tool_message_is_sent_as_its_body() {
    let message = Message {
        role: Role::Tool,
        content: "ok".to_string(),
        tool_calls: None,
        tool_call_id: Some("call_1".to_string()),
        tool_status: Some(ToolCallStatus::Finished),
        reasoning_content: None,
        images: Vec::new(),
    };
    let wire = into_openai_messages(vec![message], false);
    assert_eq!(wire[0].content.as_deref(), Some("ok"));
}

/// DeepSeek's request deserializer answers a null `content` with 422
/// "content should be a string or a list". A tool that printed nothing, or an
/// assistant turn that carried only calls, must send the empty string.
#[test]
fn an_empty_message_is_sent_as_an_empty_string_not_null() {
    let silent_tool = Message {
        role: Role::Tool,
        content: String::new(),
        tool_calls: None,
        tool_call_id: Some("call_1".to_string()),
        tool_status: Some(ToolCallStatus::Finished),
        reasoning_content: None,
        images: Vec::new(),
    };
    let calls_only = Message {
        role: Role::Assistant,
        content: String::new(),
        tool_calls: Some(vec![LlmToolCall {
            id: "call_2".to_string(),
            name: "read_file".to_string(),
            arguments: serde_json::json!({"path": "src/lib.rs"}),
        }]),
        tool_call_id: None,
        tool_status: None,
        reasoning_content: None,
        images: Vec::new(),
    };

    let wire = into_openai_messages(vec![silent_tool, calls_only], false);
    assert_eq!(wire[0].content.as_deref(), Some(""));
    assert_eq!(wire[1].content.as_deref(), Some(""));

    let body = serde_json::to_value(&wire).expect("the messages serialize");
    assert_eq!(
        body[0]["content"],
        serde_json::json!(""),
        "a null content is the 422 the endpoint answers"
    );
}

/// DeepSeek's thinking mode checks the field on every replayed assistant
/// message: a tool-call turn carries the empty string, and a reply that ended
/// the turn carries the chain of thought it streamed. Without it the next
/// request fails with "the reasoning_content must be passed back".
#[test]
fn a_deepseek_turn_echoes_its_reasoning_content() {
    let tool_turn = Message {
        role: Role::Assistant,
        content: "Checking.".to_string(),
        tool_calls: Some(vec![LlmToolCall {
            id: "call_1".to_string(),
            name: "read_file".to_string(),
            arguments: serde_json::json!({"path": "src/lib.rs"}),
        }]),
        tool_call_id: None,
        tool_status: None,
        reasoning_content: Some("I should read the file.".to_string()),
        images: Vec::new(),
    };
    let answer = Message {
        role: Role::Assistant,
        content: "It is clean.".to_string(),
        tool_calls: None,
        tool_call_id: None,
        tool_status: None,
        reasoning_content: Some("The file has no warnings.".to_string()),
        images: Vec::new(),
    };

    let wire = into_openai_messages(vec![tool_turn, answer], true);

    assert_eq!(
        wire[0].reasoning_content.as_deref(),
        Some("I should read the file."),
        "a tool-call turn echoes the thinking it streamed, not an empty string"
    );
    assert_eq!(
        wire[1].reasoning_content.as_deref(),
        Some("The file has no warnings."),
        "the answer echoes the thinking it streamed"
    );
}

/// An assistant turn stored before the reasoning column existed, or one whose
/// model reasoned nothing, still sends the field: DeepSeek checks that every
/// assistant turn has it.
#[test]
fn an_assistant_turn_without_stored_reasoning_sends_an_empty_string() {
    let turn = Message {
        role: Role::Assistant,
        content: "Done.".to_string(),
        tool_calls: None,
        tool_call_id: None,
        tool_status: None,
        reasoning_content: None,
        images: Vec::new(),
    };

    let wire = into_openai_messages(vec![turn], true);

    assert_eq!(wire[0].reasoning_content.as_deref(), Some(""));
}

/// Only assistant turns carry the field; a user, system or tool message with a
/// stray value must not put `reasoning_content` on the wire.
#[test]
fn reasoning_content_stays_on_assistant_turns() {
    let user = Message {
        role: Role::User,
        content: "hello".to_string(),
        tool_calls: None,
        tool_call_id: None,
        tool_status: None,
        reasoning_content: Some("not mine".to_string()),
        images: Vec::new(),
    };

    let wire = into_openai_messages(vec![user], true);

    assert_eq!(wire[0].reasoning_content, None);
}

/// The app reaches a `[model.deepseek]` entry through the generic
/// OpenAI-compatible provider, so the provider is named `"openai"` while the
/// endpoint is DeepSeek. Gating the replay on the name alone silently dropped
/// the stored `reasoning_content` and the next request failed with "must be
/// passed back".
#[test]
fn a_deepseek_endpoint_behind_the_openai_provider_replays_reasoning() {
    let declared = OpenAiProvider::new("openai", "key", "https://api.deepseek.com");
    assert!(declared.replays_reasoning("deepseek-flash"));

    let openrouter = OpenAiProvider::new("openrouter", "key", "https://openrouter.ai/api/v1");
    assert!(
        openrouter.replays_reasoning("deepseek/deepseek-reasoner"),
        "the model id identifies a proxied DeepSeek model"
    );

    let openai = OpenAiProvider::new("openai", "key", "https://api.openai.com/v1");
    assert!(!openai.replays_reasoning("gpt-4o"));
}

#[test]
fn a_non_thinking_provider_is_sent_no_reasoning_field() {
    let answer = Message {
        role: Role::Assistant,
        content: "Done.".to_string(),
        tool_calls: None,
        tool_call_id: None,
        tool_status: None,
        reasoning_content: Some("private thinking".to_string()),
        images: Vec::new(),
    };

    let wire = into_openai_messages(vec![answer], false);

    assert_eq!(wire[0].reasoning_content, None);
}

#[test]
fn a_stream_delta_carries_the_thinking_separately_from_the_reply() {
    let json = serde_json::json!({
        "choices": [{
            "delta": { "content": "hi", "reasoning_content": "weighing it" },
            "finish_reason": null
        }]
    });
    let chunk: OpenAiStreamChunk = serde_json::from_value(json).unwrap();
    assert_eq!(chunk.choices[0].delta.content.as_deref(), Some("hi"));
    assert_eq!(
        chunk.choices[0].delta.reasoning_content.as_deref(),
        Some("weighing it")
    );
}

#[test]
fn spend_leaves_the_cached_prompt_share_out() {
    let usage = TokenUsage {
        input: 1_234,
        cached: Some(800),
        output: 56,
    };
    assert_eq!(
        usage.total(),
        1_290,
        "the calls' size keeps the whole prompt"
    );
    assert_eq!(
        usage.spend(),
        490,
        "the meter counts prompt misses plus output"
    );
}

#[test]
fn spend_without_cache_accounting_is_prompt_plus_output() {
    let usage = TokenUsage {
        input: 900,
        cached: None,
        output: 100,
    };
    assert_eq!(usage.spend(), 1_000);
}

#[test]
fn spend_clamps_a_cached_share_larger_than_the_prompt() {
    let usage = TokenUsage {
        input: 100,
        cached: Some(250),
        output: 10,
    };
    assert_eq!(usage.spend(), 10);
}

/// The 413 that ended a turn is a body cap, not a token overflow: the status is
/// recognised, and the endpoint's own words are recognised with it. Any other
/// failure is left to the turn as it was.
#[test]
fn a_body_cap_rejection_is_recognised() {
    assert!(is_payload_too_large(
        "LLM request failed: 413 Payload Too Large <html><head><title>413 Request Entity Too Large</title></head></html>"
    ));
    assert!(is_payload_too_large(
        "LLM request failed: 412 Precondition Failed: Request Entity Too Large"
    ));
    assert!(is_payload_too_large("upstream said PAYLOAD TOO LARGE"));
    assert!(!is_payload_too_large(
        "LLM request failed: 429 Too Many Requests"
    ));
    assert!(!is_payload_too_large(
        "LLM request failed: 400 Bad Request: messages: content should be a string"
    ));
    assert!(!is_payload_too_large(
        "failed to POST to https://example.test"
    ));
}


/// A tool result carrying an admitted screenshot keeps its tool row intact and
/// adds a multimodal user message with the data URL, because OpenAI-compatible
/// tool messages cannot carry image parts.
#[test]
fn openai_sends_screenshot_attachment_as_an_image_url_content_part() {
    let message = Message {
        role: Role::Tool,
        content: "{\"savedPath\":\"/tmp/shot.png\"}".to_string(),
        tool_calls: None,
        images: vec![MessageImage::png("QUJD")],
        tool_call_id: Some("call_shot".to_string()),
        tool_status: Some(ToolCallStatus::Finished),
        reasoning_content: None,
    };
    let wire = into_openai_messages(vec![message], false);
    assert_eq!(wire.len(), 2, "tool result followed by image user message");
    assert_eq!(
        wire[0].content.as_deref(),
        Some("{\"savedPath\":\"/tmp/shot.png\"}")
    );
    let body = serde_json::to_value(&wire).expect("wire messages serialize");
    assert_eq!(body[0]["content"], serde_json::json!("{\"savedPath\":\"/tmp/shot.png\"}"));
    assert_eq!(body[1]["role"], "user");
    let parts = body[1]["content"].as_array().expect("multimodal content array");
    assert_eq!(parts[0]["type"], "text");
    assert_eq!(parts[1]["type"], "image_url");
    assert_eq!(
        parts[1]["image_url"]["url"],
        "data:image/png;base64,QUJD"
    );
}

/// A user/assistant message with images also uses the content array wire
/// shape; text-only messages keep the plain string used by every provider.
#[test]
fn openai_uses_content_array_only_for_messages_with_images() {
    let message = Message {
        role: Role::User,
        content: "what is on screen?".to_string(),
        tool_calls: None,
        images: vec![MessageImage::png("QUJD")],
        tool_call_id: None,
        tool_status: None,
        reasoning_content: None,
    };
    let wire = into_openai_messages(vec![message], false);
    let body = serde_json::to_value(&wire).unwrap();
    assert_eq!(body[0]["content"][0]["text"], "what is on screen?");
    assert_eq!(body[0]["content"][1]["type"], "image_url");
}


/// The context breakdown prices the three pieces of a real request: system
/// prompts, tool schemas and the conversation messages. The estimates follow
/// the fixed four-chars-per-token density and scale with the content.
#[test]
fn context_breakdown_prices_system_tools_and_messages() {
    let tool = ToolDefinition {
        name: "read_file".to_string(),
        description: "Read a file from the workspace.".to_string(),
        parameters: serde_json::json!({
            "type": "object",
            "properties": { "path": { "type": "string" } },
            "required": ["path"]
        }),
    };
    let request = CompletionRequest::new("provider", "model")
        .with_system("You are a helpful coding assistant.")
        .with_user("Please inspect src/main.rs")
        .with_tools(vec![tool.clone()]);
    let breakdown = request.context_breakdown();
    assert!(breakdown.system_tokens > 0);
    assert!(breakdown.tools_tokens > 0);
    assert!(breakdown.message_tokens > 0);
    assert_eq!(
        breakdown.tools_tokens,
        estimate_tools_tokens(std::slice::from_ref(&tool))
    );
    assert_eq!(breakdown.total(), breakdown.system_tokens + breakdown.tools_tokens + breakdown.message_tokens);

    let longer = CompletionRequest::new("provider", "model")
        .with_system("You are a helpful coding assistant.")
        .with_user(&"Please inspect src/main.rs. ".repeat(20))
        .with_tools(vec![tool]);
    let bigger = longer.context_breakdown();
    assert!(bigger.message_tokens > breakdown.message_tokens);
    assert_eq!(bigger.system_tokens, breakdown.system_tokens);
    assert_eq!(bigger.tools_tokens, breakdown.tools_tokens);
}
