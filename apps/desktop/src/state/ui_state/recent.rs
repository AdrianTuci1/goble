//! The "Open File" spotlight's recent-file list.
//!
//! The list is read from the workspace itself — the file's own path, name and
//! modification time — so a row that no longer exists is never drawn. The scan
//! runs when the spotlight opens (never per frame), under the same depth and
//! entry caps the artifact scan uses, and it skips the generated/dependency
//! trees that are not the user's workspace files.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::{DateTime, SecondsFormat, Utc};

use crate::state::RecentFile;

/// How deeply the recent-file scan walks. A file at the workspace root or in an
/// ordinary project directory is found; the walk does not crawl a whole home
/// directory.
const MAX_SCAN_DEPTH: usize = 6;
/// How many directory entries one scan may visit, so a huge tree cannot stall
/// the click that opens the spotlight.
const MAX_SCAN_ENTRIES: usize = 4_000;
/// The most rows the spotlight holds. The list is already newest first, so the
/// cap keeps the freshest files.
pub(crate) const RECENT_FILE_LIMIT: usize = 100;

/// The directories that hold generated or vendored content rather than the
/// workspace's own files. Hidden directories are skipped by the walk itself.
const SKIPPED_DIRS: &[&str] = &["target", "node_modules", "dist", "build", ".next"];

/// Read `root`'s files, newest modification first. `root` may be empty or a
/// directory that does not exist; both are an empty list, not an error.
pub(crate) fn scan_recent_files(root: &str) -> Vec<RecentFile> {
    let root = root.trim();
    if root.is_empty() {
        return Vec::new();
    }
    let root_path = Path::new(root);
    if !root_path.is_dir() {
        return Vec::new();
    }

    let mut found: Vec<(SystemTime, PathBuf)> = Vec::new();
    let mut visited = 0usize;
    let walk = walkdir::WalkDir::new(root_path)
        .max_depth(MAX_SCAN_DEPTH)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|entry| keeps_scanning(entry));
    for entry in walk.filter_map(|entry| entry.ok()) {
        if visited >= MAX_SCAN_ENTRIES {
            break;
        }
        visited += 1;
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        let Ok(modified) = metadata.modified() else {
            continue;
        };
        found.push((modified, entry.path().to_path_buf()));
    }

    // Newest first; the path breaks a tie so a directory copied in one batch
    // still lists in a stable order.
    found.sort_by(|left, right| {
        right
            .0
            .cmp(&left.0)
            .then_with(|| left.1.cmp(&right.1))
    });
    found
        .into_iter()
        .take(RECENT_FILE_LIMIT)
        .map(|(modified, path)| recent_file(root_path, modified, &path))
        .collect()
}

/// The rows the spotlight draws for `query`: a case-insensitive match on the
/// file's name or its workspace-relative path. An empty query is every row.
pub(crate) fn filter_recent_files<'a>(
    files: &'a [RecentFile],
    query: &str,
) -> Vec<&'a RecentFile> {
    let needle = query.trim().to_lowercase();
    files
        .iter()
        .filter(|file| {
            needle.is_empty()
                || file.name.to_lowercase().contains(&needle)
                || file.display_path.to_lowercase().contains(&needle)
        })
        .collect()
}

fn keeps_scanning(entry: &walkdir::DirEntry) -> bool {
    if entry.depth() == 0 {
        return true;
    }
    let name = entry.file_name().to_string_lossy();
    if name.starts_with('.') {
        return false;
    }
    if entry.file_type().is_dir() && SKIPPED_DIRS.contains(&name.as_ref()) {
        return false;
    }
    true
}

fn recent_file(root: &Path, modified: SystemTime, path: &Path) -> RecentFile {
    let absolute = path.to_string_lossy().into_owned();
    let display_path = match path.strip_prefix(root) {
        Ok(relative) => relative.to_string_lossy().into_owned(),
        Err(_) => crate::state::display_path(&absolute),
    };
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| absolute.clone());
    let modified_at = DateTime::<Utc>::from(modified)
        .to_rfc3339_opts(SecondsFormat::Secs, true);
    RecentFile {
        path: absolute,
        display_path,
        name,
        modified_at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::time::{Duration, UNIX_EPOCH};

    fn set_modified(path: &Path, modified: SystemTime) {
        File::options()
            .write(true)
            .open(path)
            .expect("open the file to set its mtime")
            .set_modified(modified)
            .expect("set the file's mtime");
    }

    fn make(root: &Path, relative: &str, modified: SystemTime) {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, "x").unwrap();
        set_modified(&path, modified);
    }

    #[test]
    fn recent_files_are_real_files_newest_first_and_skip_generated_trees() {
        let root = tempfile::tempdir().expect("temp workspace");
        let base = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        make(root.path(), "old.rs", base);
        make(root.path(), "src/new.rs", base + Duration::from_secs(30));
        make(root.path(), "target/generated.rs", base + Duration::from_secs(60));
        make(root.path(), ".hidden/secret.rs", base + Duration::from_secs(90));

        let rows = scan_recent_files(&root.path().to_string_lossy());
        let names: Vec<&str> = rows.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["new.rs", "old.rs"],
            "newest first, with generated and hidden entries left out"
        );
        assert_eq!(rows[0].display_path, "src/new.rs");
        assert_eq!(rows[0].modified_at, "2023-11-14T22:13:50Z");
        assert!(rows.iter().all(|row| Path::new(&row.path).is_file()));
    }

    #[test]
    fn an_empty_or_missing_root_is_an_honest_empty_list() {
        let missing = tempfile::tempdir()
            .unwrap()
            .path()
            .join("not-here")
            .to_string_lossy()
            .to_string();
        assert!(scan_recent_files("").is_empty());
        assert!(scan_recent_files(&missing).is_empty());
    }

    #[test]
    fn the_query_filters_by_name_and_workspace_path() {
        let files = vec![
            RecentFile {
                path: "/w/src/main.rs".to_string(),
                display_path: "src/main.rs".to_string(),
                name: "main.rs".to_string(),
                modified_at: String::new(),
            },
            RecentFile {
                path: "/w/README.md".to_string(),
                display_path: "README.md".to_string(),
                name: "README.md".to_string(),
                modified_at: String::new(),
            },
        ];
        let all = filter_recent_files(&files, "   ");
        assert_eq!(all.len(), 2, "an empty query is every recent file");
        let named = filter_recent_files(&files, "MAIN");
        assert_eq!(named.len(), 1);
        assert_eq!(named[0].name, "main.rs");
        let pathed = filter_recent_files(&files, "src/");
        assert_eq!(pathed.len(), 1);
        assert!(filter_recent_files(&files, "nope").is_empty());
    }
}
