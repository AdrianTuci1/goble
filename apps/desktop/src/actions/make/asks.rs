//! Small helpers the action groups call before building a closure.

use super::*;

/// Answer the question the pane's turn is suspended on, resuming it through the
/// harness. The pane reports Working until the turn's next event lands, so the
/// panel clears the moment the answer is on its way. Returns false when the pane
/// has no question to answer.
pub(super) fn answer_pending_ask(
    state: &mut UiState,
    desktop: Option<&Arc<DesktopState>>,
    pane_id: u64,
    response: &str,
    credential: Option<(String, String)>,
) -> bool {
    if !state
        .pane_runtime
        .get(&pane_id)
        .is_some_and(|rt| rt.pending_ask.is_some())
    {
        return false;
    }
    if state.remote_backend().is_some() {
        if state.send_remote_answer_user(pane_id, response) {
            if let Some(rt) = state.pane_runtime.get_mut(&pane_id) {
                rt.busy = true;
                rt.pending_ask = None;
                rt.agent_state = crate::state::PaneAgentState::Working;
            }
            state.agent_busy = true;
            state.pending_ask = None;
            let chat_id = state.pane_conversation_id(pane_id).unwrap_or_default();
            state.settle_inbox_prompts(pane_id, &chat_id, &[InboxKind::Question]);
            if let Some(desktop) = desktop {
                state.refresh_messages(desktop);
            }
            return true;
        }
        return false;
    }
    let model = if state.selected_model.trim().is_empty() {
        state.settings_llm_model.clone()
    } else {
        state.selected_model.clone()
    };
    let Some((desktop, chat_id)) =
        desktop.and_then(|desktop| state.pane_conversation_id(pane_id).map(|id| (desktop, id)))
    else {
        // No runtime to resume: the question goes with the turn it belonged to.
        if let Some(rt) = state.pane_runtime.get_mut(&pane_id) {
            rt.pending_ask = None;
        }
        state.pending_ask = None;
        return true;
    };
    match desktop.resume_chat_turn(
        &chat_id,
        response,
        credential,
        &state.settings_llm_provider,
        &model,
    ) {
        Ok(_) => {
            if let Some(rt) = state.pane_runtime.get_mut(&pane_id) {
                rt.busy = true;
                rt.pending_ask = None;
                rt.agent_state = crate::state::PaneAgentState::Working;
            }
            state.agent_busy = true;
            state.pending_ask = None;
            state.settle_inbox_prompts(pane_id, &chat_id, &[InboxKind::Question]);
        }
        Err(e) => log::warn!("resume_chat_turn failed: {e}"),
    }
    state.refresh_messages(desktop);
    true
}

/// Submit one prompt a running turn has queued, right now.
///
/// `index` names the row the card acted on (0 is the second-Enter flush, which
/// sends the head). A turn that is only busy is cancelled and the prompt starts
/// fresh; a turn suspended on a command approval is settled with a rejection
/// first, and the queued prompt goes out when that turn's `finished` event lands
/// — starting a second turn over the suspended one would race the harness
/// session. The rows behind the chosen one keep their order and are sent by the
/// turn-finish path.
pub(super) fn flush_queued_prompt_at(
    state: &mut UiState,
    desktop: Option<&Arc<DesktopState>>,
    media: &Rc<RefCell<MediaState>>,
    pane_id: u64,
    index: usize,
) {
    let model = if state.selected_model.trim().is_empty() {
        state.settings_llm_model.clone()
    } else {
        state.selected_model.clone()
    };
    // Nothing can run without a runtime and a conversation, so the prompt is
    // only taken once both are known: an empty submit must not eat the queue.
    let Some(desktop) = desktop else {
        return;
    };
    let Some(chat_id) = state.pane_conversation_id(pane_id) else {
        return;
    };
    let Some(prompt) = state.take_queued_prompt(pane_id, index) else {
        return;
    };

    // A question the turn is suspended on is answered by the queued prompt: the
    // user is responding to the panel, not starting a second turn over it.
    if answer_pending_ask(state, Some(desktop), pane_id, &prompt, None) {
        return;
    }

    // A command the harness is suspended on has no running future to cancel:
    // reject it, which resumes the turn, and let the finish event submit the
    // prompt through the queue.
    let pending = state
        .pane_runtime
        .get(&pane_id)
        .and_then(|rt| rt.pending_command.clone());
    if let Some(proposal) = pending {
        let decision =
            goble_core::harness::CommandDecision::Reject("superseded by a new message".to_string());
        crate::telemetry::approval_superseded();
        match desktop.resume_command_chat_turn(&chat_id, decision) {
            Ok(_) => {
                state.resume_command_decision(pane_id, &proposal.id);
                state.agent_busy = true;
                state.restore_queued_prompt(pane_id, index, prompt);
            }
            Err(e) => {
                log::warn!("resume_command_chat_turn (send now) failed: {e}");
                state.restore_queued_prompt(pane_id, index, prompt);
            }
        }
        state.refresh_messages(desktop);
        return;
    }

    let _ = desktop.cancel_chat_turn(&chat_id);
    let (medium_id, project_id, session_id) = {
        let media = media.borrow();
        let session_id = if media.selected_session_id().is_empty() {
            chat_id.clone()
        } else {
            media.selected_session_id().to_string()
        };
        (
            media.selected_medium_id().to_string(),
            media.selected_project_id().to_string(),
            session_id,
        )
    };
    let pane_session = state.pane_session(pane_id, &chat_id);
    let harness_id = state.pane_harness_id(pane_id);
    let thinking = state.pane_reasoning_variant(pane_id, &model, &harness_id);
    if let Err(e) = crate::runtime::run_turn_with_selection(
        desktop,
        &chat_id,
        &prompt,
        &state.settings_llm_provider,
        &model,
        state.workspace_routing,
        &medium_id,
        &project_id,
        &session_id,
        &state.composer_path,
        Some(harness_id.as_str()),
        pane_session,
        state.pane_controls(pane_id).approval_mode.harness_mode(),
        thinking.as_deref(),
    ) {
        log::warn!("run_chat_turn (queued) failed: {e}");
        state.restore_queued_prompt(pane_id, index, prompt);
    } else {
        // A prompt submitted from the queue names the conversation the same way
        // a typed one does: only a conversation still under the placeholder is
        // named (and only that one asks the model for a subject), so a queued
        // second prompt leaves the first one's subject alone.
        if state.name_conversation_from_prompt(&chat_id, &prompt, desktop)
            && state.model_harness(&model).is_none()
        {
            crate::state::spawn_title_generation(
                desktop,
                &chat_id,
                &prompt,
                &state.settings_llm_provider,
                &model,
            );
        }
        state.begin_turn(pane_id);
        state.agent_busy = true;
    }
    state.refresh_messages(desktop);
}

/// Ship the worker a cloud-agent tab runs on. The deploy is a provider call,
/// so it runs on the tokio runtime the UI thread already entered; its outcome
/// reaches the UI as the `remote:deploy` event the service emits.
pub(super) fn spawn_remote_deploy(
    desktop: Arc<DesktopState>,
    agent: String,
    project: Option<String>,
) {
    tokio::spawn(async move {
        match desktop
            .deploy_remote_agent(project.as_deref(), &agent)
            .await
        {
            Ok(sandbox) => log::info!(
                "remote agent `{agent}` deployed into {} · {}",
                sandbox.provider,
                sandbox.sandbox_name
            ),
            Err(error) => log::warn!("remote agent `{agent}` failed to deploy: {error}"),
        }
    });
}

/// Release the remote sandbox of `project`. The release is a provider call, so
/// it runs off the UI thread. The project id is resolved by the caller before
/// any conversation row is deleted, so the async task only carries an id.
pub(super) fn spawn_remote_release(desktop: Arc<DesktopState>, project: String) {
    let project = project.trim().to_string();
    if project.is_empty() {
        return;
    }
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        log::warn!("remote sandbox release for {project} skipped: no tokio runtime");
        return;
    };
    handle.spawn(async move {
        match desktop.release_remote_agent(Some(&project)).await {
            Ok(Some(release)) => log::info!(
                "released remote sandbox {} for {} after closing its conversation",
                release.sandbox_id,
                release.project_id
            ),
            Ok(None) => {}
            Err(error) => log::warn!(
                "remote sandbox release for project {project} failed: {error:#}"
            ),
        }
    });
}

/// Resolve the project each closing conversation works in and schedule its
/// release. A conversation with no durable project or no live sandbox is a
/// no-op. Call this before deleting the conversation's store row.
pub(super) fn release_conversations_on_close(
    desktop: Option<&Arc<DesktopState>>,
    conversations: impl IntoIterator<Item = String>,
) {
    let Some(desktop) = desktop else {
        return;
    };
    for conversation in conversations {
        let Some(project) = desktop.remote_project_for_chat(conversation.trim()) else {
            continue;
        };
        spawn_remote_release(Arc::clone(desktop), project);
    }
}
