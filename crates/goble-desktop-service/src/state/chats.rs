use chrono::Utc;
use goble_core::store::Store;

use super::{
    Chat, ChatMessage, ChatMessagePage, ContextUsageEvent, DesktopState, TokenUsageEvent,
};

impl DesktopState {
    pub fn add_chat_log(&self, message: impl Into<String>) {
        self.add_log(message);
    }

    /// A conversation's durable token total, as the provider reported it over
    /// its model calls (live `chat:usage` events fold the same numbers into the
    /// running app). `None` when nothing was ever reported for it, so a
    /// restored conversation shows its real total instead of a zero.
    pub fn chat_usage(&self, chat_id: &str) -> Option<TokenUsageEvent> {
        let usage = self.store.lock().chat_usage(chat_id).ok().flatten()?;
        Some(TokenUsageEvent {
            input: usage.input,
            cached: usage.cached,
            output: usage.output,
        })
    }

    /// The latest persisted context reading for a conversation: the prompt
    /// tokens the provider reported for its most recent call and the request's
    /// estimated system/tools/messages composition. `None` before any call has
    /// reported context occupancy, so a fresh conversation keeps an empty ring.
    pub fn chat_context(&self, chat_id: &str) -> Option<ContextUsageEvent> {
        let context = self.store.lock().chat_context(chat_id).ok().flatten()?;
        Some(ContextUsageEvent {
            input: context.input,
            breakdown: Some(context.breakdown),
        })
    }

    pub fn add_chat_message(&self, chat_id: &str, role: &str, content: &str) -> anyhow::Result<()> {
        let id = uuid::Uuid::new_v4().to_string();
        let created_at = Utc::now().to_rfc3339();
        let tool_calls = if role == "tool" {
            serde_json::from_str::<Vec<serde_json::Value>>(content)
                .ok()
                .and_then(|v| serde_json::to_string(&v).ok())
        } else {
            None
        };
        self.store.lock().insert_chat_message(
            &id,
            chat_id,
            role,
            content,
            tool_calls.as_deref(),
            &created_at,
        )?;
        self.messages
            .lock()
            .entry(chat_id.to_string())
            .or_default()
            .push(ChatMessage {
                id,
                role: role.to_string(),
                content: content.to_string(),
                tool_calls: tool_calls.clone(),
                created_at: created_at.clone(),
            });
        // A conversation's recency is the last message said in it, so the
        // in-memory row follows the store's update: the sidebar orders by this
        // stamp and its age label reads it.
        if let Some(chat) = self.chats.lock().iter_mut().find(|c| c.id == chat_id) {
            chat.updated_at = created_at;
        }
        self.emit("chat:updated", serde_json::json!({ "chat_id": chat_id }));
        Ok(())
    }

    /// The latest page of a conversation's history, or the page older than
    /// `before_cursor`. The store reads it through the `(chat_id, seq)` index,
    /// so a 5k-turn conversation never loads in full; `has_more` and the page's
    /// own `before_cursor` let the caller walk backwards.
    pub fn list_chat_messages_page(
        &self,
        chat_id: &str,
        before_cursor: Option<i64>,
        limit: usize,
    ) -> anyhow::Result<ChatMessagePage> {
        let page = self
            .store
            .lock()
            .list_chat_messages_page(chat_id, before_cursor, limit)?;
        Ok(ChatMessagePage {
            messages: page
                .messages
                .into_iter()
                .map(|(id, role, content, tool_calls, created_at)| ChatMessage {
                    id,
                    role,
                    content,
                    tool_calls,
                    created_at,
                })
                .collect(),
            has_more: page.has_more,
            before_cursor: page.before_cursor,
        })
    }

    pub fn list_chat_messages(&self, chat_id: &str) -> anyhow::Result<Vec<ChatMessage>> {
        let rows = self.store.lock().list_chat_messages(chat_id)?;
        Ok(rows
            .into_iter()
            .map(|(id, role, content, tool_calls, created_at)| ChatMessage {
                id,
                role,
                content,
                tool_calls,
                created_at,
            })
            .collect())
    }

    /// Return the single still-pending ask for a chat, if any. The harness
    /// persists questions it asked so the inline ask card survives a refresh or
    /// an app restart; answering clears it (status becomes `answered`).
    pub fn get_pending_ask(&self, chat_id: &str) -> anyhow::Result<Option<serde_json::Value>> {
        match self.store.lock().get_pending_ask(chat_id)? {
            Some((id, _chat_id, _mission_id, question, quick_replies, _status)) => {
                let quick: Vec<String> = quick_replies
                    .split('\n')
                    .map(|s| s.to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                Ok(Some(serde_json::json!({
                    "id": id,
                    "question": question,
                    "quick_replies": quick,
                })))
            }
            None => Ok(None),
        }
    }

    pub fn store_clone(&self) -> Store {
        self.store.lock().clone()
    }

    pub fn create_chat(
        &self,
        title: &str,
        provider: Option<&str>,
        model: Option<&str>,
    ) -> anyhow::Result<String> {
        let id = uuid::Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        self.store
            .lock()
            .insert_chat(&id, title, provider, model, &now, &now)?;
        let chat = Chat {
            id: id.clone(),
            title: title.to_string(),
            provider: provider.map(|s| s.to_string()),
            model: model.map(|s| s.to_string()),
            agent_id: None,
            worker_id: None,
            workspace_routing: None,
            working_dir: None,
            updated_at: now,
        };
        self.chats.lock().push(chat);
        self.emit("chats:updated", ());
        Ok(id)
    }

    /// Create a Side Question's own conversation, tied to the main
    /// `origin_chat_id` it was asked from.
    ///
    /// This is the same durable conversation an ordinary chat is (messages,
    /// tokens and delete all key off its id), but its row carries the origin
    /// instead of entering the sidebar/spotlight listing. The origin
    /// conversation's side panel holds the returned id.
    pub fn create_side_question_chat(
        &self,
        origin_chat_id: &str,
        title: &str,
    ) -> anyhow::Result<String> {
        let id = uuid::Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        self.store.lock().insert_side_question_chat(
            &id,
            title,
            origin_chat_id,
            &now,
            &now,
        )?;
        let chat = Chat {
            id: id.clone(),
            title: title.to_string(),
            provider: None,
            model: None,
            agent_id: None,
            worker_id: None,
            workspace_routing: None,
            working_dir: None,
            updated_at: now,
        };
        self.chats.lock().push(chat);
        self.emit("chats:updated", ());
        Ok(id)
    }

    /// One conversation by id, including a Side Question row the sidebar
    /// listing deliberately leaves out. Falls back to the durable row when the
    /// in-memory cache does not hold it.
    pub fn get_chat(&self, id: &str) -> Option<Chat> {
        if let Some(chat) = self.chats.lock().iter().find(|chat| chat.id == id) {
            return Some(chat.clone());
        }
        let (id, title, _parent, _created_at, updated_at) =
            self.store.lock().get_chat(id).ok().flatten()?;
        let (provider, model) = self
            .store
            .lock()
            .get_chat_model(&id)
            .ok()
            .flatten()
            .map(|(provider, model)| (provider, model))
            .unwrap_or_default();
        let agent_id = self.store.lock().get_chat_agent_id(&id).ok().flatten();
        let workspace_routing = self
            .store
            .lock()
            .get_chat_workspace_routing(&id)
            .ok()
            .flatten();
        let working_dir = self
            .store
            .lock()
            .get_chat_working_dir(&id)
            .ok()
            .flatten();
        Some(Chat {
            id,
            title,
            provider,
            model,
            agent_id,
            worker_id: None,
            workspace_routing,
            working_dir,
            updated_at,
        })
    }

    /// Delete a conversation and its messages, including a Side Question row
    /// the sidebar listing leaves out. The in-memory cache is dropped in the
    /// same write so a just-deleted side question cannot be found or restored.
    pub fn delete_chat(&self, id: &str) -> anyhow::Result<()> {
        self.store.lock().delete_chat(id)?;
        self.chats.lock().retain(|chat| chat.id != id);
        self.emit("chats:updated", ());
        Ok(())
    }

    /// Retitle a conversation.
    ///
    /// The write reaches the store, the in-memory list the sidebar is built
    /// from, and the frontends through `chats:updated` — so the new title is
    /// durable and visible without a restart, the same path
    /// [`Self::set_chat_model`] takes.
    pub fn set_chat_title(&self, id: &str, title: &str) -> anyhow::Result<()> {
        self.store.lock().set_chat_title(id, title)?;
        if let Some(chat) = self.chats.lock().iter_mut().find(|c| c.id == id) {
            chat.title = title.to_string();
        }
        self.emit("chats:updated", ());
        Ok(())
    }

    /// Archive a conversation, or restore it (`archived = false`).
    ///
    /// The archive stamp is durable (`chats.archived_at`, NULL while listed
    /// normally) and the write emits `chats:updated`, so the sidebar's archived
    /// filter repaints through the existing event path. The conversation keeps
    /// its order slot and its messages: archiving is a listing state, not a
    /// delete.
    pub fn set_chat_archived(&self, id: &str, archived: bool) -> anyhow::Result<()> {
        let archived_at = archived.then(|| Utc::now().to_rfc3339());
        self.store
            .lock()
            .set_chat_archived(id, archived_at.as_deref())?;
        self.emit("chats:updated", ());
        Ok(())
    }

    /// When a conversation was archived, or `None` while it is listed normally.
    pub fn chat_archived(&self, id: &str) -> anyhow::Result<Option<String>> {
        self.store.lock().get_chat_archived(id)
    }

    /// Every archived top-level conversation id, for the sidebar's filter.
    pub fn archived_chat_ids(&self) -> anyhow::Result<Vec<String>> {
        self.store.lock().archived_chat_ids()
    }

    /// Persist a conversation's Star/pin state (the sidebar's Starred block and
    /// its Star/Unstar menu row). Emits `chats:updated` like the other writes.
    pub fn set_chat_starred(&self, id: &str, starred: bool) -> anyhow::Result<()> {
        self.store.lock().set_chat_starred(id, starred)?;
        self.emit("chats:updated", ());
        Ok(())
    }

    /// Whether a conversation is starred.
    pub fn chat_starred(&self, id: &str) -> anyhow::Result<bool> {
        self.store.lock().get_chat_starred(id)
    }

    /// Every starred top-level conversation id, so the Starred block survives a
    /// restart instead of living only in the running app's memory.
    pub fn starred_chat_ids(&self) -> anyhow::Result<Vec<String>> {
        self.store.lock().starred_chat_ids()
    }

    /// Record the CLI harness session the conversation ran in.
    ///
    /// The write reaches the store, the in-memory list the sidebar is built
    /// from, and the frontends through `chats:updated`, so a card's session
    /// survives a restart and reopening it resumes the session the card named.
    pub fn set_chat_agent_id(&self, id: &str, agent_id: Option<&str>) -> anyhow::Result<()> {
        self.store.lock().set_chat_agent_id(id, agent_id)?;
        if let Some(chat) = self.chats.lock().iter_mut().find(|c| c.id == id) {
            chat.agent_id = agent_id.map(str::to_string);
        }
        self.emit("chats:updated", ());
        Ok(())
    }

    pub fn set_chat_model(&self, id: &str, provider: &str, model: &str) -> anyhow::Result<()> {
        self.store.lock().set_chat_model(id, provider, model)?;
        if let Some(chat) = self.chats.lock().iter_mut().find(|c| c.id == id) {
            chat.provider = Some(provider.to_string());
            chat.model = Some(model.to_string());
        }
        self.emit("chats:updated", ());
        Ok(())
    }

    /// Persist where a conversation's agent should run (`"local"` / `"remote"`).
    pub fn set_chat_workspace_routing(
        &self,
        id: &str,
        routing: Option<&str>,
    ) -> anyhow::Result<()> {
        self.store.lock().set_chat_workspace_routing(id, routing)?;
        if let Some(chat) = self.chats.lock().iter_mut().find(|c| c.id == id) {
            chat.workspace_routing = routing.map(|s| s.to_string());
        }
        self.emit("chats:updated", ());
        Ok(())
    }

    /// Read where a conversation's agent should run, if the user chose.
    pub fn get_chat_workspace_routing(&self, id: &str) -> anyhow::Result<Option<String>> {
        self.store.lock().get_chat_workspace_routing(id)
    }

    /// Persist the environment (medium) a conversation's turns run on, chosen in
    /// that conversation's composer at submit time.
    pub fn set_chat_medium(&self, id: &str, medium_id: Option<&str>) -> anyhow::Result<()> {
        self.store.lock().set_chat_medium(id, medium_id)?;
        self.emit("chats:updated", ());
        Ok(())
    }

    /// Read the environment a conversation's turns run on, if one was chosen.
    pub fn get_chat_medium(&self, id: &str) -> anyhow::Result<Option<String>> {
        self.store.lock().get_chat_medium(id)
    }

    /// Persist the directory a conversation works in (the pane's cwd when it
    /// ran), so its sidebar card can say where the work happens.
    pub fn set_chat_working_dir(&self, id: &str, dir: &str) -> anyhow::Result<()> {
        self.store.lock().set_chat_working_dir(id, dir)?;
        if let Some(chat) = self.chats.lock().iter_mut().find(|c| c.id == id) {
            chat.working_dir = Some(dir.to_string());
        }
        self.emit("chats:updated", ());
        Ok(())
    }

    /// The conversations the sidebar lists, newest first.
    ///
    /// The store decides which conversations still exist and when each was
    /// last said in: a chat deleted out of band (a database cleanup, or another
    /// process) must not linger in the list until the app restarts, and the
    /// harness writes its turns straight to the store, so the cache's own
    /// stamp can be behind. The in-memory cache carries the other fields each
    /// row's card draws.
    pub fn list_chats(&self) -> Vec<Chat> {
        // `Store::list_chats` returns top-level conversations only, so a
        // sub-agent's own row never reaches the sidebar through this cache.
        let rows = match self.store.lock().list_chats() {
            Ok(rows) => rows,
            // A store that cannot be read leaves the cache as the app's own
            // record of what exists, rather than emptying the sidebar.
            Err(e) => {
                log::warn!("list_chats: {e}");
                let mut chats = self.chats.lock().clone();
                chats.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
                return chats;
            }
        };
        let fresh: std::collections::HashMap<String, (String, String)> = rows
            .into_iter()
            .map(|(id, title, _provider, _model, _created_at, updated_at)| {
                (id, (title, updated_at))
            })
            .collect();
        let mut chats: Vec<Chat> = self
            .chats
            .lock()
            .iter()
            .filter(|chat| fresh.contains_key(&chat.id))
            .cloned()
            .collect();
        for chat in &mut chats {
            if let Some((title, updated_at)) = fresh.get(&chat.id) {
                chat.title = title.clone();
                chat.updated_at = updated_at.clone();
            }
        }
        // RFC 3339 stamps with the same UTC offset compare in time order, and
        // the sort is stable, so chats that share a stamp keep their creation
        // order.
        chats.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        chats
    }
}
