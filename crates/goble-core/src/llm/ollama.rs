use std::pin::Pin;

use anyhow::{Context, Result};
use futures::{Stream, StreamExt};
use serde::{Deserialize, Serialize};

use crate::llm::{
    CompletionRequest, CompletionResponse, CompletionStreamEvent, LlmProvider, LlmToolCall, Message,
    Role, ToolDefinition,
};

use super::openai::provider_content;

// --- Ollama provider ---

#[derive(Clone)]
pub struct OllamaProvider {
    name: String,
    base_url: String,
    client: reqwest::Client,
}

impl OllamaProvider {
    pub fn new(base_url: impl Into<String>) -> Self {
        Self {
            name: "ollama".to_string(),
            base_url: base_url.into(),
            client: crate::llm::streaming_client(),
        }
    }

    pub fn localhost() -> Self {
        Self::new("http://localhost:11434")
    }
}

#[derive(Debug, Serialize)]
struct OllamaRequest {
    model: String,
    messages: Vec<OllamaMessage>,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    tools: Option<Vec<OllamaTool>>,
    options: Option<serde_json::Map<String, serde_json::Value>>,
}

#[derive(Debug, Serialize)]
struct OllamaTool {
    #[serde(rename = "type")]
    kind: String,
    function: OllamaFunction,
}

#[derive(Debug, Serialize)]
struct OllamaFunction {
    name: String,
    description: String,
    parameters: serde_json::Value,
}

fn ollama_tools(tools: Vec<ToolDefinition>) -> Option<Vec<OllamaTool>> {
    if tools.is_empty() {
        return None;
    }
    Some(
        tools
            .into_iter()
            .map(|tool| OllamaTool {
                kind: "function".to_string(),
                function: OllamaFunction {
                    name: tool.name,
                    description: tool.description,
                    parameters: tool.parameters,
                },
            })
            .collect(),
    )
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct OllamaMessage {
    #[serde(default)]
    role: String,
    #[serde(default)]
    content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tool_calls: Option<Vec<OllamaToolCall>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    images: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct OllamaToolCall {
    #[serde(default)]
    id: String,
    function: OllamaToolFunction,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct OllamaToolFunction {
    #[serde(default)]
    name: String,
    #[serde(default)]
    arguments: serde_json::Value,
}

#[derive(Debug, Deserialize)]
struct OllamaStreamChunk {
    #[serde(default)]
    message: OllamaMessage,
    #[serde(default)]
    done: bool,
    /// The final chunk counts the prompt and the generation. Ollama has no
    /// prompt cache, so the cached part stays absent.
    #[serde(default)]
    prompt_eval_count: Option<u64>,
    #[serde(default)]
    eval_count: Option<u64>,
}

fn into_ollama_messages(messages: Vec<Message>) -> Vec<OllamaMessage> {
    messages
        .into_iter()
        .map(|m| OllamaMessage {
            role: match m.role {
                Role::System => "system",
                Role::User => "user",
                Role::Assistant => "assistant",
                Role::Tool => "tool",
            }
            .to_string(),
            content: provider_content(&m),
            images: (!m.images.is_empty())
                .then(|| m.images.into_iter().map(|image| image.data).collect()),
            tool_calls: m.tool_calls.map(|calls| {
                calls
                    .into_iter()
                    .map(|call| OllamaToolCall {
                        id: call.id,
                        function: OllamaToolFunction {
                            name: call.name,
                            arguments: call.arguments,
                        },
                    })
                    .collect()
            }),
        })
        .collect()
}

#[async_trait::async_trait]
impl LlmProvider for OllamaProvider {
    fn name(&self) -> &str {
        &self.name
    }

    async fn complete(&self, request: CompletionRequest) -> Result<CompletionResponse> {
        let mut stream = self.complete_stream(request).await?;
        let mut content = String::new();
        let mut usage = None;
        let mut tool_calls = Vec::new();
        while let Some(event) = stream.next().await {
            match event {
                CompletionStreamEvent::AssistantDelta(delta) => content.push_str(&delta),
                CompletionStreamEvent::ReasoningDelta(_) => {}
                CompletionStreamEvent::ToolCalls(calls) => tool_calls.extend(calls),
                CompletionStreamEvent::Usage(reported) => usage = Some(reported),
                CompletionStreamEvent::Done => {}
                CompletionStreamEvent::Error(message) => anyhow::bail!(message),
            }
        }
        Ok(CompletionResponse {
            content,
            tool_calls,
            usage,
        })
    }

    async fn complete_stream(
        &self,
        request: CompletionRequest,
    ) -> Result<Pin<Box<dyn Stream<Item = CompletionStreamEvent> + Send>>> {
        let mut options = serde_json::Map::new();
        if let Some(t) = request.temperature {
            options.insert("temperature".to_string(), serde_json::json!(t));
        }
        // Ollama spells the output-token bound `num_predict`; absent, the
        // model's own default applies.
        if let Some(max) = request.max_tokens {
            options.insert("num_predict".to_string(), serde_json::json!(max));
        }
        let tools = ollama_tools(request.tools);
        let body = OllamaRequest {
            model: request.model,
            messages: into_ollama_messages(request.messages),
            stream: true,
            tools,
            options: if options.is_empty() {
                None
            } else {
                Some(options)
            },
        };
        let url = format!("{}/api/chat", self.base_url);
        let resp = self
            .client
            .post(&url)
            .header("Accept", "application/x-ndjson")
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
                    if line.is_empty() {
                        continue;
                    }
                    let parsed: OllamaStreamChunk = match serde_json::from_str(line) {
                        Ok(c) => c,
                        Err(e) => {
                            yield CompletionStreamEvent::Error(format!("[parse error: {e}]"));
                            continue;
                        }
                    };
                    if !parsed.message.content.is_empty() {
                        yield CompletionStreamEvent::AssistantDelta(parsed.message.content);
                    }
                    if let Some(calls) = parsed.message.tool_calls {
                        let calls = calls
                            .into_iter()
                            .map(|call| LlmToolCall {
                                id: if call.id.is_empty() {
                                    format!("ollama-{}", call.function.name)
                                } else {
                                    call.id
                                },
                                name: call.function.name,
                                arguments: call.function.arguments,
                            })
                            .collect();
                        yield CompletionStreamEvent::ToolCalls(calls);
                    }
                    if parsed.done {
                        if parsed.prompt_eval_count.is_some() || parsed.eval_count.is_some() {
                            yield CompletionStreamEvent::Usage(crate::llm::TokenUsage {
                                input: parsed.prompt_eval_count.unwrap_or(0),
                                cached: None,
                                output: parsed.eval_count.unwrap_or(0),
                            });
                        }
                        yield CompletionStreamEvent::Done;
                        return;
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
    fn ollama_passes_image_base64_list() {
        let message = Message {
            role: Role::Tool,
            content: "screenshot saved".to_string(),
            tool_calls: None,
            images: vec![MessageImage::png("QUJD")],
            tool_call_id: Some("call_shot".to_string()),
            tool_status: Some(crate::harness::ToolCallStatus::Finished),
            reasoning_content: None,
        };
        let wire = into_ollama_messages(vec![message]);
        let body = serde_json::to_value(&wire).unwrap();
        assert_eq!(body[0]["images"][0], "QUJD");
        assert_eq!(body[0]["content"], "screenshot saved");
    }
}
