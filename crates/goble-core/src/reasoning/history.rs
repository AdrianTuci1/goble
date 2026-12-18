use std::collections::{HashMap, HashSet};

use base64::Engine as _;

use crate::harness::{ChatToolCall, ThinkingMode, ToolCallStatus};
use crate::llm::{LlmToolCall, Message, MessageImage, Role, ToolDefinition};
use crate::store::Store;

use super::types::MissionState;

pub(super) async fn build_history(
    store: &Store,
    chat_id: &str,
    _mission: &MissionState,
    _reasoning_tools: &[ToolDefinition],
    _execution_tools: &[ToolDefinition],
    _mode: ThinkingMode,
) -> Vec<Message> {
    stored_history(store, chat_id).await
}

/// The request rows a chat's stored messages make, with the latest compaction
/// in front. A sub-agent keeps its own history in memory and rebuilds it
/// through this after a compaction, so its retry reads the same summary a
/// parent's request would.
pub(crate) async fn stored_history(store: &Store, chat_id: &str) -> Vec<Message> {
    let Ok(all_rows) = store.list_chat_messages(chat_id) else {
        return Vec::new();
    };
    // A compacted conversation reads only what came after the boundary, with
    // the model's own summary of everything before it in front. The rows are
    // still all in the store: the transcript the user scrolls keeps every
    // message, and only the request is shortened.
    let compaction = store
        .latest_chat_compaction(chat_id)
        .ok()
        .flatten()
        .filter(|c| !c.summary.trim().is_empty())
        .and_then(|c| {
            let boundary = all_rows
                .iter()
                .position(|(id, ..)| id == &c.boundary_message_id)?;
            Some((boundary + 1, c))
        });
    let (start, compaction) = match compaction {
        Some((start, c)) => (start, Some(c)),
        None => (0, None),
    };
    let rows: Vec<_> = all_rows
        .into_iter()
        .skip(start)
        // A notice is a session event, not something the model said or was
        // told: it belongs in the transcript, never in the request.
        .filter(|(_, role, ..)| role != "notice")
        .collect();
    // The chain of thought each assistant turn streamed. A thinking model
    // (DeepSeek) rejects the next request when an assistant message is replayed
    // without it, so the history carries it back exactly as it arrived.
    let reasoning = store
        .list_chat_message_reasoning(chat_id)
        .unwrap_or_default();
    // A tool row is `<call_id>\n<body>` with no status in its text; the
    // outcome lives on the assistant row's call records. Resolve it here
    // so the model reads a failed call as failed, not as a plain result.
    let statuses: HashMap<String, ToolCallStatus> = rows
        .iter()
        .filter_map(|(_, _, _, tool_calls, _)| tool_calls.as_deref())
        .flat_map(|json| serde_json::from_str::<Vec<ChatToolCall>>(json).unwrap_or_default())
        .map(|record| (record.id, record.status))
        .collect();
    // The ids that have a tool result row. A suspended batch leaves every call
    // after the approved one unrun, so an assistant message can carry
    // `tool_calls` that no tool message answers; the provider rejects such a
    // history outright, which would brick the conversation. Keep only the
    // calls that were answered, and only the result rows that belong to a kept
    // call: a call without a result is the model's to plan again.
    let answered: HashSet<String> = rows
        .iter()
        .filter(|(_, role, _, _, _)| role == "tool")
        .filter_map(|(_, _, content, _, _)| content.split_once('\n').map(|(id, _)| id.to_string()))
        .collect();
    let paired: HashSet<String> = rows
        .iter()
        .filter(|(_, role, _, _, _)| role == "assistant" || role == "tool_calls")
        .filter_map(|(_, _, _, tool_calls, _)| tool_calls.as_deref())
        .flat_map(|json| serde_json::from_str::<Vec<ChatToolCall>>(json).unwrap_or_default())
        .filter(|record| answered.contains(&record.id))
        .map(|record| record.id)
        .collect();

    let mut messages: Vec<Message> = compaction
        .map(|c| Message {
            role: Role::System,
            content: format!(
                "This conversation was compacted to fit the context window. Summary of the earlier turns:\n{}",
                c.summary
            ),
            tool_calls: None,
            tool_call_id: None,
            tool_status: None,
            reasoning_content: None,
            images: Vec::new(),
        })
        .into_iter()
        .collect();
    messages.extend(
        rows.into_iter()
            .filter_map(|(id, role, content, tool_calls, _)| {
                let is_tool = role.as_str() == "tool";
                let (content, tool_call_id, tool_status) = if is_tool {
                    match content.split_once('\n') {
                        Some((id, rest)) if paired.contains(id) => (
                            rest.to_string(),
                            Some(id.to_string()),
                            statuses.get(id).copied(),
                        ),
                        // An orphan result, or a row that carries no call id, has
                        // no `tool_call_id` the provider would accept.
                        _ => return None,
                    }
                } else {
                    (content, None, None)
                };
                let mut calls = if role.as_str() == "assistant" || role.as_str() == "tool_calls" {
                    tool_calls
                        .and_then(|json| serde_json::from_str::<Vec<LlmToolCall>>(&json).ok())
                        .map(|calls| {
                            calls
                                .into_iter()
                                .filter(|call| paired.contains(&call.id))
                                .collect::<Vec<_>>()
                        })
                } else {
                    None
                };
                if calls.as_ref().is_some_and(|calls| calls.is_empty()) {
                    // Nothing calls this message anymore: an empty tool-call-only
                    // message is not worth a request slot.
                    if content.is_empty() {
                        return None;
                    }
                    calls = None;
                }
                // A provider rejects an assistant message that carries neither
                // text nor calls ("content or tool_calls must be set"), and a
                // suspended, cancelled or empty reply can leave exactly that row
                // behind. It is not part of the conversation the model reads back.
                if (role == "assistant" || role == "tool_calls")
                    && content.trim().is_empty()
                    && calls.as_ref().is_none_or(Vec::is_empty)
                {
                    return None;
                }
                let images = if is_tool {
                    tool_result_images(&content)
                } else {
                    Vec::new()
                };
                Some(Message {
                    role: match role.as_str() {
                        "system" => Role::System,
                        // A Side Question's hidden context block is system
                        // material: the question itself is the user turn that
                        // follows it.
                        "context" => Role::System,
                        "assistant" => Role::Assistant,
                        "tool_calls" => Role::Assistant,
                        "tool" => Role::Tool,
                        _ => Role::User,
                    },
                    content,
                    tool_calls: calls,
                    tool_call_id,
                    tool_status,
                    reasoning_content: reasoning.get(&id).cloned(),
                    images,
                })
            }),
    );
    messages
}


/// Largest attachment image replayed into a model request.
const MAX_TOOL_IMAGE_BYTES: usize = 16 * 1024 * 1024;

/// Load image attachments referenced by a stored `computer_use` tool result.
/// The attachment store already holds the PNG on disk; providers receive the
/// base64 data URL/blocks built from those bytes rather than the path.
fn tool_result_images(content: &str) -> Vec<MessageImage> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(content) else {
        return Vec::new();
    };
    let Some(path) = value
        .pointer("/attachment/path")
        .and_then(serde_json::Value::as_str)
        .or_else(|| value.get("savedPath").and_then(serde_json::Value::as_str))
    else {
        return Vec::new();
    };
    let mime_type = value
        .pointer("/attachment/mimeType")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("image/png");
    let Ok(metadata) = std::fs::metadata(path) else {
        return Vec::new();
    };
    if !metadata.is_file() || metadata.len() as usize > MAX_TOOL_IMAGE_BYTES {
        return Vec::new();
    }
    let Ok(bytes) = std::fs::read(path) else {
        return Vec::new();
    };
    if bytes.is_empty() || bytes.len() > MAX_TOOL_IMAGE_BYTES {
        return Vec::new();
    }
    vec![MessageImage {
        mime_type: mime_type.to_string(),
        data: base64::engine::general_purpose::STANDARD.encode(&bytes),
    }]
}
