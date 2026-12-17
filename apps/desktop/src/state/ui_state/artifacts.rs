//! Artifacts: the Markdown documents a conversation produced.
//!
//! Discovery is deliberately file-first. An artifact is only listed when a
//! real `.md` file exists on disk, and every field the row draws is read from
//! that file (its first heading, its timestamps) or from the agent tool call
//! that wrote it. The app keeps no placeholder rows: closing or deleting a
//! file makes its artifact disappear on the next refresh.
//!
//! Two sources feed the list:
//!
//! * write tool calls in the conversation's stored transcript, resolved
//!   against the conversation's workspace, and
//! * Markdown files in that workspace whose modification time falls inside the
//!   conversation's lifetime (a document produced by a shell command rather
//!   than a dedicated write tool).
//!
//! Refreshing happens on conversation load and after a live write tool
//! finishes, never per frame.

use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

use chrono::{DateTime, SecondsFormat, Utc};
use goble_desktop_service::DesktopState;
use goble_ui::elements::chat_content::{ChatPlan, PLAN_ARTIFACT_PREFIX};
use goble_ui::{ChatArtifact, ChatRole, ToolCall};

use super::UiState;
use crate::state::{Artifact, ArtifactSource};

/// How deeply the workspace scan walks. A document the agent wrote at the
/// workspace root or in an ordinary project directory is found; the scan does
/// not crawl an entire home directory.
const MAX_SCAN_DEPTH: usize = 5;
/// How many files one scan may visit, so a huge tree cannot stall a refresh.
const MAX_SCAN_ENTRIES: usize = 4_000;
/// The largest file whose heading and opening the artifact list reads. A
/// Markdown document past this is listed by its file name and a card with no
/// preview instead of loading the whole file.
const MAX_DOCUMENT_BYTES: u64 = 4 * 1024 * 1024;
/// A file written just before the conversation's first prompt belongs to it:
/// timestamps have sub-second ordering and a tool may prepare a file before the
/// row that names it is stored.
const CONVERSATION_START_SLACK: Duration = Duration::from_secs(5);
/// The argument keys different harnesses use for a write's target path.
const ARTIFACT_PATH_KEYS: [&str; 8] = [
    "path",
    "file_path",
    "filePath",
    "target_file",
    "notebook_path",
    "file",
    "filename",
    "destination",
];

impl UiState {
    /// Rebuild the artifact list for `conversation_id` from the files that
    /// really exist. Called when a conversation loads and when its transcript
    /// is re-read (including after an agent's write).
    pub fn refresh_artifacts(&mut self, conversation_id: &str, desktop: &DesktopState) {
        if conversation_id.trim().is_empty() {
            return;
        }
        // An artifact belongs to a real project workspace. The no-project
        // fallback (the OS home) is deliberately not treated as a workspace:
        // scanning `~/.goble` would leak every other conversation's documents
        // into this one. `None` means "files cannot belong here", not "scan
        // the home directory".
        let workspace = self.conversation_workspace(conversation_id, desktop);
        let workspace_key = workspace
            .as_deref()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default();
        let workspace = workspace.as_deref();
        // A file that no longer exists can no longer be claimed by a
        // conversation; deleting it is what removes the artifact.
        self.artifact_claims
            .retain(|path, _| std::path::Path::new(path).exists());
        if workspace.is_some() {
            self.seed_artifact_claims(&workspace_key, desktop);
        }
        let messages = desktop
            .list_chat_messages(conversation_id)
            .unwrap_or_default();
        // Each candidate carries the store row that wrote it, so the turn card
        // can be attached by ownership instead of guessing from a path alone.
        let mut candidates: Vec<(PathBuf, ArtifactSource, Option<String>)> = Vec::new();
        for message in &messages {
            let Some(tool_calls) = message.tool_calls.as_deref() else {
                continue;
            };
            let message_id = (!message.id.trim().is_empty()).then(|| message.id.clone());
            for call in ToolCall::from_llm_json(tool_calls) {
                if !is_write_call(&call) {
                    continue;
                }
                let Some(arguments) =
                    serde_json::from_str::<serde_json::Value>(&call.arguments).ok()
                else {
                    continue;
                };
                if let Some(path) = artifact_path_from_arguments(&arguments, workspace) {
                    if workspace.is_some_and(|root| is_goble_document(root, &path)) {
                        candidates.push((path, ArtifactSource::AgentWrite, message_id.clone()));
                    }
                }
            }
        }
        if let Some(workspace) = workspace {
            // A workspace-discovered document (one produced by a shell command
            // rather than a write tool) belongs to this conversation only when
            // it appeared during this conversation's lifetime. Without this
            // bound, two conversations in the same project would list each
            // other's `.goble` documents.
            let start = conversation_start(&messages);
            for path in markdown_files_in(&workspace.join(".goble")) {
                let Some(modified) = modified_at(&path) else {
                    continue;
                };
                if start.is_some_and(|start| {
                    modified
                        .checked_add(CONVERSATION_START_SLACK)
                        .is_some_and(|modified| modified < start)
                }) {
                    continue;
                }
                let Some(path) = existing_markdown_path(&path) else {
                    continue;
                };
                let key = path.to_string_lossy().into_owned();
                // A document another conversation wrote is theirs even though
                // it lives in the same project's `.goble` tree.
                if self
                    .artifact_claims
                    .get(&key)
                    .is_some_and(|owner| owner != conversation_id)
                {
                    continue;
                }
                candidates.push((path, ArtifactSource::Workspace, None));
            }
        }

        let previous_records = self
            .conversation_artifacts
            .get(conversation_id)
            .cloned()
            .unwrap_or_default();
        let mut records: Vec<Artifact> = Vec::new();
        // The turn's plan is an artifact of the conversation, but not a file:
        // it is parsed from the newest plan tool call in the stored rows. One
        // record is kept per conversation (the standing plan) and the newest
        // call replaces the previous one. A live plan update that the store has
        // not written yet survives the refresh instead of reverting.
        let stored_plan = plan_artifact_for_messages(
            conversation_id,
            &messages,
            &workspace_key,
            &previous_records,
        );
        if let Some(plan) = newest_plan_artifact(stored_plan, &previous_records, &workspace_key) {
            records.push(plan);
        }
        for (path, source, message_id) in candidates {
            let Some(path) = existing_markdown_path(&path) else {
                continue;
            };
            let key = path.to_string_lossy().into_owned();
            if records.iter().any(|record| record.path == key) {
                continue;
            }
            let previous = previous_records.iter().find(|record| {
                record.path == key && record.workspace == workspace_key
            });
            if let Some(record) = read_artifact(
                conversation_id,
                &path,
                workspace,
                source,
                message_id.as_deref(),
                previous,
            ) {
                records.push(record);
            }
        }
        records.sort_by(|left, right| {
            right
                .updated_at
                .cmp(&left.updated_at)
                .then_with(|| left.path.cmp(&right.path))
        });
        // Record this conversation's ownership and drop the path from any
        // sibling conversation's cached list. The store remains the source of
        // truth; this keeps a shared project's lists from exposing each
        // other's documents between refreshes.
        let owned: Vec<String> = records
            .iter()
            .filter(|record| record.source != ArtifactSource::Plan)
            .map(|record| record.path.clone())
            .collect();
        for path in owned {
            self.artifact_claims
                .insert(path.clone(), conversation_id.to_string());
            for (other_id, other_records) in self.conversation_artifacts.iter_mut() {
                if other_id != conversation_id {
                    other_records.retain(|record| {
                        record.source == ArtifactSource::Plan || record.path != path
                    });
                }
            }
        }
        self.conversation_artifacts
            .insert(conversation_id.to_string(), records);
    }

    /// Rebuild `artifact_claims` for a project workspace from every
    /// conversation that shares it. A `.goble` document written by another
    /// conversation must never be listed as this one's artifact; doing this
    /// once per workspace keeps the per-write refresh cheap.
    fn seed_artifact_claims(&mut self, workspace: &str, desktop: &DesktopState) {
        if self.artifact_claim_workspaces.contains(workspace) {
            return;
        }
        self.artifact_claim_workspaces.insert(workspace.to_string());
        for chat in desktop.list_chats() {
            let Some(dir) = chat
                .working_dir
                .as_deref()
                .filter(|dir| !dir.trim().is_empty())
            else {
                continue;
            };
            let Some(chat_workspace) = explicit_workspace(dir) else {
                continue;
            };
            let chat_workspace = chat_workspace.to_string_lossy().into_owned();
            if chat_workspace != workspace {
                continue;
            }
            let messages = desktop
                .list_chat_messages(&chat.id)
                .unwrap_or_default();
            for message in messages {
                let Some(tool_calls) = message.tool_calls.as_deref() else {
                    continue;
                };
                for call in ToolCall::from_llm_json(tool_calls) {
                    if !is_write_call(&call) {
                        continue;
                    }
                    let Some(arguments) =
                        serde_json::from_str::<serde_json::Value>(&call.arguments).ok()
                    else {
                        continue;
                    };
                    let Some(path) =
                        artifact_path_from_arguments(&arguments, Some(Path::new(workspace)))
                    else {
                        continue;
                    };
                    if !is_goble_document(Path::new(workspace), &path) {
                        continue;
                    }
                    if let Some(path) = existing_markdown_path(&path) {
                        self.artifact_claims.insert(
                            path.to_string_lossy().into_owned(),
                            chat.id.clone(),
                        );
                    }
                }
            }
        }
    }

    /// Record one write the live event stream just reported. The file itself is
    /// read (and must exist); a relative argument path is resolved against the
    /// pane's workspace.
    pub fn record_artifact_write(
        &mut self,
        conversation_id: &str,
        arguments: &serde_json::Value,
        workspace_hint: &str,
        message_id: Option<&str>,
    ) {
        if conversation_id.trim().is_empty() {
            return;
        }
        let Some(workspace) = explicit_workspace(workspace_hint) else {
            return;
        };
        let workspace_key = workspace.to_string_lossy().into_owned();
        let Some(path) = artifact_path_from_arguments(arguments, Some(&workspace)) else {
            return;
        };
        if !is_goble_document(&workspace, &path) {
            return;
        }
        let Some(path) = existing_markdown_path(&path) else {
            return;
        };
        let key = path.to_string_lossy().into_owned();
        let previous = self
            .conversation_artifacts
            .get(conversation_id)
            .and_then(|records| {
                records
                    .iter()
                    .find(|record| record.path == key && record.workspace == workspace_key)
            });
        let Some(record) = read_artifact(
            conversation_id,
            &path,
            Some(&workspace),
            ArtifactSource::AgentWrite,
            message_id,
            previous,
        ) else {
            return;
        };
        let records = self
            .conversation_artifacts
            .entry(conversation_id.to_string())
            .or_default();
        match records
            .iter_mut()
            .find(|existing| existing.path == record.path)
        {
            // A re-write keeps the file's original creation time.
            Some(existing) => {
                let created_at = existing.created_at.clone();
                *existing = record;
                existing.created_at = created_at;
            }
            None => records.push(record),
        }
        records.sort_by(|left, right| {
            right
                .updated_at
                .cmp(&left.updated_at)
                .then_with(|| left.path.cmp(&right.path))
        });
        // A live write claims the file for this conversation immediately; a
        // sibling conversation sharing the project must drop it on its next
        // lookup instead of showing it until a full refresh.
        self.artifact_claims
            .insert(key.clone(), conversation_id.to_string());
        for (other_id, other_records) in self.conversation_artifacts.iter_mut() {
            if other_id != conversation_id {
                other_records.retain(|record| record.path != key);
            }
        }
    }

    /// The artifacts of the conversation the active pane shows, oldest first:
    /// the order the Overview's "last four" tail reads.
    pub fn artifacts(&self) -> Vec<Artifact> {
        let conversation = self
            .pane_conversation_id(self.active_pane_id)
            .or_else(|| self.selected_id.clone());
        conversation
            .and_then(|id| self.conversation_artifacts.get(&id).cloned())
            .unwrap_or_default()
    }

    /// Attach each pane message's own turn artifacts to it: the `.goble`
    /// documents the turn's write calls named, newest first. The transcript
    /// closes the latest turn with these cards, so an artifact written in an
    /// earlier turn is never drawn again, and a turn that wrote none leaves the
    /// list empty. Matching is against the app's real artifact records: a tool
    /// call names a path, and that path must be one of the discovered files.
    pub(crate) fn attach_turn_artifacts(&mut self, pane_id: u64, conversation_id: &str) {
        let records = self
            .conversation_artifacts
            .get(conversation_id)
            .cloned()
            .unwrap_or_default();
        let Some(rt) = self.pane_runtime.get_mut(&pane_id) else {
            return;
        };
        let mut turn: Vec<ChatArtifact> = Vec::new();
        for message in rt.messages.iter_mut() {
            if message.role == ChatRole::User {
                turn.clear();
            }
            if message.role != ChatRole::Assistant {
                continue;
            }
            // A record that names its writer belongs only to that row. The
            // path fallback is for workspace-discovered documents that never
            // had a write call, not for stealing a later turn's re-write back
            // into the turn that first created the file.
            let message_id = message.id.as_deref();
            let mut matched = vec![false; records.len()];
            for (index, record) in records.iter().enumerate() {
                if record.source == ArtifactSource::Plan {
                    continue;
                }
                if let Some(owner) = record.message_id.as_deref() {
                    matched[index] = message_id == Some(owner);
                } else if message
                    .tool_calls
                    .iter()
                    .any(|call| artifact_index_for_call(&records, call) == Some(index))
                {
                    matched[index] = true;
                }
            }
            for (index, record) in records.iter().enumerate() {
                if matched[index] && !turn.iter().any(|item| item.path == record.path) {
                    turn.push(ChatArtifact::new(
                        record.path.clone(),
                        record.title.clone(),
                        record.preview.clone(),
                    ));
                }
            }
            message.artifacts = turn.clone();
        }
    }

    /// Record a live plan update: the plan tool's call is overlaid on the
    /// transcript before the store re-reads it, and the Artifacts list must
    /// reflect the same steps in the same frame. The plan's own path is stable
    /// per call, and a newer plan call replaces the previous one in the list.
    pub fn record_plan_update(
        &mut self,
        conversation_id: &str,
        pane_id: u64,
        call_id: &str,
        arguments: &str,
    ) {
        if conversation_id.trim().is_empty() {
            return;
        }
        let Some(plan) = ChatPlan::from_arguments(call_id, arguments) else {
            return;
        };
        let path = plan.artifact_path();
        let message_id = self.pane_runtime.get(&pane_id).and_then(|runtime| {
            runtime
                .messages
                .iter()
                .find(|message| message.tool_calls.iter().any(|call| call.id == call_id))
                .and_then(|message| message.id.clone())
        });
        let workspace = self
            .workspace_for_conversation(conversation_id)
            .and_then(|path| explicit_workspace(&path))
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default();
        // Nanosecond precision keeps a live update newer than the store row it
        // overlays even when both were written in the same wall-clock second.
        let now = Utc::now().to_rfc3339_opts(SecondsFormat::Nanos, true);
        let title = plan.title.clone();
        let preview = plan.progress();
        let records = self
            .conversation_artifacts
            .entry(conversation_id.to_string())
            .or_default();
        // Only the standing plan is listed: a plan call that updates the list
        // supersedes the previous artifact rather than stacking beside it, and
        // a rewritten plan keeps the standing artifact's path and created time
        // so it updates in place.
        let existing = records
            .iter()
            .find(|record| record.source == ArtifactSource::Plan)
            .cloned();
        let path = existing
            .as_ref()
            .map(|record| record.path.clone())
            .unwrap_or(path);
        let workspace = if workspace.trim().is_empty() {
            existing
                .as_ref()
                .map(|record| record.workspace.clone())
                .unwrap_or_default()
        } else {
            workspace
        };
        let created_at = existing
            .as_ref()
            .map(|record| record.created_at.clone())
            .unwrap_or_else(|| now.clone());
        let message_id = message_id.or_else(|| existing.and_then(|record| record.message_id));
        records.retain(|record| record.source != ArtifactSource::Plan);
        records.push(Artifact {
            path: path.clone(),
            display_path: path,
            workspace,
            conversation_id: conversation_id.to_string(),
            title,
            preview,
            created_at,
            updated_at: now,
            source: ArtifactSource::Plan,
            plan: Some(plan),
            message_id,
        });
        records.sort_by(|left, right| {
            right
                .updated_at
                .cmp(&left.updated_at)
                .then_with(|| left.path.cmp(&right.path))
        });
    }

    /// Focus the plan's entry in the side panel's Artifacts section and reveal
    /// the plan card in the transcript. This is the plan card's "Open" action
    /// and the Artifacts row's own click: both land on the same real plan.
    pub fn focus_plan_artifact(&mut self, path: &str) {
        if !path.starts_with(PLAN_ARTIFACT_PREFIX) {
            return;
        }
        let artifacts = self.artifacts();
        let message_id = artifacts
            .iter()
            .find(|artifact| artifact.path == path)
            .or_else(|| {
                artifacts
                    .iter()
                    .find(|artifact| artifact.source == ArtifactSource::Plan)
            })
            .and_then(|artifact| artifact.message_id.clone());
        self.open_overview_section_page("artifacts");
        if let Some(message_id) = message_id {
            self.reveal_request = Some(super::PaneMessageReveal {
                pane_id: self.active_pane_id,
                reveal: goble_ui::MessageReveal::new(message_id),
            });
        }
    }

    /// The count the section header draws.
    pub fn artifact_count(&self) -> usize {
        self.artifacts().len()
    }

    /// The pane's own working directory for a conversation, when no store row
    /// names one (a fresh pane, or a conversation loaded before its first
    /// turn).
    /// The explicit project directory a conversation's pane is bound to.
    /// The composer's no-project fallback is not an artifact workspace: it is
    /// the OS home, shared by every conversation, so using it would leak one
    /// conversation's `~/.goble` documents into another's list.
    fn workspace_for_conversation(&self, conversation_id: &str) -> Option<String> {
        self.pane_sessions
            .values()
            .find(|session| session.conversation_id == conversation_id)
            .map(|session| session.path.clone())
            .filter(|path| !path.trim().is_empty())
    }

    /// Resolve the project workspace a conversation's artifacts may come from:
    /// the store row's explicit working directory first, then the pane's own
    /// project path. A no-project conversation yields `None` rather than the
    /// home fallback.
    fn conversation_workspace(
        &self,
        conversation_id: &str,
        desktop: &DesktopState,
    ) -> Option<PathBuf> {
        let chat = desktop
            .list_chats()
            .into_iter()
            .find(|chat| chat.id == conversation_id);
        let raw = chat
            .as_ref()
            .and_then(|chat| chat.working_dir.clone())
            .filter(|dir| !dir.trim().is_empty())
            .or_else(|| self.workspace_for_conversation(conversation_id))?;
        explicit_workspace(&raw)
    }
}

/// Build the one plan artifact the conversation's stored rows carry: the
/// newest plan tool call in transcript order, with the store row that wrote it.
/// The record's path is the plan's synthetic `plan:<key>` path, and the call
/// that produced it is re-parsed from the row's own JSON so a restart and a
/// live update agree.
fn plan_artifact_for_messages(
    conversation_id: &str,
    messages: &[goble_desktop_service::ChatMessage],
    workspace: &str,
    previous: &[Artifact],
) -> Option<Artifact> {
    let mut latest: Option<(ChatPlan, String, Option<String>)> = None;
    for message in messages {
        let Some(tool_calls) = message.tool_calls.as_deref() else {
            continue;
        };
        for call in ToolCall::from_llm_json(tool_calls) {
            if let Some(plan) = ChatPlan::from_tool_call(&call) {
                latest = Some((
                    plan,
                    message.created_at.clone(),
                    (!message.id.trim().is_empty()).then(|| message.id.clone()),
                ));
            }
        }
    }
    let (plan, updated_at, message_id) = latest?;
    // The standing plan is one artifact for the conversation: a rewritten plan
    // (even under a newer tool-call id) updates the existing record in place
    // rather than minting a second path and losing the selected row's identity.
    let existing = previous
        .iter()
        .find(|record| record.source == ArtifactSource::Plan && record.workspace == workspace)
        .or_else(|| {
            previous
                .iter()
                .find(|record| record.source == ArtifactSource::Plan)
        });
    let path = existing
        .map(|record| record.path.clone())
        .unwrap_or_else(|| plan.artifact_path());
    let created_at = existing
        .map(|record| record.created_at.clone())
        .unwrap_or_else(|| updated_at.clone());
    Some(Artifact {
        path: path.clone(),
        display_path: path,
        workspace: workspace.to_string(),
        conversation_id: conversation_id.to_string(),
        title: plan.title.clone(),
        preview: plan.progress(),
        created_at,
        updated_at,
        source: ArtifactSource::Plan,
        plan: Some(plan),
        message_id,
    })
}

/// The standing plan for a conversation: the stored plan, unless a live update
/// the store has not re-read yet is newer. Only one plan is ever returned, so
/// an update can never duplicate or mix two plans in the same list.
fn newest_plan_artifact(
    stored: Option<Artifact>,
    previous: &[Artifact],
    workspace: &str,
) -> Option<Artifact> {
    let live = previous
        .iter()
        .filter(|record| record.source == ArtifactSource::Plan && record.workspace == workspace)
        .max_by(|left, right| left.updated_at.cmp(&right.updated_at));
    match (stored, live) {
        (Some(stored), Some(live)) if live.updated_at >= stored.updated_at => Some(live.clone()),
        (Some(stored), _) => Some(stored),
        (None, Some(live)) => Some(live.clone()),
        (None, None) => None,
    }
}

/// The first moment the conversation has a row: the earliest stored message's
/// time. `None` means there is nothing to bound a workspace scan by.
fn conversation_start(messages: &[goble_desktop_service::ChatMessage]) -> Option<SystemTime> {
    messages
        .iter()
        .filter_map(|message| DateTime::parse_from_rfc3339(&message.created_at).ok())
        .min()
        .map(SystemTime::from)
}

fn modified_at(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

/// Whether `path` is a harness-created document under `<workspace>/.goble`.
/// Ordinary project Markdown is not an artifact.
fn is_goble_document(workspace: &Path, path: &Path) -> bool {
    let root = std::fs::canonicalize(workspace.join(".goble"))
        .unwrap_or_else(|_| workspace.join(".goble"));
    let root = root.canonicalize().unwrap_or(root);
    let Ok(path) = path.canonicalize() else {
        return false;
    };
    path.starts_with(&root)
}

/// Resolve and verify one candidate path: it must exist, be a regular file, and
/// end in `.md`. Symlinks are canonicalized so the same file named two ways is
/// one artifact.
fn existing_markdown_path(path: &Path) -> Option<PathBuf> {
    let path = std::fs::canonicalize(path).ok()?;
    let metadata = std::fs::metadata(&path).ok()?;
    if !metadata.is_file() || !is_markdown(&path) {
        return None;
    }
    Some(path)
}

fn is_markdown(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
}

/// The record one write call names, when its argument path is one of the
/// discovered artifacts. A raw relative path is matched against the artifact's
/// workspace-relative display path as well as its absolute path.
fn artifact_index_for_call(records: &[Artifact], call: &ToolCall) -> Option<usize> {
    if !is_write_call(call) {
        return None;
    }
    let arguments: serde_json::Value = serde_json::from_str(&call.arguments).ok()?;
    let raw = path_string_in(&arguments, &ARTIFACT_PATH_KEYS)?;
    let raw = raw.strip_prefix("file://").unwrap_or(raw).trim();
    let raw = raw.trim_start_matches("./");
    records
        .iter()
        .position(|record| artifact_path_matches(record, raw))
}

/// Whether a write call's argument path names `record`. Absolute paths are
/// compared through their canonical form as well as their spelling, because
/// the stored record is canonical while a tool call may name the same file
/// through a symlink (`/tmp` vs `/private/tmp`). Relative paths are matched
/// against the `.goble`-relative display path and the path's stable suffix.
fn artifact_path_matches(record: &Artifact, raw: &str) -> bool {
    if record.source == ArtifactSource::Plan || raw.trim().is_empty() {
        return false;
    }
    let raw = raw.trim();
    let raw = raw.trim_start_matches("./");
    if Path::new(raw).is_absolute() {
        let normalized = normalize_lexically(Path::new(raw));
        if normalized.to_string_lossy() == record.path {
            return true;
        }
        if let (Ok(call_path), Ok(record_path)) = (
            std::fs::canonicalize(&normalized),
            std::fs::canonicalize(&record.path),
        ) {
            return call_path == record_path;
        }
        return false;
    }
    record.display_path.trim_start_matches("./") == raw
        || record.path.ends_with(&format!("/{raw}"))
        || record.display_path.ends_with(&format!("/{raw}"))
}

/// A workspace is only a project when it is an explicit directory other than
/// the no-project home fallback. Returns the canonical directory so the same
/// project spelled through a symlink is one scope.
fn explicit_workspace(path: &str) -> Option<PathBuf> {
    let path = path.trim();
    if path.is_empty() {
        return None;
    }
    let expanded = crate::state::expand_path(path);
    if expanded.trim().is_empty() || crate::state::is_no_project_workspace(&expanded) {
        return None;
    }
    let path = Path::new(&expanded);
    Some(
        std::fs::canonicalize(path)
            .unwrap_or_else(|_| normalize_lexically(path)),
    )
}

/// Whether a tool call is a write/edit rather than a read. The harness's
/// write-family names are matched case-insensitively; a call that recorded a
/// diff is a mutation whatever it was named.
fn is_write_call(call: &ToolCall) -> bool {
    if call
        .diff
        .as_deref()
        .is_some_and(|diff| !diff.trim().is_empty())
    {
        return true;
    }
    let name = call.name.to_ascii_lowercase();
    [
        "write", "edit", "create", "patch", "replace", "save", "append", "mkdir", "touch",
    ]
    .iter()
    .any(|word| name.contains(word))
}

/// The `.md` path a write call's arguments name, relative to `workspace` when
/// the argument is relative. Arguments from different harnesses spell the path
/// differently, so the common keys are tried before a shallow recursive walk.
fn artifact_path_from_arguments(
    arguments: &serde_json::Value,
    workspace: Option<&Path>,
) -> Option<PathBuf> {
    let raw = path_string_in(arguments, &ARTIFACT_PATH_KEYS)?;
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let raw = raw.strip_prefix("file://").unwrap_or(raw);
    let path = Path::new(raw);
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        workspace?.join(path)
    };
    let path = normalize_lexically(&path);
    is_markdown(&path).then_some(path)
}

fn path_string_in<'a>(value: &'a serde_json::Value, keys: &[&str]) -> Option<&'a str> {
    let object = value.as_object()?;
    for key in keys {
        if let Some(path) = object.get(*key).and_then(serde_json::Value::as_str) {
            if !path.trim().is_empty() {
                return Some(path);
            }
        }
    }
    for nested in object.values() {
        if let Some(path) = path_string_in(nested, keys) {
            return Some(path);
        }
    }
    None
}

/// Remove `.` and resolve `..` without touching the filesystem, so the path
/// can be canonicalized once existence is checked.
fn normalize_lexically(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Every `.md` file under `root`, skipping the directories that hold generated
/// or tool-owned content rather than the conversation's documents.
fn markdown_files_in(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut visited = 0usize;
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        if depth > MAX_SCAN_DEPTH || visited >= MAX_SCAN_ENTRIES {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            visited += 1;
            if visited >= MAX_SCAN_ENTRIES {
                break;
            }
            let path = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') || matches!(name.as_ref(), "target" | "node_modules") {
                continue;
            }
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                stack.push((path, depth + 1));
            } else if file_type.is_file() && is_markdown(&path) {
                found.push(path);
            }
        }
    }
    found
}

/// The path an artifact row shows: workspace-relative `.goble/...`, never the
/// absolute path used to open the file. The workspace may be spelled
/// differently from the canonical path stored in the record (symlinks), so
/// compare canonical forms and fall back to the stable `.goble` root.
fn artifact_display_path(path: &Path, workspace: Option<&Path>) -> String {
    let relative = workspace.and_then(|workspace| {
        let workspace =
            std::fs::canonicalize(workspace).unwrap_or_else(|_| workspace.to_path_buf());
        path.strip_prefix(&workspace).ok().map(Path::to_path_buf)
    });
    let relative = relative.or_else(|| {
        path.components()
            .position(|component| component.as_os_str() == ".goble")
            .map(|index| path.components().skip(index).collect::<PathBuf>())
    });
    match relative {
        Some(relative) => relative.to_string_lossy().replace('\\', "/"),
        None => crate::state::display_path(&path.to_string_lossy()),
    }
}

/// Read one real file into the row the section draws. `previous` supplies the
/// creation time when the filesystem does not report one, so a re-read never
/// changes a document's "created" stamp.
fn read_artifact(
    conversation_id: &str,
    path: &Path,
    workspace: Option<&Path>,
    source: ArtifactSource,
    message_id: Option<&str>,
    previous: Option<&Artifact>,
) -> Option<Artifact> {
    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_file() {
        return None;
    }
    let modified = metadata.modified().ok()?;
    let created = metadata.created().ok().or_else(|| {
        previous
            .and_then(|record| DateTime::parse_from_rfc3339(&record.created_at).ok())
            .map(SystemTime::from)
    });
    let created = created.unwrap_or(modified);
    let path_string = path.to_string_lossy().into_owned();
    let display_path = artifact_display_path(path, workspace);
    let workspace = workspace
        .map(|workspace| workspace.to_string_lossy().into_owned())
        .unwrap_or_default();
    let document = read_document_text(path, metadata.len());
    let title = document
        .as_deref()
        .and_then(first_heading)
        .unwrap_or_else(|| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path_string.clone())
        });
    let preview = document.as_deref().map(opening_text).unwrap_or_default();
    Some(Artifact {
        path: path_string,
        display_path,
        workspace,
        conversation_id: conversation_id.to_string(),
        title,
        preview,
        created_at: rfc3339(created),
        updated_at: rfc3339(modified),
        source,
        plan: None,
        message_id: message_id.map(str::to_string),
    })
}

fn read_document_text(path: &Path, length: u64) -> Option<String> {
    if length > MAX_DOCUMENT_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The document's opening prose, stripped of Markdown syntax and cut to its
/// first three non-empty body lines. A title heading, front matter, fenced
/// code, tables and rules open the document structurally, not as prose, so they
/// contribute no preview line; the card draws the text the reader would meet
/// after them.
pub(crate) fn opening_text(text: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut in_fence = false;
    let mut in_front_matter = false;
    for (index, raw) in text.lines().enumerate() {
        let trimmed = raw.trim();
        if index == 0 && trimmed == "---" {
            in_front_matter = true;
            continue;
        }
        if in_front_matter {
            if trimmed == "---" {
                in_front_matter = false;
            }
            continue;
        }
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence || trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('#')
            || trimmed.starts_with('|')
            || trimmed.starts_with("---")
            || trimmed.starts_with("***")
            || trimmed.starts_with("___")
        {
            continue;
        }
        let mut line = trimmed;
        // A quote, list item or task marker belongs to the structure; the
        // words after it are prose.
        while let Some(rest) = line.strip_prefix('>') {
            line = rest.trim_start();
        }
        if let Some(rest) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            line = rest.trim_start();
        }
        if let Some(rest) = line
            .strip_prefix("+ ")
            .or_else(|| line.strip_prefix("[ ] "))
            .or_else(|| line.strip_prefix("[x] "))
            .or_else(|| line.strip_prefix("[X] "))
        {
            line = rest.trim_start();
        }
        if let Some((marker, rest)) = line.split_once(". ") {
            if !marker.is_empty() && marker.chars().all(|c| c.is_ascii_digit()) {
                line = rest.trim_start();
            }
        }
        let plain = strip_inline_markdown(line);
        if plain.trim().is_empty() {
            continue;
        }
        lines.push(plain.trim().to_string());
        if lines.len() == 3 {
            break;
        }
    }
    lines.join(" ")
}

/// Strip the inline Markdown the opening text can carry: emphasis markers,
/// inline-code backticks, link/image destinations, HTML tags and escapes. The
/// words the document actually shows are kept; the syntax around them is not.
fn strip_inline_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut index = 0usize;
    while index < chars.len() {
        let character = chars[index];
        match character {
            '`' => index += 1,
            '*' | '_' | '~' => index += 1,
            '\\' if index + 1 < chars.len() => {
                out.push(chars[index + 1]);
                index += 2;
            }
            '<' => {
                // An HTML tag is markup; a bare comparison is text. Only a tag
                // with a close is dropped.
                if let Some(close) = chars[index + 1..].iter().position(|c| *c == '>') {
                    let tag: String = chars[index + 1..index + 1 + close].iter().collect();
                    if tag.starts_with('/')
                        || tag.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
                    {
                        index += close + 2;
                        continue;
                    }
                }
                out.push(character);
                index += 1;
            }
            '!' if chars.get(index + 1) == Some(&'[') => {
                if let Some((label, next)) = markdown_label(&chars, index + 1) {
                    out.push_str(&strip_inline_markdown(&label));
                    index = next;
                } else {
                    out.push(character);
                    index += 1;
                }
            }
            '[' => {
                if let Some((label, next)) = markdown_label(&chars, index) {
                    out.push_str(&strip_inline_markdown(&label));
                    index = next;
                } else {
                    out.push(character);
                    index += 1;
                }
            }
            _ => {
                out.push(character);
                index += 1;
            }
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The label and the index past `[label](destination)` when `[` starts one.
fn markdown_label(chars: &[char], open: usize) -> Option<(String, usize)> {
    let close = chars[open + 1..].iter().position(|c| *c == ']')? + open + 1;
    if chars.get(close + 1) != Some(&'(') {
        return None;
    }
    let destination_end = chars[close + 2..].iter().position(|c| *c == ')')? + close + 2;
    let label: String = chars[open + 1..close].iter().collect();
    Some((label, destination_end + 1))
}

/// The document's first heading: an ATX `#` heading (outside a fenced code
/// block), or a Setext heading underlined with `=`/`-`. Inline Markdown is
/// kept as written; the row's text renderer is what draws it.
fn first_heading(text: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    let mut in_fence = false;
    for (index, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        let hashes = trimmed
            .chars()
            .take_while(|character| *character == '#')
            .count();
        if (1..=6).contains(&hashes) {
            let rest = &trimmed[hashes..];
            if rest.starts_with(' ') || rest.starts_with('\t') {
                let title = rest.trim().trim_end_matches('#').trim();
                if !title.is_empty() {
                    return Some(title.to_string());
                }
            }
        }
        // Setext: a non-empty line followed by a run of `=` or `-`.
        if !trimmed.is_empty() {
            if let Some(next) = lines.get(index + 1) {
                let underline = next.trim();
                if !underline.is_empty()
                    && underline
                        .chars()
                        .all(|character| character == '=' || character == '-')
                {
                    return Some(trimmed.to_string());
                }
            }
        }
    }
    None
}

fn rfc3339(time: SystemTime) -> String {
    DateTime::<Utc>::from(time).to_rfc3339_opts(SecondsFormat::Secs, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_heading_skips_fenced_code_and_keeps_setext() {
        assert_eq!(
            first_heading("intro\n\n```sh\n# not a heading\n```\n\n## Real **title**"),
            Some("Real **title**".to_string())
        );
        assert_eq!(
            first_heading("Document\n========\n\nbody"),
            Some("Document".to_string())
        );
        assert_eq!(first_heading("```\n# fenced\n```\nbody"), None);
    }

    #[test]
    fn the_artifact_row_keeps_the_relative_dot_goble_display_path() {
        assert_eq!(
            artifact_display_path(
                Path::new("/tmp/workspace/.goble/report.md"),
                Some(Path::new("/tmp/workspace"))
            ),
            ".goble/report.md"
        );
        // Even without a workspace (or through a symlinked spelling), the
        // stable `.goble` root keeps the row relative; the open path is
        // untouched and stays absolute.
        assert_eq!(
            artifact_display_path(Path::new("/elsewhere/.goble/report.md"), None),
            ".goble/report.md"
        );
    }

    /// A harness document under `<workspace>/.goble` is tied to the
    /// conversation by its write call. Removing the file removes the artifact:
    /// the list never keeps a path the disk no longer has.
    #[test]
    fn a_write_call_discovers_a_real_file_and_a_deleted_file_disappears() {
        use goble_core::store::Store;
        use goble_desktop_service::{DesktopState, ThreadStore};

        let dir = tempfile::tempdir().expect("temp dir");
        let desktop = DesktopState::new(
            Store::open_in_memory().expect("store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        );
        let workspace = dir.path().join("workspace");
        std::fs::create_dir_all(&workspace).expect("workspace");
        let goble_dir = workspace.join(".goble");
        std::fs::create_dir_all(&goble_dir).expect(".goble dir");
        let document = goble_dir.join("outside.md");
        std::fs::write(&document, "# Outside Report\n\nDetails.\n").expect("seed document");
        // An ordinary workspace Markdown file must never become an artifact.
        std::fs::write(workspace.join("notes.md"), "# Project Notes\n").expect("root note");
        let chat = desktop.create_chat("Docs", None, None).expect("chat");
        desktop
            .set_chat_working_dir(&chat, workspace.to_str().expect("workspace"))
            .expect("working dir");
        let now = chrono::Utc::now().to_rfc3339();
        let store = desktop.store_clone();
        store
            .insert_chat_message("u1", &chat, "user", "write it", None, &now)
            .expect("user row");
        let tool_calls = serde_json::json!([{
            "id": "w1",
            "name": "write_file",
            "arguments": { "path": document.to_string_lossy() },
            "status": "finished"
        }])
        .to_string();
        store
            .insert_chat_message("a1", &chat, "assistant", "done", Some(&tool_calls), &now)
            .expect("assistant row");

        let mut state = UiState::mock();
        state.selected_id = Some(chat.clone());
        let active = state.active_pane_id;
        state
            .pane_sessions
            .entry(active)
            .or_default()
            .conversation_id = chat.clone();
        state.pane_sessions.entry(active).or_default().path =
            workspace.to_string_lossy().into_owned();
        state.refresh_artifacts(&chat, &desktop);
        let records = state
            .conversation_artifacts
            .get(&chat)
            .cloned()
            .expect("records");
        assert_eq!(records.len(), 1, "only the written document is listed");
        assert_eq!(records[0].title, "Outside Report");
        assert_eq!(records[0].source, ArtifactSource::AgentWrite);
        assert_eq!(
            records[0].display_path, ".goble/outside.md",
            "the row keeps the workspace-relative .goble path"
        );
        assert!(
            Path::new(&records[0].path).is_absolute(),
            "the open path stays absolute while the row is relative"
        );
        assert!(
            records.iter().all(|record| record.title != "Project Notes"),
            "ordinary workspace Markdown is not an artifact"
        );
        assert!(!records[0].created_at.is_empty());
        assert!(!records[0].updated_at.is_empty());

        std::fs::remove_file(&document).expect("remove document");
        state.refresh_artifacts(&chat, &desktop);
        assert!(
            state
                .conversation_artifacts
                .get(&chat)
                .is_none_or(|records| records.is_empty()),
            "a deleted file is no longer an artifact"
        );
    }

    /// The opening text is the document's prose, not its Markdown: headings,
    /// fences and markers are skipped, inline syntax is stripped, and only the
    /// first three body lines are kept.
    #[test]
    fn the_opening_text_is_plain_prose_from_the_first_three_lines() {
        let document = "# Title\n\n**Bold** and `code`, a [link](https://example.com).\n- second *line*\n> third [one](/x)\nfourth body line.\n";
        assert_eq!(
            opening_text(document),
            "Bold and code, a link. second line third one"
        );
        assert_eq!(opening_text("# Only a title\n"), "");
        assert_eq!(
            opening_text("---\ntitle: hidden\n---\n\nReal &#39;text&#39;."),
            "Real &#39;text&#39;."
        );
    }

    /// An artifact card is per turn: the write call of an earlier turn never
    /// lights the current turn's card, and a turn with no write leaves the
    /// message's artifact list empty even though the conversation has records.
    #[test]
    fn turn_artifacts_attach_only_to_the_turn_that_wrote_them() {
        use goble_core::store::Store;
        use goble_desktop_service::{DesktopState, ThreadStore};

        let dir = tempfile::tempdir().expect("temp dir");
        let desktop = DesktopState::new(
            Store::open_in_memory().expect("store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        );
        let workspace = dir.path().join("workspace");
        let goble_dir = workspace.join(".goble");
        std::fs::create_dir_all(&goble_dir).expect("workspace");
        let earlier = goble_dir.join("earlier.md");
        let later = goble_dir.join("later.md");
        std::fs::write(
            &earlier,
            "# Earlier note\n\nThe earlier turn's opening text.\n",
        )
        .expect("earlier document");
        std::fs::write(&later, "# Later note\n\nThe later turn's opening text.\n")
            .expect("later document");
        let chat = desktop.create_chat("Docs", None, None).expect("chat");
        desktop
            .set_chat_working_dir(&chat, workspace.to_str().expect("workspace"))
            .expect("working dir");
        let store = desktop.store_clone();
        let call = |path: &Path| {
            serde_json::json!([{
                "id": "w1",
                "name": "write_file",
                "arguments": { "path": path.to_string_lossy() },
                "status": "finished"
            }])
            .to_string()
        };
        for (id, role, content, calls, at) in [
            (
                "u1",
                "user",
                "write the first note",
                None,
                "2026-01-01T00:00:00Z",
            ),
            (
                "a1",
                "assistant",
                "first done",
                Some(call(&earlier)),
                "2026-01-01T00:00:01Z",
            ),
            (
                "u2",
                "user",
                "now the second note",
                None,
                "2026-01-01T00:00:02Z",
            ),
            (
                "a2",
                "assistant",
                "second done",
                Some(call(&later)),
                "2026-01-01T00:00:03Z",
            ),
            (
                "u3",
                "user",
                "just answer this one",
                None,
                "2026-01-01T00:00:04Z",
            ),
            ("a3", "assistant", "answered", None, "2026-01-01T00:00:05Z"),
        ] {
            store
                .insert_chat_message(id, &chat, role, content, calls.as_deref(), at)
                .expect("store row");
        }

        // The test's "home" is a temporary directory with its own unrelated
        // `~/.goble` documents. A no-project fallback must never turn those
        // into this conversation's artifacts.
        let home = tempfile::tempdir().expect("temp home");
        let home_goble = home.path().join(".goble");
        std::fs::create_dir_all(&home_goble).expect("home .goble");
        for index in 1..=22 {
            std::fs::write(
                home_goble.join(format!("home-{index:02}.md")),
                format!("# Unrelated home artifact {index:02}\n"),
            )
            .expect("home document");
        }

        let mut state = UiState::mock();
        state.composer_path = home.path().to_string_lossy().into_owned();
        state.selected_id = Some(chat.clone());
        let active = state.active_pane_id;
        state
            .pane_sessions
            .entry(active)
            .or_default()
            .conversation_id = chat.clone();
        state.pane_sessions.entry(active).or_default().path =
            workspace.to_string_lossy().into_owned();
        state.refresh_pane(active, &chat, &desktop);
        let records = state
            .conversation_artifacts
            .get(&chat)
            .cloned()
            .expect("records");
        assert_eq!(records.len(), 2, "exactly this turn's two documents: {records:?}");
        assert_eq!(
            records
                .iter()
                .map(|record| record.title.as_str())
                .collect::<std::collections::BTreeSet<_>>(),
            std::collections::BTreeSet::from(["Earlier note", "Later note"])
        );
        let messages = &state.pane_runtime.get(&active).expect("pane").messages;
        let message = |id: &str| {
            messages
                .iter()
                .find(|message| message.id.as_deref() == Some(id))
                .unwrap_or_else(|| panic!("{id} is in the transcript"))
        };
        let first = &message("a1").artifacts;
        assert_eq!(
            first.len(),
            1,
            "the first turn's write attaches its one document"
        );
        assert_eq!(first[0].title, "Earlier note");
        assert_eq!(first[0].preview, "The earlier turn's opening text.");
        let second = &message("a2").artifacts;
        assert_eq!(second.len(), 1, "the second turn's own document");
        assert_eq!(second[0].title, "Later note");
        assert!(
            message("a3").artifacts.is_empty(),
            "a turn that wrote nothing draws no card, even though the conversation has artifacts"
        );
    }

    /// Every artifact is owned by one project/workspace and one conversation.
    /// Switching the active conversation switches the set, and a project's
    /// refresh never picks up its sibling project's documents.
    #[test]
    fn artifacts_are_scoped_to_the_project_workspace_and_conversation() {
        use goble_core::store::Store;
        use goble_desktop_service::{DesktopState, ThreadStore};

        let dir = tempfile::tempdir().expect("temp dir");
        let desktop = DesktopState::new(
            Store::open_in_memory().expect("store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        );
        let make_project = |name: &str, title: &str| {
            let workspace = dir.path().join(name);
            let goble = workspace.join(".goble");
            std::fs::create_dir_all(&goble).expect("project .goble");
            std::fs::write(
                goble.join("report.md"),
                format!("# {title}\n\n{title} body.\n"),
            )
            .expect("project document");
            let chat = desktop.create_chat(title, None, None).expect("chat");
            desktop
                .set_chat_working_dir(&chat, workspace.to_str().expect("workspace"))
                .expect("working dir");
            let now = "2026-01-01T00:00:00Z";
            let store = desktop.store_clone();
            store
                .insert_chat_message(&format!("{name}-u"), &chat, "user", "write it", None, now)
                .expect("user row");
            let calls = serde_json::json!([{
                "id": format!("{name}-write"),
                "name": "write_file",
                "arguments": { "path": goble.join("report.md").to_string_lossy() },
                "status": "finished"
            }])
            .to_string();
            store
                .insert_chat_message(
                    &format!("{name}-a"),
                    &chat,
                    "assistant",
                    "done",
                    Some(&calls),
                    "2026-01-01T00:00:01Z",
                )
                .expect("assistant row");
            (chat, workspace)
        };
        let (alpha, alpha_workspace) = make_project("project-alpha", "Alpha report");
        let (beta, beta_workspace) = make_project("project-beta", "Beta report");

        let mut state = UiState::mock();
        let active = state.active_pane_id;
        let select = |state: &mut UiState, chat: &str, workspace: &Path| {
            state.selected_id = Some(chat.to_string());
            let session = state.pane_sessions.entry(active).or_default();
            session.conversation_id = chat.to_string();
            session.path = workspace.to_string_lossy().into_owned();
            state.refresh_pane(active, chat, &desktop);
        };

        select(&mut state, &alpha, &alpha_workspace);
        let artifacts = state.artifacts();
        assert_eq!(artifacts.len(), 1, "alpha shows only alpha's document");
        assert_eq!(artifacts[0].title, "Alpha report");
        assert_eq!(
            artifacts[0].workspace,
            std::fs::canonicalize(&alpha_workspace)
                .expect("canonical alpha")
                .to_string_lossy()
        );
        assert_eq!(artifacts[0].conversation_id, alpha);
        assert_eq!(artifacts[0].message_id.as_deref(), Some("project-alpha-a"));

        select(&mut state, &beta, &beta_workspace);
        let artifacts = state.artifacts();
        assert_eq!(artifacts.len(), 1, "beta shows only beta's document");
        assert_eq!(artifacts[0].title, "Beta report");
        assert_eq!(artifacts[0].conversation_id, beta);
        assert!(
            artifacts.iter().all(|artifact| artifact.title != "Alpha report"),
            "switching projects switches the artifact set"
        );

        // Switching back is a lookup, not a rescan: alpha's cached row is
        // still exactly its own document.
        select(&mut state, &alpha, &alpha_workspace);
        let artifacts = state.artifacts();
        assert_eq!(artifacts.len(), 1);
        assert_eq!(artifacts[0].title, "Alpha report");
        assert_eq!(
            state
                .conversation_artifacts
                .get(&beta)
                .expect("beta records")
                .len(),
            1,
            "beta's records are not mixed into alpha's list"
        );
    }

    /// Two conversations can share one project directory. The document each
    /// one wrote belongs to that conversation's turn, not to the workspace's
    /// list as a whole.
    #[test]
    fn conversations_sharing_a_project_do_not_see_each_others_artifacts() {
        use goble_core::store::Store;
        use goble_desktop_service::{DesktopState, ThreadStore};

        let dir = tempfile::tempdir().expect("temp dir");
        let desktop = DesktopState::new(
            Store::open_in_memory().expect("store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        );
        let workspace = dir.path().join("shared-project");
        std::fs::create_dir_all(workspace.join(".goble")).expect("project .goble");
        let make_conversation = |name: &str, file: &str, title: &str| {
            let document = workspace.join(".goble").join(file);
            std::fs::write(&document, format!("# {title}\n\n{title} body.\n"))
                .expect("document");
            let chat = desktop.create_chat(title, None, None).expect("chat");
            desktop
                .set_chat_working_dir(&chat, workspace.to_str().expect("workspace"))
                .expect("working dir");
            let store = desktop.store_clone();
            store
                .insert_chat_message(
                    &format!("{name}-u"),
                    &chat,
                    "user",
                    "write it",
                    None,
                    "2026-01-01T00:00:00Z",
                )
                .expect("user row");
            let calls = serde_json::json!([{
                "id": format!("{name}-write"),
                "name": "write_file",
                "arguments": { "path": document.to_string_lossy() },
                "status": "finished"
            }])
            .to_string();
            store
                .insert_chat_message(
                    &format!("{name}-a"),
                    &chat,
                    "assistant",
                    "done",
                    Some(&calls),
                    "2026-01-01T00:00:01Z",
                )
                .expect("assistant row");
            chat
        };
        let first = make_conversation("first", "first.md", "First conversation note");
        let second = make_conversation("second", "second.md", "Second conversation note");

        let mut state = UiState::mock();
        let active = state.active_pane_id;
        let select = |state: &mut UiState, chat: &str| {
            state.selected_id = Some(chat.to_string());
            let session = state.pane_sessions.entry(active).or_default();
            session.conversation_id = chat.to_string();
            session.path = workspace.to_string_lossy().into_owned();
            state.refresh_pane(active, chat, &desktop);
        };

        select(&mut state, &first);
        assert_eq!(
            state
                .artifacts()
                .iter()
                .map(|record| record.title.as_str())
                .collect::<Vec<_>>(),
            vec!["First conversation note"],
            "the first conversation lists exactly its own document"
        );
        select(&mut state, &second);
        assert_eq!(
            state
                .artifacts()
                .iter()
                .map(|record| record.title.as_str())
                .collect::<Vec<_>>(),
            vec!["Second conversation note"],
            "the sibling's document is claimed by the conversation that wrote it"
        );
        // Switching back after the sibling refreshed must not have kept the
        // sibling's document in the first conversation's cached list.
        state.selected_id = Some(first.clone());
        state.pane_sessions.entry(active).or_default().conversation_id = first;
        assert_eq!(
            state
                .artifacts()
                .iter()
                .map(|record| record.title.as_str())
                .collect::<Vec<_>>(),
            vec!["First conversation note"]
        );
    }

    #[test]
    fn only_markdown_write_paths_become_artifacts() {
        let args = serde_json::json!({ "path": "reports/summary.md" });
        let workspace = Path::new("/tmp/workspace");
        assert_eq!(
            artifact_path_from_arguments(&args, Some(workspace)),
            Some(PathBuf::from("/tmp/workspace/reports/summary.md"))
        );
        let text = serde_json::json!({ "path": "src/main.rs" });
        assert_eq!(artifact_path_from_arguments(&text, Some(workspace)), None);
    }
}

#[cfg(test)]
mod plan_artifact_tests {
    use super::*;
    use goble_core::store::Store;
    use goble_desktop_service::{DesktopState, ThreadStore};

    /// A conversation pinned to its own empty temporary project. The artifact
    /// list is scoped to that project, so a document in the developer's home
    /// `.goble` directory (the fixture's fallback workspace) cannot leak into
    /// the set this case asserts.
    fn desktop_with_plan() -> (std::sync::Arc<DesktopState>, String, tempfile::TempDir) {
        let dir = tempfile::tempdir().expect("temp dir");
        let desktop = DesktopState::new(
            Store::open_in_memory().expect("store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        );
        let workspace = dir.path().join("workspace");
        std::fs::create_dir_all(&workspace).expect("workspace");
        let chat = desktop.create_chat("Plan", None, None).expect("chat");
        desktop
            .set_chat_working_dir(&chat, workspace.to_str().expect("workspace"))
            .expect("working dir");
        let store = desktop.store_clone();
        store
            .insert_chat_message(
                "u1",
                &chat,
                "user",
                "plan the work",
                None,
                "2026-01-01T00:00:00Z",
            )
            .expect("user row");
        let calls = serde_json::json!([{
            "id": "plan-1",
            "name": "update_plan",
            "arguments": {
                "explanation": "Ship the artifact",
                "plan": [
                    { "step": "Parse the call", "status": "completed" },
                    { "step": "Render the card", "status": "in_progress" },
                    { "step": "Add tests", "status": "pending" }
                ]
            },
            "status": "finished"
        }])
        .to_string();
        store
            .insert_chat_message(
                "a1",
                &chat,
                "assistant",
                "working",
                Some(&calls),
                "2026-01-01T00:00:01Z",
            )
            .expect("assistant row");
        (desktop, chat, dir)
    }

    /// 1166: a plan tool call is an artifact of the turn, in the same list the
    /// Artifacts UI already draws, with its title, status and steps.
    #[test]
    fn a_plan_call_lists_as_an_artifact_and_updates_live() {
        let (desktop, chat, _dir) = desktop_with_plan();
        // A no-project conversation must not scan the OS home's `.goble`; the
        // fixture gives that fallback a real directory with unrelated files.
        let home = tempfile::tempdir().expect("temp home");
        let home_goble = home.path().join(".goble");
        std::fs::create_dir_all(&home_goble).expect("home .goble");
        for index in 1..=22 {
            std::fs::write(
                home_goble.join(format!("home-{index:02}.md")),
                format!("# Unrelated home artifact {index:02}\n"),
            )
            .expect("home document");
        }
        let mut state = UiState::mock();
        state.composer_path = home.path().to_string_lossy().into_owned();
        state.selected_id = Some(chat.clone());
        let active = state.active_pane_id;
        state
            .pane_sessions
            .entry(active)
            .or_default()
            .conversation_id = chat.clone();
        state.refresh_artifacts(&chat, &desktop);
        let records = state
            .conversation_artifacts
            .get(&chat)
            .cloned()
            .expect("records");
        assert_eq!(
            records.len(),
            1,
            "exactly the plan, never the home's documents: {records:?}"
        );
        let record = &records[0];
        assert_eq!(record.source, ArtifactSource::Plan);
        assert_eq!(record.title, "Ship the artifact");
        assert_eq!(record.message_id.as_deref(), Some("a1"));
        let plan = record.plan.as_ref().expect("the plan travels with it");
        assert_eq!(plan.steps.len(), 3);
        assert_eq!(plan.done_count(), 1);
        assert_eq!(record.path, "plan:plan-1");
        assert_eq!(record.preview, "1/3 · In progress");

        // A live update of the SAME plan call keeps its key and row in place.
        // The pane is bound to the same workspace the store names, so the live
        // record joins the conversation's artifact set.
        state.set_active_pane_path(_dir.path().join("workspace").to_string_lossy().into_owned());
        state.record_plan_update(
            &chat,
            active,
            "plan-1",
            r#"{"explanation":"Ship the artifact","plan":[{"step":"Parse the call","status":"completed"},{"step":"Render the card","status":"completed"},{"step":"Add tests","status":"in_progress"}]}"#,
        );
        let records = state
            .conversation_artifacts
            .get(&chat)
            .cloned()
            .expect("records");
        let plans: Vec<&Artifact> = records
            .iter()
            .filter(|record| record.source == ArtifactSource::Plan)
            .collect();
        assert_eq!(plans.len(), 1, "one standing plan: {records:?}");
        assert_eq!(plans[0].path, "plan:plan-1");
        assert_eq!(plans[0].preview, "2/3 · In progress");
        assert_eq!(plans[0].plan.as_ref().expect("plan").done_count(), 2);

        // The store has not re-read the live call yet; a refresh must preserve
        // the same live row instead of reverting to the stale stored plan.
        state.refresh_artifacts(&chat, &desktop);
        let plans: Vec<&Artifact> = state
            .conversation_artifacts
            .get(&chat)
            .expect("records")
            .iter()
            .filter(|record| record.source == ArtifactSource::Plan)
            .collect();
        assert_eq!(plans.len(), 1, "still one plan after refresh");
        assert_eq!(plans[0].path, "plan:plan-1");
        assert_eq!(plans[0].preview, "2/3 · In progress");

        // A newer plan call replaces the standing plan with the rewritten list.
        state.record_plan_update(
            &chat,
            active,
            "plan-2",
            r#"{"explanation":"Ship the artifact","plan":[{"step":"Parse the call","status":"completed"},{"step":"Render the card","status":"completed"}]}"#,
        );
        let records = state
            .conversation_artifacts
            .get(&chat)
            .cloned()
            .expect("records");
        let plans: Vec<&Artifact> = records
            .iter()
            .filter(|record| record.source == ArtifactSource::Plan)
            .collect();
        assert_eq!(
            plans.len(),
            1,
            "a newer plan replaces the old one: {records:?}"
        );
        assert_eq!(
            plans[0].path, "plan:plan-1",
            "the standing plan updates in place, keeping its artifact path"
        );
        assert_eq!(plans[0].preview, "2/2 · Done");
        assert_eq!(plans[0].plan.as_ref().expect("plan").done_count(), 2);

        // Opening the plan artifact focuses the side panel's Artifacts section.
        state.open_artifact("plan:plan-2".to_string());
        assert!(
            state.right_sidebar_open,
            "the side panel is open on the plan"
        );
        assert_eq!(
            state.overview_section_page.as_deref(),
            Some("artifacts"),
            "the Artifacts full page is open"
        );
        assert_eq!(
            state.active_side_tab_kind(),
            super::super::SideTabKind::Overview
        );
    }
}
