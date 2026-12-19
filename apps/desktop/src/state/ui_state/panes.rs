use super::*;

/// Whether `model` names `id` directly or as its legacy reasoning suffix
/// (`gemini-3.8-flash-high` for base `gemini-3.8-flash`). A plain prefix match
/// would conflate versioned ids such as `gpt-5` and `gpt-5.4`, so only known
/// variant suffixes count.
fn model_matches_id(id: &str, model: &str) -> bool {
    if id == model {
        return true;
    }
    model
        .strip_prefix(&format!("{id}-"))
        .is_some_and(|suffix| {
            matches!(
                suffix.to_ascii_lowercase().replace('_', "-").as_str(),
                "off" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max" | "none"
            )
        })
}

impl UiState {
    /// Find the pane (if any) bound to a store conversation id. Used to route
    /// backend events (e.g. `chat:turn_finished`) to the pane that owns the turn.
    /// An empty id names no conversation (an unbound terminal or file pane),
    /// so it never matches one.
    pub fn pane_id_for_conversation(&self, conversation_id: &str) -> Option<u64> {
        if conversation_id.is_empty() {
            return None;
        }
        self.pane_sessions.iter().find_map(|(id, s)| {
            if s.conversation_id == conversation_id {
                Some(*id)
            } else {
                None
            }
        })
    }

    /// Record that `pane_id` owns `conversation_id`, without rebinding the
    /// active pane or reloading a transcript.
    ///
    /// A plain-Enter send may resolve its conversation through the sidebar
    /// fallback ([`Self::pane_conversation_id`]); the id the turn actually ran
    /// on is written here before it starts, so the turn's `chat:*` events reach
    /// this pane even after the focus moves to another one.
    pub fn record_pane_conversation(&mut self, pane_id: u64, conversation_id: &str) {
        if conversation_id.is_empty() {
            return;
        }
        self.pane_sessions
            .entry(pane_id)
            .or_default()
            .conversation_id = conversation_id.to_string();
    }

    /// The store conversation id a pane is bound to. A pane with no explicit
    /// conversation lazily uses the currently selected conversation, which is
    /// how the initial single pane tracks the sidebar selection.
    ///
    /// A gesture that must not inherit the sidebar's selection — anything that
    /// starts a conversation of the pane's own — asks [`Self::pane_owns_conversation`]
    /// instead: this fallback is the conversation the pane is *showing*, which
    /// is what a send into the surface on screen wants, and what Cmd/Ctrl+Enter
    /// must not take for an answer.
    pub fn pane_conversation_id(&self, pane_id: u64) -> Option<String> {
        self.pane_sessions
            .get(&pane_id)
            .map(|s| s.conversation_id.clone())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                if pane_id == self.active_pane_id {
                    self.selected_id.clone()
                } else {
                    None
                }
            })
    }

    /// The pane's own shell for an agent turn, when the pane has one.
    ///
    /// A terminal pane's agent surface has its own shell — the one `!` lines
    /// already run in — so an agent's commands are sessions apart from the
    /// terminal's history: Escape returns to a shell that never ran them. An
    /// SSH-bound pane is the exception, because the host's shell is the
    /// environment the agent view exists to run in. Every other pane (a chat
    /// pane, or a terminal whose agent shell has not bootstrapped its
    /// integration) leaves `None`, which keeps the sandboxed runner.
    pub fn pane_session(
        &self,
        pane_id: u64,
        conversation_id: &str,
    ) -> Option<std::sync::Arc<dyn goble_core::harness::PaneSession>> {
        if self.terminal.borrow().ssh_session(pane_id).is_some() {
            return self
                .terminal
                .borrow()
                .pane_session(pane_id, conversation_id);
        }
        let is_terminal = self
            .spaces
            .iter()
            .any(|space| matches!(space.leaf_kind(pane_id), Some(PaneKind::Terminal)));
        if !is_terminal {
            return None;
        }
        let cwd = self
            .pane_sessions
            .get(&pane_id)
            .map(|session| session.path.clone())
            .unwrap_or_else(|| self.composer_path.clone());
        self.terminal
            .borrow_mut()
            .agent_pane_session(pane_id, &cwd, conversation_id)
    }

    /// The blocks a pane's terminal view draws, oldest first: the shell's own
    /// history. The agent's own shell is a session apart, so its commands are
    /// not in this list.
    pub fn pane_terminal_view(&self, pane_id: u64) -> Vec<VisibleBlock> {
        self.terminal
            .borrow()
            .visible_blocks(pane_id, &BlockView::Terminal)
    }

    /// The blocks a conversation's agent view draws in `pane_id`, oldest first:
    /// the commands the agent ran for that conversation, read from the pane's
    /// agent shell — the session the agent surface runs in.
    pub fn pane_agent_view(&self, pane_id: u64, conversation_id: &str) -> Vec<VisibleBlock> {
        self.terminal.borrow().agent_visible_blocks(
            pane_id,
            &BlockView::Agent {
                conversation_id: conversation_id.to_string(),
            },
        )
    }

    /// The view this pane's terminal surface shows: the shell's own history, or
    /// the conversation its open harness is filtered to.
    ///
    /// A pane with no controls entry yet shows the shell's own history.
    ///
    /// The answer is the pane's own surface decision
    /// ([`PaneControls::surface`]) — the same one `build_terminal` draws from —
    /// and never its view filter on its own: a pane whose harness is off is a
    /// shell however its filter was left, so no caller can read a surface other
    /// than the one the pane paints.
    pub fn pane_view(&self, pane_id: u64) -> BlockView {
        self.pane_controls(pane_id).surface()
    }

    /// Whether `pane_id` is a terminal leaf: the one pane kind whose drawn
    /// surface [`PaneControls::surface`] decides. A chat pane draws its
    /// conversation's agent view whatever its terminal filter says.
    pub fn pane_is_terminal(&self, pane_id: u64) -> bool {
        self.spaces
            .iter()
            .any(|space| matches!(space.leaf_kind(pane_id), Some(PaneKind::Terminal)))
    }

    /// Enter `conversation_id`'s agent view in `pane_id`: push the card that
    /// stands for the conversation into the pane's block list (so the terminal
    /// keeps a way back to it) and point the pane's filter at the conversation.
    ///
    /// Entering a view is entering the pane's agent surface, so the harness
    /// switch goes on with the filter: the mode and the view are the two halves
    /// of one state, written together here and in
    /// [`Self::leave_agent_view`], so [`PaneControls::surface`] always names the
    /// surface the pane paints.
    ///
    /// Returns the card's block id, or `None` when the pane has no live
    /// session. Entering the same conversation again reuses its card, so a
    /// round trip through the terminal leaves one card, not a stack.
    pub fn enter_agent_view(
        &mut self,
        pane_id: u64,
        conversation_id: &str,
        label: &str,
    ) -> Option<BlockId> {
        // The surface changes under the selection; its frozen rows no longer
        // describe what is on screen.
        self.clear_pane_transcript_selection(pane_id);
        let block =
            self.terminal
                .borrow_mut()
                .push_agent_view_block(pane_id, conversation_id, label);
        let controls = self.pane_controls_mut(pane_id);
        controls.harness_mode = true;
        controls.view = BlockView::Agent {
            conversation_id: conversation_id.to_string(),
        };
        block
    }

    /// Leave the agent view: the pane goes back to the shell's own history, and
    /// the harness switch goes off with the filter — a pane off its agent
    /// surface is a shell. The card the conversation left behind stays in the
    /// list.
    pub fn leave_agent_view(&mut self, pane_id: u64) {
        self.clear_pane_transcript_selection(pane_id);
        let controls = self.pane_controls_mut(pane_id);
        controls.harness_mode = false;
        controls.view = BlockView::Terminal;
    }

    /// Make the chat pane `pane_id` a terminal pane, in place.
    ///
    /// A chat pane has no shell behind it, so Esc at its agent view has nothing
    /// to return to. The way out is a terminal of the pane's own: the leaf
    /// becomes [`PaneKind::Terminal`] in the same space, the shell starts in the
    /// pane's directory, and the conversation stays bound — Cmd+Enter reopens
    /// its agent view. Returns false when the pane is not a chat.
    pub fn show_pane_terminal(&mut self, pane_id: u64) -> bool {
        let Some(space_idx) = self.space_index_of_pane(pane_id) else {
            return false;
        };
        if !matches!(
            self.spaces[space_idx].leaf_kind(pane_id),
            Some(PaneKind::Chat)
        ) {
            return false;
        }
        self.spaces[space_idx].set_leaf_kind(pane_id, PaneKind::Terminal);
        self.leave_agent_view(pane_id);
        // The shell starts now, so the surface the Esc reaches is a terminal
        // already instead of a blank pane waiting for its first line.
        self.start_terminal_sessions();
        // The tab is named after what it holds, and what it holds just changed.
        self.refresh_space_labels();
        // The terminal's bar is its typing surface; the chat composer that held
        // the keys is gone with the surface.
        self.composer_focused = false;
        true
    }

    /// Toggle the bottom terminal dock of an agent pane.
    ///
    /// A chat pane has no shell mounted for its pane kind, so the first open
    /// starts a real PTY in the pane's own directory. The draw is checked by the
    /// UI, which also clamps its height; this method only owns the flag and the
    /// session lifecycle. A terminal pane already is its shell: the header
    /// offers no dock there.
    pub fn toggle_terminal_dock(&mut self, pane_id: u64) -> bool {
        let Some(space_idx) = self.space_index_of_pane(pane_id) else {
            return false;
        };
        if !matches!(
            self.spaces[space_idx].leaf_kind(pane_id),
            Some(PaneKind::Chat)
        ) {
            return false;
        }
        let controls = self.pane_controls_mut(pane_id);
        controls.terminal_dock_open = !controls.terminal_dock_open;
        let opening = controls.terminal_dock_open;
        if opening {
            let cwd = self
                .pane_sessions
                .get(&pane_id)
                .map(|session| session.path.clone())
                .unwrap_or_default();
            self.terminal.borrow_mut().ensure_session(pane_id, &cwd);
            // The dock takes the keyboard when it opens: its grid is the typing
            // surface until the user clicks back into the composer.
            self.composer_focused = false;
        } else {
            *self
                .pane_controls(pane_id)
                .terminal_dock_dragging
                .borrow_mut() = false;
            self.composer_focused = true;
        }
        true
    }

    /// Set the bottom terminal dock's height, clamped to its 180pt minimum. The
    /// upper bound (75% of the pane) is applied by the dock element, which is
    /// the first place the pane's height is known.
    pub fn set_terminal_dock_height(&mut self, pane_id: u64, height: f32) {
        let controls = self.pane_controls_mut(pane_id);
        controls.terminal_dock_height = height.max(180.0);
    }

    /// Point the file pane at another file it already has open, or add the file
    /// to the pane's chips. The pane stays where it is: two files share one
    /// topbar instead of splitting the space.
    ///
    /// Returns false when `pane_id` is not a file view.
    pub fn show_file_in_pane(&mut self, pane_id: u64, path: String) -> bool {
        let Some(space_idx) = self.space_index_of_pane(pane_id) else {
            return false;
        };
        let Some(PaneKind::File { path: showing_path }) =
            self.spaces[space_idx].leaf_kind(pane_id).cloned()
        else {
            return false;
        };
        let files = self.pane_open_files.entry(pane_id).or_default();
        if files.is_empty() {
            files.push(showing_path);
        }
        // The chip row keeps the order the files were opened in: showing one
        // again leaves it where it was, and a new one joins at the end.
        if !files.iter().any(|file| file == &path) {
            files.push(path.clone());
        }
        self.spaces[space_idx].set_leaf_kind(pane_id, PaneKind::File { path });
        true
    }

    /// Whether `pane_id` is in this space's pane tree as a file view.
    pub fn active_pane_shows_file(&self) -> bool {
        self.spaces
            .get(self.active_space)
            .and_then(|space| space.leaf_kind(self.active_pane_id))
            .is_some_and(|kind| matches!(kind, PaneKind::File { .. }))
    }

    /// The working directory the cwd-following surfaces read: the project
    /// explorer's tree and the global search both walk this.
    ///
    /// It is the active pane's own directory, or — for a pane that owns no local
    /// directory (a file view, or a viewer pane whose conversation runs on a
    /// worker) — the last pane that had one, so neither opening a file nor
    /// landing on a remote conversation moves the tree the user is browsing out
    /// from under them.
    pub fn active_working_directory(&self) -> String {
        if let Some(PaneKind::Diff { cwd }) = self
            .spaces
            .get(self.active_space)
            .and_then(|space| space.leaf_kind(self.active_pane_id))
        {
            return cwd.clone();
        }
        if self.active_pane_shows_file() || self.pane_is_viewer(self.active_pane_id) {
            return self.composer_path.clone();
        }
        self.pane_sessions
            .get(&self.active_pane_id)
            .map(|session| session.path.clone())
            .unwrap_or_else(|| self.composer_path.clone())
    }

    /// The directory a review pane reads its working tree from, wherever the
    /// pane sits. `None` when the id is not a review pane.
    pub fn pane_cwd(&self, pane_id: u64) -> Option<String> {
        self.spaces
            .iter()
            .find_map(|space| match space.leaf_kind(pane_id) {
                Some(PaneKind::Diff { cwd }) => Some(cwd.clone()),
                _ => None,
            })
    }

    /// A pane that is gone owns nothing: drop every entry this state keys by
    /// its id — its conversation and composer state, its runtime, its hover
    /// flag, a child view open in it, its shell (killing its daemon session)
    /// and its viewer session.
    ///
    /// Both teardown paths call this — the pane close and the tab close — and
    /// the viewer session is why neither may skip a part of it: the panes a
    /// `worker:status` report is about are found by [`UiState::pane_workers`]
    /// alone (the `worker_panes` lookup in `worker.rs`), so a session left
    /// behind for a pane that no longer exists is a dead pane id that
    /// [`UiState::worker_status_serving`] and
    /// [`UiState::worker_connection_dropped`] re-attach and re-detach on every
    /// later report, forever.
    pub fn forget_pane(&mut self, pane_id: u64) {
        self.pane_sessions.remove(&pane_id);
        // The pane's committed content-lane width goes with it; a drag it was
        // still holding ends with the pane.
        self.content_lane_prefs.remove(&pane_id);
        if self.content_lane_drag_pane == Some(pane_id) {
            self.content_lane_drag_pane = None;
            self.content_lane_dragging = false;
            self.content_lane_drag_edge = None;
        }
        self.pane_runtime.remove(&pane_id);
        self.pane_hover.remove(&pane_id);
        self.pane_transcript_selection.remove(&pane_id);
        self.sub_agent_views.remove(&pane_id);
        self.workflow_views.remove(&pane_id);
        self.pane_workers.remove(&pane_id);
        self.pane_ssh.remove(&pane_id);
        if self
            .ssh_reconnect_prompt
            .as_ref()
            .is_some_and(|(pane, _)| *pane == pane_id)
        {
            self.ssh_reconnect_prompt = None;
        }
        self.prune_inbox_for_pane(pane_id);
        self.terminal.borrow_mut().kill_pane(pane_id);
    }

    /// The display name of a conversation, falling back to its id when the
    /// sidebar does not know it (a card naming a conversation from elsewhere).
    pub fn conversation_name(&self, conversation_id: &str) -> String {
        self.conversations
            .iter()
            .find(|c| c.id == conversation_id)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| conversation_id.to_string())
    }

    /// Whether `pane_id` owns a conversation of its own (rather than lazily
    /// following the sidebar selection, as the initial pane does). A pane with
    /// no conversation of its own — a freshly opened PTY workspace — gets one
    /// created on its first agent turn.
    pub fn pane_owns_conversation(&self, pane_id: u64) -> bool {
        self.pane_sessions
            .get(&pane_id)
            .map(|s| !s.conversation_id.is_empty())
            .unwrap_or(false)
    }

    /// Attach a file the picker returned to `pane_id`'s rich input, for the
    /// chip row over the editor. The same path twice is one attachment.
    pub fn attach_pane_file(&mut self, pane_id: u64, path: String) {
        let files = self.pane_attachments.entry(pane_id).or_default();
        if !files.iter().any(|file| file == &path) {
            files.push(path);
        }
    }

    /// The files `pane_id`'s rich input carries, for whatever draws them.
    pub fn pane_attachments(&self, pane_id: u64) -> Vec<String> {
        self.pane_attachments
            .get(&pane_id)
            .cloned()
            .unwrap_or_default()
    }

    /// The model an agent turn on `pane_id` runs: the pane's own choice, then
    /// the window-global selection, then the configured default.
    pub fn pane_agent_model(&self, pane_id: u64) -> String {
        self.pane_controls
            .get(&pane_id)
            .map(|c| c.model.clone())
            .filter(|m| !m.trim().is_empty())
            .unwrap_or_else(|| {
                if self.selected_model.trim().is_empty() {
                    self.settings_llm_model.clone()
                } else {
                    self.selected_model.clone()
                }
            })
    }

    /// The reasoning variants a model advertises, from the integration
    /// snapshot or the grouped model catalog. Empty for a model with no
    /// reasoning/variant choices.
    pub fn model_reasoning_variants(&self, harness: &str, model: &str) -> Vec<String> {
        let matches_model = |id: &str| model_matches_id(id, model);
        if let Some(integration) = self
            .integrations
            .iter()
            .find(|integration| integration.id.eq_ignore_ascii_case(harness))
        {
            if let Some(entry) = integration
                .models
                .iter()
                .find(|entry| matches_model(&entry.id))
            {
                if !entry.efforts.is_empty() {
                    return entry.efforts.clone();
                }
            }
        }
        self.model_groups
            .iter()
            .find(|group| group.harness.eq_ignore_ascii_case(harness))
            .and_then(|group| group.models.iter().find(|entry| matches_model(&entry.id)))
            .map(|entry| entry.thinking.clone())
            .unwrap_or_default()
    }

    /// If `model` belongs to an external harness integration (or a
    /// harness-backed group in the model catalog), that harness id. Direct
    /// provider API models return `None`.
    pub fn model_harness(&self, model: &str) -> Option<String> {
        let model = model.trim();
        if model.is_empty() {
            return None;
        }
        if let Some(integration) = self.integrations.iter().find(|integration| {
            integration
                .models
                .iter()
                .any(|entry| model_matches_id(&entry.id, model))
        }) {
            return Some(integration.id.clone());
        }
        if let Some(group) = self.model_groups.iter().find(|group| {
            group.models.iter().any(|entry| {
                model_matches_id(&entry.id, model) && entry.harness_backed
            })
        }) {
            return Some(group.harness.clone());
        }
        None
    }

    /// The harness a pane's next turn must route to: a harness-backed model
    /// runs through its external harness instead of falling back to the native
    /// API harness (which would answer with a mock/API model).
    pub fn pane_harness_id(&self, pane_id: u64) -> String {
        let model = self.pane_agent_model(pane_id);
        self.model_harness(&model)
            .unwrap_or_else(|| self.selected_harness.clone())
    }

    /// The reasoning variant a harness-backed turn should send for `model`: the
    /// pane's chosen variant when valid, else the model's advertised default.
    /// `None` for the native API harness (which reads its own thinking mode).
    pub fn pane_reasoning_variant(&self, pane_id: u64, model: &str, harness: &str) -> Option<String> {
        if self
            .model_harness(model)
            .as_deref()
            .is_none_or(|owner| !owner.eq_ignore_ascii_case(harness))
        {
            return None;
        }
        let current = self
            .pane_controls
            .get(&pane_id)
            .map(|controls| controls.thinking.trim().to_string())
            .unwrap_or_default();
        let variants = self.model_reasoning_variants(harness, model);
        if !variants.is_empty() {
            if let Some(found) = variants
                .iter()
                .find(|variant| variant.eq_ignore_ascii_case(&current))
            {
                return Some(found.clone());
            }
            return variants.into_iter().next();
        }
        if current.is_empty() || current == "on" || current == "off" {
            None
        } else {
            Some(current)
        }
    }

    /// Whether an agent turn on `pane_id` can run at all: an API key, a provider
    /// and a resolved model, or a model an external harness runs on its own
    /// subscription (Antigravity). Every submit path asks first, so a machine
    /// with no model never creates a conversation — and never writes a message
    /// into one — that nothing could answer. The composer shows the notice band
    /// instead.
    pub fn can_run_agent_turn(&self, pane_id: u64) -> bool {
        let model = self.pane_agent_model(pane_id);
        if model.trim().is_empty() {
            return false;
        }
        if self.model_harness(&model).is_some() {
            return true;
        }
        !self.settings_llm_api_key.trim().is_empty()
            && !self.settings_llm_provider.trim().is_empty()
    }

    /// What that notice band is headed: the missing API key, or an API key with
    /// no provider/model behind it.
    pub fn llm_notice_heading(&self) -> &'static str {
        if self.settings_llm_api_key.trim().is_empty() {
            "No API key configured"
        } else {
            "No model configured"
        }
    }

    /// Refresh one pane's runtime state (transcript + suspended ask) from the
    /// store conversation `conv`.
    ///
    /// A viewer pane that re-attached to its conversation's session reads its
    /// transcript from that session instead (the rows the re-attach replayed):
    /// the run is not on this machine, so the store's rows about the
    /// conversation are not what the session ran.
    pub(crate) fn refresh_pane(&mut self, pane_id: u64, conv: &str, desktop: &DesktopState) {
        let session_owns_transcript = self.pane_workers.get(&pane_id).is_some_and(|session| {
            matches!(session.session, Some(WorkerPaneSession::Attached { .. }))
        });
        // A suspended ask persists in the store, so the inline card survives a
        // refresh; answering clears it (status becomes `answered`).
        let needs_input = {
            let rt = self.pane_runtime.entry(pane_id).or_default();
            rt.pending_ask = desktop.get_pending_ask(conv).ok().flatten().and_then(|v| {
                let question = v.get("question")?.as_str()?.to_string();
                let quick: Vec<String> = v
                    .get("quick_replies")
                    .and_then(|q| q.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(|s| s.to_string()))
                            .collect()
                    })
                    .unwrap_or_default();
                Some(AskUserUi::new(question, quick))
            });
            rt.pending_ask.is_some()
        };
        // A suspended ask is a real report that the pane needs input, even when
        // this run did not observe the `chat:ask_user` event (a restored pane).
        if needs_input {
            self.pane_runtime.entry(pane_id).or_default().agent_state = PaneAgentState::NeedsInput;
        }
        if session_owns_transcript {
            // The session's own recording, replayed when the pane (re-)attached:
            // one row per turn's prompt and reply, in session order.
            let rt = self.pane_runtime.entry(pane_id).or_default();
            let PaneRuntime {
                messages,
                parse_cache,
                session_rows,
                ..
            } = rt;
            *messages = parse_cache.resolve(session_rows);
        } else {
            // Read only the latest page (plus whatever older pages this pane
            // already loaded), not the whole conversation. The parse cache
            // re-parses only the rows whose content changed.
            self.refresh_pane_page(pane_id, conv, desktop);
        }
        let rt = self.pane_runtime.entry(pane_id).or_default();
        // The live reasoning steps are overlaid first, so they sit ahead of the
        // assistant message's prose; a running tool call is then overlaid after
        // the store read, visible even if its persisted row has not landed.
        overlay_reasoning(&mut rt.messages, conv, &rt.reasoning);
        overlay_in_flight(&mut rt.messages, &rt.in_flight_tools);
        // The conversation's durable token total, for a pane that has not seen a
        // live `chat:usage` event yet (a restored conversation, or one whose
        // pane mounted after the turn).
        self.seed_conversation_usage(
            conv,
            desktop.chat_usage(conv).map(|usage| goble_ui::TokenUsage {
                input: usage.input,
                cached: usage.cached,
                output: usage.output,
            }),
        );
        // The latest persisted context reading, for a restored conversation
        // whose composer ring/popover should show its real usage immediately.
        self.seed_conversation_context(conv, desktop.chat_context(conv));
        // The Local/Remote runtime decision is tracked per-conversation, and it
        // is what this pane's shape follows: a conversation routed to a worker
        // is a viewer pane with nothing local behind it (see `adopt_routing`).
        // The pane's kind is read from the conversation, not from the window's
        // current choice, so every pane shows the shape its own conversation is
        // routed to.
        let routing = desktop
            .get_chat_workspace_routing(conv)
            .ok()
            .flatten()
            .and_then(|s| routing_from_str(&s));
        if pane_id == self.active_pane_id {
            self.workspace_routing = routing;
        }
        self.adopt_routing(pane_id, routing, desktop);
        // The environment this conversation's turns run on: persisted on the
        // conversation and chosen in its composer, so a viewer pane draws the
        // control beside the send affordance and the submit carries it (A3).
        self.adopt_environment(pane_id, conv, routing, desktop);
        // The conversation's artifacts are files, so they are re-read with the
        // transcript: a load, a tool write, or a re-read after a turn all land
        // here. Nothing is drawn until a real `.md` file exists.
        self.refresh_artifacts(conv, desktop);
        // A turn's closing card is per turn: attach the artifacts each turn's
        // own write calls named, after the records have been re-read.
        self.attach_turn_artifacts(pane_id, conv);
    }
}
