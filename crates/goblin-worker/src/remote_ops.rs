//! Worker-side implementations of the remote UI backend RPCs.
//!
//! Every helper here is a pure function over [`AppState`] plus bytes/paths, so
//! the transport handler in [`crate::websocket`] stays a thin dispatch layer
//! and the file/media/git behaviour is unit-testable without a socket.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::UNIX_EPOCH;

use base64::Engine as _;
use goble_core::protocol::{
    encode_attachment_bytes, DesktopMessage, WorkerMessage, MAX_FILE_READ_BYTES,
    MAX_MEDIA_CHUNK_BYTES,
};

use crate::state::AppState;

/// The error shape every RPC helper returns: a short stable code plus the
/// human-readable reason the UI shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpcError {
    pub code: String,
    pub message: String,
}

impl RpcError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
        }
    }

    pub fn error(request_id: Option<String>, error: RpcError) -> WorkerMessage {
        WorkerMessage::OperationError {
            request_id,
            code: error.code,
            message: error.message,
        }
    }
}

/// Resolve a client path against the worker's workspace root and refuse paths
/// that escape it (`..` components). Relative paths are relative to the
/// workspace; the workspace root itself is always allowed.
pub fn resolve_workspace_path(state: &AppState, raw: &str) -> Result<PathBuf, RpcError> {
    let root = state.config.lock().workspace_root.clone();
    let root = if root.as_os_str().is_empty() {
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"))
    } else {
        root
    };
    let requested = raw.trim();
    let candidate = if requested.is_empty() {
        root.clone()
    } else if Path::new(requested).is_absolute() {
        PathBuf::from(requested)
    } else {
        root.join(requested)
    };
    let normalized = normalize_lexical(&candidate);
    let normalized_root = normalize_lexical(&root);
    if !normalized.starts_with(&normalized_root) {
        return Err(RpcError::new(
            "forbidden",
            format!(
                "path {} is outside the workspace {}",
                candidate.display(),
                root.display()
            ),
        ));
    }
    Ok(normalized)
}

/// Lexically normalize `.` and `..` without touching the filesystem (so a path
/// that does not exist yet still resolves consistently).
fn normalize_lexical(path: &Path) -> PathBuf {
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

/// A coarse MIME type for a path, enough for previews and file tabs.
pub fn mime_for_path(path: &str) -> String {
    let ext = Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase())
        .unwrap_or_default();
    let mime = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" | "jfif" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "avif" => "image/avif",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "ogg" | "oga" => "audio/ogg",
        "webm_audio" => "audio/webm",
        "pdf" => "application/pdf",
        "json" => "application/json",
        "md" | "markdown" => "text/markdown",
        "toml" => "text/x-toml",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" | "mjs" | "cjs" => "text/javascript",
        "ts" | "tsx" => "text/typescript",
        "rs" => "text/x-rust",
        "py" => "text/x-python",
        "sh" | "bash" | "zsh" => "text/x-shellscript",
        "txt" | "log" | "csv" | "yaml" | "yml" | "xml" | "c" | "h" | "go" | "java" => {
            "text/plain"
        }
        _ => "application/octet-stream",
    };
    mime.to_string()
}

/// Read a byte range of `path` for `ReadFile`/`ReadMedia`.
///
/// `whole_file_limit` bounds a headerless whole-file read; range reads are
/// bounded per chunk by `max_chunk`. Errors carry stable codes (`not_found`,
/// `not_a_file`, `too_large`, `invalid_range`, `io`) so the UI can say exactly
/// what happened.
pub fn read_chunk(
    state: &AppState,
    raw_path: &str,
    offset: Option<u64>,
    max_bytes: Option<u64>,
    whole_file_limit: usize,
    max_chunk: usize,
    requested_max: Option<u64>,
) -> Result<(PathBuf, u64, u64, Vec<u8>, bool), RpcError> {
    let _ = requested_max;
    let path = resolve_workspace_path(state, raw_path)?;
    let metadata = std::fs::metadata(&path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            RpcError::new("not_found", format!("{} does not exist", path.display()))
        } else {
            RpcError::new("io", format!("stat {}: {error}", path.display()))
        }
    })?;
    if !metadata.is_file() {
        return Err(RpcError::new(
            "not_a_file",
            format!("{} is not a file", path.display()),
        ));
    }
    let total = metadata.len();
    if offset.is_none() && max_bytes.is_none() && total > whole_file_limit as u64 {
        return Err(RpcError::new(
            "too_large",
            format!(
                "{} is {} bytes; the limit for one whole read is {} bytes",
                path.display(),
                total,
                whole_file_limit
            ),
        ));
    }
    let offset = offset.unwrap_or(0);
    if offset > total {
        return Err(RpcError::new(
            "invalid_range",
            format!("offset {offset} is past the end of {} ({total} bytes)", path.display()),
        ));
    }
    let limit = max_bytes
        .map(|value| value as usize)
        .unwrap_or(max_chunk)
        .min(max_chunk);
    if limit == 0 {
        return Err(RpcError::new("invalid_range", "max_bytes must be greater than zero"));
    }
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(&path)
        .map_err(|error| RpcError::new("io", format!("open {}: {error}", path.display())))?;
    if offset > 0 {
        file.seek(SeekFrom::Start(offset))
            .map_err(|error| RpcError::new("io", format!("seek {}: {error}", path.display())))?;
    }
    let want = limit.min((total - offset) as usize);
    let mut bytes = vec![0u8; want];
    file.read_exact(&mut bytes)
        .map_err(|error| RpcError::new("io", format!("read {}: {error}", path.display())))?;
    let end = offset + bytes.len() as u64;
    let eof = end >= total;
    Ok((path, offset, total, bytes, eof))
}

pub fn file_chunk(
    state: &AppState,
    request_id: String,
    path: &str,
    offset: Option<u64>,
    max_bytes: Option<u64>,
) -> Result<WorkerMessage, (Option<String>, RpcError)> {
    let (resolved, offset, total_size, bytes, eof) = read_chunk(
        state,
        path,
        offset,
        max_bytes,
        MAX_FILE_READ_BYTES,
        MAX_FILE_READ_BYTES,
        max_bytes,
    )
    .map_err(|error| (Some(request_id.clone()), error))?;
    Ok(WorkerMessage::FileChunk {
        request_id,
        path: resolved.display().to_string(),
        offset,
        total_size,
        mime: mime_for_path(&resolved.to_string_lossy()),
        data: encode_attachment_bytes(&bytes),
        eof,
    })
}

pub fn media_chunk(
    state: &AppState,
    request_id: String,
    path: &str,
    offset: Option<u64>,
    max_bytes: Option<u64>,
) -> Result<WorkerMessage, (Option<String>, RpcError)> {
    let max = max_bytes
        .map(|value| value as usize)
        .unwrap_or(MAX_MEDIA_CHUNK_BYTES)
        .min(MAX_MEDIA_CHUNK_BYTES)
        .max(1);
    let (resolved, offset, total_size, bytes, eof) = read_chunk(
        state,
        path,
        offset,
        Some(max as u64),
        MAX_MEDIA_CHUNK_BYTES,
        MAX_MEDIA_CHUNK_BYTES,
        max_bytes,
    )
    .map_err(|error| (Some(request_id.clone()), error))?;
    Ok(WorkerMessage::MediaChunk {
        request_id,
        path: resolved.display().to_string(),
        offset,
        total_size,
        mime: mime_for_path(&resolved.to_string_lossy()),
        data: encode_attachment_bytes(&bytes),
        eof,
    })
}

pub fn list_dir(
    state: &AppState,
    request_id: String,
    raw_path: &str,
) -> Result<WorkerMessage, (Option<String>, RpcError)> {
    let path = resolve_workspace_path(state, raw_path)
        .map_err(|error| (Some(request_id.clone()), error))?;
    let entries = std::fs::read_dir(&path).map_err(|error| {
        let code = if error.kind() == std::io::ErrorKind::NotFound {
            "not_found"
        } else {
            "io"
        };
        (
            Some(request_id.clone()),
            RpcError::new(code, format!("list {}: {error}", path.display())),
        )
    })?;
    let mut items = Vec::new();
    for entry in entries.flatten() {
        let child = entry.path();
        let file_type = entry.file_type().ok();
        let is_symlink = file_type.as_ref().is_some_and(|kind| kind.is_symlink());
        let is_dir = file_type.as_ref().is_some_and(|kind| kind.is_dir())
            || (is_symlink && child.is_dir());
        let metadata = if is_symlink {
            std::fs::metadata(&child).ok()
        } else {
            entry.metadata().ok()
        };
        let (size, modified) = metadata
            .map(|meta| {
                (
                    meta.len(),
                    meta.modified()
                        .ok()
                        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                        .map(|duration| duration.as_secs()),
                )
            })
            .unwrap_or((0, None));
        items.push(serde_json::json!({
            "name": entry.file_name().to_string_lossy(),
            "path": child.display().to_string(),
            "is_dir": is_dir,
            "is_symlink": is_symlink,
            "size": size,
            "modified": modified,
        }));
    }
    items.sort_by(|a, b| {
        let a_dir = a["is_dir"].as_bool().unwrap_or(false);
        let b_dir = b["is_dir"].as_bool().unwrap_or(false);
        b_dir.cmp(&a_dir).then_with(|| {
            let a_name = a["name"].as_str().unwrap_or("").to_lowercase();
            let b_name = b["name"].as_str().unwrap_or("").to_lowercase();
            a_name.cmp(&b_name)
        })
    });
    Ok(WorkerMessage::DirListing {
        request_id,
        path: path.display().to_string(),
        entries: items,
    })
}

pub fn write_file(
    state: &AppState,
    request_id: String,
    raw_path: &str,
    data: &str,
) -> Result<WorkerMessage, (Option<String>, RpcError)> {
    let path = resolve_workspace_path(state, raw_path)
        .map_err(|error| (Some(request_id.clone()), error))?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|error| {
            (
                Some(request_id.clone()),
                RpcError::new("invalid_base64", format!("file bytes are not base64: {error}")),
            )
        })?;
    if bytes.len() > MAX_FILE_READ_BYTES {
        return Err((
            Some(request_id.clone()),
            RpcError::new(
                "too_large",
                format!("write is {} bytes; limit is {}", bytes.len(), MAX_FILE_READ_BYTES),
            ),
        ));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| {
            (
                Some(request_id.clone()),
                RpcError::new("io", format!("create {}: {error}", parent.display())),
            )
        })?;
    }
    std::fs::write(&path, &bytes).map_err(|error| {
        (
            Some(request_id.clone()),
            RpcError::new("io", format!("write {}: {error}", path.display())),
        )
    })?;
    Ok(WorkerMessage::FileWritten {
        request_id,
        path: path.display().to_string(),
        size: bytes.len() as u64,
    })
}

/// The chats the worker's store holds, newest first, with their messages.
pub fn chats_snapshot(state: &AppState) -> Result<Vec<serde_json::Value>, RpcError> {
    let store = state
        .store()
        .map_err(|error| RpcError::new("store_unavailable", error.to_string()))?;
    let rows = store
        .list_chats()
        .map_err(|error| RpcError::new("io", error.to_string()))?;
    let mut out = Vec::new();
    for (id, title, _provider, _model, created_at, updated_at) in rows.into_iter().take(100) {
        let messages = store
            .list_chat_messages(&id)
            .map_err(|error| RpcError::new("io", error.to_string()))?
            .into_iter()
            .map(|(message_id, role, content, _tool_calls, created_at)| {
                serde_json::json!({
                    "id": message_id,
                    "role": role,
                    "content": content,
                    "created_at": created_at,
                })
            })
            .collect::<Vec<_>>();
        let working_dir = store.get_chat_working_dir(&id).ok().flatten();
        out.push(serde_json::json!({
            "id": id,
            "title": title,
            "created_at": created_at,
            "updated_at": updated_at,
            "working_dir": working_dir,
            "messages": messages,
        }));
    }
    Ok(out)
}

pub fn chat_snapshot(state: &AppState, chat_id: &str) -> Result<Option<serde_json::Value>, RpcError> {
    let store = state
        .store()
        .map_err(|error| RpcError::new("store_unavailable", error.to_string()))?;
    let Some((id, title, parent_chat_id, created_at, updated_at)) = store
        .get_chat(chat_id)
        .map_err(|error| RpcError::new("io", error.to_string()))?
    else {
        return Ok(None);
    };
    let messages = store
        .list_chat_messages(&id)
        .map_err(|error| RpcError::new("io", error.to_string()))?
        .into_iter()
        .map(|(message_id, role, content, _tool_calls, created_at)| {
            serde_json::json!({
                "id": message_id,
                "role": role,
                "content": content,
                "created_at": created_at,
            })
        })
        .collect::<Vec<_>>();
    let working_dir = store.get_chat_working_dir(&id).ok().flatten();
    Ok(Some(serde_json::json!({
        "id": id,
        "title": title,
        "parent_chat_id": parent_chat_id,
        "created_at": created_at,
        "updated_at": updated_at,
        "working_dir": working_dir,
        "messages": messages,
    })))
}

pub fn projects_snapshot(state: &AppState) -> Vec<serde_json::Value> {
    let root = state.config.lock().workspace_root.clone();
    let mut directories: BTreeMap<String, String> = BTreeMap::new();
    if !root.as_os_str().is_empty() {
        let name = root
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| root.display().to_string());
        directories.insert(root.display().to_string(), name);
    }
    if let Ok(store) = state.store() {
        if let Ok(rows) = store.list_chats() {
            for (id, _title, _provider, _model, _created, _updated) in rows {
                if let Ok(Some(dir)) = store.get_chat_working_dir(&id) {
                    let dir = dir.trim().to_string();
                    if !dir.is_empty() {
                        let name = Path::new(&dir)
                            .file_name()
                            .map(|name| name.to_string_lossy().to_string())
                            .unwrap_or_else(|| dir.clone());
                        directories.insert(dir, name);
                    }
                }
            }
        }
    }
    directories
        .into_iter()
        .map(|(directory, name)| {
            serde_json::json!({
                "project_id": directory,
                "name": name,
                "directory": directory,
            })
        })
        .collect()
}

/// Settings that describe how the remote UI renders: the worker config plus
/// non-secret stored settings. Keys that could carry credentials are filtered.
pub fn settings_snapshot(state: &AppState) -> serde_json::Value {
    let config = state.config.lock().clone();
    let mut stored = serde_json::Map::new();
    if let Ok(store) = state.store() {
        if let Ok(rows) = store.list_settings() {
            for (key, value) in rows {
                let lower = key.to_ascii_lowercase();
                if lower.contains("secret")
                    || lower.contains("token")
                    || lower.contains("password")
                    || lower.contains("credential")
                    || lower.contains("wallet")
                    || lower.starts_with("cluster_")
                {
                    continue;
                }
                stored.insert(key, serde_json::Value::String(value));
            }
        }
    }
    serde_json::json!({
        "worker_id": state.worker_id.to_string(),
        "version": env!("CARGO_PKG_VERSION"),
        "protocol_version": goble_core::protocol::PROTOCOL_VERSION,
        "capabilities": goble_core::protocol::worker_capabilities(),
        "workspace_root": config.workspace_root.display().to_string(),
        "llm_provider": config.llm_provider,
        "llm_model": config.llm_model,
        "llm_base_url": config.llm_base_url,
        "paired": state.is_mtls_active() || state.pairing_hash.lock().is_some(),
        "settings": serde_json::Value::Object(stored),
    })
}

pub fn snapshot(state: &AppState) -> serde_json::Value {
    let mut snapshot = settings_snapshot(state);
    let chats = chats_snapshot(state).unwrap_or_default();
    let projects = projects_snapshot(state);
    if let Some(obj) = snapshot.as_object_mut() {
        obj.insert("chats".to_string(), serde_json::Value::Array(chats));
        obj.insert("projects".to_string(), serde_json::Value::Array(projects));
    }
    snapshot
}

/// Parse `git status --porcelain=v1 -z` into `(status, path)` pairs.
fn git_status(root: &Path) -> Vec<(String, String)> {
    let Ok(output) = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["status", "--porcelain=v1", "-z", "--untracked-files=all"])
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut parts = text.split('\0');
    let mut out = Vec::new();
    while let Some(entry) = parts.next() {
        if entry.len() < 4 {
            continue;
        }
        let status = entry[..2].to_string();
        let mut path = entry[3..].to_string();
        // Renames/copies carry the original path as the next NUL field.
        if status.starts_with('R') || status.starts_with('C') {
            let _old = parts.next();
        }
        if path.is_empty() {
            path = String::new();
        }
        out.push((status, path));
    }
    out
}

fn git_branch(root: &Path) -> String {
    Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .unwrap_or_default()
}

/// The changed files under `raw_path` with line counts. Works only inside the
/// workspace root; an empty list outside a git repository (with root set).
pub fn changed_files(
    state: &AppState,
    request_id: String,
    raw_path: &str,
) -> Result<WorkerMessage, (Option<String>, RpcError)> {
    let path = resolve_workspace_path(state, raw_path)
        .map_err(|error| (Some(request_id.clone()), error))?;
    let root = Command::new("git")
        .arg("-C")
        .arg(&path)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| PathBuf::from(String::from_utf8_lossy(&output.stdout).trim()))
        .unwrap_or_else(|| path.clone());
    let branch = git_branch(&root);
    let mut numstat: BTreeMap<String, (u32, u32)> = BTreeMap::new();
    for args in [
        vec!["diff", "--numstat", "HEAD", "--"],
        vec!["diff", "--numstat", "--"],
        vec!["diff", "--numstat", "--cached", "--"],
    ] {
        let Ok(output) = Command::new("git").arg("-C").arg(&root).args(&args).output() else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            let mut fields = line.split('\t');
            let added = fields.next().unwrap_or("0");
            let removed = fields.next().unwrap_or("0");
            let Some(file) = fields.next() else { continue };
            let added = added.parse::<u32>().unwrap_or(0);
            let removed = removed.parse::<u32>().unwrap_or(0);
            let entry = numstat.entry(file.to_string()).or_insert((0, 0));
            entry.0 = entry.0.max(added);
            entry.1 = entry.1.max(removed);
        }
        if args[1] == "HEAD" && !numstat.is_empty() {
            break;
        }
    }
    let mut files = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for (status, rel) in git_status(&root) {
        if rel.is_empty() || !seen.insert(rel.clone()) {
            continue;
        }
        let (added, removed) = numstat.get(&rel).copied().unwrap_or((0, 0));
        let absolute = root.join(&rel);
        let size = std::fs::metadata(&absolute).map(|meta| meta.len()).unwrap_or(0);
        let (added, removed) = if added == 0 && removed == 0 && size <= 512 * 1024 {
            let content = std::fs::read_to_string(&absolute).unwrap_or_default();
            (content.lines().count() as u32, 0)
        } else {
            (added, removed)
        };
        let staged = matches!(status.chars().next(), Some('A' | 'M' | 'D' | 'R' | 'C'));
        let unstaged = status.chars().nth(1).is_some_and(|c| c != ' ');
        files.push(serde_json::json!({
            "path": rel,
            "absolute_path": absolute.display().to_string(),
            "status": status.trim(),
            "added": added,
            "removed": removed,
            "staged": staged,
            "unstaged": unstaged,
            "binary": false,
            "truncated": false,
        }));
    }
    for rel in numstat.keys() {
        if seen.contains(rel) {
            continue;
        }
        let (added, removed) = numstat[rel];
        let absolute = root.join(rel);
        files.push(serde_json::json!({
            "path": rel,
            "absolute_path": absolute.display().to_string(),
            "status": "M",
            "added": added,
            "removed": removed,
            "staged": true,
            "unstaged": false,
            "binary": false,
            "truncated": false,
        }));
    }
    files.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
    Ok(WorkerMessage::ChangedFiles {
        request_id,
        root: root.display().to_string(),
        branch,
        files,
    })
}

/// The unified diff for every changed file (or one `file`), matching what the
/// review UI parses. Returns JSON rows with `path`, `absolute_path`,
/// `added`, `removed`, `diff`, `binary`, `truncated`, `staged`, `unstaged`.
pub fn diff(
    state: &AppState,
    request_id: String,
    raw_path: &str,
    file: Option<&str>,
) -> Result<WorkerMessage, (Option<String>, RpcError)> {
    let WorkerMessage::ChangedFiles {
        root,
        branch,
        files,
        ..
    } = changed_files(state, request_id.clone(), raw_path)
        .map_err(|(id, error)| (id, error))?
    else {
        unreachable!();
    };
    let root_path = PathBuf::from(&root);
    let mut out = Vec::new();
    for mut entry in files {
        let rel = entry["path"].as_str().unwrap_or("").to_string();
        if let Some(only) = file {
            if rel != only && Path::new(only).file_name().and_then(|n| n.to_str()) != Some(rel.as_str()) {
                continue;
            }
        }
        let absolute = entry["absolute_path"].as_str().unwrap_or("").to_string();
        let _staged = entry["staged"].as_bool().unwrap_or(false);
        let mut diff_text = String::new();
        for args in [
            vec!["diff", "--no-color", "HEAD", "--", rel.as_str()],
            vec!["diff", "--no-color", "--", rel.as_str()],
            vec!["diff", "--no-color", "--cached", "--", rel.as_str()],
        ] {
            let Ok(output) = Command::new("git")
                .arg("-C")
                .arg(&root_path)
                .args(&args)
                .output()
            else {
                continue;
            };
            if output.status.success() && !output.stdout.is_empty() {
                diff_text = String::from_utf8_lossy(&output.stdout).to_string();
                break;
            }
        }
        if diff_text.is_empty() {
            // Untracked file: synthesize an add diff from its lines.
            if let Ok(content) = std::fs::read_to_string(&absolute) {
                let mut synthetic = format!("--- /dev/null\n+++ b/{rel}\n");
                let lines: Vec<&str> = content.lines().collect();
                if !lines.is_empty() {
                    synthetic.push_str(&format!("@@ -0,0 +1,{} @@\n", lines.len()));
                    for line in lines {
                        synthetic.push('+');
                        synthetic.push_str(line);
                        synthetic.push('\n');
                    }
                }
                diff_text = synthetic;
            }
        }
        if let Some(obj) = entry.as_object_mut() {
            obj.insert("diff".to_string(), serde_json::Value::String(diff_text));
            obj.remove("status");
        }
        out.push(entry);
    }
    Ok(WorkerMessage::Diff {
        request_id,
        diff: serde_json::json!({
            "root": root,
            "branch": branch,
            "files": out,
        }),
    })
}

/// Handle one of the request-correlated UI RPCs. Returns `Some(result)` when
/// `msg` belongs to this family, so the caller can emit the answer and report
/// errors under the request id.
pub fn handle_rpc(
    state: &std::sync::Arc<AppState>,
    msg: &DesktopMessage,
) -> Option<Result<WorkerMessage, (Option<String>, RpcError)>> {
    use DesktopMessage as DM;
    let result = match msg {
        DM::SnapshotRequest { request_id } => Ok(WorkerMessage::Snapshot {
            request_id: request_id.clone(),
            snapshot: snapshot(state),
        }),
        DM::SettingsRequest { request_id } => Ok(WorkerMessage::SettingsSnapshot {
            request_id: request_id.clone(),
            settings: settings_snapshot(state),
        }),
        DM::SetSettingRequest {
            request_id,
            key,
            value,
        } => match state.store().and_then(|store| store.set_setting(key, value)) {
            Ok(()) => Ok(WorkerMessage::SettingUpdated {
                request_id: request_id.clone(),
                key: key.clone(),
                value: value.clone(),
                error: None,
            }),
            Err(error) => Err((
                Some(request_id.clone()),
                RpcError::new("store_unavailable", error.to_string()),
            )),
        },
        DM::ProjectsRequest { request_id } => Ok(WorkerMessage::Projects {
            request_id: request_id.clone(),
            projects: projects_snapshot(state),
        }),
        DM::ChatsRequest { request_id } => match chats_snapshot(state) {
            Ok(chats) => Ok(WorkerMessage::Chats {
                request_id: request_id.clone(),
                chats,
            }),
            Err(error) => Err((Some(request_id.clone()), error)),
        },
        DM::ChatRequest {
            request_id,
            chat_id,
        } => match chat_snapshot(state, chat_id) {
            Ok(chat) => Ok(WorkerMessage::Chat {
                request_id: request_id.clone(),
                chat,
            }),
            Err(error) => Err((Some(request_id.clone()), error)),
        },
        DM::CreateChatRequest {
            request_id,
            chat_id,
            title,
        } => {
            let result = state.store().and_then(|store| {
                let now = chrono::Utc::now().to_rfc3339();
                if store.get_chat(chat_id)?.is_none() {
                    store.insert_chat(chat_id, title, None, None, &now, &now)?;
                }
                chat_snapshot(state, chat_id)
                    .map_err(|error| anyhow::anyhow!(error.message))
            });
            match result {
                Ok(chat) => Ok(WorkerMessage::Chat {
                    request_id: request_id.clone(),
                    chat,
                }),
                Err(error) => Err((
                    Some(request_id.clone()),
                    RpcError::new("io", error.to_string()),
                )),
            }
        }
        DM::AppendChatMessageRequest {
            request_id,
            chat_id,
            role,
            content,
        } => {
            let id = uuid::Uuid::new_v4().to_string();
            let result = state.store().and_then(|store| {
                let now = chrono::Utc::now().to_rfc3339();
                if store.get_chat(chat_id)?.is_none() {
                    store.insert_chat(chat_id, &title_for_chat(content), None, None, &now, &now)?;
                }
                store.insert_chat_message(&id, chat_id, role, content, None, &now)?;
                Ok(())
            });
            match result {
                Ok(()) => Ok(WorkerMessage::MessageStored {
                    request_id: request_id.clone(),
                    chat_id: chat_id.clone(),
                    message_id: Some(id),
                }),
                Err(error) => Err((
                    Some(request_id.clone()),
                    RpcError::new("io", error.to_string()),
                )),
            }
        }
        DM::DeleteChatRequest {
            request_id,
            chat_id,
        } => match state.store().and_then(|store| store.delete_chat(chat_id)) {
            Ok(()) => Ok(WorkerMessage::ChatDeleted {
                request_id: request_id.clone(),
                chat_id: chat_id.clone(),
            }),
            Err(error) => Err((
                Some(request_id.clone()),
                RpcError::new("io", error.to_string()),
            )),
        },
        DM::ListDirRequest { request_id, path } => list_dir(state, request_id.clone(), path),
        DM::ReadFileRequest {
            request_id,
            path,
            offset,
            max_bytes,
        } => file_chunk(state, request_id.clone(), path, *offset, *max_bytes),
        DM::ReadMediaRequest {
            request_id,
            path,
            offset,
            max_bytes,
        } => media_chunk(state, request_id.clone(), path, *offset, *max_bytes),
        DM::WriteFileRequest {
            request_id,
            path,
            data,
        } => write_file(state, request_id.clone(), path, data),
        DM::ChangedFilesRequest { request_id, path } => {
            changed_files(state, request_id.clone(), path)
        }
        DM::DiffRequest {
            request_id,
            path,
            file,
        } => diff(state, request_id.clone(), path, file.as_deref()),
        DM::CancelRequest { request_id } => Ok(WorkerMessage::RequestCancelled {
            request_id: request_id.clone(),
        }),
        DM::Subscribe { request_id, topics } => Ok(WorkerMessage::Subscribed {
            request_id: request_id.clone(),
            topics: topics.clone(),
        }),
        _ => return None,
    };
    Some(result)
}

fn title_for_chat(content: &str) -> String {
    let title: String = content.trim().chars().take(54).collect();
    if title.is_empty() {
        "Chat".to_string()
    } else {
        title
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use goble_core::protocol::decode_attachment_bytes;
    use goble_core::worker::WorkerId;
    use std::sync::Arc;

    fn workspace_state() -> (tempfile::TempDir, Arc<AppState>) {
        let dir = tempfile::tempdir().unwrap();
        let workspace = dir.path().join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        let state = AppState::new(WorkerId::generate());
        state
            .set_vault_path(dir.path().join("vault.json"));
        state.set_store_path(dir.path().join("worker.db")).unwrap();
        state.config.lock().workspace_root = workspace;
        (dir, state)
    }

    #[test]
    fn file_read_supports_ranges_mime_and_limits() {
        let (_dir, state) = workspace_state();
        let root = state.config.lock().workspace_root.clone();
        let file = root.join("notes.txt");
        std::fs::write(&file, b"hello remote world").unwrap();
        let path = file.display().to_string();

        // Whole read carries the bytes, MIME and total size.
        let whole = file_chunk(&state, "r1".into(), &path, None, None).unwrap();
        match whole {
            WorkerMessage::FileChunk {
                data,
                mime,
                total_size,
                eof,
                ..
            } => {
                assert_eq!(decode_attachment_bytes(&data).unwrap(), b"hello remote world");
                assert_eq!(mime, "text/plain");
                assert_eq!(total_size, 18);
                assert!(eof);
            }
            other => panic!("unexpected reply {other:?}"),
        }

        // Range chunking marks eof only on the final chunk.
        let first = file_chunk(&state, "r2".into(), &path, Some(0), Some(5)).unwrap();
        match first {
            WorkerMessage::FileChunk {
                data, offset, eof, ..
            } => {
                assert_eq!(decode_attachment_bytes(&data).unwrap(), b"hello");
                assert_eq!(offset, 0);
                assert!(!eof);
            }
            other => panic!("unexpected reply {other:?}"),
        }
        let rest = file_chunk(&state, "r3".into(), &path, Some(5), Some(64)).unwrap();
        match rest {
            WorkerMessage::FileChunk {
                data,
                offset,
                eof,
                total_size,
                ..
            } => {
                assert_eq!(decode_attachment_bytes(&data).unwrap(), b" remote world");
                assert_eq!(offset, 5);
                assert_eq!(total_size, 18);
                assert!(eof);
            }
            other => panic!("unexpected reply {other:?}"),
        }

        // Past-the-end offset, missing file and path escape carry stable codes.
        let (_, error) = file_chunk(&state, "r4".into(), &path, Some(100), None).unwrap_err();
        assert_eq!(error.code, "invalid_range");
        let (_, error) = file_chunk(&state, "r5".into(), "/etc/passwd", None, None).unwrap_err();
        assert_eq!(error.code, "forbidden");
        let (_, error) = file_chunk(&state, "r6".into(), "missing.txt", None, None).unwrap_err();
        assert_eq!(error.code, "not_found");
    }

    #[test]
    fn file_whole_read_rejects_oversized_files_with_too_large() {
        let (_dir, state) = workspace_state();
        let root = state.config.lock().workspace_root.clone();
        let big = root.join("big.bin");
        let bytes = vec![b'x'; MAX_FILE_READ_BYTES + 1];
        std::fs::write(&big, &bytes).unwrap();
        let (_, error) =
            file_chunk(&state, "r1".into(), &big.display().to_string(), None, None).unwrap_err();
        assert_eq!(error.code, "too_large");
        // Range reads of the same file still succeed.
        let chunk = file_chunk(
            &state,
            "r2".into(),
            &big.display().to_string(),
            Some(0),
            Some(16),
        )
        .unwrap();
        assert!(matches!(chunk, WorkerMessage::FileChunk { .. }));
    }

    #[test]
    fn media_chunks_loop_with_mime_and_eof() {
        let (_dir, state) = workspace_state();
        let root = state.config.lock().workspace_root.clone();
        let image = root.join("photo.png");
        let bytes = b"\x89PNG\r\n\x1a\nfake-image-bytes-for-transport";
        std::fs::write(&image, bytes).unwrap();
        let mut offset = 0u64;
        let mut assembled = Vec::new();
        let mut mime;
        let mut guard = 0;
        loop {
            guard += 1;
            assert!(guard < 20);
            let reply = media_chunk(
                &state,
                format!("m{guard}"),
                &image.display().to_string(),
                Some(offset),
                Some(4),
            )
            .unwrap();
            match reply {
                WorkerMessage::MediaChunk {
                    data,
                    offset: at,
                    mime: m,
                    eof,
                    ..
                } => {
                    assert_eq!(at, offset);
                    let chunk = decode_attachment_bytes(&data).unwrap();
                    assert!(chunk.len() <= 4, "chunk honours the requested max: {chunk:?}");
                    assembled.extend_from_slice(&chunk);
                    mime = m;
                    offset += chunk.len() as u64;
                    if eof {
                        break;
                    }
                }
                other => panic!("unexpected reply {other:?}"),
            }
        }
        assert_eq!(assembled, bytes);
        assert_eq!(mime, "image/png");
    }

    #[test]
    fn list_dir_write_and_snapshot_chat_settings_roundtrip() {
        let (_dir, state) = workspace_state();
        let root = state.config.lock().workspace_root.clone();
        std::fs::write(root.join("a.txt"), b"a").unwrap();
        std::fs::create_dir(root.join("sub")).unwrap();

        let listing = list_dir(&state, "d1".into(), root.to_str().unwrap()).unwrap();
        match listing {
            WorkerMessage::DirListing { entries, .. } => {
                let names: Vec<&str> =
                    entries.iter().filter_map(|e| e["name"].as_str()).collect();
                assert_eq!(names, vec!["sub", "a.txt"], "dirs first then files");
                assert_eq!(entries[0]["is_dir"], true);
            }
            other => panic!("unexpected reply {other:?}"),
        }

        let written = write_file(
            &state,
            "w1".into(),
            root.join("out.txt").to_str().unwrap(),
            &encode_attachment_bytes(b"saved"),
        )
        .unwrap();
        assert!(matches!(written, WorkerMessage::FileWritten { size: 5, .. }));
        assert_eq!(std::fs::read(root.join("out.txt")).unwrap(), b"saved");

        // Chat create/append/read and settings update are request-correlated.
        let created = handle_rpc(
            &state,
            &DesktopMessage::CreateChatRequest {
                request_id: "c1".into(),
                chat_id: "chat-1".into(),
                title: "Remote chat".into(),
            },
        )
        .unwrap()
        .unwrap();
        assert!(matches!(created, WorkerMessage::Chat { chat: Some(_), .. }));
        let stored = handle_rpc(
            &state,
            &DesktopMessage::AppendChatMessageRequest {
                request_id: "c2".into(),
                chat_id: "chat-1".into(),
                role: "user".into(),
                content: "hello worker".into(),
            },
        )
        .unwrap()
        .unwrap();
        assert!(matches!(stored, WorkerMessage::MessageStored { .. }));
        let fetched = handle_rpc(
            &state,
            &DesktopMessage::ChatRequest {
                request_id: "c3".into(),
                chat_id: "chat-1".into(),
            },
        )
        .unwrap()
        .unwrap();
        match fetched {
            WorkerMessage::Chat { chat: Some(chat), .. } => {
                assert_eq!(chat["title"], "Remote chat");
                assert_eq!(chat["messages"][0]["content"], "hello worker");
            }
            other => panic!("unexpected reply {other:?}"),
        }
        let snapshot = handle_rpc(
            &state,
            &DesktopMessage::SnapshotRequest {
                request_id: "s1".into(),
            },
        )
        .unwrap()
        .unwrap();
        match snapshot {
            WorkerMessage::Snapshot { snapshot, .. } => {
                assert_eq!(
                    snapshot["workspace_root"],
                    root.to_str().unwrap()
                );
                assert!(snapshot["capabilities"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|cap| cap == "pty"));
                assert_eq!(snapshot["chats"][0]["id"], "chat-1");
                assert!(snapshot["projects"].as_array().unwrap().len() >= 1);
            }
            other => panic!("unexpected reply {other:?}"),
        }
        let set = handle_rpc(
            &state,
            &DesktopMessage::SetSettingRequest {
                request_id: "set1".into(),
                key: "ui.theme".into(),
                value: "dark".into(),
            },
        )
        .unwrap()
        .unwrap();
        assert!(matches!(set, WorkerMessage::SettingUpdated { .. }));
        let settings = handle_rpc(
            &state,
            &DesktopMessage::SettingsRequest {
                request_id: "set2".into(),
            },
        )
        .unwrap()
        .unwrap();
        match settings {
            WorkerMessage::SettingsSnapshot { settings, .. } => {
                assert_eq!(settings["settings"]["ui.theme"], "dark");
                assert_eq!(settings["worker_id"], state.worker_id.0);
            }
            other => panic!("unexpected reply {other:?}"),
        }
    }

    #[test]
    fn changed_files_and_diff_report_git_workspace() {
        let (_dir, state) = workspace_state();
        let root = state.config.lock().workspace_root.clone();
        let git_ok = Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(["init", "-q"])
            .status()
            .is_ok_and(|status| status.success());
        if !git_ok {
            return;
        }
        std::fs::write(root.join("new.txt"), b"line one\nline two\n").unwrap();
        let changed = changed_files(&state, "g1".into(), root.to_str().unwrap()).unwrap();
        match &changed {
            WorkerMessage::ChangedFiles { files, .. } => {
                assert_eq!(files.len(), 1);
                assert_eq!(files[0]["path"], "new.txt");
            }
            other => panic!("unexpected reply {other:?}"),
        }
        let diff = diff(&state, "g2".into(), root.to_str().unwrap(), None).unwrap();
        match diff {
            WorkerMessage::Diff { diff, .. } => {
                let text = diff["files"][0]["diff"].as_str().unwrap();
                assert!(text.contains("+line one"), "diff body: {text}");
            }
            other => panic!("unexpected reply {other:?}"),
        }
    }
}
