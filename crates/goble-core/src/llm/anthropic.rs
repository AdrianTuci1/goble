use std::pin::Pin;

use anyhow::{Context, Result};
use futures::{Stream, StreamExt};
use serde::{Deserialize, Serialize};

use super::openai::provider_content;
use crate::llm::{CompletionRequest, CompletionResponse, CompletionStreamEvent, LlmProvider, Message, Role};

// --- Anthropic provider ---

#[derive(Clone)]
pub struct AnthropicProvider {
    name: String,
    api_key: String,
    base_url: String,
    client: reqwest::Client,
}

impl AnthropicProvider {
    pub fn new(api_key: impl Into<String>) -> Self {
        Self {
            name: "anthropic".to_string(),
            api_key: api_key.into(),
            base_url: "https://api.anthropic.com/v1".to_string(),
            client: crate::llm::streaming_client(),
        }
    }
}

#[derive(Debug, Serialize)]
struct AnthropicRequest {
    model: String,
    max_tokens: i32,
    messages: Vec<AnthropicMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    system: Option<String>,
    stream: bool,
}

#[derive(Debug, Serialize)]
struct AnthropicMessage {
    role: String,
    content: AnthropicContent,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
enum AnthropicContent {
    Text(String),
    Blocks(Vec<AnthropicBlock>),
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum AnthropicBlock {
    Text { text: String },
    Image { source: AnthropicImageSource },
}

#[derive(Debug, Serialize)]
struct AnthropicImageSource {
    #[serde(rename = "type")]
    kind: String,
    media_type: String,
    data: String,
}

fn into_anthropic_messages(messages: Vec<Message>) -> Vec<AnthropicMessage> {
    messages
        .into_iter()
        .filter(|m| m.role != Role::System)
        .map(|m| {
            let role = match m.role {
                Role::User => "user",
                Role::Assistant => "assistant",
                _ => "user",
            }
            .to_string();
            let text = provider_content(&m);
            let content = if m.images.is_empty() {
                AnthropicContent::Text(text)
            } else {
                let mut blocks = vec![AnthropicBlock::Text { text }];
                for image in m.images {
                    blocks.push(AnthropicBlock::Image {
                        source: AnthropicImageSource {
                            kind: "base64".to_string(),
                            media_type: image.mime_type,
                            data: image.data,
                        },
                    });
                }
                AnthropicContent::Blocks(blocks)
            };
            AnthropicMessage { role, content }
        })
        .collect()
}

#[derive(Debug, Deserialize)]
struct AnthropicStreamChunk {
    #[serde(rename = "type")]
    chunk_type: String,
    delta: Option<AnthropicDelta>,
    /// `message_start` carries the prompt accounting inside its message.
    message: Option<AnthropicMessageEnvelope>,
    /// `message_delta` carries the running output count.
    usage: Option<AnthropicUsage>,
}

#[derive(Debug, Deserialize)]
struct AnthropicMessageEnvelope {
    usage: Option<AnthropicUsage>,
}

/// Anthropic splits its accounting across frames: `message_start` reports the
/// prompt (including the part served from the cache), `message_delta` the
/// output so far.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
struct AnthropicUsage {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    cache_read_input_tokens: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct AnthropicDelta {
    text: Option<String>,
}

#[async_trait::async_trait]
impl LlmProvider for AnthropicProvider {
    fn name(&self) -> &str {
        &self.name
    }

    async fn complete(&self, request: CompletionRequest) -> Result<CompletionResponse> {
        let mut stream = self.complete_stream(request).await?;
        let mut content = String::new();
        let mut usage = None;
        while let Some(event) = stream.next().await {
            match event {
                CompletionStreamEvent::AssistantDelta(delta) => content.push_str(&delta),
                CompletionStreamEvent::ReasoningDelta(_) => {}
                CompletionStreamEvent::Usage(reported) => usage = Some(reported),
                CompletionStreamEvent::Done => {}
                CompletionStreamEvent::Error(message) => anyhow::bail!(message),
                _ => {}
            }
        }
        Ok(CompletionResponse {
            content,
            tool_calls: Vec::new(),
            usage,
        })
    }

    async fn complete_stream(
        &self,
        request: CompletionRequest,
    ) -> Result<Pin<Box<dyn Stream<Item = CompletionStreamEvent> + Send>>> {
        let system = request
            .messages
            .iter()
            .find(|m| m.role == Role::System)
            .map(|m| m.content.clone());
        let messages = into_anthropic_messages(request.messages);
        let body = AnthropicRequest {
            model: request.model,
            // Anthropic requires the cap; a turn keeps the long-standing 4096
            // default and an auxiliary call (a title) sets its own small one.
            max_tokens: request.max_tokens.map_or(4096, |max| max as i32),
            messages,
            temperature: request.temperature,
            system,
            stream: true,
        };
        let url = format!("{}/messages", self.base_url);
        let resp = self
            .client
            .post(&url)
            .header("x-api-key", self.api_key.clone())
            .header("anthropic-version", "2023-06-01")
            .header("Accept", "text/event-stream")
            .json(&body)
            .send()
            .await
            .map_err(|error| {
                crate::llm::log_transport_failure(&self.name, &body.model, &url, &error);
                error
            })
            .with_context(|| format!("failed to POST to {url}"))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text: String = resp.text().await.unwrap_or_default();
            crate::llm::log_http_failure(&self.name, &body.model, &url, status.as_u16(), &text);
            anyhow::bail!("LLM request failed: {status} {text}");
        }

        let stream = async_stream::stream! {
            let mut bytes_stream = resp.bytes_stream();
            let mut buffer = String::new();
            // Prompt accounting from `message_start`, held until the closing
            // `message_delta` reports the output and the call's usage is known
            // in full.
            let mut prompt: Option<(u64, Option<u64>)> = None;
            while let Some(result) = bytes_stream.next().await {
                let chunk: bytes::Bytes = match result {
                    Ok(c) => c,
                    Err(e) => {
                        yield CompletionStreamEvent::Error(e.to_string());
                        return;
                    }
                };
                let text = String::from_utf8_lossy(&chunk);
                buffer.push_str(&text);
                while let Some(pos) = buffer.find('\n') {
                    let line = buffer.drain(..=pos).collect::<String>();
                    let line = line.trim();
                    if !line.starts_with("data: ") {
                        continue;
                    }
                    let data = &line[6..];
                    if data == "[DONE]" {
                        yield CompletionStreamEvent::Done;
                        return;
                    }
                    let parsed: AnthropicStreamChunk = match serde_json::from_str(data) {
                        Ok(c) => c,
                        Err(e) => {
                            yield CompletionStreamEvent::Error(format!("[parse error: {e}]"));
                            continue;
                        }
                    };
                    if parsed.chunk_type == "content_block_delta" {
                        if let Some(text) = parsed.delta.and_then(|d| d.text) {
                            yield CompletionStreamEvent::AssistantDelta(text);
                        }
                    }
                    if let Some(usage) = parsed.message.and_then(|m| m.usage) {
                        prompt = Some((
                            usage.input_tokens.unwrap_or(0),
                            usage.cache_read_input_tokens,
                        ));
                    }
                    if let Some(usage) = parsed.usage {
                        let (input, cached) = prompt.unwrap_or((0, None));
                        yield CompletionStreamEvent::Usage(crate::llm::TokenUsage {
                            input,
                            cached,
                            output: usage.output_tokens.unwrap_or(0),
                        });
                    }
                }
            }
            yield CompletionStreamEvent::Done;
        };
        Ok(Box::pin(stream))
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::MessageImage;

    #[test]
    fn anthropic_serializes_image_blocks_with_base64_source() {
        let message = Message {
            role: Role::Tool,
            content: "screenshot saved".to_string(),
            tool_calls: None,
            images: vec![MessageImage::png("QUJD")],
            tool_call_id: Some("call_shot".to_string()),
            tool_status: Some(crate::harness::ToolCallStatus::Finished),
            reasoning_content: None,
        };
        let wire = into_anthropic_messages(vec![message]);
        assert_eq!(wire.len(), 1);
        let body = serde_json::to_value(&wire).unwrap();
        assert_eq!(body[0]["role"], "user");
        assert_eq!(body[0]["content"][0]["type"], "text");
        assert_eq!(body[0]["content"][0]["text"], "screenshot saved");
        assert_eq!(body[0]["content"][1]["type"], "image");
        assert_eq!(body[0]["content"][1]["source"]["type"], "base64");
        assert_eq!(body[0]["content"][1]["source"]["media_type"], "image/png");
        assert_eq!(body[0]["content"][1]["source"]["data"], "QUJD");
    }
}
