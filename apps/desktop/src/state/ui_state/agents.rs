use super::*;

/// What a pane's agent is doing, as the real events reported it.
///
/// [`Self::Unknown`] is the honest default: a pane whose agent has not reported
/// anything yet is not assumed to be idle. The state is event-derived (see
/// [`UiState::begin_turn`], [`UiState::apply_command_proposed`],
/// [`UiState::apply_ask_user`] and [`UiState::finish_turn`]); the one observed
/// exception is a TUI agent, whose terminal mode and running command are the
/// signal ([`UiState::refresh_tui_agent_states`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PaneAgentState {
    #[default]
    Unknown,
    Idle,
    Working,
    NeedsInput,
    Done,
    Errored,
}

/// How a turn the app is settling actually ended, read off the terminal event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnOutcome {
    Success,
    /// A failed turn, with the terminal error's own message when one was
    /// reported.
    Failed(Option<String>),
    /// The finish event carried no status. The turn is over, but no state is
    /// invented for it.
    Unknown,
}

impl UiState {
    /// The pane a live `chat:*` event belongs to, from the conversation it
    /// names.
    ///
    /// The conversation-to-pane binding is authoritative: focus can move after
    /// a turn starts, and the event still describes the pane that started it.
    /// A conversation an event names but no pane owns is not attributed to the
    /// focused pane — an empty id is the only case with nothing to resolve, and
    /// it falls back to the active pane. A sub-agent's own conversation resolves
    /// to the pane that spawned that child, so a nested child's events stay with
    /// the transcript that drew its parent row.
    pub fn pane_for_chat_event(&self, conversation_id: &str) -> Option<u64> {
        if conversation_id.is_empty() {
            return Some(self.active_pane_id);
        }
        self.pane_id_for_conversation(conversation_id)
            .or_else(|| self.pane_id_owning_sub_agent(conversation_id))
    }

    /// The pane whose live sub-agent set holds `child_id` as a spawned child.
    fn pane_id_owning_sub_agent(&self, child_id: &str) -> Option<u64> {
        self.pane_runtime.iter().find_map(|(pane_id, rt)| {
            if rt.sub_agents.contains_key(child_id) {
                Some(*pane_id)
            } else {
                None
            }
        })
    }

    /// Apply one live `chat:tool` event: a running call is held in the owning
    /// pane's in-flight map and overlaid on the transcript immediately, without
    /// re-reading the store; a finished/errored call clears its overlay entry,
    /// leaving the persisted terminal state to the next refresh.
    pub fn apply_tool_event(&mut self, call: &goble_desktop_service::ToolCallEvent) {
        let Some(pane_id) = self.pane_for_chat_event(&call.chat_id) else {
            return;
        };
        {
            let rt = self.pane_runtime.entry(pane_id).or_default();
            if call.status == ToolCallStatus::Running {
                rt.in_flight_since
                    .entry(call.id.clone())
                    .or_insert_with(std::time::Instant::now);
                rt.work_started_at
                    .get_or_insert_with(std::time::Instant::now);
                let renderable = tool_call_from_event(call);
                if is_background_task_call(&renderable) {
                    // A retry of a background call id replaces its old row so
                    // the rail never lists the same background task twice.
                    rt.task_history.retain(|task| task.id != call.id);
                }
                rt.in_flight_tools.insert(call.id.clone(), renderable);
                overlay_in_flight(&mut rt.messages, &rt.in_flight_tools);
            } else {
                rt.in_flight_tools.remove(&call.id);
                let elapsed = rt
                    .in_flight_since
                    .remove(&call.id)
                    .map(|started| started.elapsed());
                // Keep only the runs the DSH harness classifies as background
                // tasks (a detached shell/terminal/workflow started with
                // `run_in_background: true`, or a foreground shell promoted to
                // a background job on timeout). Foreground commands, timers,
                // lookups and plan calls are not background tasks.
                let renderable = tool_call_from_event(call);
                if is_background_task_call(&renderable) {
                    let description = work_call_description(&renderable);
                    rt.task_history.retain(|task| task.id != call.id);
                    rt.task_history.insert(
                        0,
                        BackgroundTaskRecord {
                            id: call.id.clone(),
                            description,
                            command: work_call_command(&renderable),
                            status: call.status,
                            output: call.result.clone().unwrap_or_default(),
                            elapsed,
                        },
                    );
                    rt.task_history.truncate(50);
                }
                overlay_in_flight(&mut rt.messages, &rt.in_flight_tools);
                // The finished call is no longer in the in-flight map, so
                // apply its terminal state to the row it belongs to directly:
                // a fast plan/tool update must not wait for the next store
                // re-read to show its final steps/status.
                overlay_terminal_call(&mut rt.messages, &renderable);
            }
        }
        // A finished write is the moment a document appears or changes, so
        // the artifact list is refreshed from that tool call immediately: the
        // next frame draws it without waiting for the store's turn re-read.
        if call.status != ToolCallStatus::Running {
            let workspace = self
                .pane_sessions
                .get(&pane_id)
                .map(|session| session.path.clone())
                .unwrap_or_default();
            // The live event names the tool call; the transcript row that owns
            // it names the turn. The record keeps that row so the end-of-turn
            // card attaches to the turn that wrote the document.
            let message_id = self.pane_runtime.get(&pane_id).and_then(|runtime| {
                runtime
                    .messages
                    .iter()
                    .find(|message| message.tool_calls.iter().any(|tool| tool.id == call.id))
                    .and_then(|message| message.id.clone())
            });
            self.record_artifact_write(
                &call.chat_id,
                &call.arguments,
                &workspace,
                message_id.as_deref(),
            );
            // A finished write is its own artifact gate: attach the recorded
            // document to its turn card now, without waiting for the next
            // turn-finish full artifact scan.
            if self.pane_conversation_id(pane_id).as_deref() == Some(call.chat_id.as_str()) {
                self.attach_turn_artifacts(pane_id, &call.chat_id);
            }
        }
        if pane_id == self.active_pane_id {
            self.sync_active_view();
        }
    }

    /// Apply one live `chat:command_proposed` event: hold the command the
    /// harness suspended on the owning pane, so the composer draws A5's
    /// approval card. The pane stays busy — the turn is suspended, not finished.
    pub fn apply_command_proposed(&mut self, event: &goble_desktop_service::CommandProposedEvent) {
        let Some(pane_id) = self.pane_for_chat_event(&event.chat_id) else {
            return;
        };
        let detail = event
            .candidates
            .first()
            .cloned()
            .unwrap_or_else(|| event.cwd.clone());
        {
            let rt = self.pane_runtime.entry(pane_id).or_default();
            rt.pending_command = Some(CommandProposalUi::new(
                event.id.clone(),
                event.candidates.clone(),
                crate::state::display_path(&event.cwd),
            ));
            rt.command_selection = Some(Rc::new(RefCell::new(0)));
            *rt.command_scroll.borrow_mut() = goble_ui::ScrollState::default();
            // The card opens on the first candidate, ready to run or edit.
            let first = event.candidates.first().cloned().unwrap_or_default();
            *rt.command_caret.borrow_mut() = first.chars().count();
            *rt.command_draft.borrow_mut() = first;
            *rt.command_editor_scroll.borrow_mut() = goble_ui::ScrollState::default();
            *rt.command_editing.borrow_mut() = false;
            *rt.command_follow_up.borrow_mut() = String::new();
            *rt.command_follow_up_caret.borrow_mut() = 0;
            *rt.command_follow_up_scroll.borrow_mut() = goble_ui::ScrollState::default();
            *rt.command_follow_up_focused.borrow_mut() = false;
            rt.agent_state = PaneAgentState::NeedsInput;
        }
        // The card takes the keyboard when it appears: Enter approves the
        // command until the user clicks the composer to queue a follow-up.
        if pane_id == self.active_pane_id {
            self.composer_focused = false;
        }
        self.raise_inbox(
            pane_id,
            event.chat_id.clone(),
            InboxKind::Approval,
            "Command needs approval",
            detail,
        );
    }

    /// Apply one live `chat:ask_user` event: hold the question on the pane, mark
    /// the agent as needing input, and raise the question in the global inbox.
    pub fn apply_ask_user(&mut self, chat_id: &str, question: &str, quick_replies: Vec<String>) {
        let Some(pane_id) = self.pane_for_chat_event(chat_id) else {
            return;
        };
        {
            let rt = self.pane_runtime.entry(pane_id).or_default();
            rt.pending_ask = Some(AskUserUi::new(question.to_string(), quick_replies));
            rt.agent_state = PaneAgentState::NeedsInput;
        }
        // The panel takes the keyboard when it appears: its digits pick an
        // answer and Enter submits it, until the user clicks the composer.
        if pane_id == self.active_pane_id {
            self.composer_focused = false;
        }
        self.raise_inbox(
            pane_id,
            chat_id.to_string(),
            InboxKind::Question,
            "Agent asked a question",
            question,
        );
    }

    /// Settle a terminal error reported by the harness (`chat:error`). The turn
    /// is over and failed; the message is the one the event carried.
    pub fn apply_turn_error(&mut self, chat_id: &str, message: &str) {
        let Some(pane_id) = self.pane_for_chat_event(chat_id) else {
            return;
        };
        if let Some(rt) = self.pane_runtime.get_mut(&pane_id) {
            rt.turn_error = Some(message.to_string());
        }
        self.finish_turn(pane_id, TurnOutcome::Failed(Some(message.to_string())));
    }

    /// Write an allow decision's scope into the policy it names. A `Once`
    /// decision changes nothing; `Conversation` remembers the program for this
    /// pane only; `Always` remembers it app-wide. A refusal never grants.
    pub fn apply_decision_scope(
        &mut self,
        pane_id: u64,
        outcome: &goble_ui::elements::DecisionOutcome,
    ) {
        use goble_ui::elements::DecisionScope;
        if !outcome.allows() || outcome.dismissed {
            return;
        }
        let program = goble_ui::elements::command_program(&outcome.command);
        if program.is_empty() {
            return;
        }
        match outcome.variant.scope {
            DecisionScope::Once => {}
            DecisionScope::Conversation => {
                let programs = self.pane_approval_allowlist.entry(pane_id).or_default();
                if !programs.iter().any(|known| known == &program) {
                    programs.push(program);
                }
            }
            DecisionScope::Always => {
                if !self
                    .approval_allowlist
                    .iter()
                    .any(|known| known == &program)
                {
                    self.approval_allowlist.push(program);
                }
            }
        }
    }

    /// Whether a proposal's command is already allowed by the pane's
    /// conversation policy or the app-wide one. Returns the command text the
    /// caller should approve, so the card is not raised for a granted program.
    pub fn allowlisted_command(&self, chat_id: &str, command: &str) -> Option<String> {
        let pane_id = self.pane_for_chat_event(chat_id)?;
        let program = goble_ui::elements::command_program(command);
        if program.is_empty() {
            return None;
        }
        let global = self
            .approval_allowlist
            .iter()
            .any(|known| known == &program);
        let conversation = self
            .pane_approval_allowlist
            .get(&pane_id)
            .is_some_and(|programs| programs.iter().any(|known| known == &program));
        (global || conversation).then(|| command.to_string())
    }

    /// Persist the app-wide allowlist after an `Always` decision. The state
    /// keeps the in-memory copy authoritative; the store survives restarts.
    pub fn persist_approval_allowlist(
        &self,
        desktop: Option<&goble_desktop_service::DesktopState>,
    ) {
        if let Some(desktop) = desktop {
            if let Err(error) = desktop.set_approval_allowlist(&self.approval_allowlist) {
                log::warn!("set_approval_allowlist failed: {error}");
            }
        }
    }

    /// Settle a command decision the user made: the resumed turn is running, so
    /// the pane goes back to Working and the card is gone. The busy flag is
    /// recorded before the proposal is cleared, so the pane derives the same
    /// state the live event path would (`clear_command_proposal`).
    pub fn resume_command_decision(&mut self, pane_id: u64, proposal_id: &str) {
        if let Some(rt) = self.pane_runtime.get_mut(&pane_id) {
            rt.busy = true;
        }
        self.clear_command_proposal(pane_id, proposal_id);
    }

    /// Settle a skipped question: the resumed turn is running, so the pane
    /// reports Working and the card is gone.
    pub fn skip_pending_ask(&mut self, pane_id: u64) {
        if let Some(rt) = self.pane_runtime.get_mut(&pane_id) {
            rt.pending_ask = None;
            rt.busy = true;
            rt.agent_state = PaneAgentState::Working;
        }
        let conversation_id = self.pane_conversation_id(pane_id).unwrap_or_default();
        self.settle_inbox_prompts(pane_id, &conversation_id, &[InboxKind::Question]);
    }

    /// Stop a pane's turn. Cancellation has no terminal turn event of its own,
    /// so the pane reports Idle directly; the suspended approval belongs to the
    /// turn that is no longer running and goes with it.
    pub fn stop_turn(&mut self, pane_id: u64) {
        if self.remote_backend().is_some() {
            self.send_remote_cancel(pane_id);
        }
        let rt = self.pane_runtime.entry(pane_id).or_default();
        rt.busy = false;
        rt.turn_started_at = None;
        rt.reset_command_edit();
        rt.agent_state = PaneAgentState::Idle;
        let ask_pending = rt.pending_ask.is_some();
        // The approval went with the proposal above; a question that is still
        // on the pane keeps its report until it is answered or skipped.
        let mut kinds = vec![InboxKind::Approval];
        if !ask_pending {
            kinds.push(InboxKind::Question);
        }
        let conversation_id = self.pane_conversation_id(pane_id).unwrap_or_default();
        self.settle_inbox_prompts(pane_id, &conversation_id, &kinds);
    }

    /// Clear `pane_id`'s pending command proposal, so the card disappears the
    /// moment a decision is submitted. A proposal id that no longer matches
    /// (a stale card) is left alone.
    pub fn clear_command_proposal(&mut self, pane_id: u64, proposal_id: &str) {
        let mut cleared = false;
        if let Some(rt) = self.pane_runtime.get_mut(&pane_id) {
            if rt.pending_command.as_ref().map(|p| p.id.as_str()) == Some(proposal_id) {
                rt.reset_command_edit();
                cleared = true;
                // The decision resumes the suspended turn; without a further
                // signal the pane is simply running its turn again.
                if rt.agent_state == PaneAgentState::NeedsInput {
                    rt.agent_state = if rt.busy {
                        PaneAgentState::Working
                    } else {
                        PaneAgentState::Unknown
                    };
                }
            }
        }
        if cleared {
            let conversation_id = self.pane_conversation_id(pane_id).unwrap_or_default();
            self.settle_inbox_prompts(pane_id, &conversation_id, &[InboxKind::Approval]);
        }
    }

    /// Mark `pane_id`'s turn as running and record the instant the app issued
    /// it, so the chrome can show elapsed time. The app observes this itself
    /// (it starts the turn); no wire event carries a turn start.
    pub fn begin_turn(&mut self, pane_id: u64) {
        let conversation_id = self.pane_conversation_id(pane_id).unwrap_or_default();
        let rt = self.pane_runtime.entry(pane_id).or_default();
        rt.busy = true;
        rt.turn_started_at = Some(std::time::Instant::now());
        rt.agent_state = PaneAgentState::Working;
        // The previous turn's failure belongs to that turn, not to this one.
        rt.turn_error = None;
        // Its thinking belongs to it too: the transcript block is live state,
        // and carried into this turn it would sit under the message the user
        // just sent. A child's rows stay — they are another conversation's.
        rt.reasoning.retain(|row| row.chat_id != conversation_id);
    }

    /// Settle a finished turn on `pane_id`: the pane stops showing busy, its
    /// observed start time is dropped (the turn is over), and the terminal
    /// verdict becomes [`PaneAgentState::Done`] or [`PaneAgentState::Errored`].
    /// A pending approval or question outlives the finished turn: the pane
    /// stays [`PaneAgentState::NeedsInput`], the card is left standing, and no
    /// terminal inbox item is raised over it. Called from the
    /// `chat:turn_finished` / `chat:error` paths.
    pub fn finish_turn(&mut self, pane_id: u64, outcome: TurnOutcome) {
        let conversation_id = self.pane_conversation_id(pane_id).unwrap_or_default();
        if matches!(outcome, TurnOutcome::Success) && !conversation_id.is_empty() {
            let visible = self.selected_id.as_deref() == Some(conversation_id.as_str())
                || self.pane_conversation_id(self.active_pane_id).as_deref()
                    == Some(conversation_id.as_str());
            if visible {
                self.read_conversations.insert(conversation_id.clone());
            } else {
                self.read_conversations.remove(&conversation_id);
            }
        }
        let still_pending;
        if let Some(rt) = self.pane_runtime.get_mut(&pane_id) {
            rt.busy = false;
            rt.turn_started_at = None;
            still_pending = rt.pending_command.is_some() || rt.pending_ask.is_some();
            if still_pending {
                rt.agent_state = PaneAgentState::NeedsInput;
            } else {
                rt.reset_command_edit();
                rt.agent_state = match &outcome {
                    TurnOutcome::Success => {
                        rt.turn_error = None;
                        PaneAgentState::Done
                    }
                    TurnOutcome::Failed(detail) => {
                        // `chat:error` already left the message here; a bare
                        // failed status that follows it keeps that message.
                        if let Some(detail) = detail {
                            rt.turn_error = Some(detail.clone());
                        }
                        PaneAgentState::Errored
                    }
                    TurnOutcome::Unknown => PaneAgentState::Unknown,
                };
            }
        } else {
            return;
        }
        if still_pending {
            return;
        }
        // Nothing on this pane is waiting on the user any more, so a prompt
        // report it raised earlier is stale: the dashboard would otherwise
        // keep the conversation under "Awaiting your input" for good.
        self.settle_inbox_prompts(
            pane_id,
            &conversation_id,
            &[InboxKind::Approval, InboxKind::Question],
        );
        match outcome {
            TurnOutcome::Success => self.raise_inbox(
                pane_id,
                conversation_id,
                InboxKind::Done,
                "Agent turn finished",
                "The turn completed.",
            ),
            TurnOutcome::Failed(detail) => self.raise_inbox(
                pane_id,
                conversation_id,
                InboxKind::Error,
                "Agent turn failed",
                detail.unwrap_or_else(|| "The turn ended in an error.".to_string()),
            ),
            TurnOutcome::Unknown => String::new(),
        };
    }

    /// The state stored for `pane_id`'s agent, or [`PaneAgentState::Unknown`]
    /// for a pane that has reported nothing.
    pub fn pane_agent_state(&self, pane_id: u64) -> PaneAgentState {
        self.pane_runtime
            .get(&pane_id)
            .map(|rt| rt.agent_state)
            .unwrap_or(PaneAgentState::Unknown)
    }

    /// Refresh the state of every pane whose terminal is running a TUI agent.
    /// The registry's mode and its running-command flag are the signal: a
    /// command under way is [`PaneAgentState::Working`], a prompt is
    /// [`PaneAgentState::Idle`]. A shell pane is left untouched — it has no
    /// agent state to report.
    pub fn refresh_tui_agent_states(&mut self) {
        let terminal = self.terminal.borrow();
        for (pane_id, rt) in self.pane_runtime.iter_mut() {
            if let Some(state) = tui_agent_state(
                &terminal.mode(*pane_id),
                terminal.running_a_command(*pane_id),
            ) {
                rt.agent_state = state;
            }
        }
    }

    /// Fold one provider-reported token count for a model call into the
    /// conversation's running total. The conversation is the event's `chat_id`,
    /// so a pane that shows a different conversation than the active one still
    /// totals the right turn.
    pub fn apply_token_usage(&mut self, payload: &TokenUsagePayload) {
        crate::state::fold_token_usage(
            self.conversation_usage
                .entry(payload.chat_id.clone())
                .or_default(),
            &payload.usage,
        );
        // One reported model call: keep the latest beside the running total so
        // the usage dialog can show "this call" honestly, and count the calls
        // the provider actually accounted.
        self.conversation_last_usage.insert(
            payload.chat_id.clone(),
            goble_ui::TokenUsage {
                input: payload.usage.input,
                cached: payload.usage.cached,
                output: payload.usage.output,
            },
        );
        // The latest prompt size is also the context occupancy the ring shows;
        // it updates even for hosts that never report a composition breakdown.
        self.conversation_context_input
            .insert(payload.chat_id.clone(), payload.usage.input);
        *self
            .conversation_usage_calls
            .entry(payload.chat_id.clone())
            .or_default() += 1;
    }

    /// Fold one `chat:context` event: the latest call's request composition
    /// and (when present) its prompt size. The ring and popover read this so a
    /// live turn updates both as usage changes.
    pub fn apply_context_usage(&mut self, payload: &crate::state::ContextUsagePayload) {
        self.conversation_context_input
            .insert(payload.chat_id.clone(), payload.context.input);
        if let Some(breakdown) = payload.context.breakdown {
            self.conversation_context_breakdown
                .insert(payload.chat_id.clone(), breakdown);
        }
    }

    /// Seed a conversation's persisted context reading on restore, unless a
    /// live event has already supplied one.
    pub fn seed_conversation_context(
        &mut self,
        conversation_id: &str,
        context: Option<goble_desktop_service::ContextUsageEvent>,
    ) {
        let Some(context) = context else {
            return;
        };
        self.conversation_context_input
            .entry(conversation_id.to_string())
            .or_insert(context.input);
        if let Some(breakdown) = context.breakdown {
            self.conversation_context_breakdown
                .entry(conversation_id.to_string())
                .or_insert(breakdown);
        }
    }

    /// Seed a conversation's token total from the store: what its model calls
    /// reported before this app run, which is what a restored conversation shows
    /// in its footer. A conversation that already holds counts from live
    /// `chat:usage` events keeps them — the store's figure is that same spend,
    /// so seeding on top of the running total would count it twice.
    pub fn seed_conversation_usage(
        &mut self,
        conversation_id: &str,
        usage: Option<goble_ui::TokenUsage>,
    ) {
        if self.conversation_usage.contains_key(conversation_id) {
            return;
        }
        if let Some(usage) = usage {
            self.conversation_usage
                .insert(conversation_id.to_string(), usage);
        }
    }

    /// Apply one live `chat:reasoning` event: fold it into the owning pane's
    /// reasoning rows and overlay them on the transcript immediately, so the
    /// model's thinking appears as it streams instead of only after the store
    /// re-read that `chat:updated` triggers.
    pub fn apply_reasoning_event(&mut self, event: &goble_desktop_service::ReasoningEvent) {
        let Some(pane_id) = self.pane_for_chat_event(&event.chat_id) else {
            return;
        };
        let conversation_id = self.pane_conversation_id(pane_id).unwrap_or_default();
        {
            let rt = self.pane_runtime.entry(pane_id).or_default();
            rt.apply_reasoning(event);
            overlay_reasoning(&mut rt.messages, &conversation_id, &rt.reasoning);
        }
        if pane_id == self.active_pane_id {
            self.sync_active_view();
        }
    }

    /// Apply one live `chat:subagent_spawned` event: open the child's record on
    /// the pane that owns the parent conversation, so its row appears in the
    /// parent transcript at once.
    pub fn apply_subagent_spawned(&mut self, event: &goble_desktop_service::SubAgentSpawnedEvent) {
        let Some(pane_id) = self.pane_for_chat_event(&event.chat_id) else {
            return;
        };
        self.pane_runtime
            .entry(pane_id)
            .or_default()
            .start_dock_clock();
        self.pane_runtime
            .entry(pane_id)
            .or_default()
            .apply_subagent_spawned(event);
    }

    /// Apply one live `chat:subagent_progress` event: the child's status,
    /// activity label, counters and ticking elapsed time, which the parent's row
    /// draws from. The child's own conversation is not overlaid on the parent.
    pub fn apply_subagent_progress(
        &mut self,
        event: &goble_desktop_service::SubAgentProgressEvent,
    ) {
        let Some(pane_id) = self.pane_for_chat_event(&event.chat_id) else {
            return;
        };
        self.pane_runtime
            .entry(pane_id)
            .or_default()
            .apply_subagent_progress(event);
    }

    /// Apply one live `chat:subagent_finished` event: the child's terminal
    /// status, its outcome and the time it took.
    ///
    /// A failure raises an inbox item with the error; a **background** child's
    /// success raises one too, because nothing else tells the user it finished —
    /// a foreground child's answer is already the spawn call's result in the
    /// parent transcript. The background flag comes from the live record, so a
    /// child whose spawn this app never saw raises nothing.
    pub fn apply_subagent_finished(
        &mut self,
        event: &goble_desktop_service::SubAgentFinishedEvent,
    ) {
        let Some(pane_id) = self.pane_for_chat_event(&event.chat_id) else {
            return;
        };
        self.pane_runtime
            .entry(pane_id)
            .or_default()
            .apply_subagent_finished(event);
        let record = self
            .pane_runtime
            .get(&pane_id)
            .and_then(|rt| rt.sub_agents.get(&event.subagent_id))
            .cloned();
        if event.status == "failed" {
            let detail = event.error.clone().unwrap_or_else(|| event.status.clone());
            self.raise_inbox(
                pane_id,
                event.chat_id.clone(),
                InboxKind::Agent,
                "Sub-agent failed",
                detail,
            );
        } else if event.status == "completed"
            && record.as_ref().is_some_and(|record| record.row.background)
        {
            let description = record
                .as_ref()
                .map(|record| record.row.description.as_str())
                .unwrap_or_default();
            self.raise_inbox(
                pane_id,
                event.chat_id.clone(),
                InboxKind::Task,
                "Sub-agent finished",
                background_task_detail(description, event.output.as_deref()),
            );
        }
    }

    /// The live sub-agent rows for `pane_id`, keyed by the id of the parent tool
    /// call that spawned each child — the key the transcript's rows look them
    /// up by. Empty for a pane that has spawned nothing.
    pub fn sub_agent_rows(&self, pane_id: u64) -> HashMap<String, SubAgentRow> {
        let Some(rt) = self.pane_runtime.get(&pane_id) else {
            return HashMap::new();
        };
        rt.sub_agents
            .values()
            .map(|record| (record.parent_call_id.clone(), record.row.clone()))
            .collect()
    }

    /// The rows the pane's sub-agent strip lists, sorted by the child they
    /// belong to so the strip's order is stable frame to frame.
    ///
    /// Only a child that is still running is listed, including a background one
    /// that outlives the turn that spawned it. A child that ended leaves the
    /// strip at once: its answer is the spawn call's row in the parent
    /// transcript and its own entry in the block list, so keeping it above the
    /// transcript would report finished work as in flight — and would bring it
    /// back on every later turn, which never spawned it.
    pub fn pane_sub_agents(&self, pane_id: u64) -> Vec<SubAgentRow> {
        let Some(rt) = self.pane_runtime.get(&pane_id) else {
            return Vec::new();
        };
        let mut rows: Vec<SubAgentRow> = rt
            .sub_agents
            .values()
            .filter(|record| record.row.is_running())
            .map(|record| record.row.clone())
            .collect();
        rows.sort_by(|a, b| a.child_id.cmp(&b.child_id));
        rows
    }

    /// Mark `pane_id`'s child `child_id` cancelled, from the strip's stop
    /// control. The app cancels the child's own turn on the service; the row
    /// reads the cancellation at once rather than waiting for the child's
    /// finish event, and the pane's own turn — the one waiting on this child —
    /// is left running. The row reaches the strip through the per-frame
    /// snapshot, so no store re-read is needed.
    pub fn cancel_sub_agent(&mut self, pane_id: u64, child_id: &str) {
        // A side-tab card names the reserved side pane, which owns no runtime;
        // resolve the pane that actually spawned the child, so Stop works from
        // the tab exactly as it does from the parent transcript.
        let owner = if self
            .pane_runtime
            .get(&pane_id)
            .is_some_and(|rt| rt.sub_agents.contains_key(child_id))
        {
            pane_id
        } else {
            match self.pane_id_owning_sub_agent(child_id) {
                Some(owner) => owner,
                None => return,
            }
        };
        let Some(record) = self
            .pane_runtime
            .get_mut(&owner)
            .and_then(|rt| rt.sub_agents.get_mut(child_id))
        else {
            return;
        };
        record.row.status = SubAgentRowStatus::Cancelled;
        record.row.activity.clear();
    }

    /// Open a spawned child's own conversation in the SIDE PANEL's Subagent
    /// tab: the panel is brought forward, the child's card is read from the
    /// store under its own id, and the tab is selected. The pane the child was
    /// spawned from is resolved from the live records, so a child opened from
    /// the Overview, the parent transcript or the running summary all land on
    /// the same tab.
    pub fn open_side_sub_agent(&mut self, child_id: &str, desktop: Option<&DesktopState>) {
        let owner = self
            .pane_id_owning_sub_agent(child_id)
            .unwrap_or(self.active_pane_id);
        let row = self.live_sub_agent_row(owner, child_id);
        let mut view = SubAgentChildView {
            child_id: child_id.to_string(),
            row,
            messages: Vec::new().into(),
            returned_to: self.pane_view(owner),
            parse_cache: MessageParseCache::default(),
            draft: Rc::new(RefCell::new(String::new())),
            caret: Rc::new(RefCell::new(0)),
            selection_anchor: Rc::new(RefCell::new(None)),
        };
        if let Some(desktop) = desktop {
            let row = view.row.clone();
            view.refresh(row, desktop);
        }
        self.side_sub_agent_view = Some(view);
        self.add_side_tab(SideTabKind::SubAgent);
        self.right_sidebar_open = true;
        self.start_side_panel_animation();
    }

    /// Leave the side panel's Subagent tab: clear the mounted child view and
    /// close the tab, selecting its neighbour. The parent transcript is left
    /// exactly where it was.
    pub fn close_side_sub_agent(&mut self) {
        self.side_sub_agent_view = None;
        if let Some(index) = self
            .side_tabs
            .iter()
            .position(|tab| *tab == SideTabKind::SubAgent)
        {
            self.close_side_tab(index);
        }
    }

    /// Re-read the side panel's mounted child from the store and refresh its
    /// live row, so a child that keeps writing or changes status is current
    /// while its tab is open.
    pub fn refresh_side_sub_agent_view(&mut self, desktop: &DesktopState) {
        let Some(child_id) = self
            .side_sub_agent_view
            .as_ref()
            .map(|view| view.child_id.clone())
        else {
            return;
        };
        let owner = self
            .pane_id_owning_sub_agent(&child_id)
            .unwrap_or(self.active_pane_id);
        let row = self.live_sub_agent_row(owner, &child_id);
        if let Some(view) = self.side_sub_agent_view.as_mut() {
            view.refresh(row, desktop);
        }
    }

    /// Stop the in-flight task `call_id` in `pane_id`, from the running-work
    /// popover's Stop.
    ///
    /// A tool call has no cancellation of its own: the harness cancels the
    /// turn that owns it (`cancel_chat_turn`, which the action also issues), and
    /// that cancellation reaches the turn's tools and the children it spawned.
    /// The pane's in-flight set is therefore cleared in one move, and a running
    /// child the turn spawned is marked cancelled at once rather than waiting
    /// for its finish event; the pane's turn settles to idle in the same frame,
    /// so the summary the next frame counts is what is actually left running.
    ///
    /// Stopping one task in a turn with siblings therefore ends those siblings
    /// too — that is the harness's cancellation, stated here rather than
    /// pretending the row stopped alone. A subagent's own Stop is the other
    /// path ([`Self::cancel_sub_agent`]): it cancels only that child's turn.
    pub fn stop_task(&mut self, pane_id: u64, call_id: &str) {
        let Some(rt) = self.pane_runtime.get_mut(&pane_id) else {
            return;
        };
        if !rt.in_flight_tools.contains_key(call_id) {
            return;
        }
        rt.in_flight_tools.clear();
        rt.in_flight_since.clear();
        overlay_in_flight(&mut rt.messages, &rt.in_flight_tools);
        for record in rt.sub_agents.values_mut() {
            if record.row.is_running() {
                record.row.status = SubAgentRowStatus::Cancelled;
                record.row.activity.clear();
            }
        }
        self.stop_turn(pane_id);
        self.agent_busy = false;
    }

    /// How many of `pane_id`'s spawned sub-agent children are still running. A
    /// child that completed, failed or was cancelled has ended and is not
    /// counted, so the pane's still-running line names only live work.
    pub fn running_sub_agent_count(&self, pane_id: u64) -> usize {
        self.pane_runtime
            .get(&pane_id)
            .map(|rt| {
                rt.sub_agents
                    .values()
                    .filter(|record| record.row.is_running())
                    .count()
            })
            .unwrap_or(0)
    }

    /// Record one worker agent execution as running, from `agent:started`. The
    /// start time is the service's own, carried on the event; a run already
    /// tracked is refreshed rather than duplicated.
    pub fn apply_agent_started(
        &mut self,
        worker_id: &str,
        trace_id: &str,
        agent_id: &str,
        started_at: &str,
    ) {
        self.live_executions.insert(
            trace_id.to_string(),
            LiveExecution {
                trace_id: trace_id.to_string(),
                agent_id: agent_id.to_string(),
                worker_id: worker_id.to_string(),
                status: "running".to_string(),
                started_at: started_at.to_string(),
                runtime_state: None,
                last_activity: None,
            },
        );
    }

    /// Mark one worker agent execution finished (from `agent:finished`): it is
    /// no longer in flight, so it leaves the live set. Its terminal record is
    /// still re-read from the service by `executions:updated`.
    pub fn apply_agent_finished(&mut self, trace_id: &str) {
        self.live_executions.remove(trace_id);
    }

    /// Record a running execution's agent runtime state, from
    /// `agent:state_update`.
    pub fn apply_agent_state_update(&mut self, trace_id: &str, state: serde_json::Value) {
        if let Some(execution) = self.live_executions.get_mut(trace_id) {
            execution.runtime_state = Some(state);
        }
    }

    /// Record the last tool result a running execution reported, from
    /// `agent:tool_result`.
    pub fn apply_agent_tool_result(
        &mut self,
        trace_id: &str,
        step_id: &str,
        name: &str,
        result: &str,
    ) {
        if let Some(execution) = self.live_executions.get_mut(trace_id) {
            execution.last_activity = Some(format!("{name} {step_id}: {result}"));
        }
    }

    /// Record the last log line a running execution reported, from `agent:log`.
    /// The logs page has its own store; this is the live chrome's view of it.
    pub fn apply_agent_log(&mut self, trace_id: &str, level: &str, message: &str) {
        if let Some(execution) = self.live_executions.get_mut(trace_id) {
            execution.last_activity = Some(format!("{level}: {message}"));
        }
    }

    /// The one answer to "what work is in flight right now": every worker agent
    /// execution the app has seen start and not yet seen finish, the active
    /// pane's in-flight tool calls, its running sub-agent children and busy
    /// flag, and whether that pane is waiting on an approval or a question.
    ///
    /// The pane's work is the same set its header chip lists: the harness's
    /// hidden lookups are left out, and a spawn call whose child is running is
    /// counted as that child rather than as both.
    pub fn live_work(&self) -> LiveWork {
        let pane_id = self.active_pane_id;
        let runtime = self.pane_runtime.get(&pane_id);
        let mut executions: Vec<LiveExecution> = self.live_executions.values().cloned().collect();
        executions.sort_by(|a, b| a.trace_id.cmp(&b.trace_id));
        let children: Vec<&SubAgentRecord> = runtime
            .map(|rt| {
                rt.sub_agents
                    .values()
                    .filter(|r| r.row.is_running())
                    .collect()
            })
            .unwrap_or_default();
        let mut tool_calls: Vec<ToolCall> = runtime
            .map(|rt| {
                rt.in_flight_tools
                    .values()
                    .filter(|call| !is_hidden_tool(&call.name))
                    .filter(|call| !children.iter().any(|child| child.parent_call_id == call.id))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        tool_calls.sort_by(|a, b| a.id.cmp(&b.id));
        LiveWork {
            executions,
            tool_calls,
            running_sub_agents: children.len(),
            turn_busy: runtime.map(|rt| rt.busy).unwrap_or(false),
            pending_approval: runtime
                .and_then(|rt| rt.pending_command.as_ref().map(|p| p.id.clone())),
            pending_question: runtime
                .and_then(|rt| rt.pending_ask.as_ref().map(|a| a.question.clone())),
            turn_started_at: runtime.and_then(|rt| rt.turn_started_at),
        }
    }

    /// The questions the side-panel Agent conversation has asked, newest last.
    ///
    /// The Side Question tab is a real conversation of its own, so its
    /// questions are the user rows of that conversation's transcript — the same
    /// rows the tab draws. The Overview's live "Side Questions" section lists
    /// them; the newest one is the question the tab has open, and only that one
    /// carries the active marker. A side conversation with no user row yet has
    /// no questions, which is the section's honest empty state.
    pub fn side_questions(&self) -> Vec<SideQuestion> {
        let Some(runtime) = self.pane_runtime.get(&SIDE_AGENT_PANE_ID) else {
            return Vec::new();
        };
        let mut titles: Vec<String> = runtime
            .messages
            .iter()
            .filter(|message| message.role == ChatRole::User)
            .map(side_question_title)
            .filter(|title| !title.is_empty())
            .collect();
        if titles.is_empty() {
            return Vec::new();
        }
        let last = titles.len() - 1;
        titles
            .drain(..)
            .enumerate()
            .map(|(index, title)| SideQuestion {
                title,
                active: index == last,
                origin: self.side_question_origin.clone(),
            })
            .collect()
    }

    /// Capture where the open Side Question started: the main conversation's
    /// latest user turn. The first side send calls this before it binds the
    /// side conversation, so the side question owns the main turn's id and
    /// text from then on.
    ///
    /// Returns whether an origin was captured. A side question that already has
    /// one keeps it: later sends in the same side conversation still started
    /// from the same main turn.
    pub fn capture_side_question_origin(&mut self) -> bool {
        if self.side_question_origin.is_some() {
            return false;
        }
        let pane_id = self.active_pane_id;
        if pane_id == SIDE_AGENT_PANE_ID {
            return false;
        }
        let Some(conversation_id) = self.pane_chat_id(pane_id) else {
            return false;
        };
        let Some(runtime) = self.pane_runtime.get(&pane_id) else {
            return false;
        };
        // The turn that was open when the side panel asked: its latest user
        // message, or the latest row when the conversation has no user turn
        // yet (a just-opened thread still has an origin to name).
        let message = runtime
            .messages
            .iter()
            .rev()
            .find(|message| message.role == ChatRole::User)
            .or_else(|| runtime.messages.last());
        let Some(message) = message else {
            return false;
        };
        let Some(message_id) = message.id.clone().filter(|id| !id.is_empty()) else {
            return false;
        };
        let text = fragment_plain_text(&message.fragments);
        if text.trim().is_empty() {
            return false;
        }
        self.side_question_origin = Some(SideQuestionOrigin {
            conversation_id,
            message_id,
            text: origin_preview(&text),
        });
        true
    }

    /// Bind the side-panel Agent tab to a new Side Question conversation owned
    /// by `origin_chat_id`.
    ///
    /// The side question is a real chat (its own id and messages) deliberately
    /// created with `side_question_of` set, so the sidebar and spotlight leave
    /// it out. Its id is recorded in the origin conversation's side-panel state
    /// at once, so a switch away and back (or a restart) restores it.
    pub fn bind_side_question_conversation(&mut self, desktop: Option<&DesktopState>) {
        let Some(desktop) = desktop else {
            return;
        };
        let origin = self
            .side_question_origin
            .as_ref()
            .map(|origin| origin.conversation_id.clone())
            .filter(|id| !id.is_empty())
            .or_else(|| self.pane_chat_id(self.active_pane_id))
            .filter(|id| !id.is_empty());
        let Some(origin) = origin else {
            return;
        };
        let conversation_id = match desktop.create_side_question_chat(&origin, SIDE_AGENT_TITLE) {
            Ok(id) => id,
            Err(error) => {
                log::warn!("create_side_question_chat failed: {error}");
                return;
            }
        };
        if let Some(session) = self.pane_sessions.get_mut(&SIDE_AGENT_PANE_ID) {
            session.conversation_id = conversation_id.clone();
        } else {
            self.pane_sessions
                .entry(SIDE_AGENT_PANE_ID)
                .or_default()
                .conversation_id = conversation_id.clone();
        }
        self.clear_pane_transcript_selection(SIDE_AGENT_PANE_ID);
        if let Some(panel) = self.side_panel_by_chat.get_mut(&origin) {
            panel.side_chat_id = Some(conversation_id);
            panel.side_origin = self.side_question_origin.clone();
        }
        // Save the binding immediately: the first send is exactly when the
        // side question must survive a panel close or an app restart.
        if self.selected_id.as_deref() == Some(origin.as_str()) {
            self.persist_current_side_panel(desktop);
        }
    }

    /// Give a just-bound Side Question the main conversation's recent turns as
    /// a hidden `context` row, once.
    ///
    /// The row is the first thing in the side chat, so the model reads the
    /// main thread as system context ahead of the question. It is not drawn:
    /// [`crate::state::MessageParseCache`] skips `context` rows, while the
    /// harness's history includes them as a system message. Main messages are
    /// selected newest first until [`SIDE_QUESTION_CONTEXT_BUDGET`] is spent;
    /// the main conversation itself is only read.
    pub fn ensure_side_question_context(&mut self, desktop: &DesktopState) -> bool {
        let Some(side_id) = self
            .pane_chat_id(SIDE_AGENT_PANE_ID)
            .filter(|id| !id.is_empty())
        else {
            return false;
        };
        let existing = desktop.list_chat_messages(&side_id).unwrap_or_default();
        if existing.iter().any(|row| row.role == "context") {
            return false;
        }
        let origin = self
            .side_question_origin
            .as_ref()
            .map(|origin| origin.conversation_id.clone())
            .filter(|id| !id.is_empty())
            .or_else(|| self.pane_chat_id(self.active_pane_id))
            .filter(|id| !id.is_empty());
        let Some(origin) = origin else {
            return false;
        };
        let main = desktop.list_chat_messages(&origin).unwrap_or_default();
        let context = side_question_context(&main, SIDE_QUESTION_CONTEXT_BUDGET);
        if context.trim().is_empty() {
            return false;
        }
        if desktop
            .add_chat_message(&side_id, "context", &context)
            .is_err()
        {
            return false;
        }
        true
    }

    /// Show the main turn the open Side Question started from: switch to that
    /// conversation and ask its transcript to bring the origin row into view.
    ///
    /// The origin's page is loaded when it is older than the conversation's
    /// latest page, so Show reveals a real row instead of an id that is not
    /// mounted. Returns whether a reveal was requested.
    pub fn show_side_question_origin(&mut self, desktop: Option<&DesktopState>) -> bool {
        let Some(origin) = self.side_question_origin.clone() else {
            return false;
        };
        if origin.conversation_id.is_empty() || origin.message_id.is_empty() {
            return false;
        }
        self.open_conversation_tab(origin.conversation_id.clone(), desktop);
        let pane_id = self.active_pane_id;
        // Page back until the origin row is loaded. The loop is bounded: a
        // large history costs one page per round, never an unbounded read.
        if let Some(desktop) = desktop {
            let mut rounds = 0;
            while !self.pane_runtime.get(&pane_id).is_some_and(|runtime| {
                runtime
                    .messages
                    .iter()
                    .any(|message| message.id.as_deref() == Some(origin.message_id.as_str()))
            }) && rounds < 64
            {
                if !self.load_older_chat_page(pane_id, desktop) {
                    break;
                }
                rounds += 1;
            }
        }
        let mounted = self.pane_runtime.get(&pane_id).is_some_and(|runtime| {
            runtime
                .messages
                .iter()
                .any(|message| message.id.as_deref() == Some(origin.message_id.as_str()))
        });
        if !mounted {
            return false;
        }
        // The origin is a user row, so it is a completed turn's key: a page
        // loaded with older turns folds them by default. Unfold it so the row
        // the reader asked for is actually mounted and can be scrolled to.
        self.turn_fold.borrow_mut().remove(&origin.message_id);
        self.reveal_request = Some(PaneMessageReveal {
            pane_id,
            reveal: goble_ui::MessageReveal::new(origin.message_id),
        });
        true
    }

    /// Queue the open Side Question into the MAIN conversation's composer: the
    /// text the user asked there, and a short title/continuation for the blue
    /// chip. The chip is keyed by the main conversation, never written into a
    /// draft, so switching conversations cannot carry it along.
    ///
    /// Returns whether a chip was queued.
    pub fn insert_side_question_into_main(&mut self) -> bool {
        let Some(runtime) = self.pane_runtime.get(&SIDE_AGENT_PANE_ID) else {
            return false;
        };
        let user_texts: Vec<String> = runtime
            .messages
            .iter()
            .filter(|message| message.role == ChatRole::User)
            .map(|message| fragment_plain_text(&message.fragments))
            .map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty())
            .collect();
        let Some(first) = user_texts.first().cloned() else {
            return false;
        };
        // The chip belongs to the MAIN composer the user is looking at. In
        // normal use that is also the origin conversation; the stored origin
        // is the fallback when the pane has no binding of its own.
        let target = self
            .pane_chat_id(self.active_pane_id)
            .filter(|id| !id.is_empty())
            .or_else(|| {
                self.side_question_origin
                    .as_ref()
                    .map(|origin| origin.conversation_id.clone())
                    .filter(|id| !id.is_empty())
            })
            .unwrap_or_default();
        if target.is_empty() {
            return false;
        }
        let title = insert_title(&first);
        let detail = if user_texts.len() > 1 {
            insert_detail(&user_texts[1])
        } else {
            runtime
                .messages
                .iter()
                .rev()
                .find(|message| message.role == ChatRole::Assistant)
                .map(|message| fragment_plain_text(&message.fragments))
                .map(|text| insert_detail(&text))
                .filter(|text| !text.is_empty())
                .unwrap_or_else(|| "Side question".to_string())
        };
        self.side_inserts.insert(
            target.clone(),
            SideInsert {
                conversation_id: target,
                title,
                detail,
                prompt: user_texts.join("\n\n"),
            },
        );
        true
    }

    /// Dismiss the queued Side Question chip in the MAIN conversation.
    pub fn dismiss_side_insert(&mut self) -> bool {
        let Some(conversation_id) = self.pane_chat_id(self.active_pane_id) else {
            return false;
        };
        self.side_inserts.remove(&conversation_id).is_some()
    }

    /// Take the queued Side Question chip for `pane_id`, if that pane's
    /// conversation has one. The returned text is what the next send prepends:
    /// the side question's words, then the draft the user typed after them.
    pub fn take_side_insert_for_send(&mut self, pane_id: u64, draft: &str) -> Option<String> {
        let conversation_id = self.pane_chat_id(pane_id)?;
        let insert = self.side_inserts.remove(&conversation_id)?;
        let draft = draft.trim();
        Some(if draft.is_empty() {
            insert.prompt
        } else {
            format!("{}\n\n{draft}", insert.prompt)
        })
    }

    /// Continue a Side Question as a normal conversation.
    ///
    /// The side conversation's transcript is copied into a new ordinary
    /// conversation (the same message-copy path the transcript's Fork uses),
    /// that conversation opens in a main-panel tab, and the Side Question tab
    /// closes. The side pane is then reset to a fresh question, so reopening it
    /// does not show the transcript that just moved out. Returns the new
    /// conversation's id, or `None` when there is no side conversation to
    /// continue or no store to create it in.
    pub fn continue_side_question(&mut self, desktop: Option<&DesktopState>) -> Option<String> {
        let desktop = desktop?;
        let source = self.pane_conversation_id(SIDE_AGENT_PANE_ID)?;
        if self.side_questions().is_empty() {
            return None;
        }
        let continued = self.fork_conversation(&source, Some(desktop))?;
        // The fork is a new normal chat, so the sidebar and the main panel both
        // have to see it before it is opened.
        self.refresh_conversations(desktop);
        // Close the side question on its ORIGIN conversation before opening
        // the continued one: once the panel has swapped to the new tab it no
        // longer describes the origin, and the origin would otherwise restore
        // the question it just moved on the next switch back.
        self.close_side_question_tab();
        self.reset_side_question();
        self.persist_current_side_panel(desktop);
        self.open_conversation_tab(continued.clone(), Some(desktop));
        Some(continued)
    }

    /// Delete the Side Question's conversation and its tab.
    ///
    /// The store row and its messages are removed when a desktop is present;
    /// the side pane's session, runtime and transcript are cleared either way,
    /// and the Agent tab closes (the panel falls back to its previous tab, or
    /// Overview when it had no other tab). Returns whether the conversation
    /// was deleted; a store failure leaves the side question in place rather
    /// than claiming a delete that did not happen.
    pub fn delete_side_question(&mut self, desktop: Option<&DesktopState>) -> bool {
        let source = self
            .pane_conversation_id(SIDE_AGENT_PANE_ID)
            .filter(|id| !id.is_empty());
        if let (Some(desktop), Some(id)) = (desktop, source.as_deref()) {
            let _ = desktop.cancel_chat_turn(id);
            if let Err(e) = desktop.delete_chat(id) {
                log::warn!("delete_side_question: delete_chat failed: {e}");
                return false;
            }
        }
        if let Some(id) = source.as_deref() {
            self.conversations.retain(|entry| entry.id != id);
            self.agent_cards.remove(id);
            if self.selected_id.as_deref() == Some(id) {
                self.selected_id = None;
            }
        }
        self.close_side_question_tab();
        self.reset_side_question();
        if let Some(desktop) = desktop {
            self.persist_current_side_panel(desktop);
        }
        self.refresh_space_labels();
        true
    }

    /// Close the Side Question's tab when it is open, selecting its neighbour
    /// the way every other tab close does. The panel keeps Overview as its
    /// fallback when the Agent tab was the only one.
    fn close_side_question_tab(&mut self) {
        if let Some(index) = self
            .side_tabs
            .iter()
            .position(|tab| *tab == SideTabKind::Agent)
        {
            self.close_side_tab(index);
        }
    }

    /// Forget the side pane's conversation binding and transcript so the next
    /// Side Question starts clean. The old conversation is left in the store
    /// when it was continued (the new chat owns the copy).
    fn reset_side_question(&mut self) {
        if let Some(session) = self.pane_sessions.get_mut(&SIDE_AGENT_PANE_ID) {
            session.conversation_id.clear();
            session.draft.clear();
        }
        self.pane_runtime.remove(&SIDE_AGENT_PANE_ID);
        self.clear_pane_transcript_selection(SIDE_AGENT_PANE_ID);
        self.side_composer_focused = false;
        self.side_question_origin = None;
        // The conversation whose panel owned the side question forgets it too:
        // a later switch back must not restore the conversation that Continue
        // moved or Delete removed.
        if let Some(conversation_id) = self.selected_id.clone() {
            if let Some(state) = self.side_panel_by_chat.get_mut(&conversation_id) {
                state.side_chat_id = None;
                state.side_draft.clear();
                state.side_origin = None;
            }
        }
    }

    /// The background work `pane_id` alone can be charged with, one row per
    /// item: the tool calls its turn started and has not seen finish, and the
    /// sub-agent children it spawned that are still running. Empty for a pane
    /// with nothing in flight, which is the pane header's chip inert state.
    ///
    /// The app-wide work is deliberately absent. [`UiState::live_executions`]
    /// is keyed by trace id and carries no pane, and the scheduled tasks and
    /// workflows are registered globally, so none of them can be attributed to
    /// the pane a chip sits in — they stay on the app-level cue.
    ///
    /// A call is named by the row its family gives it (`Run cargo test`), never
    /// by its tool's own name, and the harness's hidden lookups are left out —
    /// the same phrasing and filter the footer uses. A spawn call whose child is
    /// still running is that child's entry, not a second one.
    pub fn pane_live_work(&self, pane_id: u64) -> Vec<PaneWorkItem> {
        let Some(rt) = self.pane_runtime.get(&pane_id) else {
            return Vec::new();
        };
        // The two sources are hash maps, so they are sorted to keep the count
        // and the tooltip's lines stable frame to frame.
        let mut calls: Vec<&ToolCall> = rt.in_flight_tools.values().collect();
        calls.sort_by(|a, b| a.id.cmp(&b.id));
        let mut children: Vec<&SubAgentRecord> = rt.sub_agents.values().collect();
        children.sort_by(|a, b| a.row.child_id.cmp(&b.row.child_id));
        // The calls a running child already accounts for, read before the
        // children are consumed below.
        let spawned_by_running: HashSet<&str> = children
            .iter()
            .filter(|record| record.row.is_running())
            .map(|record| record.parent_call_id.as_str())
            .collect();
        calls
            .into_iter()
            .filter(|call| !is_hidden_tool(&call.name))
            .filter(|call| !spawned_by_running.contains(call.id.as_str()))
            .map(|call| PaneWorkItem {
                kind: PaneWorkKind::Task,
                description: work_call_description(call),
            })
            .chain(
                children
                    .into_iter()
                    .filter(|record| record.row.is_running())
                    .map(|record| PaneWorkItem {
                        kind: PaneWorkKind::SubAgent,
                        description: format!(
                            "{} · {}",
                            record.row.subagent_type, record.row.description
                        ),
                    }),
            )
            .collect()
    }

    /// Every background task `pane_id` has run or is running, one row per
    /// call: the live in-flight tasks first, then the finished runs newest
    /// first. The terminal rail and the Background Task Output tab both read
    /// this one list, so a completed run keeps its row, status, output and
    /// measured time after it leaves the in-flight map.
    ///
    /// A spawn call whose child this pane records is the child's row, not a
    /// task of its own — the same rule the pane's work chip applies — and the
    /// harness's hidden lookups never appear.
    pub fn pane_background_tasks(&self, pane_id: u64) -> Vec<BackgroundTaskRecord> {
        let Some(rt) = self.pane_runtime.get(&pane_id) else {
            return Vec::new();
        };
        let spawn_calls: HashSet<&str> = rt
            .sub_agents
            .values()
            .map(|record| record.parent_call_id.as_str())
            .collect();
        let now = std::time::Instant::now();
        let mut calls: Vec<&ToolCall> = rt
            .in_flight_tools
            .values()
            .filter(|call| is_background_task_call(call))
            .filter(|call| !spawn_calls.contains(call.id.as_str()))
            .collect();
        calls.sort_by(|a, b| a.id.cmp(&b.id));
        let mut tasks: Vec<BackgroundTaskRecord> = calls
            .into_iter()
            .map(|call| BackgroundTaskRecord {
                id: call.id.clone(),
                description: work_call_description(call),
                command: work_call_command(call),
                status: ToolCallStatus::Running,
                output: call.result.clone().unwrap_or_default(),
                elapsed: rt
                    .in_flight_since
                    .get(&call.id)
                    .map(|started| now.saturating_duration_since(*started)),
            })
            .collect();
        tasks.extend(
            rt.task_history
                .iter()
                .filter(|task| !spawn_calls.contains(task.id.as_str()))
                .cloned(),
        );
        tasks
    }

    /// The background task `pane_id` shows in the output tab: the selected
    /// finished/running record, or the newest task when nothing is selected.
    /// `None` when the pane has run nothing.
    pub fn selected_background_task(&self, pane_id: u64) -> Option<BackgroundTaskRecord> {
        let tasks = self.pane_background_tasks(pane_id);
        let selected = self
            .side_task_output
            .as_deref()
            .and_then(|id| tasks.iter().find(|task| task.id == id));
        selected.cloned().or_else(|| tasks.first().cloned())
    }

    /// The live record's row for a child spawned by `pane_id`, if that pane
    /// still holds the record.
    pub(crate) fn live_sub_agent_row(&self, pane_id: u64, child_id: &str) -> Option<SubAgentRow> {
        self.pane_runtime
            .get(&pane_id)
            .and_then(|rt| rt.sub_agents.get(child_id))
            .map(|record| record.row.clone())
    }

    /// Enter a sub-agent child's own conversation in `pane_id` (S6): the view
    /// the parent transcript's row opens.
    ///
    /// It is the agent-view mechanism (A7) pointed at the child's conversation:
    /// the child's card goes into the pane's block list — the way back at the
    /// shell — and the pane's filter points at the child. One card per
    /// conversation, so a round trip through the shell leaves the child's card
    /// rather than a stack of them. The rows come from the store under the
    /// child's chat id, the conversation S2 gave the child, and are parsed
    /// through the same cache the pane's own transcript uses.
    ///
    /// A7 filters a pane to one conversation at a time, so entering a child from
    /// inside the parent's own agent view necessarily switches the pane to the
    /// child. That is deliberate: the pane remembers the view it came from
    /// ([`UiState::close_sub_agent_view`]) and Esc restores it, parent's card and
    /// all, so neither conversation is ever stranded.
    pub fn open_sub_agent(&mut self, pane_id: u64, child_id: &str, desktop: Option<&DesktopState>) {
        let row = self.live_sub_agent_row(pane_id, child_id);
        // The card's label names the child by what it is doing, the way the
        // transcript's row does; with no live record the conversation's own name
        // is all there is.
        let label = match &row {
            Some(row) => format!("{} · {}", row.subagent_type, row.description),
            None => self.conversation_name(child_id),
        };
        let returned_to = match self.sub_agent_views.get(&pane_id) {
            // Entering another child from inside a child view keeps the way back
            // at the conversation the user actually came from, rather than
            // stacking one child view on the next.
            Some(view) => view.returned_to.clone(),
            None => self.pane_view(pane_id),
        };
        self.enter_agent_view(pane_id, child_id, &label);
        let mut view = SubAgentChildView {
            child_id: child_id.to_string(),
            row,
            messages: Vec::new().into(),
            returned_to,
            parse_cache: MessageParseCache::default(),
            draft: Rc::new(RefCell::new(String::new())),
            caret: Rc::new(RefCell::new(0)),
            selection_anchor: Rc::new(RefCell::new(None)),
        };
        if let Some(desktop) = desktop {
            let row = view.row.clone();
            view.refresh(row, desktop);
        }
        self.sub_agent_views.insert(pane_id, view);
    }

    /// Leave the child view open in `pane_id`, if it has one: the pane goes
    /// back to the view it came from — the shell, or the parent's own agent
    /// view when the row was clicked from inside it — and both cards stay in the
    /// block list. Returns whether a child view was open.
    ///
    /// The surface the pane goes back to is decided the way it always is: a
    /// child view is entered through [`Self::enter_agent_view`], so the harness
    /// switch is on while it is open, and returning to the shell turns it off
    /// with the filter ([`Self::leave_agent_view`]) rather than leaving the pane
    /// painting an agent surface its own view calls the shell.
    pub fn close_sub_agent_view(&mut self, pane_id: u64) -> bool {
        let Some(view) = self.sub_agent_views.remove(&pane_id) else {
            return false;
        };
        match view.returned_to {
            // Back to the parent's agent view: still the pane's agent surface,
            // so the harness switch stays on with the filter.
            BlockView::Agent { .. } => self.pane_controls_mut(pane_id).view = view.returned_to,
            // Back to the shell: the switch goes off with the filter.
            BlockView::Terminal => self.leave_agent_view(pane_id),
        }
        true
    }
}

/// The origin header's text: one line, collapsed whitespace, cut at a
/// readable width with an ellipsis. The bubble header draws it inside curly
/// quotes, so this never adds its own quotation marks.
fn origin_preview(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = collapsed.chars().take(52).collect();
    if collapsed.chars().count() > 52 {
        out.push('…');
    }
    out
}

/// The blue chip's short title: the side question's first line, cut to fit the
/// chip's leading run.
fn insert_title(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    let mut out: String = line.chars().take(42).collect();
    if line.chars().count() > 42 {
        out.push('…');
    }
    out
}

/// The chip's muted continuation: the next words/answer, cut where the chip's
/// second line ends.
fn insert_detail(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = collapsed.chars().take(52).collect();
    if collapsed.chars().count() > 52 {
        out.push('…');
    }
    out
}

/// The hidden system context a Side Question starts with: the main
/// conversation's most recent user/assistant/tool turns, newest first, stopped
/// when `budget` characters are spent.
///
/// The walk is strictly backwards from the newest message, so a budget that
/// cannot hold the whole thread still holds what was just discussed. A single
/// very large row is cut to [`SIDE_QUESTION_CONTEXT_MESSAGE_LIMIT`] (and to the
/// remaining budget) rather than spending all of it and hiding the turns
/// around it. The main conversation is only read; nothing is written to it.
pub fn side_question_context(
    messages: &[goble_desktop_service::ChatMessage],
    budget: usize,
) -> String {
    let mut entries: Vec<String> = Vec::new();
    let mut used = 0usize;
    for message in messages.iter().rev() {
        let Some(label) = side_context_role(&message.role) else {
            continue;
        };
        let text = message.content.trim();
        if text.is_empty() {
            continue;
        }
        let header = format!("[{label}]\n");
        let header_len = header.chars().count();
        let remaining = budget.saturating_sub(used);
        if remaining <= header_len {
            break;
        }
        let body_limit = (remaining - header_len).min(SIDE_QUESTION_CONTEXT_MESSAGE_LIMIT);
        let body = truncate_chars(text, body_limit);
        if body.is_empty() {
            break;
        }
        let truncated = body.chars().count() < text.chars().count();
        let body_len = body.chars().count();
        entries.push(format!("{header}{body}\n\n"));
        used += header_len + body_len + 2;
        if truncated {
            // The budget (or the per-message cap) is spent on the newest row:
            // older turns would be incomplete echoes of it.
            break;
        }
    }
    if entries.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "The main conversation's recent messages are included below as context for this side question. They are listed newest first; use them to answer the user without asking them to repeat what was just discussed. The main conversation is separate and must not be modified from here.\n\n",
    );
    out.push_str(&entries.concat());
    out
}

/// The role label a main-conversation row contributes to side context. A
/// notice, a previous context block and any other session-only row are not
/// conversation turns and are left out.
fn side_context_role(role: &str) -> Option<&'static str> {
    match role {
        "user" => Some("user"),
        "assistant" | "tool_calls" => Some("assistant"),
        "tool" => Some("tool"),
        _ => None,
    }
}

/// The first `limit` characters of `text`, never splitting a character.
fn truncate_chars(text: &str, limit: usize) -> String {
    if limit == 0 {
        return String::new();
    }
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let mut out: String = text.chars().take(limit.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// The one line the Overview uses to name a side question: the first non-empty
/// line of the user row, with runs joined the way the transcript reads them.
/// Anything longer is clipped by the drawing row, never by the model here.
fn side_question_title(message: &ChatMessage) -> String {
    let text = fragment_plain_text(&message.fragments);
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("")
        .to_string()
}

/// Concatenate the human-readable text of a fragment run, recursing into quoted
/// and listed blocks so their words are not lost.
fn fragment_plain_text(fragments: &[ChatFragment]) -> String {
    use goble_ui::elements::ChatFragmentKind;
    let mut out = String::new();
    for fragment in fragments {
        match &fragment.kind {
            ChatFragmentKind::Text(text)
            | ChatFragmentKind::Bold(text)
            | ChatFragmentKind::Italic(text)
            | ChatFragmentKind::BoldItalic(text)
            | ChatFragmentKind::Code(text)
            | ChatFragmentKind::Heading { text, .. } => {
                out.push_str(text);
                out.push(' ');
            }
            ChatFragmentKind::CodeBlock { code, .. } => {
                out.push_str(code);
                out.push(' ');
            }
            ChatFragmentKind::Link { label, .. } | ChatFragmentKind::Image { alt: label, .. } => {
                out.push_str(label);
                out.push(' ');
            }
            ChatFragmentKind::List { items, .. } => {
                for item in items {
                    out.push_str(&fragment_plain_text(&item.content));
                    out.push(' ');
                }
            }
            ChatFragmentKind::BlockQuote(inner) => {
                out.push_str(&fragment_plain_text(inner));
                out.push(' ');
            }
            ChatFragmentKind::Table { header, rows } => {
                for cell in header {
                    out.push_str(cell);
                    out.push(' ');
                }
                for row in rows {
                    for cell in row {
                        out.push_str(cell);
                        out.push(' ');
                    }
                }
            }
            ChatFragmentKind::LineBreak | ChatFragmentKind::Rule => out.push(' '),
            _ => {}
        }
    }
    out.trim().to_string()
}

/// Whether the DSH harness would classify this call as a background task.
///
/// DSH only detaches work that carries explicit background semantics: a shell
/// tool (`bash`/`pwsh` and the shell names this app maps to the same family)
/// started with `run_in_background: true`, a `terminal_send` started in the
/// background, or a grouped workflow started in the background. A foreground
/// shell that times out and is promoted to a job is recognized from its
/// promoted-result marker. A foreground shell call, a timer/schedule/lookup,
/// a plan call or a spawned child (the sub-agent rows own those) is never a
/// background task merely because it is a tool call or takes a while.
fn is_background_task_call(call: &ToolCall) -> bool {
    if is_hidden_tool(&call.name) {
        return false;
    }
    let name = call.name.trim().to_ascii_lowercase();
    if name == "spawn_subagent" || name.ends_with("__spawn_subagent") {
        return false;
    }
    let arguments: serde_json::Value =
        serde_json::from_str(&call.arguments).unwrap_or(serde_json::Value::Null);
    let run_in_background = arguments
        .get("run_in_background")
        .and_then(serde_json::Value::as_bool)
        == Some(true);
    match name.as_str() {
        "terminal_send" => run_in_background,
        "workflow" | "run_workflow" => run_in_background,
        _ if tool_kind_for(&call.name) == ToolKind::Execute => {
            if run_in_background {
                return true;
            }
            // DSH promotes a foreground shell that outlives its timeout to a
            // background job and returns the promoted marker in the result.
            call.result
                .as_deref()
                .is_some_and(|result| result.contains("moved to background job"))
        }
        _ => false,
    }
}

/// The chip's line for one in-flight tool call: the row its family gives it,
/// the same phrasing the footer draws (`Run cargo test`, `Search "fn main"`),
/// rather than the tool's own name. A call no family claims keeps its name.
pub(super) fn work_call_description(call: &ToolCall) -> String {
    let arguments: serde_json::Value =
        serde_json::from_str(&call.arguments).unwrap_or(serde_json::Value::Null);
    let row = goble_core::harness::tool_row(&call.name, &arguments, None);
    format!("{}{}", row.verb, row.subject)
        .trim_end()
        .to_string()
}

/// The exact command line a tool call executed: the call's own `command`
/// argument, untouched (line breaks and all), so the task detail can show what
/// ran rather than a paraphrased row title. Empty for a call with no command
/// line (a timer, a lookup, a subagent), which the detail falls back to naming
/// with [`work_call_description`].
pub(super) fn work_call_command(call: &ToolCall) -> String {
    let arguments: serde_json::Value =
        serde_json::from_str(&call.arguments).unwrap_or(serde_json::Value::Null);
    // The same line the approval card showed and the harness ran, arguments
    // included and quoted exactly as the shell receives them.
    goble_core::harness::command_line(&arguments)
}

/// The one line a finished background child's inbox item carries: what it was
/// asked to do, then the first line of what it answered, shortened so the item
/// stays one row.
fn background_task_detail(description: &str, output: Option<&str>) -> String {
    let snippet = output
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(|line| {
            let mut short: String = line.chars().take(80).collect();
            if line.chars().count() > 80 {
                short.push('…');
            }
            short
        })
        .unwrap_or_default();
    match (description.is_empty(), snippet.is_empty()) {
        (false, false) => format!("{description} · {snippet}"),
        (false, true) => description.to_string(),
        (true, _) => snippet,
    }
}

/// The state a pane's TUI agent reports through its terminal: `Some(Working)`
/// while a command runs, `Some(Idle)` at a prompt, and `None` for a shell pane
/// that has no agent to report.
pub(super) fn tui_agent_state(
    mode: &crate::terminal::TerminalMode,
    running: bool,
) -> Option<PaneAgentState> {
    match mode {
        crate::terminal::TerminalMode::Agent(_) => Some(if running {
            PaneAgentState::Working
        } else {
            PaneAgentState::Idle
        }),
        crate::terminal::TerminalMode::Shell => None,
    }
}
