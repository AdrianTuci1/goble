use super::*;

#[test]
fn test_in_memory_store() {
    let store = Store::open_in_memory().unwrap();
    store.set_setting("theme", "dark").unwrap();
    assert_eq!(
        store.get_setting("theme").unwrap(),
        Some("dark".to_string())
    );
    store.set_setting("theme", "light").unwrap();
    assert_eq!(
        store.get_setting("theme").unwrap(),
        Some("light".to_string())
    );
}

#[test]
fn test_chat_workspace_routing_roundtrip() {
    let store = Store::open_in_memory().unwrap();
    store
        .insert_chat(
            "c1",
            "Demo",
            None,
            None,
            "2024-01-01T00:00:00Z",
            "2024-01-01T00:00:00Z",
        )
        .unwrap();
    assert_eq!(store.get_chat_workspace_routing("c1").unwrap(), None);

    store
        .set_chat_workspace_routing("c1", Some("local"))
        .unwrap();
    assert_eq!(
        store.get_chat_workspace_routing("c1").unwrap(),
        Some("local".to_string())
    );

    store
        .set_chat_workspace_routing("c1", Some("remote"))
        .unwrap();
    assert_eq!(
        store.get_chat_workspace_routing("c1").unwrap(),
        Some("remote".to_string())
    );

    // Clearing the choice is allowed (falls back to the default).
    store.set_chat_workspace_routing("c1", None).unwrap();
    assert_eq!(store.get_chat_workspace_routing("c1").unwrap(), None);

    // Unknown chats have no routing.
    assert_eq!(store.get_chat_workspace_routing("missing").unwrap(), None);
}

/// The environment a conversation's turns run on is written on its own row and
/// read back, so the choice survives a restart the way the routing does.
#[test]
fn test_chat_medium_roundtrip() {
    let store = Store::open_in_memory().unwrap();
    store
        .insert_chat(
            "c1",
            "Demo",
            None,
            None,
            "2024-01-01T00:00:00Z",
            "2024-01-01T00:00:00Z",
        )
        .unwrap();
    assert_eq!(store.get_chat_medium("c1").unwrap(), None);

    store.set_chat_medium("c1", Some("remote")).unwrap();
    assert_eq!(
        store.get_chat_medium("c1").unwrap(),
        Some("remote".to_string())
    );

    store.set_chat_medium("c1", Some("staging-vps")).unwrap();
    assert_eq!(
        store.get_chat_medium("c1").unwrap(),
        Some("staging-vps".to_string())
    );

    // Clearing the choice is allowed (the routing's own environment applies).
    store.set_chat_medium("c1", None).unwrap();
    assert_eq!(store.get_chat_medium("c1").unwrap(), None);

    // Unknown chats have no environment, and no choice of another
    // conversation's leaks into them.
    assert_eq!(store.get_chat_medium("missing").unwrap(), None);
    store
        .insert_chat(
            "c2",
            "Other",
            None,
            None,
            "2024-01-01T00:00:00Z",
            "2024-01-01T00:00:00Z",
        )
        .unwrap();
    assert_eq!(store.get_chat_medium("c2").unwrap(), None);
}

/// A conversation's title is written on its own and read back, so a subject
/// derived from the conversation survives a restart. Retitling leaves the
/// conversation's `updated_at` alone: the title says what the conversation is
/// about, not when it was last said in.
#[test]
fn test_chat_title_roundtrip() {
    let store = Store::open_in_memory().unwrap();
    store
        .insert_chat(
            "c1",
            "New conversation",
            None,
            None,
            "2024-01-01T00:00:00Z",
            "2024-01-01T00:00:00Z",
        )
        .unwrap();
    assert_eq!(
        store.get_chat_title("c1").unwrap(),
        Some("New conversation".to_string())
    );

    store
        .set_chat_title("c1", "Initial user onboarding")
        .unwrap();
    assert_eq!(
        store.get_chat_title("c1").unwrap(),
        Some("Initial user onboarding".to_string())
    );
    let rows = store.list_chats().unwrap();
    assert_eq!(rows[0].1, "Initial user onboarding");
    assert_eq!(
        rows[0].5, "2024-01-01T00:00:00Z",
        "retitling is not activity: updated_at still says when it was last said in"
    );

    // The title is the conversation's own; a chat that does not exist has none.
    store.set_chat_title("missing", "Nowhere").unwrap();
    assert_eq!(store.get_chat_title("missing").unwrap(), None);
}

/// A Side Question's conversation row is a real chat with its own messages, but
/// it carries `side_question_of` and never enters the sidebar/spotlight listing
/// or the archived/starred sets. Its origin is still readable from the row.
#[test]
fn test_side_question_chat_is_hidden_from_the_conversation_listing() {
    let store = Store::open_in_memory().unwrap();
    let ts = "2024-01-01T00:00:00Z";
    store.insert_chat("main", "Main", None, None, ts, ts).unwrap();
    store
        .insert_side_question_chat("side", "New side question", "main", ts, ts)
        .unwrap();

    let listed: Vec<String> = store
        .list_chats()
        .unwrap()
        .into_iter()
        .map(|row| row.0)
        .collect();
    assert_eq!(
        listed,
        vec!["main".to_string()],
        "the side question is not a sidebar conversation"
    );
    assert_eq!(
        store.get_chat_side_question_of("side").unwrap(),
        Some("main".to_string())
    );
    assert_eq!(store.get_chat_side_question_of("main").unwrap(), None);
    assert_eq!(
        store.get_chat_title("side").unwrap(),
        Some("New side question".to_string()),
        "the row is still a real conversation behind its origin"
    );
    assert!(
        store.list_child_chats().unwrap().is_empty(),
        "a side question is not a sub-agent child either"
    );
    assert!(store.archived_chat_ids().unwrap().is_empty());
    assert!(store.starred_chat_ids().unwrap().is_empty());
}

/// A conversation's reported token counts accumulate across its model calls and
/// are read back as one total. A provider that reports no cache accounting
/// leaves the cached figure absent rather than folding in a zero, and a chat
/// nothing has been reported for has no total at all (not a zero).
#[test]
fn test_chat_usage_accumulates_and_stays_absent_when_unreported() {
    let store = Store::open_in_memory().unwrap();
    store
        .insert_chat(
            "c1",
            "Demo",
            None,
            None,
            "2024-01-01T00:00:00Z",
            "2024-01-01T00:00:00Z",
        )
        .unwrap();
    assert_eq!(
        store.chat_usage("c1").unwrap(),
        None,
        "a chat with no reported usage has no total"
    );
    assert_eq!(store.chat_usage("missing").unwrap(), None);

    store.add_chat_usage("c1", 1_200, Some(900), 80).unwrap();
    store.add_chat_usage("c1", 300, None, 20).unwrap();

    let usage = store.chat_usage("c1").unwrap().expect("the total");
    assert_eq!(usage.input, 1_500);
    assert_eq!(
        usage.cached,
        Some(900),
        "the cache-sharing call left it as it was"
    );
    assert_eq!(usage.output, 100);
    assert_eq!(usage.total(), 1_600);
}

/// The latest context reading persists beside the running total and reads back
/// for the composer ring/popover after a restart; a chat that never reported
/// one stays absent rather than a zero.
#[test]
fn test_chat_context_roundtrips_and_stays_absent_before_reported() {
    let store = Store::open_in_memory().unwrap();
    store
        .insert_chat(
            "c1",
            "Demo",
            None,
            None,
            "2024-01-01T00:00:00Z",
            "2024-01-01T00:00:00Z",
        )
        .unwrap();
    assert_eq!(store.chat_context("c1").unwrap(), None);
    assert_eq!(store.chat_context("missing").unwrap(), None);

    let breakdown = crate::llm::ContextBreakdown {
        system_tokens: 6_100,
        tools_tokens: 9_300,
        message_tokens: 515_000,
    };
    store.set_chat_context("c1", 718_000, breakdown).unwrap();
    let context = store.chat_context("c1").unwrap().expect("the latest reading");
    assert_eq!(context.input, 718_000);
    assert_eq!(context.breakdown, breakdown);

    let second = crate::llm::ContextBreakdown {
        system_tokens: 6_200,
        tools_tokens: 9_400,
        message_tokens: 530_000,
    };
    store.set_chat_context("c1", 720_000, second).unwrap();
    let context = store.chat_context("c1").unwrap().expect("the latest reading");
    assert_eq!(context.input, 720_000, "the latest call replaces the previous one");
    assert_eq!(context.breakdown, second);
}

#[test]
fn test_credentials_roundtrip() {
    let store = Store::open_in_memory().unwrap();
    assert_eq!(store.get_credential("github_token").unwrap(), None);
    store.set_credential("github_token", "ghs_secret").unwrap();
    assert_eq!(
        store.get_credential("github_token").unwrap(),
        Some("ghs_secret".to_string())
    );
    assert_eq!(store.list_credential_names().unwrap(), vec!["github_token"]);
    // Upsert updates in place; the name set is unchanged.
    store.set_credential("github_token", "rotated").unwrap();
    assert_eq!(
        store.get_credential("github_token").unwrap(),
        Some("rotated".to_string())
    );
    assert_eq!(store.list_credential_names().unwrap(), vec!["github_token"]);
}

#[test]
fn test_access_grants_roundtrip() {
    let store = Store::open_in_memory().unwrap();
    store
        .insert_principal("p1", "user", "Ada", "2024-01-01T00:00:00Z")
        .unwrap();
    assert!(store.list_access("p1").unwrap().is_empty());

    store.grant_access("p1", "run", "workspace").unwrap();
    store.grant_access("p1", "read", "mcp:search").unwrap();
    let grants = store.list_access("p1").unwrap();
    assert_eq!(grants.len(), 2);
    assert!(grants
        .iter()
        .any(|(g, s, _)| g == "run" && s == "workspace"));

    assert!(store.revoke_access("p1", "run", "workspace").unwrap());
    assert!(!store.revoke_access("p1", "run", "workspace").unwrap());
    let grants = store.list_access("p1").unwrap();
    assert_eq!(grants.len(), 1);
    assert!(grants.iter().all(|(g, _, _)| g != "run"));
}

#[test]
fn test_agent_crud() {
    let store = Store::open_in_memory().unwrap();
    store
        .insert_agent(
            "a1",
            "test-agent",
            "{}",
            "2024-01-01T00:00:00Z",
            "2024-01-01T00:00:00Z",
        )
        .unwrap();
    let agents = store.list_agents().unwrap();
    assert_eq!(agents.len(), 1);
    assert_eq!(agents[0].1, "test-agent");
    assert!(store.get_agent("a1").unwrap().is_some());
    store.delete_agent("a1").unwrap();
    assert!(store.get_agent("a1").unwrap().is_none());
}

#[test]
fn test_worker_crud() {
    let store = Store::open_in_memory().unwrap();
    store
        .insert_worker(
            "w1",
            "vps",
            Some("localhost:8787"),
            "unpaired",
            None,
            "{}",
            "2024-01-01T00:00:00Z",
            "2024-01-01T00:00:00Z",
        )
        .unwrap();
    let workers = store.list_workers().unwrap();
    assert_eq!(workers.len(), 1);
    assert_eq!(workers[0].1, "vps");
    store.delete_worker("w1").unwrap();
    assert!(store.list_workers().unwrap().is_empty());
}

#[test]
fn test_chat_messages() {
    let store = Store::open_in_memory().unwrap();
    store
        .insert_chat(
            "c1",
            "Test",
            None,
            None,
            "2024-01-01T00:00:00Z",
            "2024-01-01T00:00:00Z",
        )
        .unwrap();
    store
        .insert_chat_message("m1", "c1", "user", "hello", None, "2024-01-01T00:00:01Z")
        .unwrap();
    let msgs = store.list_chat_messages("c1").unwrap();
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0].2, "hello");
}

/// A thinking model's chain of thought is stored beside its assistant message
/// and only read back for the messages that carried one.
#[test]
fn chat_messages_keep_the_reasoning_content_they_came_with() {
    let store = Store::open_in_memory().unwrap();
    store
        .insert_chat(
            "c1",
            "Test",
            None,
            None,
            "2024-01-01T00:00:00Z",
            "2024-01-01T00:00:00Z",
        )
        .unwrap();
    store
        .insert_chat_message(
            "m1",
            "c1",
            "assistant",
            "It is clean.",
            None,
            "2024-01-01T00:00:01Z",
        )
        .unwrap();
    store
        .insert_chat_message("m2", "c1", "user", "thanks", None, "2024-01-01T00:00:02Z")
        .unwrap();
    store
        .set_chat_message_reasoning("m1", "The file has no warnings.")
        .unwrap();

    let reasoning = store.list_chat_message_reasoning("c1").unwrap();

    assert_eq!(
        reasoning.get("m1").map(String::as_str),
        Some("The file has no warnings.")
    );
    assert!(
        !reasoning.contains_key("m2"),
        "a row without thinking is absent from the map"
    );
    // The reply itself is untouched: the thinking lives beside it, not in it.
    assert_eq!(store.list_chat_messages("c1").unwrap()[0].2, "It is clean.");
}

/// The sub-agent listing reads the child rows the sidebar leaves out, newest
/// first, with the parent's title and the child's own last message joined in.
/// A top-level conversation is not a sub-agent, so it never appears here.
#[test]
fn test_subagent_chats_join_parent_and_last_message() {
    let store = Store::open_in_memory().unwrap();
    store
        .insert_chat(
            "parent",
            "Parent talk",
            None,
            None,
            "2024-01-01T00:00:00Z",
            "2024-01-01T00:00:00Z",
        )
        .unwrap();
    store
        .insert_chat(
            "top",
            "Top talk",
            None,
            None,
            "2024-01-01T00:00:00Z",
            "2024-01-01T00:00:00Z",
        )
        .unwrap();
    store
        .insert_subagent_chat(
            "child-old",
            "Old child",
            "parent",
            None,
            None,
            "2024-01-01T00:00:01Z",
            "2024-01-01T00:00:05Z",
        )
        .unwrap();
    store
        .insert_subagent_chat(
            "child-new",
            "New child",
            "gone",
            None,
            None,
            "2024-01-01T00:00:02Z",
            "2024-01-01T00:00:10Z",
        )
        .unwrap();
    store
        .insert_chat_message(
            "m1",
            "child-old",
            "user",
            "first",
            None,
            "2024-01-01T00:00:03Z",
        )
        .unwrap();
    store
        .insert_chat_message(
            "m2",
            "child-old",
            "assistant",
            "last word",
            None,
            "2024-01-01T00:00:04Z",
        )
        .unwrap();

    let rows = store.list_subagent_chats(100).unwrap();
    assert_eq!(
        rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
        ["child-new", "child-old"],
        "children are newest first and top-level chats are not among them"
    );

    let old = &rows[1];
    assert_eq!(old.parent_chat_id, "parent");
    assert_eq!(old.parent_title.as_deref(), Some("Parent talk"));
    assert_eq!(old.message_count, 2);
    assert_eq!(old.last_message.as_deref(), Some("last word"));
    assert_eq!(old.last_role.as_deref(), Some("assistant"));
    assert_eq!(old.last_message_at.as_deref(), Some("2024-01-01T00:00:04Z"));

    let new = &rows[0];
    assert_eq!(
        new.parent_title, None,
        "a parent row that is gone has no title"
    );
    assert_eq!(new.message_count, 0);
    assert!(
        new.last_message.is_none() && new.last_role.is_none() && new.last_message_at.is_none(),
        "a child with no messages has no last-message facts"
    );

    // The cap belongs to the query, so it keeps the newest children.
    let capped = store.list_subagent_chats(1).unwrap();
    assert_eq!(capped.len(), 1);
    assert_eq!(capped[0].id, "child-new");

    // One chat row is readable on its own, child or not.
    let child = store.get_chat("child-old").unwrap().unwrap();
    assert_eq!(child.1, "Old child");
    assert_eq!(child.2.as_deref(), Some("parent"));
    assert!(store.get_chat("top").unwrap().unwrap().2.is_none());
    assert!(store.get_chat("missing").unwrap().is_none());
}

#[test]
fn test_mcp_server_crud() {
    let store = Store::open_in_memory().unwrap();
    store
        .insert_mcp_server(
            "mcp1",
            "files",
            "npm",
            Some("@modelcontextprotocol/server-files"),
            "{}",
            None,
            "[]",
            "[]",
            "2024-01-01T00:00:00Z",
            "2024-01-01T00:00:00Z",
        )
        .unwrap();
    let servers = store.list_mcp_servers().unwrap();
    assert_eq!(servers.len(), 1);
    assert_eq!(servers[0].1, "files");
}

#[test]
fn test_agent_memory_crud_roundtrip() {
    let store = Store::open_in_memory().unwrap();
    assert!(store.get_agent_memory("a1").unwrap().is_none());

    let mut memory = crate::agent_memory::AgentMemory::new("a1", "ship v1");
    memory.add_goal("implement memory");
    memory.record_decision("use sqlite", "simple");
    store.put_agent_memory(&memory).unwrap();

    let loaded = store.get_agent_memory("a1").unwrap().unwrap();
    assert_eq!(loaded.brief, "ship v1");
    assert_eq!(loaded.goals.len(), 1);
    assert_eq!(loaded.decisions.len(), 1);
    assert_eq!(loaded.version, memory.version);

    // Upsert updates in place.
    let mut updated = loaded.clone();
    updated.add_fact("new fact");
    store.put_agent_memory(&updated).unwrap();
    let reloaded = store.get_agent_memory("a1").unwrap().unwrap();
    assert_eq!(reloaded.facts.len(), 1);
    assert_eq!(store.list_agent_memories().unwrap().len(), 1);
}

#[test]
fn test_agent_memory_in_snapshot() {
    let store = Store::open_in_memory().unwrap();
    let mut memory = crate::agent_memory::AgentMemory::new("a1", "brief");
    memory.add_goal("goal");
    store.put_agent_memory(&memory).unwrap();

    let payload = store.export_snapshot_payload().unwrap();
    assert!(payload.tables.contains_key("agent_memory"));
    assert_eq!(payload.tables["agent_memory"].len(), 1);

    let store2 = Store::open_in_memory().unwrap();
    store2.import_snapshot_payload(payload).unwrap();
    let loaded = store2.get_agent_memory("a1").unwrap().unwrap();
    assert_eq!(loaded.brief, "brief");
    assert_eq!(loaded.goals.len(), 1);
}

#[test]
fn test_team_crud() {
    let store = Store::open_in_memory().unwrap();
    store
        .insert_team("t1", "Platform", "{}", "2024-01-01T00:00:00Z")
        .unwrap();
    let teams = store.list_teams().unwrap();
    assert_eq!(teams.len(), 1);
    assert_eq!(teams[0].1, "Platform");
    store.insert_team_member("t1", "a1").unwrap();
    let members = store.list_team_members("t1").unwrap();
    assert_eq!(members.len(), 1);
    assert_eq!(members[0].1, "a1");
}

#[test]
fn test_vault_secret_crud() {
    let store = Store::open_in_memory().unwrap();
    store
        .insert_vault_secret("api_key", b"secret", "{}", "2024-01-01T00:00:00Z")
        .unwrap();
    let secrets = store.list_vault_secrets().unwrap();
    assert_eq!(secrets.len(), 1);
    assert_eq!(secrets[0].0, "api_key");
    assert_eq!(secrets[0].1, b"secret");
}

#[test]
fn test_workflow_crud() {
    let store = Store::open_in_memory().unwrap();
    store
        .insert_workflow(
            "wf1",
            "Deploy",
            "Deploy app",
            "{}",
            "manual",
            true,
            "2024-01-01T00:00:00Z",
            "2024-01-01T00:00:00Z",
        )
        .unwrap();
    let workflows = store.list_workflows().unwrap();
    assert_eq!(workflows.len(), 1);
    assert_eq!(workflows[0].1, "Deploy");
    assert!(workflows[0].5);
    store.set_workflow_enabled("wf1", false).unwrap();
    assert!(!store.list_workflows().unwrap()[0].5);
    store.delete_workflow("wf1").unwrap();
    assert!(store.list_workflows().unwrap().is_empty());
}

#[test]
fn test_execution_crud() {
    let store = Store::open_in_memory().unwrap();
    store
        .insert_execution(
            "e1",
            Some("a1"),
            Some("w1"),
            "running",
            "{}",
            "2024-01-01T00:00:00Z",
            None,
        )
        .unwrap();
    let execs = store.list_executions().unwrap();
    assert_eq!(execs.len(), 1);
    assert_eq!(execs[0].3, "running");
}

#[test]
fn test_audit_log_roundtrip() {
    use crate::audit::{AuditCategory, AuditEntry};
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::open(tmp.path().join("store.db")).unwrap();
    let entry = AuditEntry::new(
        "audit-1",
        "2026-08-14T00:00:00Z",
        AuditCategory::Identity,
        "device-1",
        "cluster_created",
    )
    .with_detail("cluster_name", "prod");
    store.append_audit_log(&entry).unwrap();
    let loaded = store.list_audit_logs(Some(10)).unwrap();
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].action, "cluster_created");
    assert_eq!(loaded[0].details.get("cluster_name").unwrap(), "prod");
}

#[test]
fn test_snapshot_export_import_roundtrip() {
    use crate::snapshot::Snapshot;
    use crate::worker::WorkerId;

    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("store.db");
    let store1 = Store::open(&path).unwrap();
    store1.set_setting("hello", "world").unwrap();
    store1
        .insert_agent(
            "a1",
            "agent",
            "{}",
            "2024-01-01T00:00:00Z",
            "2024-01-01T00:00:00Z",
        )
        .unwrap();

    let key = crate::cluster_key::ClusterKey::generate();
    let worker_id = WorkerId::generate();
    let snapshot = Snapshot::from_store(&store1, &worker_id, &key).unwrap();

    let path2 = tmp.path().join("store2.db");
    let store2 = Store::open(&path2).unwrap();
    snapshot.restore_into_store(&store2, &key).unwrap();

    assert_eq!(
        store2.get_setting("hello").unwrap(),
        Some("world".to_string())
    );
    assert_eq!(store2.list_agents().unwrap().len(), 1);
}

#[test]
fn test_identity_wallet_roundtrip_in_snapshot() {
    use crate::cluster_key::ClusterKey;
    use crate::encrypted_wallet::IdentityWallet;
    use crate::snapshot::Snapshot;
    use crate::worker::WorkerId;

    let tmp = tempfile::tempdir().unwrap();
    let store1 = Store::open(tmp.path().join("store1.db")).unwrap();
    let identity = IdentityWallet::new(
        ClusterKey::generate().to_base64(),
        "test-cluster",
        "ca-cert-pem",
        "ca-key-pem",
    );
    let sealed = identity.seal(b"passphrase").unwrap();
    store1.set_cluster_wallet(&sealed).unwrap();

    let key = ClusterKey::generate();
    let worker_id = WorkerId::generate();
    let snapshot = Snapshot::from_store(&store1, &worker_id, &key).unwrap();

    let store2 = Store::open(tmp.path().join("store2.db")).unwrap();
    snapshot.restore_into_store(&store2, &key).unwrap();

    let loaded = store2
        .get_cluster_wallet()
        .unwrap()
        .expect("wallet missing");
    let opened = IdentityWallet::open(&loaded, b"passphrase").unwrap();
    assert_eq!(opened, identity);
}

#[test]
fn update_agent_changes_name_and_spec() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("store.db")).unwrap();
    let id = "agent-1";
    store
        .insert_agent(
            id,
            "Old",
            "{}",
            "2024-01-01T00:00:00Z",
            "2024-01-01T00:00:00Z",
        )
        .unwrap();
    let spec = r#"{"prompt":"hello"}"#;
    store
        .update_agent(id, "New", spec, "2024-02-01T00:00:00Z")
        .unwrap();
    let agent = store.get_agent(id).unwrap().unwrap();
    assert_eq!(agent.1, "New");
    assert_eq!(agent.2, spec);
}

/// An environment group is a thing of its own: it is created, listed with its
/// entries, edited in place by (group, name), and deleted with every entry it
/// holds. A group that is deleted takes its entries with it, and an entry that
/// is renamed does not leave the old name behind.
#[test]
fn test_secret_groups_roundtrip_and_lifecycle() {
    let store = Store::open_in_memory().unwrap();
    assert!(store.list_secret_groups().unwrap().is_empty());

    store
        .create_secret_group("g1", "production", "2024-01-01T00:00:00Z")
        .unwrap();
    store
        .create_secret_group("g2", "staging", "2024-01-01T00:00:00Z")
        .unwrap();

    // A fresh group has no entries, and comes back with an empty list rather
    // than being absent.
    let groups = store.list_secret_groups().unwrap();
    assert_eq!(groups.len(), 2, "both groups are listed, ordered by name");
    assert_eq!(groups[0].name, "production");
    assert_eq!(groups[1].name, "staging");
    assert!(groups[0].entries.is_empty());

    store
        .upsert_secret_entry("e1", "g1", "API_KEY", "sk-live", "2024-01-01T00:00:01Z")
        .unwrap();
    store
        .upsert_secret_entry("e2", "g1", "DB_URL", "postgres://x", "2024-01-01T00:00:02Z")
        .unwrap();
    store
        .upsert_secret_entry("e3", "g2", "API_KEY", "sk-stage", "2024-01-01T00:00:03Z")
        .unwrap();

    let production = store.get_secret_group("g1").unwrap().expect("production");
    assert_eq!(production.entries.len(), 2);
    // Entries are ordered by name, and each one belongs to its own group.
    assert_eq!(production.entries[0].name, "API_KEY");
    assert_eq!(production.entries[0].value, "sk-live");
    assert_eq!(production.entries[1].name, "DB_URL");
    assert!(production.entries.iter().all(|e| e.group_id == "g1"));
    let staging = store.get_secret_group("g2").unwrap().expect("staging");
    assert_eq!(staging.entries.len(), 1);
    assert_eq!(staging.entries[0].value, "sk-stage");

    // The same name in the same group edits the entry rather than duplicating
    // it; the same name in another group is a different entry.
    store
        .upsert_secret_entry("e9", "g1", "API_KEY", "sk-rotated", "2024-01-02T00:00:00Z")
        .unwrap();
    let production = store.get_secret_group("g1").unwrap().unwrap();
    assert_eq!(production.entries.len(), 2, "the name did not duplicate");
    assert_eq!(production.entries[0].value, "sk-rotated");

    // Renaming an entry removes the name it used to carry.
    assert!(store.delete_secret_entry_named("g1", "DB_URL").unwrap());
    assert!(!store.delete_secret_entry_named("g1", "DB_URL").unwrap());
    store
        .upsert_secret_entry(
            "e4",
            "g1",
            "DATABASE_URL",
            "postgres://y",
            "2024-01-02T00:00:01Z",
        )
        .unwrap();
    let names: Vec<String> = store
        .get_secret_group("g1")
        .unwrap()
        .unwrap()
        .entries
        .into_iter()
        .map(|e| e.name)
        .collect();
    assert_eq!(
        names,
        vec!["API_KEY".to_string(), "DATABASE_URL".to_string()]
    );

    // Removing one entry leaves the others. (`e2` is already gone: the rename
    // above removed the entry that carried `DB_URL`.)
    assert!(!store.delete_secret_entry("e2").unwrap());
    assert!(store.delete_secret_entry("e4").unwrap());
    assert!(!store.delete_secret_entry("e4").unwrap());
    assert_eq!(
        store.get_secret_group("g1").unwrap().unwrap().entries.len(),
        1
    );

    // Deleting a group removes its entries and leaves the other groups alone.
    assert!(store.delete_secret_group("g1").unwrap());
    assert!(!store.delete_secret_group("g1").unwrap());
    assert!(store.get_secret_group("g1").unwrap().is_none());
    let remaining = store.list_secret_groups().unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].name, "staging");
    assert_eq!(remaining[0].entries.len(), 1);
    assert!(
        store
            .list_secret_groups()
            .unwrap()
            .iter()
            .all(|g| g.entries.iter().all(|e| e.group_id != "g1")),
        "no entry outlives the group it belonged to"
    );
}

/// The sidebar's Archive action writes a real timestamp and the archived
/// listing reads exactly the top-level rows it names: clearing the stamp
/// restores the conversation, and a sub-agent's own chat row (which the sidebar
/// never lists) can be archived without leaking into the filter.
#[test]
fn test_chat_archived_roundtrip() {
    let store = Store::open_in_memory().unwrap();
    let ts = "2024-01-01T00:00:00Z";
    store.insert_chat("c1", "Demo", None, None, ts, ts).unwrap();
    store
        .insert_chat("c2", "Other", None, None, ts, ts)
        .unwrap();
    store
        .insert_subagent_chat("s1", "Child", "c1", None, None, ts, ts)
        .unwrap();

    assert!(store.archived_chat_ids().unwrap().is_empty());
    assert_eq!(store.get_chat_archived("c1").unwrap(), None);

    store
        .set_chat_archived("c1", Some("2024-02-01T00:00:00Z"))
        .unwrap();
    assert_eq!(
        store.get_chat_archived("c1").unwrap(),
        Some("2024-02-01T00:00:00Z".to_string())
    );
    assert_eq!(store.archived_chat_ids().unwrap(), vec!["c1".to_string()]);
    assert_eq!(
        store.get_chat_archived("c2").unwrap(),
        None,
        "archiving one conversation leaves the others alone"
    );

    // A sub-agent's own chat carries `parent_chat_id`; the sidebar never lists
    // it, so it never reaches the archived filter either.
    store
        .set_chat_archived("s1", Some("2024-02-01T00:00:00Z"))
        .unwrap();
    assert_eq!(store.archived_chat_ids().unwrap(), vec!["c1".to_string()]);

    // Restoring clears the stamp: the id leaves the archived set and the row
    // returns to its normal slot.
    store.set_chat_archived("c1", None).unwrap();
    assert!(store.archived_chat_ids().unwrap().is_empty());
    assert_eq!(store.get_chat_archived("c1").unwrap(), None);

    // Unknown conversations are a no-op rather than an error.
    store.set_chat_archived("missing", Some(ts)).unwrap();
    assert_eq!(store.get_chat_archived("missing").unwrap(), None);
}

/// The Star/Unstar menu row persists a pin: the Starred block reads the
/// `starred_chat_ids` set, and only top-level conversations are in it (a
/// sub-agent's own chat row is never a sidebar card).
#[test]
fn test_chat_starred_roundtrip() {
    let store = Store::open_in_memory().unwrap();
    let ts = "2024-01-01T00:00:00Z";
    store.insert_chat("c1", "Demo", None, None, ts, ts).unwrap();
    store
        .insert_chat("c2", "Other", None, None, ts, ts)
        .unwrap();
    store
        .insert_subagent_chat("s1", "Child", "c1", None, None, ts, ts)
        .unwrap();

    assert!(store.starred_chat_ids().unwrap().is_empty());
    assert!(!store.get_chat_starred("c1").unwrap());

    store.set_chat_starred("c1", true).unwrap();
    assert!(store.get_chat_starred("c1").unwrap());
    assert_eq!(store.starred_chat_ids().unwrap(), vec!["c1".to_string()]);
    assert!(
        !store.get_chat_starred("c2").unwrap(),
        "starring one conversation leaves the others alone"
    );

    store.set_chat_starred("s1", true).unwrap();
    assert_eq!(
        store.starred_chat_ids().unwrap(),
        vec!["c1".to_string()],
        "a sub-agent's own chat is not a sidebar pin"
    );

    store.set_chat_starred("c1", false).unwrap();
    assert!(store.starred_chat_ids().unwrap().is_empty());

    // Unknown conversations are a no-op rather than an error.
    store.set_chat_starred("missing", true).unwrap();
    assert!(!store.get_chat_starred("missing").unwrap());
}

/// A store created before the sidebar menu existed gains the two new `chats`
/// columns on the next open, and its old rows read as listed/unstarred (the
/// `ALTER TABLE` idiom the other columns already use).
#[test]
fn test_legacy_chats_table_gains_the_new_columns() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("legacy.db");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            r#"
            CREATE TABLE chats (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                provider TEXT,
                model TEXT,
                agent_id TEXT,
                worker_id TEXT,
                workspace_routing TEXT,
                medium_id TEXT,
                parent_chat_id TEXT,
                working_dir TEXT,
                usage_input INTEGER NOT NULL DEFAULT 0,
                usage_output INTEGER NOT NULL DEFAULT 0,
                usage_cached INTEGER,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            ) STRICT;
            INSERT INTO chats (id, title, created_at, updated_at)
                VALUES ('old', 'Old conversation', '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z');
            "#,
        )
        .unwrap();
    }

    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.get_chat_archived("old").unwrap(),
        None,
        "an old row is listed normally"
    );
    assert!(
        !store.get_chat_starred("old").unwrap(),
        "an old row is not starred"
    );
    assert!(store.archived_chat_ids().unwrap().is_empty());
    assert!(store.starred_chat_ids().unwrap().is_empty());

    // The columns are writable on the migrated table, so both new actions work
    // on a store that predates them.
    store
        .set_chat_archived("old", Some("2024-02-01T00:00:00Z"))
        .unwrap();
    store.set_chat_starred("old", true).unwrap();
    assert_eq!(store.archived_chat_ids().unwrap(), vec!["old".to_string()]);
    assert_eq!(store.starred_chat_ids().unwrap(), vec!["old".to_string()]);
}

/// Paged history reads only the newest page through the `(chat_id, seq)`
/// index, then walks older pages from the cursor. A 5k-row conversation never
/// loads in full, and another conversation's rows never leak into the page.
#[test]
fn paged_chat_history_walks_back_from_a_seq_cursor() {
    let store = Store::open_in_memory().unwrap();
    store
        .insert_chat(
            "c1",
            "Long",
            None,
            None,
            "2024-01-01T00:00:00Z",
            "2024-01-01T00:00:00Z",
        )
        .unwrap();
    store
        .insert_chat(
            "c2",
            "Other",
            None,
            None,
            "2024-01-01T00:00:00Z",
            "2024-01-01T00:00:00Z",
        )
        .unwrap();
    for index in 0..5_000 {
        store
            .insert_chat_message(
                &format!("m{index}"),
                "c1",
                if index % 2 == 0 { "user" } else { "assistant" },
                &format!("row {index}"),
                None,
                &format!("2024-01-01T00:{:02}:{:02}Z", index / 60, index % 60),
            )
            .unwrap();
    }
    store
        .insert_chat_message(
            "other",
            "c2",
            "user",
            "not mine",
            None,
            "2024-01-01T00:00:01Z",
        )
        .unwrap();

    let latest = store.list_chat_messages_page("c1", None, 40).unwrap();
    assert_eq!(latest.messages.len(), 40, "only the latest page is read");
    assert_eq!(latest.messages[0].2, "row 4960");
    assert_eq!(latest.messages[39].2, "row 4999");
    assert!(latest.has_more, "the rest of the conversation is older");
    let cursor = latest
        .before_cursor
        .expect("the oldest row names the cursor");

    let older = store
        .list_chat_messages_page("c1", Some(cursor), 40)
        .unwrap();
    assert_eq!(older.messages.len(), 40);
    assert_eq!(older.messages[0].2, "row 4920");
    assert_eq!(older.messages[39].2, "row 4959");
    assert!(older.has_more);

    // Walk to the start: every page is contiguous and the last one says there
    // is nothing older.
    let mut cursor = Some(cursor);
    let mut seen = latest.messages.len();
    loop {
        let page = store.list_chat_messages_page("c1", cursor, 500).unwrap();
        seen += page.messages.len();
        if !page.has_more {
            assert_eq!(seen, 5_000, "paging covers the whole conversation");
            assert_eq!(page.messages[0].2, "row 0");
            break;
        }
        cursor = page.before_cursor;
    }
    assert!(
        !latest.messages.iter().any(|row| row.0 == "other"),
        "another conversation's rows never appear"
    );

    // The page query is an index walk, not a table scan.
    let plan: Vec<String> = {
        let conn = store.conn.lock();
        let mut stmt = conn
            .prepare(
                "EXPLAIN QUERY PLAN SELECT id FROM chat_messages \
                 WHERE chat_id = ?1 AND (?2 IS NULL OR seq < ?2) \
                 ORDER BY seq DESC LIMIT ?3",
            )
            .unwrap();
        stmt.query_map(rusqlite::params!["c1", None::<i64>, 41i64], |row| {
            row.get::<_, String>(3)
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
    };
    assert!(
        plan.iter()
            .any(|line| line.contains("idx_chat_messages_chat_seq")),
        "the page query uses the (chat_id, seq) index: {plan:?}"
    );
    assert!(
        !plan.iter().any(|line| line.contains("SCAN chat_messages")),
        "the page query never scans the whole table: {plan:?}"
    );
}

/// 766: the dev fixture writes deterministic closed turns directly, and the
/// paged reader walks them without loading the whole table.
#[test]
fn synthetic_fixture_seeds_closed_turns_for_paging() {
    let store = Store::open_in_memory().unwrap();
    store
        .seed_synthetic_chat("seed", "Synthetic", 200)
        .unwrap();
    let page = store
        .list_chat_messages_page("seed", None, 12)
        .unwrap();
    assert_eq!(page.messages.len(), 12);
    assert!(page.has_more);
    assert!(page
        .messages
        .iter()
        .any(|row| row.2.contains("unique-marker-")));
}
