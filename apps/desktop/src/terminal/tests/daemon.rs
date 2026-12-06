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

/// Launch starts the shell behind every terminal leaf, and only those: a chat
/// leaf in the same space gets none. Rendering a pane no longer starts one, so
/// a test that paints the shell never leaves a real shell behind.
#[test]
fn launch_starts_a_shell_for_terminal_leaves_only() {
    let daemon = TestDaemon::start();
    let mut state = UiState::mock();
    state
        .terminal
        .borrow_mut()
        .use_socket(daemon.socket.clone());

    let active = state.active_pane_id;
    let mut next = state.next_pane_id;
    let terminal_pane = state.spaces[0]
        .split_with_kind(active, SplitDir::Vertical, &mut next, PaneKind::Terminal)
        .expect("open a terminal leaf");
    let chat_pane = state.spaces[0]
        .split_with_kind(terminal_pane, SplitDir::Vertical, &mut next, PaneKind::Chat)
        .expect("open a chat leaf");
    state.next_pane_id = next;
    for pane in [terminal_pane, chat_pane] {
        state.pane_sessions.entry(pane).or_default().path = "/tmp".to_string();
    }

    assert!(
        !state
            .terminal
            .borrow()
            .sessions
            .contains_key(&terminal_pane),
        "nothing starts before launch"
    );

    state.start_terminal_sessions();

    let terminal = state.terminal.borrow();
    assert!(
        terminal.sessions.contains_key(&terminal_pane),
        "the terminal leaf got a shell"
    );
    assert!(
        !terminal.sessions.contains_key(&chat_pane),
        "a chat leaf runs no local shell"
    );
    drop(terminal);

    state.kill_terminal_sessions();
    assert!(
        daemon.list().is_empty(),
        "leaving the app closes every pane shell: {:?}",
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

/// The shell route an agent turn takes is the pane's *agent* shell, the same
/// one `!` lines run in, never the terminal pane's shell. Esc back to the
/// terminal therefore shows its own history and none of the turn's commands.
#[test]
fn an_agent_turns_command_runs_in_the_agents_own_shell() {
    use crate::ui::{Pane, Space};
    use goble_terminal::blocks::BlockView;

    let daemon = TestDaemon::start();
    let shell_cwd = tempfile::tempdir().expect("create a shell cwd");
    let cwd = shell_cwd.path().to_str().expect("a path");

    let mut state = UiState::mock();
    state.spaces = vec![Space::new(
        "Shell",
        Pane::Leaf {
            id: 1,
            kind: PaneKind::Terminal,
        },
    )];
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
    {
        let mut reg = state.terminal.borrow_mut();
        reg.ensure_session(pane_id, cwd);
        reg.ensure_agent_session(pane_id, cwd);
    }
    assert!(
        wait_for(|| {
            let mut reg = state.terminal.borrow_mut();
            reg.pump_sessions();
            reg.pane_session(pane_id, "conv-1").is_some()
                && reg
                    .agent_session(pane_id)
                    .is_some_and(|session| session.is_bootstrapped())
        }),
        "both of the pane's shells bootstrap"
    );

    // A command of the terminal pane's own, so the two histories can be told
    // apart afterwards.
    state
        .terminal
        .borrow_mut()
        .sessions
        .get_mut(&pane_id)
        .expect("the terminal session")
        .write(b"printf 'TERMINAL-ONLY\\n'\n");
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

    // The turn's route is the pane's agent shell.
    let route = state
        .pane_session(pane_id, "conv-1")
        .expect("a bootstrapped agent shell is the harness's route");
    let runner = std::thread::spawn(move || {
        tokio::runtime::Runtime::new()
            .expect("build a runtime")
            .block_on(route.run_in_pane("printf 'AGENT-ROUTE\\n'"))
    });

    let conversation = BlockView::Agent {
        conversation_id: "conv-1".to_string(),
    };
    assert!(
        wait_for(|| {
            let mut reg = state.terminal.borrow_mut();
            reg.pump_sessions();
            reg.agent_visible_blocks(pane_id, &conversation)
                .iter()
                .any(|block| block.output.contains("AGENT-ROUTE"))
        }),
        "the agent's command ran in the agent shell; agent blocks: {:?}",
        state
            .terminal
            .borrow()
            .agent_visible_blocks(pane_id, &conversation)
            .iter()
            .map(|block| (block.command.clone(), block.output.clone()))
            .collect::<Vec<_>>()
    );
    // The reply to the tool call is sent by a *later* pump than the one that
    // first shows the output. Keep pumping until the runner has its answer:
    // joining first would stop the pump and let a command that already ran time
    // out on its reply (the suite's load widens that window).
    assert!(
        wait_for(|| {
            state.terminal.borrow_mut().pump_sessions();
            runner.is_finished()
        }),
        "the agent command's reply reaches the runner"
    );
    let output = runner
        .join()
        .expect("the runner thread")
        .expect("the command answered");
    assert!(
        output.contains("AGENT-ROUTE"),
        "the tool call reads the agent shell's output: {output:?}"
    );

    let terminal = state.terminal.borrow();
    let terminal_blocks = terminal.visible_blocks(pane_id, &BlockView::Terminal);
    assert!(
        !terminal_blocks
            .iter()
            .any(|block| block.command.contains("AGENT-ROUTE")
                || block.output.contains("AGENT-ROUTE")),
        "Escape shows a terminal that never ran the turn's command; terminal blocks: {:?}",
        terminal_blocks
            .iter()
            .map(|block| (block.command.clone(), block.output.clone()))
            .collect::<Vec<_>>()
    );
    drop(terminal);
    assert_eq!(
        daemon.list().iter().filter(|session| session.alive).count(),
        2,
        "the pane owns a terminal shell and an agent shell"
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
