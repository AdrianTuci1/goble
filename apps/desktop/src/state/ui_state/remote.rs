//! The SSH/remote window's live remote-backend pump and actions.
//!
//! This is where the remote daemon transport meets the existing UI state:
//! connection events become status/notices, snapshots refresh the mirrored
//! conversation/project/settings view, worker turn events resolve turns and
//! approvals, and remote prompts/approvals/cancels travel over the transport.

use std::sync::Arc;

use goble_core::agent::AgentSpec;
use goble_core::harness::CommandDecision;
use goble_core::protocol::WorkerMessage;

use crate::media::MediaState;
use crate::remote_backend::RemoteBackend;

use super::*;

impl UiState {
    /// Attach the window's remote backend to the terminal registry (so panes
    /// open durable PTYs on the remote worker) and return it.
    pub fn sync_remote_backend(&mut self) -> Option<Arc<RemoteBackend>> {
        let backend = self.remote_backend();
        let mut terminal = self.terminal.borrow_mut();
        if terminal.remote_backend().map(Arc::as_ptr) != backend.as_ref().map(Arc::as_ptr) {
            terminal.set_remote_backend(backend.clone());
        }
        backend
    }

    /// Drain remote transport events and fold them into the UI state. Called
    /// once per frame before the snapshot is built.
    pub fn pump_remote_backend(&mut self, desktop: Option<&DesktopState>) {
        let Some(backend) = self.sync_remote_backend() else {
            return;
        };
        backend.pump();

        for notice in backend.take_notices() {
            let warning = notice.level != "info";
            self.show_toast(ToastKind::RemoteNotice {
                message: notice.message,
                warning,
            });
        }

        let events = backend.take_ui_events();
        for event in events {
            self.apply_remote_worker_event(event, desktop);
        }

        if backend.take_snapshot_dirty() {
            if let (Some(snapshot), Some(desktop)) = (backend.snapshot(), desktop) {
                self.apply_remote_snapshot(&snapshot, desktop);
            }
        }
    }

    fn apply_remote_snapshot(
        &mut self,
        snapshot: &serde_json::Value,
        desktop: &DesktopState,
    ) {
        desktop.apply_remote_snapshot(snapshot);
        if let Some(root) = snapshot
            .get("workspace_root")
            .and_then(|value| value.as_str())
            .map(str::trim)
            .filter(|root| !root.is_empty())
        {
            let local_home = home_workspace_path();
            if self.composer_path.trim().is_empty() || self.composer_path == local_home {
                self.composer_path = root.to_string();
            }
            for session in self.pane_sessions.values_mut() {
                if session.path.trim().is_empty() || session.path == local_home {
                    session.path = root.to_string();
                }
            }
        }
        if let Some(provider) = snapshot
            .get("llm_provider")
            .and_then(|value| value.as_str())
            .filter(|value| !value.trim().is_empty())
        {
            self.settings_llm_provider = provider.to_string();
        }
        if let Some(model) = snapshot
            .get("llm_model")
            .and_then(|value| value.as_str())
            .filter(|value| !value.trim().is_empty())
        {
            self.settings_llm_model = model.to_string();
        }
        if let Some(base_url) = snapshot
            .get("llm_base_url")
            .and_then(|value| value.as_str())
            .filter(|value| !value.trim().is_empty())
        {
            self.settings_llm_base_url = base_url.to_string();
        }
        // Present the worker's projects as the remote window's isolated
        // Projects list (persisted under the remote scope key).
        if let Some(projects) = snapshot.get("projects").and_then(|value| value.as_array()) {
            for project in projects {
                let Some(dir) = project
                    .get("directory")
                    .and_then(|value| value.as_str())
                    .map(str::trim)
                    .filter(|dir| !dir.is_empty())
                else {
                    continue;
                };
                if !self.sidebar_workspaces.iter().any(|row| row.path == dir) {
                    self.add_workspace(dir, Some(desktop));
                }
            }
        }
        self.refresh_conversations(desktop);
        self.refresh_workspaces(desktop);
        self.refresh_messages(desktop);
        self.refresh_executions(desktop);
        self.refresh_tasks(desktop);
    }

    fn apply_remote_worker_event(
        &mut self,
        event: WorkerMessage,
        desktop: Option<&DesktopState>,
    ) {
        match event {
            WorkerMessage::ThreadAgentReply {
                trace_id,
                thread_id,
                content,
            } => {
                let streamed = self.remote_streaming.remove(&trace_id).unwrap_or_default();
                let content = if content.trim().is_empty() {
                    streamed
                } else {
                    content
                };
                if let Some(desktop) = desktop {
                    desktop.apply_remote_agent_reply(&thread_id, &content);
                    self.refresh_conversations(desktop);
                    self.refresh_messages(desktop);
                }
            }
            WorkerMessage::AgentFinished { trace_id, status } => {
                let outcome = match &status {
                    goble_core::execution::ExecutionStatus::Success => TurnOutcome::Success,
                    other => TurnOutcome::Failed(Some(format!("{other:?}"))),
                };
                self.remote_streaming.remove(&trace_id);
                if let Some((pane_id, chat_id)) = self.remote_traces.remove(&trace_id) {
                    if let (TurnOutcome::Failed(_), Some(desktop)) = (&outcome, desktop) {
                        let _ = desktop.add_chat_message(
                            &chat_id,
                            "assistant",
                            "The remote turn failed before it produced a reply.",
                        );
                        self.refresh_messages(desktop);
                    }
                    self.finish_turn(pane_id, outcome);
                    self.agent_busy = self.pane_runtime.values().any(|rt| rt.busy);
                } else if let Some(desktop) = desktop {
                    self.refresh_messages(desktop);
                }
            }
            WorkerMessage::AskUser {
                trace_id,
                question,
                quick_replies,
            } => {
                let chat_id = self.remote_chat_for_trace(&trace_id);
                if let Some(chat_id) = chat_id {
                    self.apply_ask_user(&chat_id, &question, quick_replies);
                }
            }
            WorkerMessage::CommandProposed {
                trace_id,
                id,
                candidates,
                cwd,
            } => {
                let chat_id = self.remote_chat_for_trace(&trace_id).unwrap_or_default();
                // An allowlisted program from a prior decision is approved
                // without raising the card again; the decision still resumes
                // the remote turn over the transport.
                let allowed = candidates.first().and_then(|command| {
                    self.allowlisted_command(&chat_id, command)
                });
                if let Some(command) = allowed {
                    if let Some(backend) = self.remote_backend() {
                        let _ = backend.answer_command(
                            &trace_id,
                            goble_core::harness::CommandDecision::Approve(command),
                        );
                        return;
                    }
                }
                self.apply_command_proposed(&goble_desktop_service::CommandProposedEvent {
                    chat_id,
                    id,
                    candidates,
                    cwd,
                });
            }
            WorkerMessage::OperationError {
                request_id: None,
                code,
                message,
            } => {
                let _ = code;
                self.show_toast(ToastKind::RemoteNotice {
                    message,
                    warning: true,
                });
            }
            WorkerMessage::Notification {
                level,
                message,
                code: _,
            } => {
                if level != "debug" {
                    self.show_toast(ToastKind::RemoteNotice {
                        message,
                        warning: level == "warning" || level == "error",
                    });
                }
            }
            WorkerMessage::AssistantDelta { trace_id, delta } => {
                // Accumulate streaming text without writing a row per delta;
                // the completed reply (or the accumulated text) is persisted
                // once when ThreadAgentReply/AgentFinished lands.
                self.remote_streaming
                    .entry(trace_id)
                    .or_default()
                    .push_str(&delta);
            }
            _ => {}
        }
    }

    fn remote_chat_for_trace(&self, trace_id: &str) -> Option<String> {
        self.remote_traces
            .get(trace_id)
            .map(|(_, chat_id)| chat_id.clone())
            .or_else(|| self.remote_traces.values().next().map(|(_, id)| id.clone()))
    }

    /// The live trace id for `pane_id`'s remote turn, if one is in flight.
    pub fn remote_trace_for_pane(&self, pane_id: u64) -> Option<String> {
        self.remote_traces
            .iter()
            .find(|(_, (pane, _))| *pane == pane_id)
            .map(|(trace, _)| trace.clone())
    }

    /// Start one remote agent turn over the daemon transport. Returns false
    /// when the backend refuses the send or there is no conversation.
    pub(crate) fn send_remote_prompt(
        &mut self,
        backend: &Arc<RemoteBackend>,
        desktop: Option<&Arc<DesktopState>>,
        media: &Rc<RefCell<MediaState>>,
        text: &str,
        pane_id: u64,
        attachments: &[String],
    ) -> bool {
        let Some(desktop) = desktop else {
            return false;
        };
        let mut chat_id = self.pane_conversation_id(pane_id).unwrap_or_default();
        if chat_id.trim().is_empty() {
            chat_id = uuid::Uuid::new_v4().to_string();
            let title: String = text.trim().chars().take(54).collect();
            let title = if title.is_empty() {
                "Remote chat".to_string()
            } else {
                title
            };
            desktop.ensure_remote_chat(&chat_id, &title);
            self.record_pane_conversation(pane_id, &chat_id);
            if self.selected_id.is_none() {
                self.selected_id = Some(chat_id.clone());
            }
        }
        self.record_pane_conversation(pane_id, &chat_id);

        // Upload local attachments to the worker and refer to their remote
        // paths in the turn payload; a local path would mean nothing there.
        let mut prompt = text.to_string();
        if !attachments.is_empty() {
            let mut block = String::new();
            for path in attachments {
                let name = std::path::Path::new(path)
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.clone());
                let bytes = match std::fs::read(path) {
                    Ok(bytes) => bytes,
                    Err(error) => {
                        self.show_toast(ToastKind::RemoteNotice {
                            message: format!("Couldn't read {name} to upload: {error}"),
                            warning: true,
                        });
                        return false;
                    }
                };
                match backend.upload_attachment_blocking(&name, &bytes) {
                    Ok(remote_path) => {
                        block.push_str(&format!(
                            "- {remote_path} ({} bytes)\n",
                            bytes.len()
                        ));
                    }
                    Err(error) => {
                        self.show_toast(ToastKind::RemoteNotice {
                            message: format!("Couldn't upload {name} to the remote worker: {error}"),
                            warning: true,
                        });
                        return false;
                    }
                }
            }
            let body = prompt.trim_end();
            prompt = if body.is_empty() {
                format!("The user submitted these files with no message:\n{block}")
            } else {
                format!("{body}\n\nAttached files:\n{block}")
            };
        }

        let trace_id = uuid::Uuid::new_v4().to_string();
        let spec = AgentSpec::new(
            "goble-desktop",
            "You are Goble's coding agent. Work in the remote workspace and use the available tools.",
        );
        let agent_id = spec.id.clone();
        if let Err(error) = backend.run_agent_turn(
            trace_id.clone(),
            chat_id.clone(),
            agent_id,
            prompt.clone(),
            spec,
            Vec::new(),
        ) {
            self.show_toast(ToastKind::RemoteNotice {
                message: format!("Couldn't start the remote turn: {error}"),
                warning: true,
            });
            return false;
        }
        let _ = desktop.add_chat_message(&chat_id, "user", &text_display(text, attachments));
        let _ = media;
        self.remote_traces
            .insert(trace_id, (pane_id, chat_id.clone()));
        self.begin_turn(pane_id);
        self.agent_busy = true;
        self.refresh_conversations(desktop);
        self.refresh_messages(desktop);
        true
    }

    /// Send a command decision to the remote turn, if this pane's turn is
    /// remote. Returns false when the pane has no remote trace (local path).
    pub fn send_remote_command_decision(
        &mut self,
        pane_id: u64,
        decision: CommandDecision,
    ) -> bool {
        let Some(backend) = self.remote_backend() else {
            return false;
        };
        let Some(trace_id) = self.remote_trace_for_pane(pane_id) else {
            return false;
        };
        match backend.answer_command(&trace_id, decision) {
            Ok(()) => true,
            Err(error) => {
                self.show_toast(ToastKind::RemoteNotice {
                    message: format!("Couldn't send the approval to the remote worker: {error}"),
                    warning: true,
                });
                false
            }
        }
    }

    /// Answer a remote turn's question.
    pub fn send_remote_answer_user(&mut self, pane_id: u64, answer: &str) -> bool {
        let Some(backend) = self.remote_backend() else {
            return false;
        };
        let Some(trace_id) = self.remote_trace_for_pane(pane_id) else {
            return false;
        };
        match backend.answer_user(&trace_id, answer) {
            Ok(()) => true,
            Err(error) => {
                self.show_toast(ToastKind::RemoteNotice {
                    message: format!("Couldn't answer the remote turn: {error}"),
                    warning: true,
                });
                false
            }
        }
    }

    /// Cancel a remote turn.
    pub fn send_remote_cancel(&mut self, pane_id: u64) -> bool {
        let Some(backend) = self.remote_backend() else {
            return false;
        };
        let Some(trace_id) = self.remote_trace_for_pane(pane_id) else {
            return false;
        };
        let ok = backend.cancel_run(&trace_id).is_ok();
        self.remote_traces.remove(&trace_id);
        ok
    }
}

fn text_display(text: &str, attachments: &[String]) -> String {
    if attachments.is_empty() {
        text.to_string()
    } else if text.trim().is_empty() {
        format!("Attached {} file(s)", attachments.len())
    } else {
        format!("{text}\n\nAttached {} file(s)", attachments.len())
    }
}
