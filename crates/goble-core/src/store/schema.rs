use anyhow::{Context, Result};

use super::Store;

impl Store {
    pub(super) fn migrate(&self) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            ) STRICT;

            CREATE TABLE IF NOT EXISTS agents (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                spec TEXT NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            ) STRICT;

            CREATE TABLE IF NOT EXISTS workers (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                host TEXT,
                pairing_status TEXT NOT NULL,
                public_key TEXT,
                config TEXT,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            ) STRICT;

            CREATE TABLE IF NOT EXISTS teams (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                metadata TEXT NOT NULL,
                created_at TEXT NOT NULL
            ) STRICT;

            CREATE TABLE IF NOT EXISTS team_members (
                team_id TEXT NOT NULL,
                agent_id TEXT NOT NULL,
                PRIMARY KEY (team_id, agent_id)
            ) STRICT;

            CREATE TABLE IF NOT EXISTS chats (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                provider TEXT,
                model TEXT,
                agent_id TEXT,
                worker_id TEXT,
                workspace_routing TEXT,
                medium_id TEXT,
                parent_chat_id TEXT,
                -- The main conversation this row is a Side Question of, when
                -- it is one. A side question is a real conversation with its
                -- own messages, but it is reached only from the origin
                -- conversation's side panel, never from the sidebar/search.
                side_question_of TEXT,
                working_dir TEXT,
                usage_input INTEGER NOT NULL DEFAULT 0,
                usage_output INTEGER NOT NULL DEFAULT 0,
                usage_cached INTEGER,
                context_input INTEGER,
                context_system_tokens INTEGER NOT NULL DEFAULT 0,
                context_tools_tokens INTEGER NOT NULL DEFAULT 0,
                context_message_tokens INTEGER NOT NULL DEFAULT 0,
                -- The sidebar's archived filter and its Star/Unstar menu row:
                -- `archived_at` is when the user archived the conversation
                -- (NULL = listed normally, the archived row keeps its order
                -- accounting slot) and `starred` is the persisted pin.
                archived_at TEXT,
                starred INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            ) STRICT;

            CREATE TABLE IF NOT EXISTS chat_messages (
                id TEXT PRIMARY KEY,
                chat_id TEXT NOT NULL,
                role TEXT NOT NULL,
                content TEXT NOT NULL,
                tool_calls TEXT,
                reasoning_content TEXT,
                created_at TEXT NOT NULL,
                -- The conversation-local ordering cursor. Paged history reads
                -- the newest rows with `(chat_id, seq)` and walks backwards
                -- from a seq instead of loading the whole transcript.
                seq INTEGER NOT NULL DEFAULT 0
            ) STRICT;

            CREATE TABLE IF NOT EXISTS executions (
                id TEXT PRIMARY KEY,
                agent_id TEXT,
                worker_id TEXT,
                status TEXT NOT NULL,
                trace TEXT NOT NULL,
                started_at TEXT NOT NULL,
                finished_at TEXT
            ) STRICT;

            CREATE TABLE IF NOT EXISTS mcp_servers (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                source TEXT NOT NULL,
                source_value TEXT,
                manifest TEXT NOT NULL,
                credentials_key TEXT,
                secret_ids TEXT NOT NULL DEFAULT '[]',
                enabled_tools TEXT NOT NULL DEFAULT '[]',
                installed_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            ) STRICT;

            CREATE TABLE IF NOT EXISTS vault_secrets (
                key TEXT PRIMARY KEY,
                encrypted_value BLOB NOT NULL,
                metadata TEXT NOT NULL,
                updated_at TEXT NOT NULL
            ) STRICT;

            CREATE TABLE IF NOT EXISTS principals (
                id TEXT PRIMARY KEY,
                kind TEXT NOT NULL,
                name TEXT NOT NULL,
                created_at TEXT NOT NULL
            ) STRICT;

            CREATE TABLE IF NOT EXISTS mcp_accounts (
                id TEXT PRIMARY KEY,
                server_id TEXT NOT NULL,
                principal_id TEXT NOT NULL,
                name TEXT NOT NULL,
                secret_ids TEXT NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            ) STRICT;

            CREATE TABLE IF NOT EXISTS access_grants (
                id TEXT PRIMARY KEY,
                principal_id TEXT NOT NULL,
                grant TEXT NOT NULL,
                scope TEXT,
                created_at TEXT NOT NULL
            ) STRICT;
            CREATE INDEX IF NOT EXISTS idx_access_grants_principal ON access_grants(principal_id);

            CREATE TABLE IF NOT EXISTS workflows (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                description TEXT NOT NULL,
                spec TEXT NOT NULL,
                trigger TEXT NOT NULL,
                enabled INTEGER NOT NULL DEFAULT 1,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            ) STRICT;

            CREATE TABLE IF NOT EXISTS workflow_runs (
                id TEXT PRIMARY KEY,
                workflow_id TEXT NOT NULL,
                status TEXT NOT NULL,
                run_json TEXT NOT NULL,
                started_at TEXT NOT NULL,
                finished_at TEXT
            ) STRICT;

            CREATE INDEX IF NOT EXISTS idx_workflow_runs_workflow ON workflow_runs(workflow_id, started_at);

            CREATE INDEX IF NOT EXISTS idx_chat_messages_chat_id ON chat_messages(chat_id);
            CREATE INDEX IF NOT EXISTS idx_executions_agent_id ON executions(agent_id);
            CREATE INDEX IF NOT EXISTS idx_team_members_team_id ON team_members(team_id);
            CREATE INDEX IF NOT EXISTS idx_workflows_updated_at ON workflows(updated_at);
            CREATE INDEX IF NOT EXISTS idx_mcp_accounts_principal ON mcp_accounts(principal_id);

            CREATE TABLE IF NOT EXISTS missions (
                id TEXT PRIMARY KEY,
                chat_id TEXT NOT NULL,
                goal TEXT NOT NULL,
                status TEXT NOT NULL,
                plan TEXT,
                workflow_id TEXT,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            ) STRICT;

            CREATE INDEX IF NOT EXISTS idx_missions_chat_id ON missions(chat_id);
            CREATE INDEX IF NOT EXISTS idx_missions_status ON missions(status);

            CREATE TABLE IF NOT EXISTS reasoning_steps (
                id TEXT PRIMARY KEY,
                mission_id TEXT NOT NULL,
                step_index INTEGER NOT NULL,
                mode TEXT NOT NULL,
                content TEXT NOT NULL,
                decision TEXT,
                tool_calls TEXT,
                created_at TEXT NOT NULL
            ) STRICT;

            CREATE INDEX IF NOT EXISTS idx_reasoning_mission ON reasoning_steps(mission_id, step_index);

            CREATE TABLE IF NOT EXISTS pending_asks (
                id TEXT PRIMARY KEY,
                chat_id TEXT NOT NULL,
                mission_id TEXT,
                question TEXT NOT NULL,
                quick_replies TEXT NOT NULL,
                status TEXT NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            ) STRICT;

            CREATE INDEX IF NOT EXISTS idx_pending_asks_chat ON pending_asks(chat_id, status);

            CREATE TABLE IF NOT EXISTS pending_commands (
                call_id TEXT PRIMARY KEY,
                chat_id TEXT NOT NULL,
                message_id TEXT NOT NULL,
                candidates TEXT NOT NULL,
                cwd TEXT NOT NULL,
                status TEXT NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            ) STRICT;

            CREATE INDEX IF NOT EXISTS idx_pending_commands_chat ON pending_commands(chat_id, status);

            CREATE TABLE IF NOT EXISTS llm_settings (
                provider TEXT PRIMARY KEY,
                api_key TEXT NOT NULL,
                base_url TEXT,
                model TEXT NOT NULL,
                temperature REAL
            ) STRICT;
            CREATE TABLE IF NOT EXISTS credentials (
                name TEXT PRIMARY KEY,
                value TEXT NOT NULL
            ) STRICT;

            -- Settings -> Environment: named groups of secrets, each group a
            -- set of name/value pairs. A group of secrets is its own thing, not
            -- a `credentials` row under a prefix, so it gets its own tables.
            CREATE TABLE IF NOT EXISTS secret_groups (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL UNIQUE,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            ) STRICT;

            CREATE TABLE IF NOT EXISTS secret_group_entries (
                id TEXT PRIMARY KEY,
                group_id TEXT NOT NULL,
                name TEXT NOT NULL,
                value TEXT NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                UNIQUE (group_id, name)
            ) STRICT;

            CREATE INDEX IF NOT EXISTS idx_secret_group_entries_group
                ON secret_group_entries(group_id);
            CREATE TABLE IF NOT EXISTS audit_log (
                id TEXT PRIMARY KEY,
                timestamp TEXT NOT NULL,
                category TEXT NOT NULL,
                actor TEXT NOT NULL,
                action TEXT NOT NULL,
                details TEXT NOT NULL
            ) STRICT;

            CREATE INDEX IF NOT EXISTS idx_audit_log_timestamp ON audit_log(timestamp DESC);

            CREATE TABLE IF NOT EXISTS agent_memory (
                agent_id TEXT PRIMARY KEY,
                version INTEGER NOT NULL,
                memory TEXT NOT NULL,
                updated_at TEXT NOT NULL
            ) STRICT;

            CREATE TABLE IF NOT EXISTS device_identities (
                id TEXT PRIMARY KEY,
                cluster_name TEXT NOT NULL,
                cert_pem TEXT NOT NULL,
                key_pem TEXT NOT NULL,
                ca_cert_pem TEXT NOT NULL,
                role TEXT NOT NULL,
                is_owner INTEGER NOT NULL DEFAULT 0,
                deployment_mode TEXT NOT NULL DEFAULT 'local',
                deployment_config TEXT NOT NULL DEFAULT '{}',
                created_at TEXT NOT NULL
            ) STRICT;
            CREATE INDEX IF NOT EXISTS idx_device_identities_owner ON device_identities(is_owner);

            CREATE TABLE IF NOT EXISTS cluster_invites (
                id TEXT PRIMARY KEY,
                cluster_name TEXT NOT NULL,
                code TEXT NOT NULL UNIQUE,
                pem_bundle TEXT NOT NULL,
                revoked INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL
            ) STRICT;
            CREATE INDEX IF NOT EXISTS idx_cluster_invites_code ON cluster_invites(code);
            CREATE INDEX IF NOT EXISTS idx_cluster_invites_cluster ON cluster_invites(cluster_name);

            -- One successful auto-compaction of a conversation's history. The
            -- harness summarises the turns before `boundary_message_id` and,
            -- from then on, reads that summary plus the rows after it instead
            -- of the whole transcript. The conversation itself keeps every row,
            -- so the user's transcript is untouched.
            CREATE TABLE IF NOT EXISTS chat_compactions (
                id TEXT PRIMARY KEY,
                chat_id TEXT NOT NULL,
                boundary_message_id TEXT NOT NULL,
                summary TEXT NOT NULL,
                before_tokens INTEGER NOT NULL DEFAULT 0,
                after_tokens INTEGER NOT NULL DEFAULT 0,
                message_count INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL
            ) STRICT;
            CREATE INDEX IF NOT EXISTS idx_chat_compactions_chat ON chat_compactions(chat_id, created_at);
            "#,
        )
        .context("failed to run migrations")?;

        // `CREATE TABLE IF NOT EXISTS` does not add a column to a table that
        // already exists, so add `workspace_routing` to pre-existing `chats`
        // tables (created before the column existed).
        let has_routing: bool = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('chats') WHERE name = 'workspace_routing'",
                [],
                |r| r.get(0),
            )
            .context("failed to check for chats.workspace_routing")?;
        if !has_routing {
            conn.execute("ALTER TABLE chats ADD COLUMN workspace_routing TEXT", [])
                .context("failed to add chats.workspace_routing")?;
        }

        // Same idiom for `parent_chat_id`: present only on a sub-agent's own
        // chats row, naming the conversation that spawned it.
        let has_parent: bool = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('chats') WHERE name = 'parent_chat_id'",
                [],
                |r| r.get(0),
            )
            .context("failed to check for chats.parent_chat_id")?;
        if !has_parent {
            conn.execute("ALTER TABLE chats ADD COLUMN parent_chat_id TEXT", [])
                .context("failed to add chats.parent_chat_id")?;
        }

        // Same idiom for `side_question_of`: present only on a Side Question's
        // own chats row, naming the main conversation it was asked from. The
        // sidebar and spotlight listings leave these rows out.
        let has_side_question_of: bool = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('chats') WHERE name = 'side_question_of'",
                [],
                |r| r.get(0),
            )
            .context("failed to check for chats.side_question_of")?;
        if !has_side_question_of {
            conn.execute("ALTER TABLE chats ADD COLUMN side_question_of TEXT", [])
                .context("failed to add chats.side_question_of")?;
        }

        // Same idiom for `working_dir`: the directory a conversation works in,
        // shown on its sidebar card.
        let has_working_dir: bool = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('chats') WHERE name = 'working_dir'",
                [],
                |r| r.get(0),
            )
            .context("failed to check for chats.working_dir")?;
        if !has_working_dir {
            conn.execute("ALTER TABLE chats ADD COLUMN working_dir TEXT", [])
                .context("failed to add chats.working_dir")?;
        }

        // Same idiom for `medium_id`: the environment (medium) a conversation's
        // turns run on, chosen in its composer and remembered per conversation.
        let has_medium_id: bool = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('chats') WHERE name = 'medium_id'",
                [],
                |r| r.get(0),
            )
            .context("failed to check for chats.medium_id")?;
        if !has_medium_id {
            conn.execute("ALTER TABLE chats ADD COLUMN medium_id TEXT", [])
                .context("failed to add chats.medium_id")?;
        }

        // The token counts the provider reported for a conversation, so its
        // totals survive a restart instead of living only in the running app's
        // memory. `usage_cached` stays nullable: a provider that reports no
        // cache accounting leaves the figure absent, which is not a zero.
        for (column, ty) in [
            ("usage_input", "INTEGER NOT NULL DEFAULT 0"),
            ("usage_output", "INTEGER NOT NULL DEFAULT 0"),
            ("usage_cached", "INTEGER"),
            ("context_input", "INTEGER"),
            ("context_system_tokens", "INTEGER NOT NULL DEFAULT 0"),
            ("context_tools_tokens", "INTEGER NOT NULL DEFAULT 0"),
            ("context_message_tokens", "INTEGER NOT NULL DEFAULT 0"),
        ] {
            let present: bool = conn
                .query_row(
                    "SELECT COUNT(*) FROM pragma_table_info('chats') WHERE name = ?1",
                    [column],
                    |r| r.get(0),
                )
                .with_context(|| format!("failed to check for chats.{column}"))?;
            if !present {
                conn.execute(&format!("ALTER TABLE chats ADD COLUMN {column} {ty}"), [])
                    .with_context(|| format!("failed to add chats.{column}"))?;
            }
        }

        // Same idiom for the sidebar session menu's two pieces of durable
        // state: `archived_at` is when the conversation was archived (NULL
        // while it is listed normally) and `starred` is the persisted pin.
        // Both live beside the title so they survive a restart the way a
        // rename does.
        for (column, ty) in [
            ("archived_at", "TEXT"),
            ("starred", "INTEGER NOT NULL DEFAULT 0"),
        ] {
            let present: bool = conn
                .query_row(
                    "SELECT COUNT(*) FROM pragma_table_info('chats') WHERE name = ?1",
                    [column],
                    |r| r.get(0),
                )
                .with_context(|| format!("failed to check for chats.{column}"))?;
            if !present {
                conn.execute(&format!("ALTER TABLE chats ADD COLUMN {column} {ty}"), [])
                    .with_context(|| format!("failed to add chats.{column}"))?;
            }
        }

        // The chain of thought a thinking model streamed for an assistant
        // message. DeepSeek's thinking mode rejects the next request when the
        // turn is replayed without it, so old tables grow the column here.
        let has_reasoning: bool = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('chat_messages') WHERE name = 'reasoning_content'",
                [],
                |r| r.get(0),
            )
            .context("failed to check for chat_messages.reasoning_content")?;
        if !has_reasoning {
            conn.execute(
                "ALTER TABLE chat_messages ADD COLUMN reasoning_content TEXT",
                [],
            )
            .context("failed to add chat_messages.reasoning_content")?;
        }

        // The paged-history cursor. Existing transcripts keep their insertion
        // order: their rows are stamped with the sqlite rowid (unique and
        // monotonic within the table) before the index is built, so an old
        // conversation pages exactly as it was written.
        let has_seq: bool = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('chat_messages') WHERE name = 'seq'",
                [],
                |r| r.get(0),
            )
            .context("failed to check for chat_messages.seq")?;
        if !has_seq {
            conn.execute(
                "ALTER TABLE chat_messages ADD COLUMN seq INTEGER NOT NULL DEFAULT 0",
                [],
            )
            .context("failed to add chat_messages.seq")?;
        }
        conn.execute("UPDATE chat_messages SET seq = rowid WHERE seq = 0", [])
            .context("failed to backfill chat_messages.seq")?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_chat_messages_chat_seq ON chat_messages(chat_id, seq)",
            [],
        )
        .context("failed to create chat_messages(chat_id, seq) index")?;

        Ok(())
    }
}
