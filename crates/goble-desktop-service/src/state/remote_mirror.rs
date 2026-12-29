//! Applying snapshot/events from a remote daemon into the GUI's view model.
//!
//! An SSH/browser window's conversations, projects and settings live on the
//! remote worker. The desktop service's in-memory caches are the UI's view
//! model, so the remote backend folds the worker's snapshot and turn events
//! into them here. Nothing in this module starts local work or reads the local
//! user's workspace — it only mirrors what the remote worker reported.

use chrono::Utc;
use serde_json::Value;

use crate::state::{Chat, ChatMessage, DesktopState};

impl DesktopState {
    /// Replace the mirrored conversation list with the remote worker's
    /// snapshot and update the workspace root / settings the remote reported.
    ///
    /// Returns whether anything changed (so the frame can refresh).
    pub fn apply_remote_snapshot(&self, snapshot: &Value) -> bool {
        let mut changed = false;
        if let Some(root) = snapshot
            .get("workspace_root")
            .and_then(|value| value.as_str())
            .filter(|root| !root.trim().is_empty())
        {
            // Stored as a UI setting the pickers/explorer default read.
            let _ = self.store.lock().set_setting("remote.workspace_root", root);
            changed = true;
        }
        if let Some(worker_settings) = snapshot.get("settings").and_then(|value| value.as_object())
        {
            for (key, value) in worker_settings {
                if let Some(value) = value.as_str() {
                    let _ = self.store.lock().set_setting(key, value);
                }
            }
            changed = true;
        }
        if let Some(provider) = snapshot.get("llm_provider").and_then(|v| v.as_str()) {
            let _ = self.store.lock().set_setting("remote.llm_provider", provider);
        }
        if let Some(model) = snapshot.get("llm_model").and_then(|v| v.as_str()) {
            let _ = self.store.lock().set_setting("remote.llm_model", model);
        }
        if let Some(base_url) = snapshot.get("llm_base_url").and_then(|v| v.as_str()) {
            let _ = self.store.lock().set_setting("remote.llm_base_url", base_url);
        }
        if let Some(chats) = snapshot.get("chats").and_then(|value| value.as_array()) {
            let existing: Vec<String> = self.chats.lock().iter().map(|chat| chat.id.clone()).collect();
            for id in existing {
                let _ = self.delete_chat(&id);
            }
            self.chats.lock().clear();
            self.messages.lock().clear();
            for chat in chats {
                let Some(id) = chat.get("id").and_then(|v| v.as_str()) else {
                    continue;
                };
                let title = chat
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Chat");
                let created_at = chat
                    .get("created_at")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let updated_at = chat
                    .get("updated_at")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
                    .filter(|stamp| !stamp.is_empty())
                    .unwrap_or_else(|| created_at.clone());
                let now = if created_at.is_empty() {
                    Utc::now().to_rfc3339()
                } else {
                    created_at.clone()
                };
                let _ = self
                    .store
                    .lock()
                    .insert_chat(id, title, None, None, &now, &updated_at);
                let working_dir = chat
                    .get("working_dir")
                    .and_then(|v| v.as_str())
                    .filter(|dir| !dir.trim().is_empty());
                if let Some(dir) = working_dir {
                    let _ = self.store.lock().set_chat_working_dir(id, dir);
                }
                let mut messages = Vec::new();
                if let Some(list) = chat.get("messages").and_then(|v| v.as_array()) {
                    for message in list {
                        let Some(message_id) = message.get("id").and_then(|v| v.as_str()) else {
                            continue;
                        };
                        let role = message
                            .get("role")
                            .and_then(|v| v.as_str())
                            .unwrap_or("assistant");
                        let content = message
                            .get("content")
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        let created = message
                            .get("created_at")
                            .and_then(|v| v.as_str())
                            .unwrap_or(&updated_at)
                            .to_string();
                        let _ = self.store.lock().insert_chat_message(
                            message_id,
                            id,
                            role,
                            content,
                            None,
                            &created,
                        );
                        messages.push(ChatMessage {
                            id: message_id.to_string(),
                            role: role.to_string(),
                            content: content.to_string(),
                            tool_calls: None,
                            created_at: created,
                        });
                    }
                }
                self.chats.lock().push(Chat {
                    id: id.to_string(),
                    title: title.to_string(),
                    provider: None,
                    model: None,
                    agent_id: None,
                    worker_id: snapshot
                        .get("worker_id")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                    workspace_routing: Some("remote".to_string()),
                    working_dir: working_dir.map(str::to_string),
                    updated_at,
                });
                self.messages.lock().insert(id.to_string(), messages);
                changed = true;
            }
            self.emit("chats:updated", ());
        }
        changed
    }

    /// Fold one remote assistant reply into a mirrored conversation.
    pub fn apply_remote_agent_reply(&self, chat_id: &str, content: &str) -> bool {
        if content.trim().is_empty() {
            return false;
        }
        let _ = self.add_chat_message(chat_id, "assistant", content);
        self.emit("chat:turn_finished", serde_json::json!({ "chat_id": chat_id, "status": "success" }));
        true
    }

    /// Ensure the mirrored conversation exists (a new remote chat created on
    /// send) before its first message.
    pub fn ensure_remote_chat(&self, chat_id: &str, title: &str) -> bool {
        if self.chats.lock().iter().any(|chat| chat.id == chat_id) {
            return false;
        }
        let now = Utc::now().to_rfc3339();
        let _ = self
            .store
            .lock()
            .insert_chat(chat_id, title, None, None, &now, &now);
        self.chats.lock().push(Chat {
            id: chat_id.to_string(),
            title: title.to_string(),
            provider: None,
            model: None,
            agent_id: None,
            worker_id: None,
            workspace_routing: Some("remote".to_string()),
            working_dir: None,
            updated_at: now,
        });
        self.emit("chats:updated", ());
        true
    }
}
