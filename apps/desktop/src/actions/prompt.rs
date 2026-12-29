use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use goble_desktop_service::DesktopState;

use crate::media::MediaState;
use crate::state::UiState;

/// Run one agent turn on `pane_id`'s own conversation (see `on_send_message`).
///
/// Shared by the chat composer's Enter path, the Cmd/Ctrl+Enter new-conversation
/// path and the terminal pane's Cmd+Enter path, so all three send the prompt
/// through the same [`crate::runtime::run_turn`] → daemon pipeline. Returns
/// whether a turn actually started (so the caller can flip the Stop button).
///
/// With no runnable model (no API key, or a key with no provider/model) there is
/// nothing to send the prompt to: no turn starts, no conversation is created for
/// it and nothing is written into one — the pane shows only the notice band
/// naming what is missing, and the composer keeps the text the user typed.
pub(crate) fn send_agent_prompt(
    state: &mut UiState,
    desktop: Option<&Arc<DesktopState>>,
    media: &Rc<RefCell<MediaState>>,
    text: &str,
    pane_id: u64,
) -> bool {
    send_agent_prompt_with_attachments(state, desktop, media, text, pane_id, &[])
}

/// [`send_agent_prompt`] carrying the files the pane's composer attached to the
/// draft.
///
/// The attachments are part of the submitted turn: they go to
/// [`crate::runtime::run_turn_with_attachments`], which records them in the
/// turn's payload (path, kind and size per file, because the provider request
/// is text-only and the agent reads the contents with its own file tools). The
/// harness persists that payload as the user message, so the transcript shows
/// what was submitted. The chips are spent only by a turn that actually
/// started: a refused or failed send leaves them on the composer.
pub(crate) fn send_agent_prompt_with_attachments(
    state: &mut UiState,
    desktop: Option<&Arc<DesktopState>>,
    media: &Rc<RefCell<MediaState>>,
    text: &str,
    pane_id: u64,
    attachments: &[String],
) -> bool {
    // An SSH/remote window drives the worker's daemon over the remote
    // transport: the prompt (with attachments uploaded to the worker's
    // workspace) travels as RunAgentForThreadReply, never the local daemon.
    if let Some(backend) = state.remote_backend() {
        let sent = state.send_remote_prompt(
            &backend,
            desktop,
            media,
            text,
            pane_id,
            attachments,
        );
        if sent {
            if pane_id == state.active_pane_id {
                state.set_active_pane_draft(String::new());
            }
            state.pane_attachments.remove(&pane_id);
            state.agent_busy = true;
        }
        return sent;
    }
    // A viewer pane's turn runs on a worker, and this machine's file paths mean
    // nothing there: the worker upload protocol has no client wired yet. Refuse
    // the send with a notice in the conversation and keep the chips, instead of
    // hanging them on a prompt the worker cannot read.
    if !attachments.is_empty() && state.pane_is_viewer(pane_id) {
        if let (Some(desktop), Some(chat_id)) = (desktop, state.pane_conversation_id(pane_id)) {
            let names: Vec<String> = attachments
                .iter()
                .map(|path| {
                    std::path::Path::new(path)
                        .file_name()
                        .map(|name| name.to_string_lossy().to_string())
                        .unwrap_or_else(|| path.clone())
                })
                .collect();
            let notice = format!(
                "Attached files are not sent to a worker yet: {}. Remove them to send, or run the turn locally.",
                names.join(", ")
            );
            let _ = desktop.add_chat_message(&chat_id, "notice", &notice);
            state.refresh_messages(desktop);
        }
        return false;
    }
    if !state.can_run_agent_turn(pane_id) {
        state.show_llm_key_banner = true;
        state.agent_busy = false;
        return false;
    }
    // The turn uses this pane's own model; a pane that has not chosen one falls
    // back to the window-global selection, then to the configured default.
    let model = state.pane_agent_model(pane_id);
    // A harness-backed model runs through its provider CLI/ACP harness (with
    // its own sign-in), never through the native API harness fallback.
    let harness_id = state.pane_harness_id(pane_id);
    let thinking = state.pane_reasoning_variant(pane_id, &model, &harness_id);
    let harness_backed = state.model_harness(&model).is_some();
    // Auto-approve is a per-pane control: point the shared setting at this
    // pane's value so an auto-approving pane does not leak into a sibling.
    if let (Some(desktop), Some(pane_auto)) = (
        desktop,
        state.pane_controls.get(&pane_id).map(|c| c.auto_approve),
    ) {
        if desktop.get_auto_approve() != pane_auto {
            let _ = desktop.set_auto_approve(pane_auto);
        }
    }
    let chat_id = state.pane_conversation_id(pane_id);
    // A plain-Enter send may have taken the sidebar fallback rather than the
    // pane's own binding. Record the id the turn will actually run on before it
    // starts, so every event it reports is attributed to this pane even if the
    // focus moves elsewhere before they arrive.
    if let Some(chat_id) = &chat_id {
        state.record_pane_conversation(pane_id, chat_id);
    }
    // The turn's working directory is the pane's own cwd (falls back to the
    // global composer path for a pane without a session entry). A viewer pane
    // has no local cwd: the worker resolves the workspace directory for a turn
    // that runs on it, so this machine's path is never handed over as one.
    let path = if state.pane_is_viewer(pane_id) {
        String::new()
    } else {
        state
            .pane_sessions
            .get(&pane_id)
            .map(|s| s.path.clone())
            .unwrap_or_else(|| state.composer_path.clone())
    };
    let (medium_id, project_id, session_id) = {
        let media_b = media.borrow();
        let session_id = if media_b.selected_session_id().is_empty() {
            chat_id.clone().unwrap_or_default()
        } else {
            media_b.selected_session_id().to_string()
        };
        // A conversation that runs on a worker carries the environment chosen in
        // its own composer (A3): the persisted medium, or the one its routing
        // implies while nothing has been chosen. The project follows that
        // environment, so the turn is not scoped to another environment's
        // project. Every other pane keeps the window's selected environment.
        match state.pane_environment(pane_id) {
            Some(environment) => (
                environment.clone(),
                media_b.default_project_for_medium(&environment),
                session_id,
            ),
            None => (
                media_b.selected_medium_id().to_string(),
                media_b.selected_project_id().to_string(),
                session_id,
            ),
        }
    };
    // The pane's own shell when it has a terminal: the agent's commands then run
    // in it, visibly, instead of the sandbox. A pane with no terminal passes
    // `None` and keeps the sandboxed runner.
    let mut ran_turn = false;
    if let (Some(desktop), Some(chat_id)) = (desktop, chat_id) {
        let pane_session = state.pane_session(pane_id, &chat_id);
        if let Err(e) = crate::runtime::run_turn_with_attachments_and_selection(
            desktop,
            &chat_id,
            text,
            &state.settings_llm_provider,
            &model,
            state.workspace_routing,
            &medium_id,
            &project_id,
            &session_id,
            &path,
            Some(harness_id.as_str()),
            pane_session,
            attachments,
            state.pane_controls(pane_id).approval_mode.harness_mode(),
            thinking.as_deref(),
        ) {
            log::warn!("run_chat_turn failed: {e}");
            // A viewer pane reports the connection it could not make instead of
            // running the turn locally: the pane's session never becomes a
            // shell, and the failure is the state it draws.
            if state.pane_is_viewer(pane_id) {
                state.worker_connection_lost(pane_id, &e.to_string());
            }
            let _ = desktop.add_chat_message(
                &chat_id,
                "assistant",
                &format!("Could not start the model: {e}"),
            );
        } else {
            // The first prompt names the conversation at once: the deterministic
            // subject ([`crate::state::deterministic_subject`]) is the fallback
            // that stands when no provider key exists, and the model-backed
            // title request replaces it with a generated subject when it
            // returns. It runs beside the turn, never in front of it. A
            // conversation the user named, or one a prompt already named, keeps
            // that name and asks the model for nothing.
            if state.name_conversation_from_prompt(&chat_id, text, desktop) && !harness_backed {
                crate::state::spawn_title_generation(
                    desktop,
                    &chat_id,
                    text,
                    &state.settings_llm_provider,
                    &model,
                );
            }
            state.begin_turn(pane_id);
            ran_turn = true;
        }
        state.refresh_messages(desktop);
    } else {
        state.sync_active_view();
    }
    if pane_id == state.active_pane_id {
        state.set_active_pane_draft(String::new());
    }
    // The attachments described the draft that was just sent, so a turn that
    // started spends them: the next draft begins with no chips. A send that
    // failed keeps them on the composer, so nothing the user attached is lost
    // to an error they can retry from.
    if ran_turn {
        state.pane_attachments.remove(&pane_id);
    }
    state.agent_busy = ran_turn;
    ran_turn
}

/// Run the text typed in a child view as that child's next turn.
///
/// A child view reads the child's own conversation, but the pane's bound
/// conversation is its parent's, so the ordinary composer path would write to
/// the parent. This runs the turn on `child_id` itself, with the pane's own
/// model, environment and working directory, so a finished child can be woken
/// with a follow-up (grok-build's takeover accepts a prompt in the child's own
/// input the same way). A child that is still working is left alone: its turn
/// already owns that conversation.
pub(crate) fn send_sub_agent_prompt(
    state: &mut UiState,
    desktop: Option<&Arc<DesktopState>>,
    media: &Rc<RefCell<MediaState>>,
    pane_id: u64,
    child_id: &str,
    text: &str,
) -> bool {
    if text.trim().is_empty() {
        return false;
    }
    let Some(desktop) = desktop else {
        return false;
    };
    if state
        .live_sub_agent_row(pane_id, child_id)
        .is_some_and(|row| row.is_running())
    {
        return false;
    }
    let model = state.pane_agent_model(pane_id);
    let harness_id = state.pane_harness_id(pane_id);
    let thinking = state.pane_reasoning_variant(pane_id, &model, &harness_id);
    let path = state
        .pane_sessions
        .get(&pane_id)
        .map(|s| s.path.clone())
        .unwrap_or_else(|| state.composer_path.clone());
    let (medium_id, project_id) = {
        let media = media.borrow();
        match state.pane_environment(pane_id) {
            Some(environment) => (
                environment.clone(),
                media.default_project_for_medium(&environment),
            ),
            None => (
                media.selected_medium_id().to_string(),
                media.selected_project_id().to_string(),
            ),
        }
    };
    // The turn runs under the child's own conversation id: the store keys the
    // child's rows by it, and the view reads them back by the same id.
    match crate::runtime::run_turn_with_selection(
        desktop,
        child_id,
        text,
        &state.settings_llm_provider,
        &model,
        state.workspace_routing,
        &medium_id,
        &project_id,
        child_id,
        &path,
        Some(harness_id.as_str()),
        None,
        state.pane_controls(pane_id).approval_mode.harness_mode(),
        thinking.as_deref(),
    ) {
        Ok(_) => {
            state.refresh_messages(desktop);
            true
        }
        Err(error) => {
            log::warn!("run_chat_turn({child_id}) failed: {error}");
            false
        }
    }
}

/// Run `text` as a shell command in `pane_id`'s real PTY session.
///
/// Every pane (chat or terminal) is given a live [`TerminalSession`] on demand
/// so a terminal command actually executes in a shell; the output lands in the
/// pane's terminal buffer (rendered live for a terminal pane). The shell echoes
/// the typed line, so no separate echo is needed.
///
/// A command typed inside a conversation runs in the conversation's own shell
/// (`TerminalRegistry::agent_sessions`), a session separate from the pane's
/// terminal: the agent view and the shell behind Esc are two surfaces, so a
/// command stays on the one it was typed in and the terminal never shows it.
///
/// The line is also read for where it leaves the pane's shell: an interactive
/// `ssh` command binds the pane's session to the host it names — its alias
/// resolved through the machine's `~/.ssh/config` — and `exit` returns it to a
/// local shell, so the pane can name the host it is on
/// ([`goble_core::ssh_command`]).
///
/// `conversation` names the conversation this command was typed inside, when it
/// was one: the block the shell runs it in becomes that conversation's own
/// block, so the conversation's agent view draws it and the shell's history
/// leaves it out — a command typed inside a conversation is the conversation's
/// (warp-new's split between a block created in the terminal and one created in
/// an agent view). A command typed at the shell's own bar passes `None`.
pub(crate) fn run_terminal_command(
    state: &mut UiState,
    text: &str,
    pane_id: u64,
    conversation: Option<&str>,
    desktop: Option<&DesktopState>,
) {
    // A viewer pane has no local shell, whatever the line: its commands belong
    // to the worker, and spawning a pty here would be exactly the local
    // fallback the pane exists to refuse. Nothing is run, here or anywhere.
    if state.pane_is_viewer(pane_id) {
        return;
    }
    let cwd = state
        .pane_sessions
        .get(&pane_id)
        .map(|s| s.path.clone())
        .unwrap_or_default();
    // A line that names a CLI harness opens that harness's agent view: the
    // TUI never starts in a pane's shell, on either surface, so Esc back to
    // the terminal shows the shell rather than an agent's screen. The agent
    // view is the surface goble runs a harness in, and the harness the line
    // names gets a conversation of its own. A harness whose program is not
    // installed stays a shell line, so the shell's own `command not found`
    // reaches the user instead of a surface for a program that is not there.
    let harness_spec = if crate::terminal::command_installed(text) {
        crate::terminal::TuiAgent::launched_by(text).and_then(|agent| agent.spec())
    } else {
        None
    };
    if let Some(spec) = harness_spec {
        let already = conversation
            .and_then(|conversation_id| {
                state
                    .conversations
                    .iter()
                    .find(|entry| entry.id == conversation_id)
            })
            .and_then(|entry| goble_core::harness::harness_for(&entry.harness))
            .is_some_and(|current| current.id == spec.id);
        if !already {
            state.bind_pane_harness_chat(pane_id, spec, desktop);
        }
        state.open_harness_agent_view(pane_id);
        return;
    }
    // Where this line leaves the pane's shell: an interactive `ssh` command
    // binds the pane to the host it names, `exit` returns it to the local
    // shell. The line is read here, where the user's own command is submitted —
    // the shell's bar and the pane's agent view (`!command`) both arrive here —
    // and any other line leaves the binding where it was: whether it ran locally
    // or on the remote cannot be told from the line, so it is not guessed.
    // `~/.ssh` is only read for a line that opens a session. A conversation's
    // own shell has its own binding, so it never moves the pane's terminal.
    let ssh_session = match conversation {
        None => match goble_core::ssh_command::parse_ssh_command(text) {
            Some(target) => {
                let hosts = state.ssh_hosts_for_command();
                Some(target.resolve(hosts.as_ref(), &goble_core::ssh_hosts::current_user()))
            }
            None => None,
        },
        Some(_) => None,
    };
    let leaves_the_shell =
        conversation.is_none() && goble_core::ssh_command::returns_to_local_shell(text);
    {
        let mut reg = state.terminal.borrow_mut();
        if let Some(session) = ssh_session.clone() {
            reg.set_ssh_session(pane_id, Some(session));
        } else if leaves_the_shell {
            reg.set_ssh_session(pane_id, None);
        }
        match conversation {
            // The conversation's own shell: a `!` line runs there, in its own
            // blocks, and the pane's terminal is untouched.
            Some(conversation) => {
                reg.run_agent_command(pane_id, &cwd, conversation, text);
            }
            // The pane's shell: the line runs in the shell's own blocks. A
            // line naming a harness never reaches here — it opened the
            // harness's agent view above, so no TUI is started in the shell.
            None => {
                reg.note_command(pane_id, text);
                reg.ensure_session(pane_id, &cwd);
                if let Some(session) = reg.sessions.get_mut(&pane_id) {
                    session.write(&crate::terminal::command_line_bytes(text));
                }
            }
        }
    }
    // A typed `ssh` line and a saved-host pane share one binding record: the
    // line clears a saved host's name (it named its own target), and `exit`
    // leaves a saved host behind as the reconnect offer. A conversation's
    // command belongs to its own shell, so it does not move the pane.
    if conversation.is_none() {
        state.note_shell_line(pane_id, text);
    }
}
