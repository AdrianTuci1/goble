use std::pin::Pin;

use crate::harness::ToolCallStatus;
use anyhow::Result;
use futures::Stream;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LlmToolCall {
    pub id: String,
    pub name: String,
    pub arguments: serde_json::Value,
}

/// An image attached to a model message. `data` is base64 of the raw image
/// bytes; `mime_type` names the format (for CUA screenshots, `image/png`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageImage {
    pub mime_type: String,
    pub data: String,
}

impl MessageImage {
    pub fn png(data: impl Into<String>) -> Self {
        Self {
            mime_type: "image/png".to_string(),
            data: data.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub content: String,
    pub tool_calls: Option<Vec<LlmToolCall>>,
    /// Images admitted into the model transcript/tool result (for example a
    /// CUA screenshot attachment). Empty for text-only messages.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<MessageImage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    /// The outcome of the call a `Role::Tool` message answers. A tool row is
    /// persisted as `<call_id>\n<body>` with the status on the call record, not
    /// in its text, so the history builder resolves the status and carries it
    /// here — otherwise the model reads a failure as an ordinary result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_status: Option<ToolCallStatus>,
    /// The chain of thought the provider streamed for this assistant turn.
    /// DeepSeek's thinking mode rejects the next request when the turn it just
    /// answered is replayed without it, so the harness stores it beside the
    /// message and echoes it back. OpenAI and Anthropic never read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_content: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub parameters: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompletionRequest {
    pub provider: String,
    pub model: String,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolDefinition>,
    pub temperature: Option<f32>,
    /// The most tokens the model may generate, when the caller bounds it. A
    /// conversational turn leaves it unset (the provider's own default applies);
    /// a short auxiliary call — a conversation title, say — sets a small cap so
    /// its cost stays nothing like a turn's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
}

impl CompletionRequest {
    pub fn new(provider: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            provider: provider.into(),
            model: model.into(),
            messages: Vec::new(),
            tools: Vec::new(),
            temperature: None,
            max_tokens: None,
        }
    }

    /// Heuristic composition of this request as the model will receive it:
    /// system prompts, tool definitions and the other conversation messages.
    pub fn context_breakdown(&self) -> ContextBreakdown {
        let mut breakdown = ContextBreakdown::default();
        for message in &self.messages {
            match message.role {
                Role::System => {
                    breakdown.system_tokens = breakdown
                        .system_tokens
                        .saturating_add(estimate_message_tokens(message));
                }
                _ => {
                    breakdown.message_tokens = breakdown
                        .message_tokens
                        .saturating_add(estimate_message_tokens(message));
                }
            }
        }
        breakdown.tools_tokens = estimate_tools_tokens(&self.tools);
        breakdown
    }

    /// Bound the model's output to `max_tokens` (see [`Self::max_tokens`]).
    pub fn with_max_tokens(mut self, max_tokens: u32) -> Self {
        self.max_tokens = Some(max_tokens);
        self
    }

    /// Set the sampling temperature for this call.
    pub fn with_temperature(mut self, temperature: Option<f32>) -> Self {
        self.temperature = temperature;
        self
    }

    pub fn with_system(mut self, content: impl Into<String>) -> Self {
        self.messages.push(Message {
            role: Role::System,
            content: content.into(),
            tool_calls: None,
            images: Vec::new(),
            tool_call_id: None,
            tool_status: None,
            reasoning_content: None,
        });
        self
    }

    pub fn with_user(mut self, content: impl Into<String>) -> Self {
        self.messages.push(Message {
            role: Role::User,
            content: content.into(),
            tool_calls: None,
            images: Vec::new(),
            tool_call_id: None,
            tool_status: None,
            reasoning_content: None,
        });
        self
    }

    pub fn with_tool(mut self, tool: ToolDefinition) -> Self {
        self.tools.push(tool);
        self
    }

    pub fn with_tools(mut self, tools: Vec<ToolDefinition>) -> Self {
        self.tools = tools;
        self
    }

    /// Append the conversation to the messages already on the request.
    ///
    /// The builder accumulates in the order it is called: a prompt set with
    /// [`Self::with_system`] stays in front of the history that follows it. Every
    /// call site names that order (system prompt, then the turns), so replacing
    /// the list here would silently drop the prompt from the request.
    pub fn with_messages(mut self, messages: Vec<Message>) -> Self {
        self.messages.extend(messages);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompletionResponse {
    pub content: String,
    pub tool_calls: Vec<LlmToolCall>,
    /// What the provider said the call cost in tokens, when it said anything at
    /// all. Streamed calls surface this as [`CompletionStreamEvent::Usage`
    /// instead; a caller that collects the whole response reads it here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<TokenUsage>,
}

impl CompletionResponse {
    /// A response that reported no usage — the shape every caller that only
    /// carries content and tool calls wants.
    pub fn new(content: impl Into<String>, tool_calls: Vec<LlmToolCall>) -> Self {
        Self {
            content: content.into(),
            tool_calls,
            usage: None,
        }
    }

    pub fn with_usage(mut self, usage: Option<TokenUsage>) -> Self {
        self.usage = usage;
        self
    }
}

/// The estimated composition of one model request: the system prompt, the tool
/// definitions and the conversation messages. Figures use a fixed density
/// heuristic (four characters per token plus framing overhead) and are useful
/// for proportions, never as a billing or provider-exact total.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextBreakdown {
    /// Estimated tokens of the system prompt sent with the request.
    pub system_tokens: u64,
    /// Estimated tokens of the tool definitions sent with the request.
    pub tools_tokens: u64,
    /// Estimated tokens of the user, assistant and tool messages.
    pub message_tokens: u64,
}

impl ContextBreakdown {
    /// All three composition buckets together.
    pub fn total(&self) -> u64 {
        self.system_tokens
            .saturating_add(self.tools_tokens)
            .saturating_add(self.message_tokens)
    }

    /// Whether no bucket carries any estimate.
    pub fn is_empty(&self) -> bool {
        self.total() == 0
    }
}

/// Fixed-density heuristic for one run of text: four characters per token,
/// rounded up, matching the compaction estimator's convention.
pub fn estimate_text_tokens(text: &str) -> u64 {
    let characters = text.chars().count() as u64;
    characters.div_ceil(4)
}

/// Heuristic token price for one message: its text, its tool calls, its
/// replayed reasoning and the structural framing around them.
pub fn estimate_message_tokens(message: &Message) -> u64 {
    match message.role {
        Role::System => {
            if message.content.is_empty() {
                0
            } else {
                estimate_text_tokens(&message.content).saturating_add(4)
            }
        }
        _ => {
            let mut tokens = 4u64;
            if !message.content.is_empty() {
                tokens = tokens
                    .saturating_add(4)
                    .saturating_add(estimate_text_tokens(&message.content));
            }
            if let Some(calls) = message.tool_calls.as_ref() {
                for call in calls {
                    let arguments = call.arguments.to_string();
                    tokens = tokens
                        .saturating_add(4)
                        .saturating_add(estimate_text_tokens(&call.name))
                        .saturating_add(estimate_text_tokens(&arguments));
                }
            }
            if let Some(reasoning) = message.reasoning_content.as_deref() {
                tokens = tokens.saturating_add(estimate_text_tokens(reasoning));
            }
            for image in &message.images {
                // The provider's route owns an image's real token price; count
                // only the reference's structural cost so a base64 payload
                // never inflates the composition estimate.
                tokens = tokens.saturating_add(4).saturating_add(
                    estimate_text_tokens(&format!(
                        "{{\"type\":\"image\",\"mime\":\"{}\"}}",
                        image.mime_type
                    )),
                );
            }
            tokens
        }
    }
}

/// Heuristic token price for a request's tool-schema array: the canonical
/// JSON form under the fixed density estimate plus structural overhead.
pub fn estimate_tools_tokens(tools: &[ToolDefinition]) -> u64 {
    if tools.is_empty() {
        return 0;
    }
    let bytes = serde_json::to_vec(tools).map(|v| v.len() as u64).unwrap_or(0);
    bytes.div_ceil(4).saturating_add(4)
}

/// How many tokens one model call used, as the provider itself reported it.
///
/// This is accounting, not billing: it carries no price. A provider that does
/// not report usage leaves the whole thing absent, and the UI shows nothing
/// rather than a guessed number.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    /// Prompt tokens, including any the provider served from its cache.
    pub input: u64,
    /// The part of `input` the provider served from its prompt cache, when it
    /// distinguishes it (OpenAI's `cached_tokens`, Anthropic's
    /// `cache_read_input_tokens`). `None` when the provider reports no cache
    /// accounting at all — which is not the same as a cache hit of zero.
    pub cached: Option<u64>,
    /// Generated tokens.
    pub output: u64,
}

impl TokenUsage {
    /// Prompt tokens plus generated tokens, as the provider reported them.
    /// `input` already includes the cached share, so this is the size of the
    /// calls, not the spend.
    pub fn total(&self) -> u64 {
        self.input.saturating_add(self.output)
    }

    /// The tokens the conversation actually paid for: the prompt tokens the
    /// provider did not serve from its cache, plus the completion. Cache hits
    /// are billed below the full prompt rate, so the meter leaves them out and
    /// counts what was spent.
    pub fn spend(&self) -> u64 {
        self.input
            .saturating_sub(self.cached.unwrap_or(0))
            .saturating_add(self.output)
    }

    /// Whether the provider reported anything at all. A call with no accounted
    /// tokens draws no usage affordance instead of a zero.
    pub fn is_empty(&self) -> bool {
        self.total() == 0 && self.cached.is_none()
    }
}

#[async_trait::async_trait]
pub trait LlmProvider: Send + Sync {
    fn name(&self) -> &str;
    async fn complete(&self, request: CompletionRequest) -> Result<CompletionResponse>;

    async fn complete_stream(
        &self,
        request: CompletionRequest,
    ) -> Result<Pin<Box<dyn Stream<Item = CompletionStreamEvent> + Send>>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompletionStreamEvent {
    AssistantDelta(String),
    /// A reasoning token from a thinking model. It is the provider's chain of
    /// thought, kept out of the reply: the harness stores it beside the
    /// assistant message so a later request can echo it back.
    ReasoningDelta(String),
    ToolCalls(Vec<LlmToolCall>),
    /// What the call cost in tokens, when the provider reported it. It arrives
    /// before [`Self::Done`] on the providers that send a usage frame; one per
    /// model call.
    Usage(TokenUsage),
    Done,
    Error(String),
}

pub struct MockProvider {
    name: String,
    response: CompletionResponse,
}

impl MockProvider {
    pub fn new(name: impl Into<String>, response: CompletionResponse) -> Self {
        Self {
            name: name.into(),
            response,
        }
    }
}

#[async_trait::async_trait]
impl LlmProvider for MockProvider {
    fn name(&self) -> &str {
        &self.name
    }

    async fn complete(&self, _request: CompletionRequest) -> Result<CompletionResponse> {
        Ok(self.response.clone())
    }

    async fn complete_stream(
        &self,
        _request: CompletionRequest,
    ) -> Result<Pin<Box<dyn Stream<Item = CompletionStreamEvent> + Send>>> {
        let events = vec![
            CompletionStreamEvent::AssistantDelta(self.response.content.clone()),
            CompletionStreamEvent::ToolCalls(self.response.tool_calls.clone()),
            CompletionStreamEvent::Done,
        ];
        Ok(Box::pin(futures::stream::iter(events)))
    }
}
