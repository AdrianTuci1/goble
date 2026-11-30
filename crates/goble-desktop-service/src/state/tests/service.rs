use goble_core::agent::Trigger;
use goble_core::protocol::WorkerMessage;
use goble_core::store::Store;
use goble_core::workflow::WorkflowStep;

use crate::state::*;

use super::tmp_state;

#[test]
fn test_state_add_worker() {
    let (_dir, state) = tmp_state();
    let wid = WorkerId::generate();
    state
        .add_worker(
            wid.clone(),
            "vps".to_string(),
            "wss://localhost:8787/ws".to_string(),
        )
        .unwrap();
    let workers = state.list_workers();
    assert_eq!(workers.len(), 1);
    assert_eq!(workers[0].name, "vps");
    assert!(!workers[0].paired);
    state.remove_worker(&wid);
    assert!(state.list_workers().is_empty());
}

#[test]
fn test_state_logs_and_chat() {
    let (_dir, state) = tmp_state();
    state.add_log("hello");
    assert_eq!(state.get_logs().len(), 1);
    let chat_id = state.create_chat("Test chat", None, None).unwrap();
    state
        .add_chat_message(&chat_id, "user", "hello agent")
        .unwrap();
    let msgs = state.list_chat_messages(&chat_id).unwrap();
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0].role, "user");
    assert_eq!(msgs[0].content, "hello agent");
}

#[test]
fn test_state_agent_and_workflow() {
    let (_dir, state) = tmp_state();
    let agent = state
        .create_agent("greeter", "say hello", Some("test agent"), vec![])
        .unwrap();
    assert_eq!(state.list_agents().len(), 1);
    let step = WorkflowStep {
        id: uuid::Uuid::new_v4().to_string(),
        name: "greet".to_string(),
        agent_id: AgentId(agent.id.clone()),
        input_template: "Greet the user".to_string(),
        depends_on: vec![],
    };
    let wf = state
        .create_workflow("hello", "Hello workflow", vec![step], Trigger::Manual)
        .unwrap();
    assert_eq!(state.list_workflows().len(), 1);
    assert_eq!(wf.steps.len(), 1);
    state.delete_workflow(&WorkflowId(wf.id)).unwrap();
    assert!(state.list_workflows().is_empty());
    state.delete_agent(&AgentId(agent.id)).unwrap();
    assert!(state.list_agents().is_empty());
}

/// A workflow's turns and a chat with no pane directory work under the app
/// home's worktrees root, never in the directory the app was launched from.
#[test]
fn agent_workspaces_live_under_the_worktrees_root() {
    let (dir, state) = tmp_state();
    state.set_worktrees_root(dir.path().join("worktrees"));

    let workflow = state
        .agent_workspace("workflows", "Daily report")
        .expect("a state with a home has a worktrees root");
    assert_eq!(
        workflow,
        dir.path().join("worktrees/workflows/daily-report")
    );
    assert!(workflow.is_dir(), "the workspace is created on demand");

    let chat = state.agent_workspace("chats", "0dcb4f28-aaaa").unwrap();
    assert_eq!(chat, dir.path().join("worktrees/chats/0dcb4f28-aaaa"));

    // No home, no redirect: a bare state leaves the harness on its own workspace.
    let (_dir2, bare) = tmp_state();
    assert!(bare.agent_workspace("workflows", "x").is_none());
}

#[test]
fn test_state_team_and_vault() {
    let (_dir, state) = tmp_state();
    state.set_vault_passphrase("passphrase".to_string());
    state.set_vault_secret("api_key", "sk-123").unwrap();
    assert_eq!(state.list_vault_secrets().len(), 1);
    state
        .create_team("team1", "Platform", "{}", vec!["a1".to_string()])
        .unwrap();
    assert_eq!(state.list_teams().len(), 1);
}

#[test]
fn test_worker_message_handling() {
    let (_dir, state) = tmp_state();
    let wid = WorkerId::generate();
    state
        .add_worker(
            wid.clone(),
            "vps".to_string(),
            "ws://localhost:8787/ws".to_string(),
        )
        .unwrap();
    state.handle_worker_message(&wid, WorkerMessage::Paired);
    assert!(state.list_workers()[0].paired);
    state.handle_worker_message(
        &wid,
        WorkerMessage::AgentLog {
            trace_id: "t1".to_string(),
            step_id: "s1".to_string(),
            level: goble_core::execution::LogLevel::Info,
            message: "hello".to_string(),
        },
    );
    assert_eq!(state.get_logs().len(), 2);
}

#[test]
fn test_agent_workflow_team_vault_roundtrip() {
    let (_dir, state) = tmp_state();
    state.set_vault_passphrase("secret".to_string());
    let agent = state
        .create_agent("greeter", "say hello", Some("test agent"), vec![])
        .unwrap();
    let step = WorkflowStep {
        id: uuid::Uuid::new_v4().to_string(),
        name: "greet".to_string(),
        agent_id: AgentId(agent.id.clone()),
        input_template: "Greet the user".to_string(),
        depends_on: vec![],
    };
    let wf = state
        .create_workflow(
            "hello",
            "Hello workflow",
            vec![step],
            goble_core::agent::Trigger::Manual,
        )
        .unwrap();
    assert_eq!(state.list_agents().len(), 1);
    assert_eq!(state.list_workflows().len(), 1);

    state
        .create_team("team1", "Platform", "{}", vec![agent.id.clone()])
        .unwrap();
    assert_eq!(state.list_teams().len(), 1);
    assert_eq!(state.list_teams()[0].members.len(), 1);

    state.set_vault_secret("api_key", "sk-123").unwrap();
    assert_eq!(state.list_vault_secrets().len(), 1);

    state.delete_workflow(&WorkflowId(wf.id)).unwrap();
    state.delete_agent(&AgentId(agent.id)).unwrap();
    assert!(state.list_workflows().is_empty());
    assert!(state.list_agents().is_empty());
}

#[test]
fn test_persistence_roundtrip() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::open(tmp.path().join("store.db")).unwrap();
    let state = DesktopState::new(
        store,
        crate::thread_store::ThreadStore::new(tmp.path().join("threads")).unwrap(),
    );
    state.set_vault_passphrase("p".to_string());
    let agent = state.create_agent("a", "prompt", None, vec![]).unwrap();
    let step = WorkflowStep {
        id: uuid::Uuid::new_v4().to_string(),
        name: "s".to_string(),
        agent_id: AgentId(agent.id.clone()),
        input_template: "in".to_string(),
        depends_on: vec![],
    };
    state
        .create_workflow("wf", "desc", vec![step], goble_core::agent::Trigger::Manual)
        .unwrap();
    state
        .create_team("t", "Team", "{}", vec![agent.id])
        .unwrap();
    state.set_vault_secret("k", "v").unwrap();

    let state2 = DesktopState::new(
        Store::open(tmp.path().join("store.db")).unwrap(),
        crate::thread_store::ThreadStore::new(tmp.path().join("threads")).unwrap(),
    );
    state2.load_from_store().unwrap();
    assert_eq!(state2.list_agents().len(), 1);
    assert_eq!(state2.list_workflows().len(), 1);
    assert_eq!(state2.list_teams().len(), 1);
    assert_eq!(state2.list_vault_secrets().len(), 1);
}

#[test]
fn test_cluster_identity_encrypted_roundtrip() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::open(tmp.path().join("store.db")).unwrap();
    let state = DesktopState::new(
        store,
        crate::thread_store::ThreadStore::new(tmp.path().join("threads")).unwrap(),
    );
    let identity = state.create_cluster("test-cluster", "secret-pass").unwrap();
    assert!(!identity.cluster_name.is_empty());

    let state2 = DesktopState::new(
        Store::open(tmp.path().join("store.db")).unwrap(),
        crate::thread_store::ThreadStore::new(tmp.path().join("threads")).unwrap(),
    );
    assert!(state2.has_stored_cluster_identity());
    assert!(state2.unlock_cluster_identity("wrong").is_err());
    assert!(state2.unlock_cluster_identity("secret-pass").unwrap());
    let loaded = state2.get_cluster_identity().unwrap();
    assert_eq!(loaded.cluster_name, identity.cluster_name);
}

#[test]
fn migrate_legacy_chats_creates_threads() {
    let (_dir, state) = tmp_state();
    // Create a legacy chat with two messages
    state.create_chat("legacy chat", None, None).unwrap();
    let chats = state.list_chats();
    let chat = &chats[0];
    state.add_chat_message(&chat.id, "user", "hello").unwrap();
    state
        .add_chat_message(&chat.id, "user", "hi there")
        .unwrap();

    let threads = state.migrate_legacy_chats_to_threads().unwrap();
    assert_eq!(threads.len(), 1);
    let summary = &threads[0];
    assert_eq!(summary.title, "legacy chat");

    let messages = state
        .thread_store()
        .list_messages(&goble_core::thread::ThreadId(summary.id.clone()))
        .unwrap();
    assert_eq!(messages.len(), 2);
}

/// A conversation's title is written to the store, into the in-memory list the
/// sidebar is built from, and onto the bus as `chats:updated` — the write path
/// a subject derived from the conversation's own content takes, so the app
/// re-reads the list and shows the new subject.
#[test]
fn setting_a_chat_title_reaches_the_store_the_list_and_the_bus() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open_in_memory().unwrap();
    let state = DesktopState::new(
        store.clone(),
        crate::thread_store::ThreadStore::new(dir.path()).unwrap(),
    );
    let bus = Arc::new(crate::event_bus::CollectingEventBus::new());
    state.set_event_bus(bus.clone());
    let chat_id = state
        .create_chat("New conversation", None, None)
        .expect("create chat");
    // The creation's own event is taken away, so the one below is this write's.
    bus.take_events();

    state
        .set_chat_title(&chat_id, "Initial user onboarding")
        .expect("retitle the conversation");

    assert_eq!(
        store.get_chat_title(&chat_id).unwrap(),
        Some("Initial user onboarding".to_string()),
        "the title is durable"
    );
    assert_eq!(
        state.list_chats()[0].title,
        "Initial user onboarding",
        "the list the sidebar is built from carries it"
    );
    let events = bus.take_events();
    assert!(
        events.iter().any(|(name, _)| name == "chats:updated"),
        "the write is announced so the app re-reads the list: {events:?}"
    );

    // Retitling one conversation leaves its neighbours' titles alone.
    let other = state.create_chat("Kept", None, None).expect("create chat");
    state
        .set_chat_title(&chat_id, "Sidebar subjects")
        .expect("retitle again");
    let listed = state.list_chats();
    let kept = listed
        .iter()
        .find(|c| c.id == other)
        .expect("the other chat");
    assert_eq!(kept.title, "Kept");
    assert_eq!(
        store.get_chat_title(&chat_id).unwrap(),
        Some("Sidebar subjects".to_string())
    );
}

/// The desktop exposes the store's paged history without loading a whole
/// conversation: the latest page reports its cursor and `has_more`, and the
/// older page continues exactly where it stopped.
#[test]
fn paged_history_returns_latest_then_older_pages() {
    let (_dir, state) = tmp_state();
    let chat_id = state.create_chat("Paged", None, None).unwrap();
    for index in 0..120 {
        state
            .add_chat_message(&chat_id, "user", &format!("row {index}"))
            .unwrap();
    }
    let latest = state.list_chat_messages_page(&chat_id, None, 50).unwrap();
    assert_eq!(latest.messages.len(), 50);
    assert_eq!(latest.messages[0].content, "row 70");
    assert_eq!(latest.messages[49].content, "row 119");
    assert!(latest.has_more);
    let older = state
        .list_chat_messages_page(&chat_id, latest.before_cursor, 50)
        .unwrap();
    assert_eq!(older.messages[0].content, "row 20");
    assert_eq!(older.messages[49].content, "row 69");
    assert!(older.has_more);
    let first = state
        .list_chat_messages_page(&chat_id, older.before_cursor, 50)
        .unwrap();
    assert_eq!(first.messages.len(), 20);
    assert_eq!(first.messages[0].content, "row 0");
    assert!(!first.has_more);
}
