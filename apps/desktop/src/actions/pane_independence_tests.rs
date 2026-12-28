use super::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use goble_core::store::Store;
use goble_desktop_service::DesktopState;
use goble_desktop_service::ThreadStore;
use goble_ui::platform::WindowControl;

use crate::media::MediaState;
use crate::state::{UiState, NEW_AGENT_TAB_LABEL};
use crate::ui::{AppTab, Pane, PaneKind, SettingsCategory, UiActions, WorkspaceRouting};

fn desktop_state() -> (Arc<DesktopState>, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = DesktopState::new(
        Store::open_in_memory().expect("store"),
        ThreadStore::new(dir.path()).expect("thread store"),
    );
    (state, dir)
}

fn build(
    desktop: &Arc<DesktopState>,
) -> (Rc<RefCell<UiState>>, UiActions, Rc<RefCell<MediaState>>) {
    let state = Rc::new(RefCell::new(UiState::from_desktop(desktop)));
    let media = Rc::new(RefCell::new(MediaState::mock()));
    let actions = make_actions(
        Rc::clone(&state),
        Some(Arc::clone(desktop)),
        Rc::clone(&media),
        WindowControl::default(),
        Rc::new(RefCell::new(1.0)),
    );
    (state, actions, media)
}

/// Give Remote somewhere to run, so choosing it selects the environment
/// instead of opening its configuration. A gateway is the fixture with no
/// provider API behind it.
fn configure_remote(desktop: &Arc<DesktopState>, dir: &tempfile::TempDir) {
    desktop.set_config_path(dir.path().join("config.toml"));
    let mut config = desktop.config();
    config.remote.mode = goble_core::config::RemoteMode::Gateway;
    config.remote.gateway_url = Some("https://gateway.example.com".to_string());
    config.remote.worker_token = Some("wt-test".to_string());
    desktop
        .save_config(&config)
        .expect("save the remote config");
}

/// Make the app a configured one — provider `mock` plus a key, so a turn
/// actually runs — and hand back the runtime for the test to enter. A prompt
/// with no runnable model is not persisted at all (`chat_flow`), so every test
/// that expects messages to land calls this first.
fn configured(state: &Rc<RefCell<UiState>>) -> tokio::runtime::Runtime {
    let runtime = tokio::runtime::Runtime::new().expect("build runtime");
    let mut s = state.borrow_mut();
    s.settings_llm_provider = "mock".to_string();
    s.settings_llm_api_key = "test-key".to_string();
    runtime
}

/// Wait until `conversation` holds at least `count` messages, so a test can
/// assert on the turn the provider writes on its background task.
fn wait_for_messages(desktop: &DesktopState, conversation: &str, count: usize) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while desktop
        .list_chat_messages(conversation)
        .map(|m| m.len())
        .unwrap_or(0)
        < count
    {
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for {count} messages in {conversation}"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn split_binds_new_pane_to_a_distinct_conversation() {
    let (desktop, _dir) = desktop_state();
    let chat_id = desktop
        .create_chat("Initial", None, None)
        .expect("create chat");
    let (state, actions, _media) = build(&desktop);

    (actions.on_split_right.borrow_mut())();

    let s = state.borrow();
    assert_eq!(s.active_pane_id, 3, "split creates + focuses a new leaf");
    let conv1 = s
        .pane_sessions
        .get(&1)
        .map(|x| x.conversation_id.clone())
        .unwrap_or_default();
    let conv3 = s
        .pane_sessions
        .get(&3)
        .map(|x| x.conversation_id.clone())
        .unwrap_or_default();
    assert!(!conv3.is_empty(), "split pane binds a new conversation");
    assert_ne!(conv1, conv3, "two panes never share a conversation");
    assert!(
        !s.pane_sessions.get(&3).unwrap().path.is_empty(),
        "new pane initializes a cwd"
    );
    assert_eq!(
        s.selected_id.as_deref(),
        Some(conv3.as_str()),
        "selected_id mirrors the active pane's conversation"
    );
    drop(s);
    let _ = chat_id;
}

/// The split-right chord opens an agent chat pane, never the removed main
/// terminal pane: the new leaf is a chat leaf with its own conversation and no
/// interactive terminal session is started.
#[test]
fn split_right_opens_a_chat_pane_never_a_terminal() {
    let (desktop, _dir) = desktop_state();
    let (state, actions, _media) = build(&desktop);

    (actions.on_split_right.borrow_mut())();

    let s = state.borrow();
    let pane = s.active_pane_id;
    assert!(
        matches!(
            s.spaces[0].root,
            Pane::Split { ref second, .. }
                if matches!(**second, Pane::Leaf { kind: PaneKind::Chat, .. })
        ),
        "the new leaf is a chat pane"
    );
    assert!(
        s.pane_owns_conversation(pane),
        "the split pane owns its own conversation"
    );
    assert!(
        s.terminal.borrow().sessions.is_empty(),
        "no main-work-area terminal shell is started by a split"
    );
}

/// A TUI harness typed at the shell's prompt is opened in the agent view. The
/// launch becomes a conversation with that harness in the sidebar, and the pane
/// switches to it, so the CLI's own screen is not the surface the user works
/// in.
#[test]
fn a_shell_line_that_launches_a_tui_harness_opens_its_agent_view() {
    let (desktop, _dir) = desktop_state();
    let (state, actions, _media) = build(&desktop);
    let pane_id = state.borrow().active_pane_id;

    // The pane only opens a harness whose program it can run. The line names
    // `claude` by a path that exists in this test, so the check does not depend
    // on the machine having the real CLI — the catalog matches the base name.
    let (_claude_dir, claude) = installed_claude();
    (actions.on_shell_line.borrow_mut())(pane_id, claude.clone());

    let s = state.borrow();
    assert!(
        s.pane_controls(pane_id).harness_mode,
        "the launched harness is open in the pane"
    );
    assert!(
        matches!(
            s.pane_view(pane_id),
            goble_terminal::blocks::BlockView::Agent { .. }
        ),
        "the pane draws the launched harness's agent view"
    );
    assert!(s.composer_focused, "the agent input takes the keyboard");
    let conversation_id = s
        .pane_sessions
        .get(&pane_id)
        .map(|session| session.conversation_id.clone())
        .expect("the pane owns the conversation it launched");
    let chat = desktop
        .list_chats()
        .into_iter()
        .find(|chat| chat.id == conversation_id)
        .expect("the launch is a conversation in the sidebar");
    assert_eq!(
        chat.provider.as_deref(),
        Some("claude"),
        "the conversation carries the harness it launched"
    );
}

/// A shell line that names a harness this machine does not have stays a shell
/// line: no conversation is bound and no agent view opens, so the shell's own
/// `command not found` is the answer the user sees.
#[test]
fn a_shell_line_for_a_missing_harness_stays_a_shell_line() {
    let (desktop, _dir) = desktop_state();
    let (state, actions, _media) = build(&desktop);
    let pane_id = state.borrow().active_pane_id;

    // The base name names a harness; the path is not there, the way `pi` is not
    // on a machine that never installed it.
    (actions.on_shell_line.borrow_mut())(pane_id, "/definitely/not/here/pi".to_string());

    let s = state.borrow();
    assert!(
        !s.pane_controls(pane_id).harness_mode,
        "no harness view opens for a program that is not installed"
    );
    assert!(
        matches!(
            s.pane_view(pane_id),
            goble_terminal::blocks::BlockView::Terminal
        ),
        "the pane stays on its terminal, where the shell reports the missing program"
    );
}

/// Clicking a file in the explorer opens it in a pane of its own beside the
/// active one, in the tab on screen — and a second click while that view is up
/// loads the other file into the same pane instead of tiling the tab with them.
#[test]
fn a_file_click_opens_the_side_files_tab_and_a_second_click_retargets_it() {
    let (desktop, _dir) = desktop_state();
    let (state, actions, _media) = build(&desktop);
    let pane = state.borrow().active_pane_id;
    let max = state.borrow().spaces[0].root.max_id();

    (actions.on_explorer_file_click.borrow_mut())("/tmp/one.rs".to_string());
    {
        let s = state.borrow();
        assert_eq!(s.active_pane_id, pane, "the main pane is not retargeted");
        assert_eq!(s.spaces[0].root.max_id(), max, "a file click opens no pane");
        assert_eq!(
            s.active_side_tab_kind(),
            crate::state::SideTabKind::Files,
            "the Files side tab opens"
        );
        assert_eq!(s.side_file.as_deref(), Some("/tmp/one.rs"));
        assert!(s.right_sidebar_open);
    }

    (actions.on_explorer_file_click.borrow_mut())("/tmp/two.rs".to_string());
    let s = state.borrow();
    assert_eq!(s.side_file.as_deref(), Some("/tmp/two.rs"));
    assert_eq!(
        s.spaces[0].root.max_id(),
        max,
        "a second click still opens no pane"
    );
}

#[test]
fn send_routes_to_active_pane_conversation() {
    let (desktop, _dir) = desktop_state();
    let chat_id = desktop
        .create_chat("Initial", None, None)
        .expect("create chat");
    let (state, actions, _media) = build(&desktop);

    (actions.on_split_right.borrow_mut())();
    let conv3 = {
        state
            .borrow()
            .pane_sessions
            .get(&3)
            .unwrap()
            .conversation_id
            .clone()
    };
    assert_ne!(conv3, chat_id);

    // The turn runs on the pane's own conversation, not pane 1's.
    let rt = configured(&state);
    let _guard = rt.enter();
    (actions.on_composer_change.borrow_mut())("hi".to_string());
    (actions.on_send_message.borrow_mut())("hi".to_string());

    wait_for_messages(&desktop, &conv3, 2);
    let messages3 = desktop.list_chat_messages(&conv3).expect("list pane 3");
    assert_eq!(messages3.len(), 2);
    assert_eq!(messages3[0].role, "user");
    assert_eq!(messages3[1].role, "assistant");
    let messages1 = desktop.list_chat_messages(&chat_id).expect("list pane 1");
    assert_eq!(messages1.len(), 0, "pane 1's conversation stays untouched");
}

/// A plain-Enter send into a pane with no binding of its own (a restored
/// layout, or a pane the store no longer knows) runs on the sidebar's
/// selection, and records that conversation on the pane before the turn
/// starts. The turn's `chat:*` events then resolve to this pane even if the
/// focus moves elsewhere before they arrive.
#[test]
fn plain_enter_records_the_sidebar_fallback_on_the_pane() {
    let (desktop, _dir) = desktop_state();
    let previous = desktop
        .create_chat("Previous", None, None)
        .expect("create chat");
    let (state, actions, _media) = build(&desktop);
    {
        let mut s = state.borrow_mut();
        s.pane_sessions.get_mut(&1).unwrap().conversation_id.clear();
        s.selected_id = Some(previous.clone());
        assert!(
            !s.pane_owns_conversation(1),
            "pane 1 owns no conversation of its own"
        );
        assert_eq!(
            s.pane_conversation_id(1).as_deref(),
            Some(previous.as_str()),
            "the sidebar's selection is what a send falls back to"
        );
    }

    let rt = configured(&state);
    let _guard = rt.enter();
    (actions.on_send_message.borrow_mut())("continue here".to_string());

    {
        let s = state.borrow();
        assert_eq!(
            s.pane_sessions.get(&1).map(|x| x.conversation_id.as_str()),
            Some(previous.as_str()),
            "the pane records the conversation the turn actually ran on"
        );
        assert!(s.pane_owns_conversation(1), "the pane owns it now");
        assert_eq!(
            s.pane_id_for_conversation(&previous),
            Some(1),
            "the turn's events resolve to the pane that sent it"
        );
    }
    wait_for_messages(&desktop, &previous, 2);
}

#[test]
fn cmd_enter_appends_to_the_pane_conversation() {
    let (desktop, _dir) = desktop_state();
    let (state, actions, _media) = build(&desktop);
    // Bind pane 1 to an initial conversation: the pane owns it, so Cmd/Ctrl+Enter
    // appends to the thread the user is on instead of starting another one. (A
    // pane that owns *no* conversation starts one — see
    // `cmd_enter_opens_a_new_conversation_instead_of_adopting_the_selected_one`.)
    let initial = desktop
        .create_chat("Initial", None, None)
        .expect("create chat");
    state
        .borrow_mut()
        .bind_active_pane_conversation(initial.clone(), Some(&desktop));
    let initial = state.borrow().pane_conversation_id(1).unwrap();

    // Cmd/Ctrl+Enter keeps the turn on the pane's own conversation; it does
    // NOT create a new conversation.
    let rt = configured(&state);
    let _guard = rt.enter();
    (actions.on_cmd_enter.borrow_mut())("hello from cmd+enter".to_string());

    let conv = state.borrow().pane_conversation_id(1).unwrap();
    assert_eq!(
        conv, initial,
        "Cmd+Enter reuses the pane's own conversation"
    );
    wait_for_messages(&desktop, &conv, 2);
    let msgs = desktop.list_chat_messages(&conv).expect("list conv");
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[0].role, "user");
    assert_eq!(msgs[1].role, "assistant");
}

/// Cmd/Ctrl+Enter opens a conversation *for the pane* when the pane owns none,
/// even though `pane_conversation_id` would answer with the sidebar's previously
/// selected conversation: the initial pane shows that one (`refresh` seeds the
/// selection from the store), and showing it is not owning it. Sending the
/// gesture into it would continue the conversation that was active before
/// instead of starting the one the user asked for.
#[test]
fn cmd_enter_opens_a_new_conversation_instead_of_adopting_the_selected_one() {
    let (desktop, _dir) = desktop_state();
    // The conversation the sidebar has active. A chat pane is bound at creation
    // now, so this case is reached by clearing that binding: a restored layout
    // from before per-pane sessions, or a pane the store no longer knows.
    let previous = desktop
        .create_chat("Previous", None, None)
        .expect("create chat");
    let (state, actions, _media) = build(&desktop);
    {
        let mut s = state.borrow_mut();
        s.pane_sessions.get_mut(&1).unwrap().conversation_id.clear();
        s.selected_id = Some(previous.clone());
        assert!(
            !s.pane_owns_conversation(1),
            "pane 1 owns no conversation of its own"
        );
        assert_eq!(
            s.pane_conversation_id(1).as_deref(),
            Some(previous.as_str()),
            "and the fallback is the previously active conversation"
        );
    }

    let rt = configured(&state);
    let _guard = rt.enter();
    (actions.on_cmd_enter.borrow_mut())("a fresh start".to_string());

    let opened = state
        .borrow()
        .pane_conversation_id(1)
        .expect("the pane owns a conversation now");
    assert_ne!(
        opened, previous,
        "Cmd+Enter opens a conversation of the pane's own"
    );
    wait_for_messages(&desktop, &opened, 2);
    let msgs = desktop
        .list_chat_messages(&opened)
        .expect("list the new conversation");
    assert_eq!(msgs.len(), 2, "the turn ran in the conversation it opened");
    assert_eq!(msgs[0].role, "user");
    assert_eq!(
        desktop
            .list_chat_messages(&previous)
            .expect("list the previously active conversation")
            .len(),
        0,
        "the conversation that was active before stays untouched"
    );
}

/// Send to cloud (`⌘⌥↵`) is a routing choice plus the submit: the pane's
/// conversation is pointed at the cloud medium and the draft runs through the
/// ordinary send path. There is no remote transport in this tree, so the test
/// asserts the routing the app chose, not a remote run.
#[test]
fn send_to_cloud_routes_the_conversation_remote() {
    let (desktop, _dir) = desktop_state();
    let (state, actions, _media) = build(&desktop);
    let initial = desktop
        .create_chat("Initial", None, None)
        .expect("create chat");
    state
        .borrow_mut()
        .bind_active_pane_conversation(initial.clone(), Some(&desktop));
    let conv = state
        .borrow()
        .pane_conversation_id(1)
        .expect("pane 1 has a conversation");

    (actions.on_send_to_cloud.borrow_mut())("ship it".to_string());

    assert_eq!(
        state.borrow().workspace_routing,
        Some(WorkspaceRouting::Remote),
        "the pane routes its next turn to the cloud"
    );
    assert_eq!(
        desktop
            .get_chat_workspace_routing(&conv)
            .expect("read the conversation's routing"),
        Some("remote".to_string()),
        "and the choice is persisted on the conversation"
    );
}

/// The sidebar's "New conversation" row (and the palette's entry, which runs the
/// same action) opens a tab of its own: one new space holding one agent leaf
/// over a conversation of its own, focused. Clicking it again opens another, so
/// the row never disturbs the tab the user is in. The tab is named after its
/// conversation: `New Agent` while that conversation has no subject, and the
/// subject from then on.
#[test]
fn new_conversation_opens_a_tab_named_by_its_conversation() {
    let (desktop, _dir) = desktop_state();
    let (state, actions, _media) = build(&desktop);
    let spaces_before = state.borrow().spaces.len();

    (actions.on_create_submit.borrow_mut())();

    let first_pane;
    {
        let s = state.borrow();
        assert_eq!(
            s.spaces.len(),
            spaces_before + 1,
            "the row appends exactly one space"
        );
        assert_eq!(
            s.active_space,
            s.spaces.len() - 1,
            "the new tab is the one on screen"
        );
        first_pane = s.active_pane_id;
        let space = s.spaces.last().expect("the new space");
        assert!(
            matches!(space.root, Pane::Leaf { id, kind: PaneKind::Chat } if id == first_pane),
            "the tab's pane is one agent leaf"
        );
        assert!(
            s.pane_owns_conversation(first_pane),
            "the pane is bound to a conversation of its own"
        );
        assert_eq!(
            s.space_label(s.active_space),
            NEW_AGENT_TAB_LABEL,
            "a fresh conversation has no subject yet, so the tab reads New Agent"
        );
        assert_eq!(
            space.name, NEW_AGENT_TAB_LABEL,
            "and the tab draws the derived label, not its working directory"
        );
    }
    let first_conversation = state
        .borrow()
        .pane_conversation_id(first_pane)
        .expect("the binding is a real conversation id");
    assert!(
        desktop
            .list_chats()
            .iter()
            .any(|c| c.id == first_conversation),
        "the conversation was persisted, so the sidebar can list it"
    );

    // The tab follows the conversation: once it has a subject, the label the
    // strip draws is that subject.
    desktop
        .set_chat_title(&first_conversation, "Ship the topbar")
        .expect("rename the conversation");
    {
        let mut s = state.borrow_mut();
        s.refresh_conversations(&desktop);
        s.refresh_space_labels();
    }
    let s = state.borrow();
    assert_eq!(
        s.space_label(s.active_space),
        "Ship the topbar",
        "the tab takes the conversation's subject"
    );
    assert_eq!(
        s.spaces.last().expect("the new space").name,
        "Ship the topbar",
        "and that is what the strip draws"
    );
    drop(s);

    // A second click is another tab with another conversation, never a reuse of
    // the one on screen.
    (actions.on_create_submit.borrow_mut())();
    let s = state.borrow();
    assert_eq!(s.spaces.len(), spaces_before + 2, "one more tab");
    assert_ne!(s.active_pane_id, first_pane, "the new tab's pane has focus");
    let second_conversation = s
        .pane_conversation_id(s.active_pane_id)
        .expect("the second tab's pane owns a conversation");
    assert_ne!(
        second_conversation, first_conversation,
        "each tab opens its own conversation"
    );
    assert_eq!(
        s.space_label(s.active_space),
        NEW_AGENT_TAB_LABEL,
        "the second tab reads New Agent until its own conversation is named"
    );
}

/// 1745: a subject typed into the New conversation row names the conversation;
/// it does not bind the new conversation to the medium's default project
/// directory. The persisted workspace stays the home fallback, so the sidebar
/// groups the row under Conversations, never under a project.
#[test]
fn a_typed_subject_keeps_a_new_conversation_in_the_no_project_group() {
    let (desktop, _dir) = desktop_state();
    let (state, actions, _media) = build(&desktop);
    state.borrow_mut().new_conversation_draft = "Plan the sidebar grouping".to_string();

    (actions.on_create_submit.borrow_mut())();

    let conversation = state
        .borrow()
        .pane_conversation_id(state.borrow().active_pane_id)
        .expect("the new tab owns a conversation");
    assert_eq!(
        desktop
            .get_chat(&conversation)
            .and_then(|chat| chat.working_dir),
        Some(crate::state::home_workspace_path()),
        "a no-project conversation starts in the home fallback, not a default project"
    );
    desktop
        .add_chat_message(&conversation, "assistant", "Grouped.")
        .expect("the agent's reply");

    let mut state = state.borrow_mut();
    state.refresh_conversations(&desktop);
    let entry = state
        .conversations
        .iter()
        .find(|entry| entry.id == conversation)
        .expect("the answered conversation is listed");
    assert_eq!(
        entry.name, "Plan the sidebar grouping",
        "the typed subject names the conversation"
    );
    assert_eq!(
        entry.folder, "Conversations",
        "no project means the loose Conversations group, not a project or General"
    );
}

#[test]
fn closing_a_space_removes_its_sessions_and_reindexes_active() {
    let (desktop, _dir) = desktop_state();
    let (state, actions, _media) = build(&desktop);
    // Add a second space so there are two tabs to close from.
    (actions.on_add_space.borrow_mut())();
    assert_eq!(state.borrow().spaces.len(), 2);
    // Give the first space's pane (id 1) a runtime so we can see it dropped.
    state.borrow_mut().pane_runtime.entry(1).or_default();
    // Close the first (non-active) space tab.
    (actions.on_close_space.borrow_mut())(0);
    let s = state.borrow();
    assert_eq!(
        s.spaces.len(),
        1,
        "one space remains after closing one of two"
    );
    assert_eq!(
        s.active_space, 0,
        "active index shifts down onto the survivor"
    );
    assert!(
        !s.pane_sessions.contains_key(&1),
        "closed space's pane session is dropped"
    );
    assert!(
        !s.pane_runtime.contains_key(&1),
        "closed space's pane runtime is dropped"
    );
    assert_ne!(
        s.active_pane_id, 1,
        "focus moves to the surviving space's leaf"
    );
}

#[test]
fn closing_the_last_space_resets_to_a_fresh_space() {
    let (desktop, _dir) = desktop_state();
    let (state, actions, _media) = build(&desktop);
    assert_eq!(state.borrow().spaces.len(), 1);
    // Close the only tab: the app must not empty out (that would tear down
    // the window); instead a fresh space replaces it.
    (actions.on_close_space.borrow_mut())(0);
    let s = state.borrow();
    assert_eq!(
        s.spaces.len(),
        1,
        "closing the last tab never empties the app"
    );
    assert_eq!(s.active_space, 0);
    assert_ne!(
        s.pane_sessions
            .get(&s.active_pane_id)
            .map(|x| x.conversation_id.as_str()),
        None,
        "the fresh space gets a pane session"
    );
}

#[test]
fn bang_prefix_runs_a_terminal_command_instead_of_an_agent_turn() {
    let (desktop, _dir) = desktop_state();
    let (state, actions, _media) = build(&desktop);
    // Bind pane 1 to a real conversation before routing an input to it.
    let initial = desktop
        .create_chat("Initial", None, None)
        .expect("create chat");
    state
        .borrow_mut()
        .bind_active_pane_conversation(initial.clone(), Some(&desktop));
    let conv = state
        .borrow()
        .pane_conversation_id(state.borrow().active_pane_id)
        .unwrap();

    // `!pwd` is classified as a terminal command (agent mode + `!`), so it
    // must NOT add an agent message to the pane's conversation.
    (actions.on_send_message.borrow_mut())("!pwd".to_string());
    let msgs = desktop.list_chat_messages(&conv).unwrap();
    assert_eq!(
        msgs.len(),
        0,
        "a `!`-prefixed input runs in the shell, not the agent"
    );
}

#[test]
fn selecting_environment_session_updates_active_pane_path() {
    let (desktop, _dir) = desktop_state();
    let (state, _actions, media) = build(&desktop);

    let media_actions = crate::media::make_media_actions(
        Rc::clone(&media),
        Rc::clone(&state),
        Some(Arc::clone(&desktop)),
    );
    // Picking the remote session leaf scopes the turn to medium+project+session
    // and points the active pane's cwd at that session's path.
    (media_actions.on_select_session.borrow_mut())(
        "remote".to_string(),
        "remote".to_string(),
        "s-remote".to_string(),
    );

    assert_eq!(state.borrow().composer_path, "/workspace/remote");
    assert_eq!(
        state.borrow().pane_sessions.get(&1).unwrap().path,
        "/workspace/remote",
        "active pane's cwd is stored per-pane"
    );
    let media_b = media.borrow();
    assert_eq!(media_b.selected_medium_id(), "remote");
    assert_eq!(media_b.selected_project_id(), "remote");
    assert_eq!(media_b.selected_session_id(), "s-remote");
}

#[test]
fn on_select_harness_selects_medium() {
    // The composer's left pill selects the work environment (medium), not a
    // registered harness: picking a medium resets the project to its default
    // and closes the menu; an unknown id leaves the selection unchanged.
    let (desktop, dir) = desktop_state();
    configure_remote(&desktop, &dir);
    let (_state, actions, media) = build(&desktop);
    assert_eq!(media.borrow().selected_medium_id(), "local");

    (actions.on_select_harness.borrow_mut())(1, "remote".to_string());
    assert_eq!(media.borrow().selected_medium_id(), "remote");
    assert_eq!(media.borrow().selected_project_id(), "remote");
    assert_eq!(media.borrow().selected_session_id(), "");

    (actions.on_select_harness.borrow_mut())(1, "nope".to_string());
    assert_eq!(
        media.borrow().selected_medium_id(),
        "remote",
        "an unknown medium id leaves the selection unchanged"
    );
}

#[test]
fn new_space_opens_an_agent_conversation_not_a_terminal() {
    let (desktop, _dir) = desktop_state();
    let (state, actions, _media) = build(&desktop);
    let before = desktop.list_chats().len();

    (actions.on_add_space.borrow_mut())();

    let s = state.borrow();
    let last = s.spaces.last().expect("a new space was added");
    assert!(
        matches!(
            last.root,
            Pane::Leaf {
                kind: PaneKind::Chat,
                ..
            }
        ),
        "a new workspace is an agent chat pane, never a terminal pane"
    );
    assert!(
        s.pane_owns_conversation(s.active_pane_id),
        "opening a workspace creates its conversation"
    );
    drop(s);
    assert_eq!(
        desktop.list_chats().len(),
        before + 1,
        "the new workspace's conversation is persisted"
    );
}

#[test]
fn add_space_with_medium_sets_medium_and_workspace_routing() {
    let (desktop, dir) = desktop_state();
    configure_remote(&desktop, &dir);
    let (state, actions, media) = build(&desktop);

    (actions.on_add_space_with_medium.borrow_mut())("remote".to_string());

    let s = state.borrow();
    let last = s.spaces.last().expect("a new space was added");
    assert_eq!(last.medium, "remote", "space carries its default medium");
    assert_eq!(
        s.workspace_routing,
        Some(WorkspaceRouting::Remote),
        "new thread routes remote"
    );
    assert_eq!(
        s.active_space,
        s.spaces.len() - 1,
        "new space becomes active"
    );
    drop(s);
    assert_eq!(
        media.borrow().selected_medium_id(),
        "remote",
        "the chosen environment becomes the active medium"
    );
}

/// The topbar's cloud control opens the surface a run on a worker starts on:
/// a tab on Remote whose pane is a viewer (there is no local shell behind it)
/// and whose label says what it is about to do.
#[test]
fn the_cloud_agent_opens_a_viewer_pane_on_remote() {
    let (desktop, dir) = desktop_state();
    configure_remote(&desktop, &dir);
    let (state, actions, media) = build(&desktop);
    let before = state.borrow().spaces.len();

    (actions.on_new_cloud_agent.borrow_mut())();

    let s = state.borrow();
    assert_eq!(s.spaces.len(), before + 1, "a tab opened");
    let last = s.spaces.last().expect("the new tab");
    assert_eq!(last.medium, "remote", "the tab runs on the worker");
    assert_eq!(
        s.workspace_routing,
        Some(WorkspaceRouting::Remote),
        "its turns route to the worker"
    );
    assert_eq!(
        last.leaf_kind(s.active_pane_id).cloned(),
        Some(PaneKind::Worker),
        "its pane is a viewer, never a local shell"
    );
    assert_eq!(
        s.space_label(s.active_space),
        crate::state::NEW_CLOUD_AGENT_TITLE,
        "the tab reads what it is about to start"
    );
    drop(s);
    assert_eq!(
        media.borrow().selected_medium_id(),
        "remote",
        "and the environment follows the tab"
    );
}

/// The environment selector belongs to the tab on screen: switching tabs
/// brings that tab's environment (and so its conversations) back, instead of
/// leaving the previous tab's selection in the sidebar and the topbar.
#[test]
fn switching_tabs_brings_that_tabs_environment_back() {
    let (desktop, dir) = desktop_state();
    configure_remote(&desktop, &dir);
    let (state, actions, media) = build(&desktop);

    (actions.on_add_space_with_medium.borrow_mut())("remote".to_string());
    let remote_space = state.borrow().active_space;
    (actions.on_add_space_with_medium.borrow_mut())("local".to_string());
    let local_space = state.borrow().active_space;
    assert_eq!(media.borrow().selected_medium_id(), "local");

    (actions.on_select_space.borrow_mut())(remote_space);
    assert_eq!(
        media.borrow().selected_medium_id(),
        "remote",
        "the remote tab brings its environment with it"
    );
    assert_eq!(
        state.borrow().workspace_routing,
        Some(WorkspaceRouting::Remote),
        "and the turns on it route there"
    );

    (actions.on_select_space.borrow_mut())(local_space);
    assert_eq!(
        media.borrow().selected_medium_id(),
        "local",
        "opening the local tab brings the local conversations back"
    );
    assert_eq!(
        state.borrow().workspace_routing,
        Some(WorkspaceRouting::Local),
        "and the turns on it run locally"
    );

    // The keyboard walk over the strip reads the same tab medium.
    (actions.on_switch_space.borrow_mut())(-1);
    assert_eq!(media.borrow().selected_medium_id(), "remote");
}

/// `[remote]` in the config file configures Remote: a gateway URL and token
/// make it ready, and the next chooser goes straight through.
#[test]
fn the_config_file_configures_the_gateway() {
    let (desktop, dir) = desktop_state();
    desktop.set_config_path(dir.path().join("config.toml"));
    std::fs::write(
        dir.path().join("config.toml"),
        "[remote]\nmode = \"gateway\"\ngateway_url = \"https://gateway.example.com\"\nworker_token = \"wt-test\"\n",
    )
    .expect("write config.toml");
    let (state, actions, media) = build(&desktop);

    (actions.settings.dispatch.borrow_mut())(crate::ui::settings::SettingsAction::Reload);

    {
        let s = state.borrow();
        assert!(s.remote_configured(), "the gateway is ready");
        assert_eq!(
            s.remote_gateway_url, "https://gateway.example.com",
            "the page reads the file"
        );
        assert!(
            s.remote_config_path.ends_with("config.toml"),
            "and names it: {}",
            s.remote_config_path
        );
    }

    (actions.on_select_harness.borrow_mut())(1, "remote".to_string());
    assert_eq!(media.borrow().selected_medium_id(), "remote");
}

/// A platform table in the config file becomes the page's row, with the key
/// the provider reads already filled in.
#[test]
fn the_config_file_lists_a_sandbox_platform() {
    let (desktop, dir) = desktop_state();
    desktop.set_config_path(dir.path().join("config.toml"));
    std::fs::write(
        dir.path().join("config.toml"),
        "[remote_agents.builder]\nprovider = \"e2b\"\napi_key = \"e2b-key\"\n",
    )
    .expect("write config.toml");
    let (state, actions, _media) = build(&desktop);

    (actions.settings.dispatch.borrow_mut())(crate::ui::settings::SettingsAction::Reload);

    let s = state.borrow();
    assert!(s.remote_configured(), "the platform is ready");
    assert_eq!(s.remote_agents.len(), 1);
    assert_eq!(s.remote_agents[0].name, "builder");
    assert_eq!(s.remote_agents[0].provider, "e2b");
    assert_eq!(s.remote_agents[0].status, "ready");
    assert_eq!(s.workspace_routing, None);
}

#[test]
fn on_add_medium_adds_persists_and_selects_custom_medium() {
    let (desktop, _dir) = desktop_state();
    let (state, _actions, media) = build(&desktop);
    let media_actions = crate::media::make_media_actions(
        Rc::clone(&media),
        Rc::clone(&state),
        Some(Arc::clone(&desktop)),
    );

    (media_actions.on_add_medium.borrow_mut())("Staging VPS".to_string());

    assert!(
        media
            .borrow()
            .mediums
            .iter()
            .any(|m| m.label == "Staging VPS"),
        "the custom medium is added to the tree"
    );
    assert_eq!(media.borrow().selected_medium_id(), "staging-vps");
    assert!(
        desktop.get_ui_mediums().is_some(),
        "the custom medium is persisted so it reappears"
    );
    assert!(
        !state.borrow().add_medium_dialog_open,
        "the add-medium dialog closes after adding"
    );
}

/// Every workspace/pane creation entry point opens agent chat panes now: none
/// of them creates the removed main-work-area terminal pane or starts a shell.
#[test]
fn workspace_creating_entry_points_never_create_a_main_terminal_pane() {
    let (desktop, dir) = desktop_state();
    configure_remote(&desktop, &dir);
    let (state, actions, _media) = build(&desktop);
    let initial_panes = state.borrow().spaces.len();

    for (label, act) in [
        ("New Space", actions.on_add_space.clone()),
        ("New Agent", actions.on_add_agent_space.clone()),
        (
            "env space",
            Rc::new(RefCell::new({
                let act = actions.on_add_space_with_medium.clone();
                move || (act.borrow_mut())("local".to_string())
            })) as Rc<RefCell<dyn FnMut()>>,
        ),
        ("Split right", actions.on_split_right.clone()),
        ("Split down", actions.on_split_down.clone()),
    ] {
        let before_spaces = state.borrow().spaces.len();
        (act.borrow_mut())();
        let s = state.borrow();
        assert!(
            s.spaces.len() >= before_spaces && s.spaces.len() >= initial_panes,
            "{label}: no workspace disappeared"
        );
        for space in &s.spaces {
            let mut leaves = Vec::new();
            goble_app_pane_leaves(&space.root, &mut leaves);
            for (id, kind) in leaves {
                assert!(
                    matches!(kind, PaneKind::Chat | PaneKind::Worker | PaneKind::File { .. } | PaneKind::Diff { .. } | PaneKind::Explorer | PaneKind::Settings { .. }),
                    "{label}: pane {id} is a supported non-terminal surface"
                );
            }
        }
        assert!(
            s.terminal.borrow().sessions.is_empty(),
            "{label}: no main-work-area terminal shell is started"
        );
        drop(s);
    }
}

fn goble_app_pane_leaves(pane: &Pane, out: &mut Vec<(u64, PaneKind)>) {
    match pane {
        Pane::Leaf { id, kind } => out.push((*id, kind.clone())),
        Pane::Split { first, second, .. } => {
            goble_app_pane_leaves(first, out);
            goble_app_pane_leaves(second, out);
        }
    }
}

/// The side panel's Terminal tab opens its own reserved live shell without
/// creating a workspace terminal pane; closing it tears only that shell down
/// and leaves the chat pane intact.
#[test]
fn side_panel_terminal_attaches_and_closes_without_a_workspace_terminal() {
    let (desktop, _dir) = desktop_state();
    let (state, actions, _media) = build(&desktop);
    let pane = state.borrow().active_pane_id;
    let spaces_before = state.borrow().spaces.clone();

    (actions.on_side_tab.borrow_mut())(crate::state::SideTabAction::Add(
        crate::state::SideTabKind::Terminal,
    ));
    {
        let s = state.borrow();
        assert!(s.right_sidebar_open, "opening Terminal shows the side panel");
        assert_eq!(
            s.active_side_tab_kind(),
            crate::state::SideTabKind::Terminal,
            "the side panel selects its Terminal tab"
        );
        assert_eq!(
            s.side_terminal_pane,
            Some(crate::state::SIDE_TERMINAL_PANE_ID),
            "the side shell owns its reserved terminal id, not the chat pane's"
        );
        assert!(
            s.terminal
                .borrow()
                .sessions
                .contains_key(&crate::state::SIDE_TERMINAL_PANE_ID),
            "a live side-panel shell exists"
        );
        assert!(
            s.terminal
                .borrow()
                .sessions[&crate::state::SIDE_TERMINAL_PANE_ID]
                .is_alive()
                || s.terminal
                    .borrow()
                    .sessions
                    .contains_key(&crate::state::SIDE_TERMINAL_PANE_ID),
            "the side terminal session is mounted"
        );
        assert!(
            matches!(s.spaces[0].leaf_kind(pane), Some(PaneKind::Chat)),
            "the workspace pane remains the chat pane"
        );
        assert_eq!(
            s.spaces[0].root.leaf_count(),
            spaces_before[0].root.leaf_count(),
            "opening the side terminal does not split or add a workspace pane"
        );
    }

    let terminal_tab = state
        .borrow()
        .side_tabs
        .iter()
        .position(|kind| *kind == crate::state::SideTabKind::Terminal)
        .expect("the Terminal tab is in the strip");
    (actions.on_side_tab.borrow_mut())(crate::state::SideTabAction::Close(terminal_tab));
    let s = state.borrow();
    assert!(
        !s.terminal
            .borrow()
            .sessions
            .contains_key(&crate::state::SIDE_TERMINAL_PANE_ID),
        "closing the Terminal tab kills its shell session"
    );
    assert!(
        matches!(s.spaces[0].leaf_kind(pane), Some(PaneKind::Chat)),
        "closing the side terminal leaves the chat pane untouched"
    );
    assert!(
        !s.has_open_terminal(),
        "no terminal remains open after the side tab closes"
    );
}

#[test]
fn harness_tab_navigation_toggles_a_page_and_returns_to_chat() {
    let (desktop, _dir) = desktop_state();
    let (state, actions, _media) = build(&desktop);

    assert_eq!(state.borrow().current_tab, AppTab::Chat, "starts on chat");

    // Navigate to a harness observability tab via its topbar action.
    (actions.on_workflows.borrow_mut())();
    assert_eq!(state.borrow().current_tab, AppTab::Workflows);

    (actions.on_mcps.borrow_mut())();
    assert_eq!(state.borrow().current_tab, AppTab::Mcps);

    (actions.on_timeline.borrow_mut())();
    assert_eq!(state.borrow().current_tab, AppTab::Timeline);

    // Clicking the currently-open page again returns to the chat workspace.
    (actions.on_timeline.borrow_mut())();
    assert_eq!(state.borrow().current_tab, AppTab::Chat, "returns to chat");
}

#[test]
fn toggle_fullscreen_flips_state_and_requests_window() {
    let (desktop, _dir) = desktop_state();
    let state = Rc::new(RefCell::new(UiState::from_desktop(&desktop)));

    // Install a handler that records the requested fullscreen value.
    let last = Rc::new(RefCell::new(None));
    let last_clone = last.clone();
    let window_control = WindowControl::default();
    window_control.install(move |fullscreen| *last_clone.borrow_mut() = Some(fullscreen));

    let actions = make_actions(
        Rc::clone(&state),
        Some(Arc::clone(&desktop)),
        Rc::new(RefCell::new(MediaState::mock())),
        window_control,
        Rc::new(RefCell::new(1.0)),
    );

    assert!(!state.borrow().fullscreen, "window starts windowed");
    (actions.on_toggle_fullscreen.borrow_mut())();
    assert!(state.borrow().fullscreen, "toggle enters fullscreen");
    assert_eq!(
        last.borrow_mut().take(),
        Some(true),
        "window requested fullscreen"
    );

    (actions.on_toggle_fullscreen.borrow_mut())();
    assert!(!state.borrow().fullscreen, "toggle leaves fullscreen");
    assert_eq!(
        last.borrow_mut().take(),
        Some(false),
        "window requested windowed"
    );
}

#[test]
fn clear_transcript_clears_active_pane_messages() {
    let (desktop, _dir) = desktop_state();
    let chat_id = desktop
        .create_chat("Initial", None, None)
        .expect("create chat");
    let state = Rc::new(RefCell::new(UiState::from_desktop(&desktop)));
    {
        let mut s = state.borrow_mut();
        s.bind_active_pane_conversation(chat_id.clone(), Some(desktop.as_ref()));
        desktop
            .add_chat_message(&chat_id, "user", "hello")
            .expect("add message");
        s.refresh_messages(&desktop);
        assert!(!s.chat_messages.is_empty(), "transcript is populated");
        let pane_id = s.active_pane_id;
        let rt = s.pane_runtime.entry(pane_id).or_default();
        rt.pending_command = Some(goble_ui::CommandProposalUi::new(
            "call-1".to_string(),
            vec!["git status".to_string()],
            "/workspace".to_string(),
        ));
        rt.command_selection = Some(Rc::new(RefCell::new(0)));
    }
    let actions = make_actions(
        Rc::clone(&state),
        Some(Arc::clone(&desktop)),
        Rc::new(RefCell::new(MediaState::mock())),
        WindowControl::default(),
        Rc::new(RefCell::new(1.0)),
    );
    (actions.on_clear_transcript.borrow_mut())();
    assert!(
        state.borrow().chat_messages.is_empty(),
        "clear empties the active pane's transcript"
    );
    let s = state.borrow();
    let rt = s.pane_runtime.get(&s.active_pane_id).expect("pane runtime");
    assert!(
        rt.pending_command.is_none(),
        "clear drops the pending approval"
    );
    assert!(
        rt.command_selection.is_none(),
        "clear drops the approval's selected candidate"
    );
}

#[test]
fn stop_refreshes_the_agent_state_to_idle() {
    let (desktop, _dir) = desktop_state();
    let (state, actions, _media) = build(&desktop);
    {
        let mut s = state.borrow_mut();
        let pane_id = s.active_pane_id;
        s.begin_turn(pane_id);
    }
    assert_eq!(
        state.borrow().pane_agent_state(1),
        crate::state::PaneAgentState::Working
    );

    (actions.on_stop.borrow_mut())();

    assert_eq!(
        state.borrow().pane_agent_state(1),
        crate::state::PaneAgentState::Idle,
        "Stop settles the pane's state at once, without waiting for an event"
    );
}

#[test]
fn stop_drops_the_pending_approval() {
    let (desktop, _dir) = desktop_state();
    let (state, actions, _media) = build(&desktop);
    {
        let mut s = state.borrow_mut();
        let pane_id = s.active_pane_id;
        let rt = s.pane_runtime.entry(pane_id).or_default();
        rt.busy = true;
        rt.pending_command = Some(goble_ui::CommandProposalUi::new(
            "call-1".to_string(),
            vec!["git status".to_string()],
            "/workspace".to_string(),
        ));
        rt.command_selection = Some(Rc::new(RefCell::new(0)));
    }

    (actions.on_stop.borrow_mut())();

    let s = state.borrow();
    let rt = s.pane_runtime.get(&s.active_pane_id).expect("pane runtime");
    assert!(!rt.busy, "stop frees the pane");
    assert!(
        rt.pending_command.is_none(),
        "stop drops the pending approval"
    );
    assert!(
        rt.command_selection.is_none(),
        "stop drops the approval's selected candidate"
    );
}

/// The attach control opens the system's own file picker: the click reports no
/// message of its own, and a picker that answers with nothing (cancelled, or a
/// thread/platform that has none) attaches nothing. The path a picker does
/// return becomes an attachment of the pane's own rich input.
#[test]
fn the_attach_control_opens_the_file_picker_and_writes_no_message() {
    let (desktop, _dir) = desktop_state();
    let chat_id = desktop
        .create_chat("Initial", None, None)
        .expect("create chat");
    let (state, actions, _media) = build(&desktop);
    state
        .borrow_mut()
        .bind_active_pane_conversation(chat_id.clone(), Some(&desktop));

    // Inject a picker that answers "no backend" so the test never spawns a
    // real desktop dialog. The click still attaches nothing.
    let _picker = goble_ui::platform::current::set_test_picker_with_availability(
        false,
        |_| panic!("unavailable picker must not run"),
    );
    (actions.on_attach.borrow_mut())();
    drop(_picker);

    assert!(
        state.borrow().chat_messages.is_empty(),
        "the click writes no message of its own into the transcript"
    );
    assert_eq!(
        desktop
            .list_chat_messages(&chat_id)
            .expect("list conv")
            .len(),
        0,
        "and nothing lands in the conversation"
    );
    assert!(
        state.borrow().pane_attachments(1).is_empty(),
        "no path was picked, so nothing is attached"
    );

    // What a picker hands back is an attachment of the pane that asked for it,
    // and one file attached twice is one chip.
    state
        .borrow_mut()
        .attach_pane_file(1, "/tmp/notes.md".to_string());
    state
        .borrow_mut()
        .attach_pane_file(1, "/tmp/notes.md".to_string());
    assert_eq!(
        state.borrow().pane_attachments(1),
        vec!["/tmp/notes.md".to_string()],
        "the picked path is the pane's attachment, counted once"
    );
}

/// A photo frame's X removes only that attachment from its own pane: the other
/// attached photo/file stays, the pane's snapshot updates at once, and the
/// side panel's composer removes from the side pane, never the active pane.
#[test]
fn removing_one_attachment_updates_the_pane_and_side_panel_state() {
    use crate::state::SIDE_AGENT_PANE_ID;
    use crate::ui::SideChatAction;

    let (desktop, _dir) = desktop_state();
    let (state, actions, _media) = build(&desktop);
    let pane = state.borrow().active_pane_id;
    {
        let mut s = state.borrow_mut();
        s.attach_pane_file(pane, "/tmp/one.png".to_string());
        s.attach_pane_file(pane, "/tmp/notes.md".to_string());
        s.attach_pane_file(pane, "/tmp/two.jpg".to_string());
    }
    // The main composer's X names the second photo's original index.
    (actions.on_remove_composer_attachment.borrow_mut())(2);
    assert_eq!(
        state.borrow().pane_attachments(pane),
        vec!["/tmp/one.png".to_string(), "/tmp/notes.md".to_string()],
        "only the clicked photo leaves the active pane"
    );
    assert_eq!(
        state
            .borrow()
            .pane_chat_snapshot()
            .get(&pane)
            .map(|snapshot| snapshot.composer_attachments.clone())
            .unwrap_or_default(),
        vec!["/tmp/one.png".to_string(), "/tmp/notes.md".to_string()],
        "the very next frame's snapshot drops the removed photo immediately"
    );
    (actions.on_remove_composer_attachment.borrow_mut())(1);
    assert_eq!(
        state.borrow().pane_attachments(pane),
        vec!["/tmp/one.png".to_string()],
        "removing the non-image file keeps the remaining photo"
    );
    (actions.on_remove_composer_attachment.borrow_mut())(0);
    assert!(
        state.borrow().pane_attachments(pane).is_empty(),
        "removing the last attachment clears the pane"
    );

    // The side panel's own composer names the reserved side pane.
    state
        .borrow_mut()
        .attach_pane_file(SIDE_AGENT_PANE_ID, "/tmp/side-one.png".to_string());
    state
        .borrow_mut()
        .attach_pane_file(SIDE_AGENT_PANE_ID, "/tmp/side-two.webp".to_string());
    (actions.on_side_chat.borrow_mut())(SideChatAction::RemoveAttachment(0));
    assert_eq!(
        state.borrow().pane_attachments(SIDE_AGENT_PANE_ID),
        vec!["/tmp/side-two.webp".to_string()],
        "the side composer removes only its own clicked attachment"
    );
    assert!(
        state.borrow().pane_attachments(pane).is_empty(),
        "the main pane's composer is untouched"
    );
    // Out-of-range indices are inert.
    (actions.on_side_chat.borrow_mut())(SideChatAction::RemoveAttachment(9));
    assert_eq!(
        state.borrow().pane_attachments(SIDE_AGENT_PANE_ID),
        vec!["/tmp/side-two.webp".to_string()]
    );
    let (state, actions, _media) = build(&desktop);
    let pane = state.borrow().active_pane_id;
    state
        .borrow_mut()
        .attach_pane_file(pane, "/tmp/active.png".to_string());
    (actions.on_side_chat.borrow_mut())(SideChatAction::RemoveAttachment(0));
    assert_eq!(
        state.borrow().pane_attachments(pane),
        vec!["/tmp/active.png".to_string()],
        "a side action cannot remove the active pane's attachment"
    );
}

/// Q: the composer's diff control opens Review as a side-panel tab — no diff
/// pane split, no second file rail — and asking again reselects the file and
/// keeps a single Review tab.
#[test]
fn the_diff_control_opens_the_review_side_tab() {
    use crate::state::SideTabKind;
    use crate::ui::DiffPanelAction;

    let (desktop, _dir) = desktop_state();
    let (state, actions, _media) = build(&desktop);
    let cwd = "/tmp/review-one".to_string();
    state
        .borrow_mut()
        .pane_sessions
        .get_mut(&1)
        .expect("the first pane has a session")
        .path = cwd.clone();

    (actions.on_diff_panel.borrow_mut())(1, DiffPanelAction::Open(None));
    let before = state.borrow().active_pane_id;
    {
        let s = state.borrow();
        assert_eq!(s.active_pane_id, before, "no diff pane is split in");
        assert!(s.right_sidebar_open, "opening Review reveals the panel");
        assert_eq!(
            s.side_tabs
                .iter()
                .filter(|kind| **kind == SideTabKind::Review)
                .count(),
            1,
            "exactly one Review tab"
        );
        assert_eq!(s.active_side_tab_kind(), SideTabKind::Review);
        assert_eq!(
            s.side_review,
            Some((1, cwd.clone())),
            "the tab reviews the asking pane's directory"
        );
        assert_eq!(
            *s.pane_controls
                .get(&1)
                .expect("controls")
                .diff_selected
                .borrow(),
            None,
            "the whole tree is shown first"
        );
    }

    (actions.on_diff_panel.borrow_mut())(1, DiffPanelAction::Open(Some("src/lib.rs".to_string())));
    {
        let s = state.borrow();
        assert_eq!(s.active_pane_id, before, "still no split pane");
        assert_eq!(
            s.side_tabs
                .iter()
                .filter(|kind| **kind == SideTabKind::Review)
                .count(),
            1,
            "no second Review tab"
        );
        assert_eq!(
            *s.pane_controls
                .get(&1)
                .expect("controls")
                .diff_selected
                .borrow(),
            Some("src/lib.rs".to_string()),
            "the file the menu row named is selected"
        );
    }

    state
        .borrow_mut()
        .pane_sessions
        .get_mut(&1)
        .expect("the first pane has a session")
        .path = "/tmp/review-two".to_string();
    (actions.on_diff_panel.borrow_mut())(1, DiffPanelAction::Open(None));
    {
        let s = state.borrow();
        assert_eq!(s.active_pane_id, before, "the split layout is preserved");
        assert_eq!(
            s.side_review,
            Some((1, "/tmp/review-two".to_string())),
            "the same tab follows the pane's current directory"
        );
    }
}

/// A path to an executable named `claude`, so a harness line in a test names a
/// program that is really there whatever the machine has installed. The temp
/// dir is handed back so the file outlives the line.
fn installed_claude() -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().expect("create a temp dir");
    let program = dir.path().join("claude");
    std::fs::write(&program, "#!/bin/sh\n").expect("write the program");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))
            .expect("make it executable");
    }
    let path = program.to_str().expect("a path").to_string();
    (dir, path)
}

/// A `!` line that names a harness in agent mode opens that harness's agent
/// view; it never starts the harness's TUI in the conversation's shell, where
/// the full-screen program would have no way out.
#[test]
fn a_bang_harness_line_in_agent_mode_opens_the_harness_view() {
    let (desktop, _dir) = desktop_state();
    let (state, actions, _media) = build(&desktop);
    let pane_id = state.borrow().active_pane_id;

    (actions.on_set_pane_harness_mode.borrow_mut())(pane_id, true);
    // The pane only opens a harness whose program it can run. The line names
    // `claude` by a path that exists in this test, so the check does not depend
    // on the machine having the real CLI — the catalog matches the base name.
    let (_claude_dir, claude) = installed_claude();
    (actions.on_send_message.borrow_mut())(format!("!{claude}"));

    let s = state.borrow();
    assert!(
        s.pane_controls(pane_id).harness_mode,
        "the pane stays in agent mode"
    );
    assert!(
        matches!(
            s.pane_view(pane_id),
            goble_terminal::blocks::BlockView::Agent { .. }
        ),
        "the harness view is what the pane draws"
    );
    let conversation_id = s
        .pane_sessions
        .get(&pane_id)
        .map(|session| session.conversation_id.clone())
        .expect("the pane owns the conversation the launch opened");
    let chat = desktop
        .list_chats()
        .into_iter()
        .find(|chat| chat.id == conversation_id)
        .expect("the launch is a conversation in the sidebar");
    assert_eq!(
        chat.provider.as_deref(),
        Some("claude"),
        "the conversation carries the harness the line named"
    );
    assert!(
        !s.terminal.borrow().sessions.contains_key(&pane_id),
        "no harness TUI is started in the pane's shell"
    );
    assert!(
        !s.terminal.borrow().agent_sessions.contains_key(&pane_id),
        "the launch runs no command; the harness is the conversation's surface"
    );
}

/// A `!` line naming a harness whose program is missing must not open the
/// harness's surface: the line is the conversation's shell's own, so the shell
/// prints its `command not found` where the user typed it.
#[test]
fn a_bang_harness_line_for_a_missing_program_stays_in_the_conversation_shell() {
    let (desktop, _dir) = desktop_state();
    let (state, actions, _media) = build(&desktop);
    let pane_id = state.borrow().active_pane_id;

    (actions.on_set_pane_harness_mode.borrow_mut())(pane_id, true);
    let view_before = state.borrow().pane_view(pane_id);
    let conversation_before = state
        .borrow()
        .pane_sessions
        .get(&pane_id)
        .map(|session| session.conversation_id.clone());
    let chats_before = desktop.list_chats().len();

    // The catalog names `claude` from the base name, but no file lives here.
    (actions.on_send_message.borrow_mut())("!/definitely/not/a/real/claude".to_string());

    let s = state.borrow();
    assert_eq!(
        s.pane_view(pane_id),
        view_before,
        "the pane keeps the conversation it was drawing"
    );
    assert_eq!(
        s.pane_sessions
            .get(&pane_id)
            .map(|session| session.conversation_id.clone()),
        conversation_before,
        "no conversation is bound to the harness that is not installed"
    );
    assert_eq!(
        desktop.list_chats().len(),
        chats_before,
        "a missing harness opens no conversation of its own"
    );
}

/// A harness whose turn produces nothing and never finishes on its own: only
/// the daemon's cancel ends it, so a test can observe the cancellation itself.
#[derive(Default)]
struct HangingHarness {
    cancelled: std::sync::atomic::AtomicBool,
}

impl HangingHarness {
    fn cancelled(&self) -> bool {
        self.cancelled.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl goble_harness_runtime::HarnessRuntime for HangingHarness {
    fn id(&self) -> goble_harness_types::HarnessId {
        goble_harness_types::HarnessId::new("hang")
    }

    fn capabilities(&self) -> goble_harness_types::HarnessCapabilities {
        goble_harness_types::HarnessCapabilities::internal()
    }

    fn run(
        &self,
        _turn: goble_harness_types::HarnessTurn,
        _cancel: Arc<std::sync::atomic::AtomicBool>,
    ) -> goble_harness_runtime::HarnessRun {
        goble_harness_runtime::HarnessRun {
            events: Box::pin(futures::stream::pending()),
        }
    }

    fn cancel(&self) {
        self.cancelled
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

/// The stop control in the pane's sub-agent strip cancels the child's own
/// running turn — by the child's conversation id, which is what the row
/// carries — and marks that child's row cancelled at once. The parent's turn is
/// not the one being stopped and is left alone.
#[test]
fn stopping_a_sub_agent_cancels_its_turn_and_marks_its_row() {
    let (desktop, _dir) = desktop_state();
    let (state, actions, _media) = build(&desktop);
    let pane_id = state.borrow().active_pane_id;
    let child_id = desktop
        .create_chat("Child", None, None)
        .expect("create the child's conversation");

    // The child's turn runs on a harness that never ends by itself, so only the
    // Stop can end it.
    let harness = Arc::new(HangingHarness::default());
    desktop.register_harness(harness.clone());
    let runtime = tokio::runtime::Runtime::new().expect("build runtime");
    let _guard = runtime.enter();
    let _turn = desktop
        .run_chat_turn(
            &child_id,
            "audit the migration",
            "mock",
            "",
            "local",
            "default",
            &child_id,
            None,
            Some("hang"),
        )
        .expect("run the child's turn");

    // The pane that spawned the child holds its live row, keyed by the spawn
    // call the transcript looks it up by.
    state
        .borrow_mut()
        .apply_subagent_spawned(&goble_desktop_service::SubAgentSpawnedEvent {
            // An empty chat id resolves to the active pane, which is the pane
            // this test spawned the child on.
            chat_id: String::new(),
            subagent_id: child_id.clone(),
            subagent_type: "reviewer".to_string(),
            description: "audit the migration".to_string(),
            parent_call_id: "call_spawn".to_string(),
            run_in_background: false,
        });

    (actions.on_stop_sub_agent.borrow_mut())(pane_id, child_id.clone());

    assert!(harness.cancelled(), "the Stop cancels the child's own turn");
    let rows = state.borrow().sub_agent_rows(pane_id);
    assert_eq!(
        rows.get("call_spawn").map(|row| row.status),
        Some(goble_ui::SubAgentRowStatus::Cancelled),
        "the child's row reads cancelled as soon as the Stop is pressed"
    );
}

/// The composer's files are part of the turn, not decoration: a draft with N
/// attached files submits one turn whose persisted user row names all N (path,
/// kind and size), and the chips are spent by that turn.
#[test]
fn a_draft_with_attachments_sends_a_turn_carrying_them() {
    let (desktop, _dir) = desktop_state();
    let chat_id = desktop
        .create_chat("Initial", None, None)
        .expect("create chat");
    let (state, actions, _media) = build(&desktop);
    state
        .borrow_mut()
        .bind_active_pane_conversation(chat_id.clone(), Some(&desktop));

    let files = tempfile::tempdir().expect("files");
    let notes = files.path().join("notes.md");
    std::fs::write(&notes, "# notes\n").expect("write notes");
    let trace = files.path().join("trace.txt");
    std::fs::write(&trace, "trace line\n").expect("write trace");
    let notes_path = notes.to_string_lossy().to_string();
    let trace_path = trace.to_string_lossy().to_string();
    {
        let mut s = state.borrow_mut();
        s.attach_pane_file(1, notes_path.clone());
        s.attach_pane_file(1, trace_path.clone());
        s.set_active_pane_draft("read these files".to_string());
    }

    let rt = configured(&state);
    let _guard = rt.enter();
    (actions.on_send_message.borrow_mut())("read these files".to_string());
    wait_for_messages(&desktop, &chat_id, 2);

    let messages = desktop.list_chat_messages(&chat_id).expect("list messages");
    let user = messages
        .iter()
        .find(|message| message.role == "user")
        .expect("the turn persisted its user row");
    assert!(
        user.content.contains("read these files"),
        "the typed draft is still the prompt: {user:?}"
    );
    assert!(
        user.content.contains("Attached files:"),
        "the payload names the files: {user:?}"
    );
    assert!(
        user.content.contains(&notes_path) && user.content.contains(&trace_path),
        "every attached path rides the turn: {user:?}"
    );
    assert!(
        user.content.contains("notes.md (text file, 8 B)"),
        "each file is named with its kind and size: {user:?}"
    );
    assert_eq!(
        messages
            .iter()
            .filter(|message| message.role == "user")
            .count(),
        1,
        "N attachments ride one turn, not one turn per file"
    );
    assert!(
        state.borrow().pane_attachments(1).is_empty(),
        "the turn spends the chips"
    );
}

/// A photo draft sends its real path exactly as before (the model still gets
/// the `Attached files:` block) while the transcript parses it into a photo
/// above the bubble and the composer clears the photo attachment on send.
#[test]
fn a_photo_draft_keeps_the_model_path_and_clears_the_attachment_on_send() {
    let (desktop, _dir) = desktop_state();
    let chat_id = desktop
        .create_chat("Initial", None, None)
        .expect("create chat");
    let (state, actions, _media) = build(&desktop);
    state
        .borrow_mut()
        .bind_active_pane_conversation(chat_id.clone(), Some(&desktop));

    let files = tempfile::tempdir().expect("files");
    let photo = files.path().join("photo.png");
    ::image::RgbaImage::from_pixel(16, 16, ::image::Rgba([200, 80, 120, 255]))
        .save(&photo)
        .expect("write real png");
    let photo_path = photo.to_string_lossy().to_string();
    {
        let mut s = state.borrow_mut();
        s.attach_pane_file(1, photo_path.clone());
        s.set_active_pane_draft("look at this".to_string());
    }

    let rt = configured(&state);
    let _guard = rt.enter();
    (actions.on_send_message.borrow_mut())("look at this".to_string());
    wait_for_messages(&desktop, &chat_id, 2);

    let messages = desktop.list_chat_messages(&chat_id).expect("list messages");
    let user = messages
        .iter()
        .find(|message| message.role == "user")
        .expect("persisted user row");
    assert!(
        user.content.contains("Attached files:")
            && user.content.contains(&photo_path),
        "the model still receives the real path in the payload: {user:?}"
    );
    assert!(
        state.borrow().pane_attachments(1).is_empty(),
        "the photo attachment is cleared from the composer when sent"
    );
    state.borrow_mut().refresh_messages(&desktop);
    let parsed = state
        .borrow()
        .pane_runtime
        .get(&1)
        .map(|runtime| runtime.messages.clone())
        .unwrap_or_default();
    let user_message = parsed
        .iter()
        .find(|message| message.role == goble_ui::ChatRole::User)
        .expect("parsed user message");
    assert_eq!(
        user_message.photo_attachments,
        vec![photo_path.clone()],
        "the transcript carries the parsed photo path for its frame"
    );
    let visible = format!("{:?}", user_message.fragments);
    assert!(visible.contains("look at this"), "{visible}");
    assert!(
        !visible.contains(&photo_path),
        "the image path is not duplicated as bubble text: {visible}"
    );
}

/// An attachment-only draft is a submission: with no text at all, the files
/// still start a turn and the persisted user row records them.
#[test]
fn an_attachment_only_draft_submits_a_turn() {
    let (desktop, _dir) = desktop_state();
    let chat_id = desktop
        .create_chat("Initial", None, None)
        .expect("create chat");
    let (state, actions, _media) = build(&desktop);
    state
        .borrow_mut()
        .bind_active_pane_conversation(chat_id.clone(), Some(&desktop));

    let files = tempfile::tempdir().expect("files");
    let only = files.path().join("only.txt");
    std::fs::write(&only, "only these\n").expect("write file");
    let only_path = only.to_string_lossy().to_string();
    state.borrow_mut().attach_pane_file(1, only_path.clone());

    let rt = configured(&state);
    let _guard = rt.enter();
    // The composer submits an empty draft: the files are the whole submission.
    (actions.on_send_message.borrow_mut())("".to_string());
    wait_for_messages(&desktop, &chat_id, 2);

    let messages = desktop.list_chat_messages(&chat_id).expect("list messages");
    let user = messages
        .iter()
        .find(|message| message.role == "user")
        .expect("the attachment-only draft persisted a user row");
    assert!(
        user.content
            .contains("submitted these files with no message"),
        "the row records that the files were the submission: {user:?}"
    );
    assert!(
        user.content.contains(&only_path),
        "the attached path rides the turn: {user:?}"
    );
    assert!(
        state.borrow().pane_attachments(1).is_empty(),
        "the turn spends the chips"
    );
}

/// A send that cannot start keeps the files: nothing the user attached is lost
/// to a turn that never ran.
#[test]
fn a_failed_send_keeps_the_attachments() {
    let (desktop, _dir) = desktop_state();
    let chat_id = desktop
        .create_chat("Initial", None, None)
        .expect("create chat");
    let (state, actions, _media) = build(&desktop);
    state
        .borrow_mut()
        .bind_active_pane_conversation(chat_id.clone(), Some(&desktop));
    // No key: a turn cannot run, so nothing is submitted.
    state.borrow_mut().settings_llm_provider = "mock".to_string();
    state.borrow_mut().settings_llm_api_key = String::new();

    let files = tempfile::tempdir().expect("files");
    let kept = files.path().join("kept.md");
    std::fs::write(&kept, "kept\n").expect("write file");
    let kept_path = kept.to_string_lossy().to_string();
    state.borrow_mut().attach_pane_file(1, kept_path.clone());

    (actions.on_send_message.borrow_mut())("hello".to_string());

    assert_eq!(
        state.borrow().pane_attachments(1),
        vec![kept_path],
        "the files stay on the composer for the retry"
    );
    assert!(
        desktop
            .list_chat_messages(&chat_id)
            .expect("list messages")
            .is_empty(),
        "and no turn was written"
    );
}

/// A worker pane's turn runs on a machine that cannot read this one's paths:
/// the send is refused with a notice in the conversation, and the files stay on
/// the composer rather than riding a prompt the worker could not read.
#[test]
fn an_attachment_send_to_a_worker_is_refused_and_keeps_the_files() {
    let (desktop, dir) = desktop_state();
    configure_remote(&desktop, &dir);
    let (state, actions, _media) = build(&desktop);
    (actions.on_new_cloud_agent.borrow_mut())();
    let pane_id = state.borrow().active_pane_id;
    // The cloud-agent action opens a viewer pane already bound to its own
    // remote-routed conversation.
    assert!(
        state.borrow().pane_is_viewer(pane_id),
        "the cloud agent opened a viewer pane"
    );
    let chat_id = state
        .borrow()
        .pane_conversation_id(pane_id)
        .expect("the viewer pane owns a conversation");

    let files = tempfile::tempdir().expect("files");
    let local = files.path().join("local-only.png");
    std::fs::write(&local, [0x89, b'P', b'N', b'G', 0]).expect("write file");
    let local_path = local.to_string_lossy().to_string();
    state
        .borrow_mut()
        .attach_pane_file(pane_id, local_path.clone());

    (actions.on_send_message.borrow_mut())("".to_string());

    assert_eq!(
        state.borrow().pane_attachments(pane_id),
        vec![local_path],
        "the files are not dropped by a refused send"
    );
    let messages = desktop.list_chat_messages(&chat_id).expect("list messages");
    assert!(
        messages
            .iter()
            .any(|message| message.role == "notice"
                && message.content.contains("not sent to a worker")),
        "the refusal is reported in the conversation: {messages:?}"
    );
    assert!(
        messages.iter().all(|message| message.role != "user"),
        "nothing was submitted to the worker"
    );
}

/// While a turn is running the submission is queued; the queued payload is the
/// exact prompt that will run later, so it carries the attachments and the
/// chips are spent with it (the queued message cannot pick up a different
/// draft's files afterwards).
#[test]
fn while_a_turn_runs_attachments_ride_the_queued_prompt() {
    let (desktop, _dir) = desktop_state();
    let chat_id = desktop
        .create_chat("Initial", None, None)
        .expect("create chat");
    let (state, actions, _media) = build(&desktop);
    state
        .borrow_mut()
        .bind_active_pane_conversation(chat_id.clone(), Some(&desktop));

    let files = tempfile::tempdir().expect("files");
    let queued_file = files.path().join("queued.md");
    std::fs::write(&queued_file, "queued notes\n").expect("write file");
    let queued_path = queued_file.to_string_lossy().to_string();
    {
        let mut s = state.borrow_mut();
        s.attach_pane_file(1, queued_path.clone());
        // The pane is mid-turn: the next submit has to queue.
        s.pane_runtime.entry(1).or_default().busy = true;
    }

    (actions.on_send_message.borrow_mut())("next".to_string());

    let queued = state
        .borrow()
        .pane_runtime
        .get(&1)
        .and_then(|rt| rt.queued_prompts.first().cloned())
        .expect("the submit queued a prompt");
    assert!(queued.contains("next"), "the text is queued: {queued}");
    assert!(
        queued.contains(&queued_path) && queued.contains("Attached files:"),
        "the queued payload carries the files: {queued}"
    );
    assert!(
        state.borrow().pane_attachments(1).is_empty(),
        "the queued submission spends the chips"
    );
}

/// Submissions made while the turn runs join one ordered queue; the second
/// Enter on the empty composer flushes its head, and the rows behind it keep
/// their order for the next finish.
#[test]
fn messages_sent_while_busy_queue_in_order_and_double_enter_flushes_the_head() {
    let (desktop, _dir) = desktop_state();
    let chat_id = desktop
        .create_chat("Initial", None, None)
        .expect("create chat");
    let (state, actions, _media) = build(&desktop);
    let runtime = configured(&state);
    let _guard = runtime.enter();
    let pane_id = state.borrow().active_pane_id;
    state
        .borrow_mut()
        .bind_active_pane_conversation(chat_id, Some(&desktop));
    state
        .borrow_mut()
        .pane_runtime
        .entry(pane_id)
        .or_default()
        .busy = true;

    for text in ["one", "two", "three"] {
        (actions.on_send_message.borrow_mut())(text.to_string());
    }
    assert_eq!(
        state
            .borrow()
            .pane_runtime
            .get(&pane_id)
            .map(|rt| rt.queued_prompts.clone())
            .unwrap_or_default(),
        vec!["one", "two", "three"],
        "the queue keeps submission order"
    );

    // Single Enter queued only; the empty second Enter is the send-now flush.
    (actions.on_send_message.borrow_mut())(String::new());
    assert_eq!(
        state
            .borrow()
            .pane_runtime
            .get(&pane_id)
            .map(|rt| rt.queued_prompts.clone())
            .unwrap_or_default(),
        vec!["two", "three"],
        "double-Enter sends the head and leaves the rest queued"
    );
}

/// Edit takes the row's words back into the composer and drops that row;
/// delete removes only its row; send-now starts the chosen row immediately
/// while the rows behind it stay queued in order.
#[test]
fn queued_rows_edit_delete_and_send_now_keep_the_remaining_order() {
    let (desktop, _dir) = desktop_state();
    let chat_id = desktop
        .create_chat("Initial", None, None)
        .expect("create chat");
    let (state, actions, _media) = build(&desktop);
    let runtime = configured(&state);
    let _guard = runtime.enter();
    let pane_id = state.borrow().active_pane_id;
    state
        .borrow_mut()
        .bind_active_pane_conversation(chat_id, Some(&desktop));
    state
        .borrow_mut()
        .pane_runtime
        .entry(pane_id)
        .or_default()
        .busy = true;
    for text in ["one", "two", "three"] {
        (actions.on_send_message.borrow_mut())(text.to_string());
    }

    (actions.on_edit_queued.borrow_mut())(pane_id, 1);
    {
        let s = state.borrow();
        assert_eq!(
            s.pane_runtime
                .get(&pane_id)
                .map(|rt| rt.queued_prompts.clone())
                .unwrap_or_default(),
            vec!["one", "three"],
            "the edited row is gone from the queue"
        );
        assert_eq!(
            s.pane_sessions
                .get(&pane_id)
                .map(|session| session.draft.as_str()),
            Some("two"),
            "the edited words are back in the composer"
        );
    }

    (actions.on_delete_queued.borrow_mut())(pane_id, 0);
    assert_eq!(
        state
            .borrow()
            .pane_runtime
            .get(&pane_id)
            .map(|rt| rt.queued_prompts.clone())
            .unwrap_or_default(),
        vec!["three"]
    );

    state.borrow_mut().queue_prompt(pane_id, "four".to_string());
    (actions.on_send_queued.borrow_mut())(pane_id, 1);
    assert_eq!(
        state
            .borrow()
            .pane_runtime
            .get(&pane_id)
            .map(|rt| rt.queued_prompts.clone())
            .unwrap_or_default(),
        vec!["three"],
        "send-now removes only the row it was asked for"
    );
}

/// The card's fold is keyed by conversation: folding one leaves another open,
/// and the pane's snapshot carries the conversation's own fold.
#[test]
fn the_queued_card_fold_is_per_conversation() {
    let (desktop, _dir) = desktop_state();
    let (state, _actions, _media) = build(&desktop);
    let first = desktop.create_chat("First", None, None).expect("chat");
    let second = desktop.create_chat("Second", None, None).expect("chat");
    {
        let mut s = state.borrow_mut();
        s.toggle_queued_messages_collapsed(&first);
        assert!(s.queued_messages_collapsed(&first));
        assert!(!s.queued_messages_collapsed(&second));
        s.toggle_queued_messages_collapsed(&first);
        assert!(!s.queued_messages_collapsed(&first));
    }
}

/// The side panel's Agent tab is a conversation of its own: its draft and its
/// send route to the reserved side pane, so typing/submitting there never
/// touches the active pane's draft or binds the active pane's conversation.
#[test]
fn the_side_agent_tab_owns_its_own_conversation_and_draft() {
    use crate::state::SIDE_AGENT_PANE_ID;
    use crate::ui::SideChatAction;

    let (desktop, _dir) = desktop_state();
    let (state, actions, _media) = build(&desktop);
    let runtime = configured(&state);
    let active = state.borrow().active_pane_id;
    {
        let mut s = state.borrow_mut();
        s.selected_model = "mock-model".to_string();
        s.ensure_pane_controls();
        s.set_active_pane_draft("main draft".to_string());
    }

    // A draft typed in the side composer is the side session's, not the active
    // pane's (which is what the pane composer callbacks would write).
    (actions.on_side_chat.borrow_mut())(SideChatAction::Draft("side draft".to_string()));
    {
        let s = state.borrow();
        assert_eq!(
            s.pane_sessions[&SIDE_AGENT_PANE_ID].draft, "side draft",
            "the side draft lands on the reserved side pane"
        );
        assert_eq!(
            s.pane_sessions[&active].draft, "main draft",
            "the active pane's draft is untouched"
        );
        assert!(
            s.pane_sessions[&SIDE_AGENT_PANE_ID]
                .conversation_id
                .is_empty(),
            "the side tab starts without a conversation"
        );
    }

    // The first send creates the side conversation and keeps it separate from
    // the pane tree's conversation.
    {
        let _guard = runtime.enter();
        (actions.on_side_chat.borrow_mut())(SideChatAction::Send("side prompt".to_string()));
    }
    let s = state.borrow();
    let side = s.pane_sessions[&SIDE_AGENT_PANE_ID].conversation_id.clone();
    assert!(!side.is_empty(), "the first side send binds a conversation");
    assert_eq!(
        s.pane_sessions[&SIDE_AGENT_PANE_ID].draft, "",
        "a submitted side draft is spent"
    );
    assert_eq!(
        s.pane_sessions[&active].draft, "main draft",
        "the active pane's draft still survives"
    );
    assert_ne!(
        Some(&side),
        s.pane_sessions
            .get(&active)
            .map(|session| &session.conversation_id)
            .filter(|id| !id.is_empty()),
        "the side conversation is never the active pane's"
    );
    assert!(
        desktop.get_chat(&side).is_some(),
        "the side conversation is a real store chat"
    );
    assert!(
        desktop.list_chats().iter().all(|chat| chat.id != side),
        "the side conversation is not a sidebar conversation"
    );
}
