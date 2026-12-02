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
use goble_ui::ToolCall;

use super::UiState;
use crate::state::{Artifact, ArtifactSource};

/// How deeply the workspace scan walks. A document the agent wrote at the
/// workspace root or in an ordinary project directory is found; the scan does
/// not crawl an entire home directory.
const MAX_SCAN_DEPTH: usize = 5;
/// How many files one scan may visit, so a huge tree cannot stall a refresh.
const MAX_SCAN_ENTRIES: usize = 4_000;
/// The largest file whose heading the artifact list reads. A Markdown document
/// past this is listed by its file name instead of loading the whole file.
const MAX_HEADING_BYTES: u64 = 4 * 1024 * 1024;
/// A file written just before the conversation's first prompt belongs to it:
/// timestamps have sub-second ordering and a tool may prepare a file before the
/// row that names it is stored.
const CONVERSATION_START_SLACK: Duration = Duration::from_secs(5);

impl UiState {
    /// Rebuild the artifact list for `conversation_id` from the files that
    /// really exist. Called when a conversation loads and when its transcript
    /// is re-read (including after an agent's write).
    pub fn refresh_artifacts(&mut self, conversation_id: &str, desktop: &DesktopState) {
        if conversation_id.trim().is_empty() {
            return;
        }
        let chat = desktop
            .list_chats()
            .into_iter()
            .find(|chat| chat.id == conversation_id);
        let workspace = chat
            .as_ref()
            .and_then(|chat| chat.working_dir.clone())
            .filter(|dir| !dir.trim().is_empty())
            .or_else(|| self.workspace_for_conversation(conversation_id));
        let workspace = workspace.map(|dir| crate::state::expand_path(&dir));
        let workspace = workspace.as_deref().map(Path::new);
        let messages = desktop
            .list_chat_messages(conversation_id)
            .unwrap_or_default();
        let started_at = conversation_start(&messages);

        let mut candidates: Vec<(PathBuf, ArtifactSource)> = Vec::new();
        for message in &messages {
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
                if let Some(path) = artifact_path_from_arguments(&arguments, workspace) {
                    if workspace.is_some_and(|root| is_goble_document(root, &path)) {
                        candidates.push((path, ArtifactSource::AgentWrite));
                    }
                }
            }
        }
        if let Some(workspace) = workspace {
            for path in markdown_files_in(&workspace.join(".goble")) {
                let Some(modified) = modified_at(&path) else {
                    continue;
                };
                if started_at.is_none_or(|start| modified + CONVERSATION_START_SLACK >= start) {
                    candidates.push((path, ArtifactSource::Workspace));
                }
            }
        }

        let mut records: Vec<Artifact> = Vec::new();
        for (path, source) in candidates {
            let Some(path) = existing_markdown_path(&path) else {
                continue;
            };
            let key = path.to_string_lossy().into_owned();
            if records.iter().any(|record| record.path == key) {
                continue;
            }
            let previous = self
                .conversation_artifacts
                .get(conversation_id)
                .and_then(|records| records.iter().find(|record| record.path == key));
            if let Some(record) = read_artifact(conversation_id, &path, workspace, source, previous)
            {
                records.push(record);
            }
        }
        records.sort_by(|left, right| {
            right
                .updated_at
                .cmp(&left.updated_at)
                .then_with(|| left.path.cmp(&right.path))
        });
        self.conversation_artifacts
            .insert(conversation_id.to_string(), records);
    }

    /// Record one write the live event stream just reported. The file itself is
    /// read (and must exist); a relative argument path is resolved against the
    /// pane's workspace.
    pub fn record_artifact_write(
        &mut self,
        conversation_id: &str,
        arguments: &serde_json::Value,
        workspace_hint: &str,
    ) {
        if conversation_id.trim().is_empty() {
            return;
        }
        let workspace =
            (!workspace_hint.trim().is_empty()).then(|| crate::state::expand_path(workspace_hint));
        let workspace = workspace.as_deref().map(Path::new);
        let Some(path) = artifact_path_from_arguments(arguments, workspace) else {
            return;
        };
        if !workspace.is_some_and(|root| is_goble_document(root, &path)) {
            return;
        }
        let Some(path) = existing_markdown_path(&path) else {
            return;
        };
        let key = path.to_string_lossy().into_owned();
        let previous = self
            .conversation_artifacts
            .get(conversation_id)
            .and_then(|records| records.iter().find(|record| record.path == key));
        let Some(record) = read_artifact(
            conversation_id,
            &path,
            workspace,
            ArtifactSource::AgentWrite,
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

    /// The count the section header draws.
    pub fn artifact_count(&self) -> usize {
        self.artifacts().len()
    }

    /// The pane's own working directory for a conversation, when no store row
    /// names one (a fresh pane, or a conversation loaded before its first
    /// turn).
    fn workspace_for_conversation(&self, conversation_id: &str) -> Option<String> {
        self.pane_sessions
            .values()
            .find(|session| session.conversation_id == conversation_id)
            .map(|session| session.path.clone())
            .filter(|path| !path.trim().is_empty())
            .or_else(|| {
                (self.selected_id.as_deref() == Some(conversation_id))
                    .then(|| self.composer_path.clone())
                    .filter(|path| !path.trim().is_empty())
            })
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
    const KEYS: [&str; 8] = [
        "path",
        "file_path",
        "filePath",
        "target_file",
        "notebook_path",
        "file",
        "filename",
        "destination",
    ];
    let raw = path_string_in(arguments, &KEYS)?;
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

/// Read one real file into the row the section draws. `previous` supplies the
/// creation time when the filesystem does not report one, so a re-read never
/// changes a document's "created" stamp.
fn read_artifact(
    conversation_id: &str,
    path: &Path,
    workspace: Option<&Path>,
    source: ArtifactSource,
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
    let display_path = match workspace.and_then(|workspace| path.strip_prefix(workspace).ok()) {
        Some(relative) => relative.to_string_lossy().into_owned(),
        None => crate::state::display_path(&path_string),
    };
    let title = read_heading(path, metadata.len()).unwrap_or_else(|| {
        path.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path_string.clone())
    });
    Some(Artifact {
        path: path_string,
        display_path,
        conversation_id: conversation_id.to_string(),
        title,
        created_at: rfc3339(created),
        updated_at: rfc3339(modified),
        source,
    })
}

fn read_heading(path: &Path, length: u64) -> Option<String> {
    if length > MAX_HEADING_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    first_heading(&text)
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
