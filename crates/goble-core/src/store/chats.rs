use std::collections::HashMap;

use anyhow::Result;
use rusqlite::params;

use super::Store;
use crate::llm::{ContextBreakdown, TokenUsage};

/// The latest context-usage reading persisted for a conversation: the prompt
/// tokens the provider reported for its most recent call and the estimated
/// composition of that request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChatContextUsage {
    pub input: u64,
    pub breakdown: ContextBreakdown,
}

/// One conversation compaction: the last summarised message, the model's
/// summary and the token counts on either side. See the `chat_compactions`
/// table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatCompaction {
    pub boundary_message_id: String,
    pub summary: String,
    pub before_tokens: u64,
    pub after_tokens: u64,
    pub message_count: usize,
    pub created_at: String,
}

/// One page of a conversation's history, oldest row first.
///
/// `before_cursor` is the `seq` of the oldest row in this page, so the next
/// older page is read with it; `has_more` says whether another older page
/// exists. A page is read newest-first from the `(chat_id, seq)` index and
/// reversed here so callers append/prepend in transcript order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessagePage {
    pub messages: Vec<(String, String, String, Option<String>, String)>,
    pub has_more: bool,
    pub before_cursor: Option<i64>,
}

/// One sub-agent conversation as a client's list card reads it: the child's own
/// row, the title of the conversation that spawned it, and the facts of its
/// last message. `parent_title` is `None` when the parent row is gone, and the
/// `last_*` fields are `None` for a child that has not said anything yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubagentChat {
    pub id: String,
    pub title: String,
    pub parent_chat_id: String,
    pub parent_title: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub message_count: u64,
    pub last_message: Option<String>,
    pub last_role: Option<String>,
    pub last_message_at: Option<String>,
}

impl Store {
    pub fn insert_chat(
        &self,
        id: &str,
        title: &str,
        provider: Option<&str>,
        model: Option<&str>,
        created_at: &str,
        updated_at: &str,
    ) -> Result<()> {
        self.conn.lock().execute(
            "INSERT INTO chats (id, title, provider, model, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![id, title, provider, model, created_at, updated_at],
        )?;
        Ok(())
    }

    /// Create a Side Question's own conversation row: a real chat with its own
    /// messages, tied to the main `origin_chat_id` it was asked from.
    ///
    /// The row is deliberately absent from [`Self::list_chats`] and the other
    /// listing reads: the one doorway to it is the origin conversation's side
    /// panel, which holds its id. It is still an ordinary row for messages,
    /// tokens, rename and delete, so the side tab can draw a real transcript.
    pub fn insert_side_question_chat(
        &self,
        id: &str,
        title: &str,
        origin_chat_id: &str,
        created_at: &str,
        updated_at: &str,
    ) -> Result<()> {
        self.conn.lock().execute(
            "INSERT INTO chats (id, title, side_question_of, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, title, origin_chat_id, created_at, updated_at],
        )?;
        Ok(())
    }

    /// The main conversation a Side Question row belongs to, or `None` when
    /// `id` is an ordinary conversation (or unknown).
    pub fn get_chat_side_question_of(&self, id: &str) -> Result<Option<String>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT side_question_of FROM chats WHERE id = ?1")?;
        let mut rows = stmt.query(params![id])?;
        if let Some(row) = rows.next()? {
            Ok(row.get::<_, Option<String>>(0)?)
        } else {
            Ok(None)
        }
    }

    pub fn delete_chat(&self, id: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute("DELETE FROM chat_messages WHERE chat_id = ?1", params![id])?;
        conn.execute(
            "DELETE FROM chat_compactions WHERE chat_id = ?1",
            params![id],
        )?;
        conn.execute("DELETE FROM chats WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// Write a conversation's title. The title is the subject its sidebar card
    /// reads, so it is written on its own rather than with the message rows; the
    /// conversation's `updated_at` keeps naming when it was last *said* in.
    pub fn set_chat_title(&self, id: &str, title: &str) -> Result<()> {
        self.conn.lock().execute(
            "UPDATE chats SET title = ?1 WHERE id = ?2",
            params![title, id],
        )?;
        Ok(())
    }

    /// Read a conversation's title, or `None` when there is no such
    /// conversation.
    pub fn get_chat_title(&self, id: &str) -> Result<Option<String>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT title FROM chats WHERE id = ?1")?;
        let mut rows = stmt.query(params![id])?;
        if let Some(row) = rows.next()? {
            Ok(Some(row.get::<_, String>(0)?))
        } else {
            Ok(None)
        }
    }

    /// Record or clear a conversation's archive stamp. `Some(ts)` is when the
    /// user archived it (the sidebar's archived filter reads this: `NULL` is a
    /// normally listed conversation); `None` restores it. The sidebar row keeps
    /// its order slot while archived, so restoring needs no other write.
    pub fn set_chat_archived(&self, id: &str, archived_at: Option<&str>) -> Result<()> {
        self.conn.lock().execute(
            "UPDATE chats SET archived_at = ?1 WHERE id = ?2",
            params![archived_at, id],
        )?;
        Ok(())
    }

    /// Record a conversation's archive stamp, or `None` when it is listed
    /// normally.
    pub fn get_chat_archived(&self, id: &str) -> Result<Option<String>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT archived_at FROM chats WHERE id = ?1")?;
        let mut rows = stmt.query(params![id])?;
        if let Some(row) = rows.next()? {
            Ok(row.get::<_, Option<String>>(0)?)
        } else {
            Ok(None)
        }
    }

    /// Persist a conversation's Star/pin state (the sidebar's Starred block).
    pub fn set_chat_starred(&self, id: &str, starred: bool) -> Result<()> {
        self.conn.lock().execute(
            "UPDATE chats SET starred = ?1 WHERE id = ?2",
            params![starred as i64, id],
        )?;
        Ok(())
    }

    /// Whether a conversation is starred. An unknown id is not.
    pub fn get_chat_starred(&self, id: &str) -> Result<bool> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT starred FROM chats WHERE id = ?1")?;
        let mut rows = stmt.query(params![id])?;
        if let Some(row) = rows.next()? {
            Ok(row.get::<_, i64>(0)? != 0)
        } else {
            Ok(false)
        }
    }

    /// Every archived top-level conversation id. A sub-agent's own row carries
    /// `parent_chat_id` and is never listed, so it is not one of these; the
    /// sidebar loads this once per refresh and filters its rows with it.
    pub fn archived_chat_ids(&self) -> Result<Vec<String>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id FROM chats WHERE archived_at IS NOT NULL AND parent_chat_id IS NULL AND side_question_of IS NULL",
        )?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Every starred top-level conversation id (the persisted pin block).
    pub fn starred_chat_ids(&self) -> Result<Vec<String>> {
        let conn = self.conn.lock();
        let mut stmt =
            conn.prepare(
                "SELECT id FROM chats WHERE starred != 0 AND parent_chat_id IS NULL AND side_question_of IS NULL",
            )?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// One stored conversation's row — child or top-level — or `None` when the
    /// id is unknown. The transcript is read separately with
    /// [`Self::list_chat_messages`], which returns a child's own messages too.
    pub fn get_chat(
        &self,
        id: &str,
    ) -> Result<Option<(String, String, Option<String>, String, String)>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, title, parent_chat_id, created_at, updated_at FROM chats WHERE id = ?1",
        )?;
        let mut rows = stmt.query(params![id])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        Ok(Some((
            row.get(0)?,
            row.get(1)?,
            row.get(2)?,
            row.get(3)?,
            row.get(4)?,
        )))
    }

    pub fn set_chat_model(&self, id: &str, provider: &str, model: &str) -> Result<()> {
        self.conn.lock().execute(
            "UPDATE chats SET provider = ?1, model = ?2 WHERE id = ?3",
            params![provider, model, id],
        )?;
        Ok(())
    }

    pub fn get_chat_model(&self, id: &str) -> Result<Option<(Option<String>, Option<String>)>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT provider, model FROM chats WHERE id = ?1")?;
        let mut rows = stmt.query(params![id])?;
        if let Some(row) = rows.next()? {
            Ok(Some((
                row.get::<_, Option<String>>(0)?,
                row.get::<_, Option<String>>(1)?,
            )))
        } else {
            Ok(None)
        }
    }

    /// Persist the workspace routing (`local` / `remote`) for a chat.
    pub fn set_chat_workspace_routing(&self, id: &str, routing: Option<&str>) -> Result<()> {
        self.conn.lock().execute(
            "UPDATE chats SET workspace_routing = ?1 WHERE id = ?2",
            params![routing, id],
        )?;
        Ok(())
    }

    /// Read the workspace routing for a chat, if it has been chosen.
    pub fn get_chat_workspace_routing(&self, id: &str) -> Result<Option<String>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT workspace_routing FROM chats WHERE id = ?1")?;
        let mut rows = stmt.query(params![id])?;
        if let Some(row) = rows.next()? {
            Ok(row.get::<_, Option<String>>(0)?)
        } else {
            Ok(None)
        }
    }

    /// Persist the environment (medium) a chat's turns run on, chosen where the
    /// prompt is submitted.
    pub fn set_chat_medium(&self, id: &str, medium_id: Option<&str>) -> Result<()> {
        self.conn.lock().execute(
            "UPDATE chats SET medium_id = ?1 WHERE id = ?2",
            params![medium_id, id],
        )?;
        Ok(())
    }

    /// Read the environment a chat's turns run on, if one was chosen.
    pub fn get_chat_medium(&self, id: &str) -> Result<Option<String>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT medium_id FROM chats WHERE id = ?1")?;
        let mut rows = stmt.query(params![id])?;
        if let Some(row) = rows.next()? {
            Ok(row.get::<_, Option<String>>(0)?)
        } else {
            Ok(None)
        }
    }

    /// Fold one model call's provider-reported token counts into a
    /// conversation's durable total. Accounting only, no price. A call that
    /// reports no cache accounting leaves `usage_cached` as it was rather than
    /// folding in a zero, which is not the same as a cache hit of zero.
    pub fn add_chat_usage(
        &self,
        id: &str,
        input: u64,
        cached: Option<u64>,
        output: u64,
    ) -> Result<()> {
        self.conn.lock().execute(
            "UPDATE chats
                SET usage_input = usage_input + ?2,
                    usage_output = usage_output + ?3,
                    usage_cached = CASE
                        WHEN ?4 IS NULL THEN usage_cached
                        ELSE COALESCE(usage_cached, 0) + ?4
                    END
              WHERE id = ?1",
            params![id, input, output, cached],
        )?;
        Ok(())
    }

    /// Record the latest model call's context occupancy and request
    /// composition for a conversation, so the composer ring and its usage
    /// popover survive a restart and follow every fresh call.
    pub fn set_chat_context(
        &self,
        id: &str,
        input: u64,
        breakdown: ContextBreakdown,
    ) -> Result<()> {
        self.conn.lock().execute(
            "UPDATE chats
                SET context_input = ?2,
                    context_system_tokens = ?3,
                    context_tools_tokens = ?4,
                    context_message_tokens = ?5
              WHERE id = ?1",
            params![
                id,
                input,
                breakdown.system_tokens,
                breakdown.tools_tokens,
                breakdown.message_tokens
            ],
        )?;
        Ok(())
    }

    /// The latest persisted context reading for a conversation, or `None`
    /// before any call has reported context occupancy.
    pub fn chat_context(&self, id: &str) -> Result<Option<ChatContextUsage>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT context_input, context_system_tokens, context_tools_tokens, context_message_tokens
               FROM chats WHERE id = ?1",
        )?;
        let mut rows = stmt.query(params![id])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        let Some(input) = row.get::<_, Option<i64>>(0)? else {
            return Ok(None);
        };
        Ok(Some(ChatContextUsage {
            input: input.max(0) as u64,
            breakdown: ContextBreakdown {
                system_tokens: row.get::<_, i64>(1)?.max(0) as u64,
                tools_tokens: row.get::<_, i64>(2)?.max(0) as u64,
                message_tokens: row.get::<_, i64>(3)?.max(0) as u64,
            },
        }))
    }

    /// A conversation's durable token total. `None` when the provider has
    /// reported no counts for it at all — the UI then draws no usage rather
    /// than a zero.
    pub fn chat_usage(&self, id: &str) -> Result<Option<TokenUsage>> {
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare("SELECT usage_input, usage_cached, usage_output FROM chats WHERE id = ?1")?;
        let mut rows = stmt.query(params![id])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        let usage = TokenUsage {
            input: row.get(0)?,
            cached: row.get(1)?,
            output: row.get(2)?,
        };
        Ok(if usage.is_empty() { None } else { Some(usage) })
    }

    /// Open a sub-agent's own conversation: a `chats` row keyed by the child's
    /// id (its `SubAgentId`) carrying the `parent_chat_id` that spawned it. The
    /// child's messages live under its own id, never in the parent's rows
    /// (`.agents/04-agent-runtime/subagents.md`, S2).
    pub fn insert_subagent_chat(
        &self,
        id: &str,
        title: &str,
        parent_chat_id: &str,
        provider: Option<&str>,
        model: Option<&str>,
        created_at: &str,
        updated_at: &str,
    ) -> Result<()> {
        self.conn.lock().execute(
            "INSERT INTO chats (id, title, provider, model, parent_chat_id, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![id, title, provider, model, parent_chat_id, created_at, updated_at],
        )?;
        Ok(())
    }

    /// The conversation that spawned this chat, or `None` for a top-level chat
    /// (and for a chat that does not exist).
    pub fn get_chat_parent(&self, id: &str) -> Result<Option<String>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT parent_chat_id FROM chats WHERE id = ?1")?;
        let mut rows = stmt.query(params![id])?;
        if let Some(row) = rows.next()? {
            Ok(row.get::<_, Option<String>>(0)?)
        } else {
            Ok(None)
        }
    }

    /// The app's top-level conversations, newest first. A sub-agent's own
    /// conversation carries `parent_chat_id` and is not one of these: it is
    /// reached through the child view that spawned it, so it never reaches the
    /// sidebar or the thread migration. [`Self::list_child_chats`] returns
    /// those.
    pub fn list_chats(
        &self,
    ) -> Result<
        Vec<(
            String,
            String,
            Option<String>,
            Option<String>,
            String,
            String,
        )>,
    > {
        self.list_chats_by_parent(false)
    }

    /// Every sub-agent conversation, newest first, in the same shape as
    /// [`Self::list_chats`]. The rows the sidebar must not list stay readable
    /// here, so a caller that needs a child's own row (and its messages, which
    /// [`Self::list_chat_messages`] still returns for a child id) can find it.
    pub fn list_child_chats(
        &self,
    ) -> Result<
        Vec<(
            String,
            String,
            Option<String>,
            Option<String>,
            String,
            String,
        )>,
    > {
        self.list_chats_by_parent(true)
    }

    /// The conversation rows split by whether they are a sub-agent's, so the
    /// two listings cannot disagree about the column that splits them.
    fn list_chats_by_parent(
        &self,
        children: bool,
    ) -> Result<
        Vec<(
            String,
            String,
            Option<String>,
            Option<String>,
            String,
            String,
        )>,
    > {
        let conn = self.conn.lock();
        let sql = if children {
            "SELECT id, title, provider, model, created_at, updated_at FROM chats WHERE parent_chat_id IS NOT NULL ORDER BY updated_at DESC"
        } else {
            // A Side Question is not a sidebar conversation: it carries
            // `side_question_of` and is reached only through its origin's
            // side panel, so it never enters the top-level listing.
            "SELECT id, title, provider, model, created_at, updated_at FROM chats WHERE parent_chat_id IS NULL AND side_question_of IS NULL ORDER BY updated_at DESC"
        };
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
            ))
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// The sub-agent conversations, newest first, with the parent's title and
    /// the child's message facts already joined in. A sub-agent is a child chat
    /// (see [`Self::list_chats`]), so it is absent from the top-level listing and
    /// this is how a client sees it. One query reads every row's counts and last
    /// message, so a list of `limit` children is not `limit` more reads.
    pub fn list_subagent_chats(&self, limit: usize) -> Result<Vec<SubagentChat>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT
                c.id,
                c.title,
                c.parent_chat_id,
                p.title,
                c.created_at,
                c.updated_at,
                (SELECT COUNT(*) FROM chat_messages m WHERE m.chat_id = c.id),
                lm.content,
                lm.role,
                lm.created_at
             FROM chats c
             LEFT JOIN chats p ON p.id = c.parent_chat_id
             LEFT JOIN chat_messages lm ON lm.rowid = (
                 SELECT m.rowid FROM chat_messages m
                 WHERE m.chat_id = c.id
                 ORDER BY m.created_at DESC, m.rowid DESC
                 LIMIT 1
             )
             WHERE c.parent_chat_id IS NOT NULL
             ORDER BY c.updated_at DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |r| {
            Ok(SubagentChat {
                id: r.get(0)?,
                title: r.get(1)?,
                parent_chat_id: r.get(2)?,
                parent_title: r.get(3)?,
                created_at: r.get(4)?,
                updated_at: r.get(5)?,
                message_count: r.get::<_, i64>(6)?.max(0) as u64,
                last_message: r.get(7)?,
                last_role: r.get(8)?,
                last_message_at: r.get(9)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Persist the id a CLI harness keeps for the conversation's own session.
    ///
    /// `chats.agent_id` is otherwise unused for a conversation: the column is
    /// where a goble agent's id lived before conversations were chats, and the
    /// thread-migration path still reads it as a fallback name. For a chat bound
    /// to a CLI harness it names the harness's session, so reopening the card
    /// resumes that session rather than whichever one ran last in the directory.
    pub fn set_chat_agent_id(&self, id: &str, agent_id: Option<&str>) -> Result<()> {
        self.conn.lock().execute(
            "UPDATE chats SET agent_id = ?1 WHERE id = ?2",
            params![agent_id, id],
        )?;
        Ok(())
    }

    /// Read the CLI harness session id a conversation carries, if any.
    pub fn get_chat_agent_id(&self, id: &str) -> Result<Option<String>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT agent_id FROM chats WHERE id = ?1")?;
        let mut rows = stmt.query(params![id])?;
        if let Some(row) = rows.next()? {
            Ok(row.get::<_, Option<String>>(0)?)
        } else {
            Ok(None)
        }
    }

    /// Persist the directory a conversation works in.
    pub fn set_chat_working_dir(&self, id: &str, dir: &str) -> Result<()> {
        self.conn.lock().execute(
            "UPDATE chats SET working_dir = ?1 WHERE id = ?2",
            params![dir, id],
        )?;
        Ok(())
    }

    /// Read the directory a conversation works in, if it has one.
    pub fn get_chat_working_dir(&self, id: &str) -> Result<Option<String>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT working_dir FROM chats WHERE id = ?1")?;
        let mut rows = stmt.query(params![id])?;
        if let Some(row) = rows.next()? {
            Ok(row.get::<_, Option<String>>(0)?)
        } else {
            Ok(None)
        }
    }

    pub fn insert_chat_message(
        &self,
        id: &str,
        chat_id: &str,
        role: &str,
        content: &str,
        tool_calls: Option<&str>,
        created_at: &str,
    ) -> Result<()> {
        self.conn.lock().execute(
            "INSERT INTO chat_messages (id, chat_id, role, content, tool_calls, created_at, seq) VALUES (?1, ?2, ?3, ?4, ?5, ?6, (SELECT COALESCE(MAX(seq), 0) + 1 FROM chat_messages WHERE chat_id = ?2))",
            params![id, chat_id, role, content, tool_calls, created_at],
        )?;
        self.conn.lock().execute(
            "UPDATE chats SET updated_at = ?1 WHERE id = ?2",
            params![created_at, chat_id],
        )?;
        Ok(())
    }

    /// Dev-only synthetic fixture: write `turns` closed turns directly into a
    /// temporary database. No model/network calls. Used by `seed-chat` and the
    /// 5k-turn performance fixture; never called by the product path.
    pub fn seed_synthetic_chat(
        &self,
        chat_id: &str,
        title: &str,
        turns: usize,
    ) -> Result<()> {
        use chrono::{SecondsFormat, TimeZone, Utc};
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let base = Utc
            .with_ymd_and_hms(2024, 1, 1, 0, 0, 0)
            .single()
            .expect("fixed base timestamp");
        let stamp = |offset: usize| {
            (base + chrono::Duration::seconds(offset as i64))
                .to_rfc3339_opts(SecondsFormat::Secs, true)
        };
        tx.execute(
            "INSERT INTO chats (id, title, provider, model, created_at, updated_at) VALUES (?1, ?2, NULL, NULL, ?3, ?4)",
            params![chat_id, title, stamp(0), stamp(turns.saturating_mul(3))],
        )?;
        {
            let mut insert = tx.prepare(
                "INSERT INTO chat_messages (id, chat_id, role, content, tool_calls, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            let mut seq = 0usize;
            for turn in 0..turns {
                let user_id = format!("seed-{chat_id}-{turn}-user");
                let assistant_id = format!("seed-{chat_id}-{turn}-assistant");
                insert.execute(params![
                    user_id,
                    chat_id,
                    "user",
                    format!("Prompt {turn}: unique-marker-{turn}"),
                    Option::<String>::None,
                    stamp(seq),
                ])?;
                seq += 1;
                insert.execute(params![
                    assistant_id,
                    chat_id,
                    "assistant",
                    format!("Reply {turn}: completed synthetic turn {turn}."),
                    Option::<String>::None,
                    stamp(seq),
                ])?;
                seq += 1;
                if turn % 3 == 0 {
                    let tool_id = format!("seed-{chat_id}-{turn}-tool");
                    insert.execute(params![
                        tool_id,
                        chat_id,
                        "tool",
                        format!("$ echo marker-{turn}\nmarker-{turn}"),
                        Some(r#"{"name":"bash"}"#.to_string()),
                        stamp(seq),
                    ])?;
                    seq += 1;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn list_chat_messages(
        &self,
        chat_id: &str,
    ) -> Result<Vec<(String, String, String, Option<String>, String)>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT id, role, content, tool_calls, created_at FROM chat_messages WHERE chat_id = ?1 ORDER BY created_at ASC")?;
        let rows = stmt.query_map(params![chat_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// One page of `chat_id`'s history, read through the `(chat_id, seq)`
    /// index. `before_seq` names the cursor of the oldest row the caller
    /// already holds (load older); `None` reads the latest page. At most
    /// `limit` rows come back, oldest first, and `has_more` reports whether
    /// older rows remain. The query reads only this page: never the whole
    /// transcript.
    pub fn list_chat_messages_page(
        &self,
        chat_id: &str,
        before_seq: Option<i64>,
        limit: usize,
    ) -> Result<ChatMessagePage> {
        let limit = limit.max(1);
        let conn = self.conn.lock();
        // Ask for one extra row: its presence is `has_more`, and it is never
        // returned.
        let mut stmt = conn.prepare(
            "SELECT id, role, content, tool_calls, created_at, seq \
             FROM chat_messages \
             WHERE chat_id = ?1 AND (?2 IS NULL OR seq < ?2) \
             ORDER BY seq DESC LIMIT ?3",
        )?;
        let mut rows = stmt.query(params![chat_id, before_seq, (limit + 1) as i64])?;
        let mut page: Vec<(String, String, String, Option<String>, String, i64)> = Vec::new();
        while let Some(row) = rows.next()? {
            page.push((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            ));
        }
        drop(rows);
        let has_more = page.len() > limit;
        page.truncate(limit);
        let before_cursor = page.last().map(|row| row.5);
        page.reverse();
        Ok(ChatMessagePage {
            messages: page
                .into_iter()
                .map(|(id, role, content, tool_calls, created_at, _seq)| {
                    (id, role, content, tool_calls, created_at)
                })
                .collect(),
            has_more,
            before_cursor,
        })
    }

    /// Append `delta` to an existing chat message's content. Used by the harness
    /// to stream assistant deltas into a single message row so the renderer can
    /// show the reply progressively.
    pub fn append_chat_message_content(&self, message_id: &str, delta: &str) -> Result<()> {
        self.conn.lock().execute(
            "UPDATE chat_messages SET content = content || ?1 WHERE id = ?2",
            params![delta, message_id],
        )?;
        Ok(())
    }

    /// Attach tool-call JSON to an existing chat message. Used by the harness to
    /// record the tool-call metadata on the streamed assistant message once the
    /// current turn's stream finishes.
    pub fn set_chat_message_tool_calls(&self, message_id: &str, tool_calls: &str) -> Result<()> {
        self.conn.lock().execute(
            "UPDATE chat_messages SET tool_calls = ?1 WHERE id = ?2",
            params![tool_calls, message_id],
        )?;
        Ok(())
    }

    /// Record the chain of thought a thinking model streamed for an assistant
    /// message. DeepSeek's thinking mode requires it back on the next request;
    /// nothing displays it, so it lives beside the row and not in its content.
    pub fn set_chat_message_reasoning(&self, message_id: &str, reasoning: &str) -> Result<()> {
        self.conn.lock().execute(
            "UPDATE chat_messages SET reasoning_content = ?1 WHERE id = ?2",
            params![reasoning, message_id],
        )?;
        Ok(())
    }

    /// Replace a message's content. The compaction notice is written when the
    /// compaction starts and rewritten in place when it ends, so one row tells
    /// the story instead of two.
    pub fn set_chat_message_content(&self, message_id: &str, content: &str) -> Result<()> {
        self.conn.lock().execute(
            "UPDATE chat_messages SET content = ?1 WHERE id = ?2",
            params![content, message_id],
        )?;
        Ok(())
    }

    /// Record a successful auto-compaction: the message that bounds the
    /// summarised turns, the summary the model wrote, and the token counts on
    /// either side of it.
    #[allow(clippy::too_many_arguments)]
    pub fn insert_chat_compaction(
        &self,
        id: &str,
        chat_id: &str,
        boundary_message_id: &str,
        summary: &str,
        before_tokens: u64,
        after_tokens: u64,
        message_count: usize,
        created_at: &str,
    ) -> Result<()> {
        self.conn.lock().execute(
            "INSERT INTO chat_compactions (id, chat_id, boundary_message_id, summary, before_tokens, after_tokens, message_count, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                id,
                chat_id,
                boundary_message_id,
                summary,
                before_tokens as i64,
                after_tokens as i64,
                message_count as i64,
                created_at
            ],
        )?;
        Ok(())
    }

    /// The most recent compaction of a conversation, if it has one. History
    /// reads only this one: each compaction's boundary is after the previous
    /// one's, so the newest summary already folds in everything older.
    pub fn latest_chat_compaction(&self, chat_id: &str) -> Result<Option<ChatCompaction>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT boundary_message_id, summary, before_tokens, after_tokens, message_count, created_at FROM chat_compactions WHERE chat_id = ?1 ORDER BY created_at DESC LIMIT 1",
        )?;
        let mut rows = stmt.query(params![chat_id])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        Ok(Some(ChatCompaction {
            boundary_message_id: row.get(0)?,
            summary: row.get(1)?,
            before_tokens: row.get::<_, i64>(2)?.max(0) as u64,
            after_tokens: row.get::<_, i64>(3)?.max(0) as u64,
            message_count: row.get::<_, i64>(4)?.max(0) as usize,
            created_at: row.get(5)?,
        }))
    }

    /// The stored chain of thought of every assistant message in `chat_id`,
    /// keyed by message id. Rows that never carried one are absent.
    pub fn list_chat_message_reasoning(&self, chat_id: &str) -> Result<HashMap<String, String>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, reasoning_content FROM chat_messages WHERE chat_id = ?1 AND reasoning_content IS NOT NULL AND reasoning_content != ''",
        )?;
        let rows = stmt.query_map(params![chat_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        rows.collect::<Result<HashMap<_, _>, _>>()
            .map_err(Into::into)
    }
}
