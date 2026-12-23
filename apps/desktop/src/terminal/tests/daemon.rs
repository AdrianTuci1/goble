//! Panes run on the PTY daemon: the registry reattaches to a persisted
//! session, dropping detaches while closing kills, and shell-integration hooks
//! arrive from the daemon's replay just as they do live.

use super::*;

use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_terminal::hooks::{encode_hook, PrecmdValue};
use goble_terminal::HookEvent;

use crate::state::UiState;
use crate::ui::{PaneKind, SplitDir};

/// Two panes (as two app instances would be) can attach to one daemon session.
/// The second attach is a broadcast subscriber, not a takeover: both see live
/// output and dropping either leaves the other attached and the shell alive.
#[test]
fn a_second_client_attaches_without_stealing_or_killing_the_session() {
    let daemon = TestDaemon::start();
    let shell_cwd = tempfile::tempdir().expect("create a shell cwd");
    let cwd = shell_cwd.path().to_str().expect("a path");

    let mut first = daemon.open(1, cwd, None);
    let session_id = first
        .session_id()
        .expect("the first pane has a daemon session")
        .to_string();
    let mut second = daemon.open(1, cwd, Some(&session_id));
    assert_eq!(
        second.session_id(),
        Some(session_id.as_str()),
        "the second client attached to the existing session"
    );
    assert!(
        first.is_alive() && second.is_alive(),
        "neither attach killed it"
    );
    assert_eq!(
        daemon.list().iter().filter(|session| session.alive).count(),
        1,
        "both clients share one shell"
    );

    first.write(b"printf 'F5B-SHARED\\n'\n");
    assert!(
        wait_for(|| {
            first.pump();
            second.pump();
            first
                .snapshot(48)
                .lines
                .iter()
                .any(|line| line.contains("F5B-SHARED"))
                && second
                    .snapshot(48)
                    .lines
                    .iter()
                    .any(|line| line.contains("F5B-SHARED"))
        }),
        "both clients receive the same broadcast output"
    );

    // The second client leaving is a detach, not a kill, and not the first
    // client's detach either.
    drop(second);
    first.write(b"printf 'F5B-STILL-HERE\\n'\n");
    assert!(
        wait_for(|| {
            first.pump();
            first
                .snapshot(48)
                .lines
                .iter()
                .any(|line| line.contains("F5B-STILL-HERE"))
        }),
        "the first client stays attached after the second leaves; screen held:\n{}",
        first.snapshot(48).lines.join("\n")
    );
    assert_eq!(
        daemon.list().iter().filter(|session| session.alive).count(),
        1,
        "the shell survived the second client's detach"
    );
}

/// The id a restored pane persisted is reused while the daemon still has that
/// session alive, so an app restart lands back in the same shell.
#[test]
fn ensure_session_reuses_the_persisted_daemon_session() {
    let daemon = TestDaemon::start();
    let shell_cwd = tempfile::tempdir().expect("create a shell cwd");
    let cwd = shell_cwd.path().to_str().expect("a path");

    // A session the previous run left behind: attach once, then detach.
    let first = daemon.open(1, cwd, None);
    let session_id = first.session_id().expect("a daemon session").to_string();
    drop(first);
    assert_eq!(
        daemon.list().iter().filter(|session| session.alive).count(),
        1,
        "the detached shell is still running"
    );

    // Persist the id the way the pane state does, then restore it.
    let dir = tempfile::tempdir().expect("create a thread store dir");
    let desktop = DesktopState::new(
        Store::open_in_memory().expect("open in-memory store"),
        ThreadStore::new(dir.path()).expect("open thread store"),
    );
    let mut saved = UiState::mock();
    saved
        .pane_sessions
        .get_mut(&1)
        .expect("pane 1 has a session")
        .daemon_session_id = session_id.clone();
    saved.save_panes(&desktop);

    let mut restored = UiState::mock();
    restored.restore_panes(&desktop);
    restored
        .terminal
        .borrow_mut()
        .use_socket(daemon.socket.clone());
    assert_eq!(
        restored
            .terminal
            .borrow()
            .session_ids
            .get(&1)
            .map(String::as_str),
        Some(session_id.as_str()),
        "the restored pane remembered its daemon session"
    );

    restored.terminal.borrow_mut().ensure_session(1, cwd);
    let terminal = restored.terminal.borrow();
    let session = terminal.sessions.get(&1).expect("the pane has a session");
    assert_eq!(session.session_id(), Some(session_id.as_str()));
    assert!(session.is_alive(), "the reattached shell is live");
    assert_eq!(daemon.list().len(), 1, "no second shell was started");
}

/// A session the daemon no longer holds is replaced rather than reused: a
/// stale persisted id must not leave the pane attached to nothing.
#[test]
fn a_gone_daemon_session_gets_a_fresh_one() {
    let daemon = TestDaemon::start();
    let shell_cwd = tempfile::tempdir().expect("create a shell cwd");
    let cwd = shell_cwd.path().to_str().expect("a path");

    let mut reg = TerminalRegistry::default();
    reg.use_socket(daemon.socket.clone());
    reg.adopt_session_id(1, "session-that-is-gone".to_string());
    reg.ensure_session(1, cwd);

    let session = reg.sessions.get(&1).expect("the pane has a session");
    let fresh = session.session_id().expect("a fresh daemon session");
    assert_ne!(fresh, "session-that-is-gone");
    assert!(session.is_alive());
    let sessions = daemon.list();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].session_id, fresh);
}

/// Dropping a pane's session detaches: the daemon keeps the shell for the next
/// attach. This is what adoption into a viewer pane does, and what an app exit
/// does.
#[test]
fn drop_pane_detaches_rather_than_kills() {
    let daemon = TestDaemon::start();
    let shell_cwd = tempfile::tempdir().expect("create a shell cwd");
    let cwd = shell_cwd.path().to_str().expect("a path");

    let mut reg = TerminalRegistry::default();
    reg.use_socket(daemon.socket.clone());
    let session = daemon.open(1, cwd, None);
    let session_id = session.session_id().expect("a daemon session").to_string();
    reg.sessions.insert(1, session);

    reg.drop_pane(1);
    assert!(reg.sessions.is_empty());

    let sessions = daemon.list();
    assert_eq!(sessions.len(), 1, "the shell outlives the pane's session");
    assert_eq!(sessions[0].session_id, session_id);
    assert!(sessions[0].alive, "and is still running");
}

/// Closing a pane kills its shell. `UiState::forget_pane` is the close path
/// (pane close and tab close both use it).
#[test]
fn closing_a_pane_kills_its_daemon_session() {
    let daemon = TestDaemon::start();
    let shell_cwd = tempfile::tempdir().expect("create a shell cwd");
    let cwd = shell_cwd.path().to_str().expect("a path");

    let mut state = UiState::mock();
    state
        .terminal
        .borrow_mut()
        .use_socket(daemon.socket.clone());
    let session = daemon.open(1, cwd, None);
    let session_id = session.session_id().expect("a daemon session").to_string();
    state.terminal.borrow_mut().sessions.insert(1, session);

    state.forget_pane(1);
    assert!(
        !state.terminal.borrow().sessions.contains_key(&1),
        "the pane's session is gone with it"
    );
    assert!(
        wait_for(|| daemon
            .list()
            .iter()
            .all(|session| session.session_id != session_id)),
        "the daemon killed the shell instead of only detaching"
    );
}

/// Shell-integration hooks are bytes on the PTY stream. The daemon replays the
/// bytes produced before the pane attached, and the app's own parser turns them
/// into the handshake and the reported directory — the claim protocol and the
/// block list keep working through the daemon.
#[test]
fn shell_integration_hooks_reach_the_emulator_from_replayed_bytes() {
    let daemon = TestDaemon::start();
    let shell_cwd = tempfile::tempdir().expect("create a shell cwd");

    let hooks: Vec<u8> = [
        HookEvent::Bootstrapped(Default::default()),
        HookEvent::Precmd(PrecmdValue {
            pwd: Some("/replayed".to_string()),
            ..Default::default()
        }),
    ]
    .iter()
    .flat_map(encode_hook)
    .collect();
    let hook_file = shell_cwd.path().join("hooks.bin");
    std::fs::write(&hook_file, hooks).expect("write the hook bytes");

    // The shell emits the hooks and a plain marker, then stays alive. Waiting
    // for the marker proves the bytes reached the daemon before the pane
    // attached below, so the pane's own view comes from a replay.
    let info = daemon.create(
        "pane-replay",
        "/bin/sh",
        vec![
            "-c".to_string(),
            "cat \"$GOBLE_HOOKS\"; printf 'F1B-READY\\n'; exec sleep 30".to_string(),
        ],
        vec![("GOBLE_HOOKS".to_string(), hook_file.display().to_string())],
        shell_cwd.path(),
    );
    daemon.wait_for_output(&info.session_id, b"F1B-READY");

    let mut session = daemon.open(
        7,
        shell_cwd.path().to_str().expect("a path"),
        Some(&info.session_id),
    );
    assert_eq!(
        session.session_id(),
        Some(info.session_id.as_str()),
        "the pane attached to the existing session"
    );

    let parsed = wait_for(|| {
        session.pump();
        session.is_bootstrapped() && session.reported_cwd() == Some("/replayed")
    });
    assert!(
        parsed,
        "the replayed hooks must reach the emulator; screen held:\n{}",
        session.snapshot(48).lines.join("\n")
    );
    assert!(
        session
            .hooks()
            .iter()
            .any(|hook| matches!(hook, HookEvent::Bootstrapped(_))),
        "the bootstrapped handshake came through the replay"
    );
}

/// A pane that detaches and comes back sees the command it ran and that
/// command's output again: the daemon replays the bytes, and the fresh
/// emulator rebuilds the same block from the hooks in them.
#[test]
fn a_reattached_pane_rebuilds_the_command_and_its_output_from_the_replay() {
    use goble_terminal::blocks::BlockView;
    use goble_terminal::hooks::{CommandFinishedValue, PreexecValue};

    let daemon = TestDaemon::start();
    let shell_cwd = tempfile::tempdir().expect("create a shell cwd");

    let stream: Vec<u8> = [
        encode_hook(&HookEvent::Bootstrapped(Default::default())),
        encode_hook(&HookEvent::Precmd(PrecmdValue {
            pwd: Some("/replayed".to_string()),
            ..Default::default()
        })),
        encode_hook(&HookEvent::Preexec(PreexecValue {
            command: Some("echo persisted".to_string()),
        })),
        b"persisted output\r\n".to_vec(),
        encode_hook(&HookEvent::CommandFinished(CommandFinishedValue {
            exit_code: 0,
            ..Default::default()
        })),
    ]
    .concat();
    let script_file = shell_cwd.path().join("stream.bin");
    std::fs::write(&script_file, stream).expect("write the replay stream");

    let info = daemon.create(
        "pane-replay-output",
        "/bin/sh",
        vec![
            "-c".to_string(),
            "cat \"$GOBLE_HOOKS\"; printf 'F5C-READY\\n'; exec sleep 30".to_string(),
        ],
        vec![("GOBLE_HOOKS".to_string(), script_file.display().to_string())],
        shell_cwd.path(),
    );
    daemon.wait_for_output(&info.session_id, b"F5C-READY");

    let mut session = daemon.open(
        8,
        shell_cwd.path().to_str().expect("a path"),
        Some(&info.session_id),
    );
    let rebuilt = wait_for(|| {
        session.pump();
        session
            .visible_blocks(&BlockView::Terminal)
            .iter()
            .any(|block| {
                block.command.contains("echo persisted")
                    && block.output.contains("persisted output")
            })
    });
    assert!(
        rebuilt,
        "the replayed block keeps its command and output; blocks held: {:?}",
        session
            .visible_blocks(&BlockView::Terminal)
            .iter()
            .map(|block| (block.command.clone(), block.output.clone()))
            .collect::<Vec<_>>()
    );
}

/// Launch starts no main-work-area terminal shells: there are no terminal
/// leaves any more. A chat leaf runs no local shell; the side panel's Terminal
/// tab starts its session lazily when opened. Rendering a pane never starts
/// one, so a test that paints the shell never leaves a real shell behind.
#[test]
fn launch_starts_no_shell_for_chat_leaves() {
    let daemon = TestDaemon::start();
    let mut state = UiState::mock();
    state
        .terminal
        .borrow_mut()
        .use_socket(daemon.socket.clone());

    let active = state.active_pane_id;
    let mut next = state.next_pane_id;
    let chat_pane = state.spaces[0]
        .split_with_kind(active, SplitDir::Vertical, &mut next, PaneKind::Chat)
        .expect("open a chat leaf");
    state.next_pane_id = next;
    for pane in [active, chat_pane] {
        state.pane_sessions.entry(pane).or_default().path = "/tmp".to_string();
    }

    state.start_terminal_sessions();

    let terminal = state.terminal.borrow();
    assert!(
        terminal.sessions.is_empty(),
        "no chat leaf gets a local shell at launch"
    );
    drop(terminal);

    state.kill_terminal_sessions();
    assert!(
        daemon.list().is_empty(),
        "leaving the app closes every shell: {:?}",
        daemon.list()
    );
}

/// A `!` line typed inside a conversation runs in the conversation's own
/// shell. The pane's terminal is a separate session: Esc back to it shows the
/// shell's own history, with none of the conversation's commands in it.
#[test]
fn a_conversation_command_runs_in_its_own_shell() {
    use goble_terminal::blocks::BlockView;

    let daemon = TestDaemon::start();
    let shell_cwd = tempfile::tempdir().expect("create a shell cwd");
    let cwd = shell_cwd.path().to_str().expect("a path");

    let mut state = UiState::mock();
    state
        .terminal
        .borrow_mut()
        .use_socket(daemon.socket.clone());
    state
        .pane_sessions
        .get_mut(&1)
        .expect("pane 1 has a session")
        .path = cwd.to_string();
    let pane_id = state.active_pane_id;
    state.terminal.borrow_mut().ensure_session(pane_id, cwd);
    {
        let mut reg = state.terminal.borrow_mut();
        reg.sessions
            .get_mut(&pane_id)
            .expect("the terminal session")
            .write(b"printf 'TERMINAL-ONLY\\n'\n");
    }
    assert!(
        wait_for(|| {
            let mut reg = state.terminal.borrow_mut();
            reg.pump_sessions();
            reg.visible_blocks(pane_id, &BlockView::Terminal)
                .iter()
                .any(|block| block.output.contains("TERMINAL-ONLY"))
        }),
        "the terminal's own command runs in the terminal session"
    );

    crate::actions::prompt::run_terminal_command(
        &mut state,
        "printf 'AGENT-ONLY\\n'",
        pane_id,
        Some("conv-1"),
        None,
    );

    let conversation = BlockView::Agent {
        conversation_id: "conv-1".to_string(),
    };
    assert!(
        wait_for(|| {
            let mut reg = state.terminal.borrow_mut();
            reg.pump_sessions();
            reg.agent_visible_blocks(pane_id, &conversation)
                .iter()
                .any(|block| block.output.contains("AGENT-ONLY"))
        }),
        "the conversation's command ran in its own shell; agent blocks: {:?}",
        state
            .terminal
            .borrow()
            .agent_visible_blocks(pane_id, &conversation)
            .iter()
            .map(|block| (block.command.clone(), block.output.clone()))
            .collect::<Vec<_>>()
    );

    let terminal = state.terminal.borrow();
    let terminal_blocks = terminal.visible_blocks(pane_id, &BlockView::Terminal);
    assert!(
        !terminal_blocks.iter().any(
            |block| block.command.contains("AGENT-ONLY") || block.output.contains("AGENT-ONLY")
        ),
        "the terminal never sees the conversation's command; terminal blocks: {:?}",
        terminal_blocks
            .iter()
            .map(|block| (block.command.clone(), block.output.clone()))
            .collect::<Vec<_>>()
    );
    drop(terminal);
    assert_eq!(
        daemon.list().iter().filter(|session| session.alive).count(),
        2,
        "the pane owns a terminal shell and a conversation shell"
    );
}

/// The launch that follows a force-quit closes the sessions the restored
/// layout no longer owns, while a pane that is still there keeps its shell.
#[test]
fn launch_sweeps_the_sessions_no_pane_owns() {
    let daemon = TestDaemon::start();
    let shell_cwd = tempfile::tempdir().expect("create a shell cwd");
    let kept = daemon.create(
        "pane-1",
        "/bin/bash",
        Vec::new(),
        Vec::new(),
        shell_cwd.path(),
    );
    let _orphan = daemon.create(
        "pane-99",
        "/bin/bash",
        Vec::new(),
        Vec::new(),
        shell_cwd.path(),
    );
    assert_eq!(daemon.list().len(), 2);

    let mut state = UiState::mock();
    state
        .terminal
        .borrow_mut()
        .use_socket(daemon.socket.clone());
    state
        .pane_sessions
        .get_mut(&1)
        .expect("pane 1 has a session")
        .daemon_session_id = kept.session_id.clone();
    state.prune_orphan_terminal_sessions();

    let left = daemon.list();
    assert_eq!(left.len(), 1, "one session belonged to no pane: {left:?}");
    assert_eq!(left[0].pane_id, "pane-1");
    assert_eq!(left[0].session_id, kept.session_id);
}

/// 1346: a pane with no project resolves its shell cwd to the OS user's home
/// directory and the real PTY starts there, instead of in an empty string.
#[test]
fn a_no_project_pane_shell_starts_in_the_home_workspace() {
    let home = crate::state::home_workspace_path();
    if !Path::new(&home).is_dir() {
        return;
    }
    let mut state = UiState::mock();
    state
        .pane_sessions
        .get_mut(&1)
        .expect("pane 1 has a session")
        .path
        .clear();
    state.ensure_pane_sessions(None);
    let cwd = state.active_working_directory();
    assert_eq!(cwd, home, "the no-project pane resolves home");

    let daemon = TestDaemon::start();
    let mut session = daemon.open(1, &cwd, None);
    session.write(b"pwd\n");
    assert!(
        wait_for(|| {
            session.pump();
            session
                .snapshot(48)
                .lines
                .iter()
                .any(|line| line.contains(&home))
        }),
        "the shell starts in home; screen held:\n{}",
        session.snapshot(48).lines.join("\n")
    );
}

/// Closing the side panel's Terminal tab kills only its own reserved daemon
/// session. The active chat pane's agent shell (the shell its conversation
/// runs `!` commands in) must survive untouched.
#[test]
fn closing_the_side_terminal_tab_kills_only_the_terminal_not_the_agent_shell() {
    use crate::state::SideTabKind;

    let daemon = TestDaemon::start();
    let cwd_dir = tempfile::tempdir().expect("create a shell cwd");
    let cwd = cwd_dir.path().to_str().expect("a path");

    let mut state = UiState::mock();
    state
        .terminal
        .borrow_mut()
        .use_socket(daemon.socket.clone());
    state
        .pane_sessions
        .get_mut(&1)
        .expect("pane 1 has a session")
        .path = cwd.to_string();

    state.terminal.borrow_mut().ensure_agent_session(1, cwd);
    let agent_session_id = state
        .terminal
        .borrow()
        .agent_sessions
        .get(&1)
        .and_then(|session| session.session_id().map(str::to_string))
        .expect("the chat pane has an agent shell");

    state.add_side_tab(SideTabKind::Terminal);
    let side_pane = state.ensure_side_terminal();
    assert_eq!(side_pane, crate::state::SIDE_TERMINAL_PANE_ID);
    assert_ne!(
        side_pane, state.active_pane_id,
        "the side terminal has its own key, never the chat pane's id"
    );
    let side_session_id = state
        .terminal
        .borrow()
        .sessions
        .get(&side_pane)
        .and_then(|session| session.session_id().map(str::to_string))
        .expect("the side terminal attached to the daemon");
    assert_ne!(side_session_id, agent_session_id);
    assert_eq!(daemon.list().iter().filter(|s| s.alive).count(), 2);

    let index = state
        .side_tabs
        .iter()
        .position(|kind| *kind == SideTabKind::Terminal)
        .expect("the Terminal tab is in the strip");
    state.close_side_tab(index);

    assert!(
        !state.terminal.borrow().sessions.contains_key(&side_pane),
        "closing the Terminal tab removes its terminal session"
    );
    assert!(
        state.terminal.borrow().agent_sessions.contains_key(&1),
        "the chat pane's agent shell is not touched"
    );
    assert!(
        wait_for(|| daemon
            .list()
            .iter()
            .all(|session| session.session_id != side_session_id)),
        "the side terminal's daemon session was killed"
    );
    let remaining = daemon.list();
    assert_eq!(
        remaining
            .iter()
            .filter(|session| session.alive)
            .map(|session| session.session_id.as_str())
            .collect::<Vec<_>>(),
        vec![agent_session_id.as_str()],
        "only the agent shell remains alive: {remaining:?}"
    );
    assert!(
        state.pane_sessions.contains_key(&1),
        "the chat pane itself stays in the layout state"
    );
}

/// Adopting viewer shape for a remote-routed conversation kills every local
/// shell the pane had — terminal and agent — instead of detaching them, and
/// clears the persisted daemon id so a later launch cannot resurrect them.
#[test]
fn viewer_conversion_kills_detached_shell_sessions() {
    use goble_core::protocol::WorkerMessage;
    use goble_core::worker::WorkerId;
    use crate::ui::WorkspaceRouting;

    let daemon = TestDaemon::start();
    let cwd_dir = tempfile::tempdir().expect("create a shell cwd");
    let cwd = cwd_dir.path().to_str().expect("a path");
    let store_dir = tempfile::tempdir().expect("create a thread store dir");
    let desktop = DesktopState::new(
        Store::open_in_memory().expect("open in-memory store"),
        ThreadStore::new(store_dir.path()).expect("open thread store"),
    );
    let worker = WorkerId("vps".to_string());
    desktop
        .add_worker(
            worker.clone(),
            "vps".to_string(),
            "ws://vps:8787/ws".to_string(),
        )
        .expect("register the worker");
    desktop.handle_worker_message(&worker, WorkerMessage::Paired);

    let mut state = UiState::mock();
    state
        .terminal
        .borrow_mut()
        .use_socket(daemon.socket.clone());
    state
        .pane_sessions
        .get_mut(&1)
        .expect("pane 1 has a session")
        .path = cwd.to_string();
    state.terminal.borrow_mut().ensure_session(1, cwd);
    state.terminal.borrow_mut().ensure_agent_session(1, cwd);
    let terminal_id = state
        .terminal
        .borrow()
        .sessions
        .get(&1)
        .and_then(|session| session.session_id().map(str::to_string))
        .expect("pane terminal session");
    let agent_id = state
        .terminal
        .borrow()
        .agent_sessions
        .get(&1)
        .and_then(|session| session.session_id().map(str::to_string))
        .expect("pane agent session");
    state
        .terminal
        .borrow_mut()
        .session_ids
        .insert(1, terminal_id.clone());
    state
        .pane_sessions
        .get_mut(&1)
        .expect("pane 1 has a session")
        .daemon_session_id = terminal_id.clone();
    assert_eq!(daemon.list().len(), 2);

    state.adopt_routing(1, Some(WorkspaceRouting::Remote), &desktop);

    assert!(state.pane_is_viewer(1), "the pane became a viewer");
    assert!(!state.terminal.borrow().sessions.contains_key(&1));
    assert!(!state.terminal.borrow().agent_sessions.contains_key(&1));
    assert!(!state.terminal.borrow().session_ids.contains_key(&1));
    assert_eq!(
        state.pane_sessions[&1].daemon_session_id, "",
        "the persisted daemon session id is cleared"
    );
    assert!(
        wait_for(|| daemon.list().iter().all(|session| {
            session.session_id != terminal_id && session.session_id != agent_id
        })),
        "both local shells were killed, not detached: {:?}",
        daemon.list()
    );
}

/// A leaked session still claiming a viewer pane's id is an orphan on the next
/// launch: the sweep does not keep sessions for `Worker` leaves.
#[test]
fn orphan_sweep_does_not_keep_sessions_for_viewer_panes() {
    use crate::ui::PaneKind;

    let daemon = TestDaemon::start();
    let cwd_dir = tempfile::tempdir().expect("create a shell cwd");
    let cwd = cwd_dir.path().to_str().expect("a path");
    let leaked = daemon.create(
        "pane-1",
        "/bin/bash",
        Vec::new(),
        Vec::new(),
        cwd_dir.path(),
    );
    assert_eq!(daemon.list().len(), 1);

    let mut state = UiState::mock();
    state
        .terminal
        .borrow_mut()
        .use_socket(daemon.socket.clone());
    state.spaces[0]
        .set_leaf_kind(1, PaneKind::Worker)
        .then_some(())
        .expect("pane 1 became a viewer leaf");
    state
        .pane_sessions
        .get_mut(&1)
        .expect("pane 1 has a session")
        .daemon_session_id = leaked.session_id.clone();

    state.prune_orphan_terminal_sessions();
    assert!(
        wait_for(|| daemon.list().is_empty()),
        "the viewer pane's leaked session was swept: {:?}",
        daemon.list()
    );
}

/// Quit closes both terminal and agent shells, clears every per-pane entry,
/// and does so even when sessions live under separate daemon connections.
#[test]
fn kill_all_closes_every_shell_and_clears_pane_state() {
    let daemon = TestDaemon::start();
    let cwd_dir = tempfile::tempdir().expect("create a shell cwd");
    let cwd = cwd_dir.path().to_str().expect("a path");

    let mut state = UiState::mock();
    state
        .terminal
        .borrow_mut()
        .use_socket(daemon.socket.clone());
    state.pane_sessions.get_mut(&1).expect("pane 1").path = cwd.to_string();
    state.terminal.borrow_mut().ensure_session(1, cwd);
    state.terminal.borrow_mut().ensure_agent_session(1, cwd);
    state
        .terminal
        .borrow_mut()
        .ensure_session(crate::state::SIDE_TERMINAL_PANE_ID, cwd);
    assert_eq!(daemon.list().len(), 3);

    state.kill_terminal_sessions();
    let terminal = state.terminal.borrow();
    assert!(terminal.sessions.is_empty());
    assert!(terminal.agent_sessions.is_empty());
    assert!(terminal.session_ids.is_empty());
    assert!(terminal.modes.is_empty());
    assert!(terminal.input.is_empty());
    assert!(terminal.ui.is_empty());
    drop(terminal);
    assert!(
        wait_for(|| daemon.list().is_empty()),
        "every shell was killed on quit: {:?}",
        daemon.list()
    );
}

/// A hello or attach refused on the reader connection after `create` must
/// kill the just-created daemon session instead of leaving it detached.
#[test]
fn a_failed_reader_hello_or_attach_kills_the_created_session() {
    use std::io::BufReader;
    use std::os::unix::net::UnixListener;
    use std::sync::{Arc, Mutex};
    use goble_pty::protocol::{
        read_message, write_message, Request, ServerMessage, SessionInfo,
    };

    for mode in ["hello", "attach"] {
        let dir = tempfile::tempdir().expect("create fake daemon dir");
        let socket = dir.path().join("fake.sock");
        let listener = UnixListener::bind(&socket).expect("bind fake daemon");
        let killed: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let killed_for_server = Arc::clone(&killed);
        std::thread::spawn(move || {
            for accepted in 0..2 {
                let Ok((stream, _)) = listener.accept() else {
                    return;
                };
                let is_reader = accepted == 1;
                let killed = Arc::clone(&killed_for_server);
                std::thread::spawn(move || {
                    let Ok(mut writer) = stream.try_clone() else {
                        return;
                    };
                    let mut reader = BufReader::new(stream);
                    loop {
                        let Ok(Some(request)) = read_message::<_, Request>(&mut reader) else {
                            break;
                        };
                        let id = request.id();
                        let response = match request {
                            Request::Hello { .. } if is_reader && mode == "hello" => {
                                let _ = write_message(
                                    &mut writer,
                                    &ServerMessage::Error {
                                        id: Some(id),
                                        message: "reader hello refused".into(),
                                    },
                                );
                                break;
                            }
                            Request::Hello { .. } => ServerMessage::Ok { id, session: None },
                            Request::List { .. } => ServerMessage::Sessions {
                                id,
                                sessions: Vec::new(),
                            },
                            Request::Create {
                                pane_id, cols, rows, ..
                            } => ServerMessage::Ok {
                                id,
                                session: Some(SessionInfo {
                                    session_id: "fake-created".into(),
                                    pane_id,
                                    alive: true,
                                    cols,
                                    rows,
                                }),
                            },
                            Request::Attach { .. } if mode == "attach" => {
                                let _ = write_message(
                                    &mut writer,
                                    &ServerMessage::Error {
                                        id: Some(id),
                                        message: "attach refused".into(),
                                    },
                                );
                                break;
                            }
                            Request::Attach { .. } => ServerMessage::Error {
                                id: Some(id),
                                message: "unexpected attach".into(),
                            },
                            Request::Kill { session_id, .. } => {
                                killed.lock().unwrap().push(session_id);
                                let _ = write_message(
                                    &mut writer,
                                    &ServerMessage::Ok { id, session: None },
                                );
                                break;
                            }
                            _ => ServerMessage::Ok { id, session: None },
                        };
                        if write_message(&mut writer, &response).is_err() {
                            break;
                        }
                    }
                });
            }
        });

        let cwd = tempfile::tempdir().expect("create a shell cwd");
        let result = TerminalSession::spawn_at(
            &socket,
            1,
            cwd.path().to_str().expect("a path"),
            None,
        );
        assert!(result.is_err(), "{mode}: spawn reports the failure");
        assert!(
            wait_for(|| {
                killed
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|session_id| session_id == "fake-created")
            }),
            "{mode}: the created session was killed: {:?}",
            killed.lock().unwrap()
        );
    }
}

/// Quit cleanup bounds its wait per session and runs sessions concurrently:
/// against a daemon that never answers `kill`, a handful of sessions must not
/// serialize their timeouts into a multi-second quit stall.
#[test]
fn kill_all_bounds_and_parallelizes_a_silent_daemon() {
    use std::io::BufReader;
    use std::os::unix::net::UnixListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};
    use goble_pty::protocol::{
        read_message, write_message, Request, ServerMessage, SessionInfo,
    };

    const SESSIONS: usize = 4;
    let dir = tempfile::tempdir().expect("create fake daemon dir");
    let socket = dir.path().join("fake.sock");
    let listener = UnixListener::bind(&socket).expect("bind fake daemon");
    let next_session = Arc::new(AtomicUsize::new(0));
    std::thread::spawn(move || {
        for _ in 0..(SESSIONS * 2) {
            let Ok((stream, _)) = listener.accept() else {
                return;
            };
            let next_session = Arc::clone(&next_session);
            std::thread::spawn(move || {
                let Ok(mut writer) = stream.try_clone() else {
                    return;
                };
                let mut reader = BufReader::new(stream);
                loop {
                    let Ok(Some(request)) = read_message::<_, Request>(&mut reader) else {
                        break;
                    };
                    let id = request.id();
                    let mut break_after = false;
                    let response = match request {
                        Request::Hello { .. } => ServerMessage::Ok { id, session: None },
                        Request::List { .. } => ServerMessage::Sessions {
                            id,
                            sessions: Vec::new(),
                        },
                        Request::Create {
                            pane_id, cols, rows, ..
                        } => {
                            let n = next_session.fetch_add(1, Ordering::SeqCst);
                            ServerMessage::Ok {
                                id,
                                session: Some(SessionInfo {
                                    session_id: format!("fake-{n}"),
                                    pane_id,
                                    alive: true,
                                    cols,
                                    rows,
                                }),
                            }
                        }
                        Request::Attach { session_id, .. } => {
                            break_after = true;
                            ServerMessage::Ok {
                                id,
                                session: Some(SessionInfo {
                                    session_id,
                                    pane_id: "pane".into(),
                                    alive: true,
                                    cols: 80,
                                    rows: 24,
                                }),
                            }
                        }
                        Request::Kill { .. } => {
                            // Hold the connection open without answering, so
                            // each kill must honor its own bounded timeout.
                            std::thread::sleep(Duration::from_millis(1500));
                            break;
                        }
                        _ => ServerMessage::Ok { id, session: None },
                    };
                    if write_message(&mut writer, &response).is_err() {
                        break;
                    }
                    if break_after {
                        break;
                    }
                }
            });
        }
    });

    let cwd = tempfile::tempdir().expect("create a shell cwd");
    let cwd = cwd.path().to_str().expect("a path");
    let mut registry = TerminalRegistry::default();
    registry.use_socket(socket);
    for pane in 1..=(SESSIONS as u64) {
        registry.ensure_session(pane, cwd);
        assert!(
            registry.sessions.contains_key(&pane),
            "pane {pane} attached to the fake daemon"
        );
    }

    let started = Instant::now();
    registry.kill_all();
    let elapsed = started.elapsed();
    assert!(
        registry.sessions.is_empty() && registry.agent_sessions.is_empty(),
        "kill_all cleared every pane entry"
    );
    assert!(
        elapsed < Duration::from_secs(2),
        "kill_all should run the {SESSIONS} session kills concurrently under one bound, took {:?}",
        elapsed
    );
}
