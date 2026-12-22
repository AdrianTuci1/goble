//! The "Open File" spotlight's recent-file list.
//!
//! The list is read from the workspace itself — the file's own path, name and
//! modification time — so a row that no longer exists is never drawn. The scan
//! runs when the spotlight opens (never per frame), under the same depth and
//! entry caps the artifact scan uses, and it skips the generated/dependency
//! trees that are not the user's workspace files.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime};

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
    scan_recent_files_cancellable(root, &|| false)
}

/// The same walk, giving up (empty list) when `cancelled` says a newer scan or
/// a closed spotlight superseded it.
pub(crate) fn scan_recent_files_cancellable(
    root: &str,
    cancelled: &dyn Fn() -> bool,
) -> Vec<RecentFile> {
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
        if visited % 64 == 0 && cancelled() {
            return Vec::new();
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

/// A finished recent-file scan waiting for the frame thread to collect it.
pub(crate) struct RecentScanOutcome {
    generation: u64,
    pub root: String,
    pub rows: Vec<RecentFile>,
}

struct RecentScanJob {
    generation: u64,
    root: String,
}

/// The background scanner behind the Open File spotlight. The click that opens
/// the spotlight returns at once; the walk runs on this worker's thread and the
/// newest query replaces any older queued one. The frame collects the answer in
/// [`RecentScanWorker::take`], so the UI thread never pays for the walk.
pub struct RecentScanWorker {
    jobs: std::cell::RefCell<Option<Sender<RecentScanJob>>>,
    latest: Arc<AtomicU64>,
    done: Arc<(Mutex<Option<RecentScanOutcome>>, Condvar)>,
    generation: Cell<u64>,
}

impl RecentScanWorker {
    pub(crate) fn new() -> Self {
        Self {
            jobs: std::cell::RefCell::new(None),
            latest: Arc::new(AtomicU64::new(0)),
            done: Arc::new((Mutex::new(None), Condvar::new())),
            generation: Cell::new(0),
        }
    }

    /// Ask the worker to scan `root`, superseding any scan already running or
    /// queued. A refused thread falls back to scanning right away.
    pub(crate) fn scan(&self, root: &str) {
        let generation = self.supersede();
        let job = RecentScanJob {
            generation,
            root: root.to_string(),
        };
        let mut jobs = self.jobs.borrow_mut();
        if jobs.is_none() {
            *jobs = spawn_recent_worker(Arc::clone(&self.latest), Arc::clone(&self.done));
        }
        match jobs.as_ref() {
            Some(sender) => {
                let _ = sender.send(job);
            }
            None => {
                let rows = scan_recent_files(root);
                publish_recent_scan(
                    &self.done,
                    generation,
                    root.to_string(),
                    rows,
                );
            }
        }
    }

    /// Abandon the scan in flight (the spotlight closed or another workspace
    /// is being opened); its answer is never collected.
    pub(crate) fn cancel(&self) {
        self.supersede();
        let (lock, _) = &*self.done;
        if let Ok(mut slot) = lock.lock() {
            *slot = None;
        }
    }

    /// The finished scan for the newest root, if the worker answered it.
    pub(crate) fn take(&self) -> Option<RecentScanOutcome> {
        let (lock, _) = &*self.done;
        let mut slot = lock.lock().ok()?;
        let matches = slot
            .as_ref()
            .is_some_and(|outcome| outcome.generation == self.generation.get());
        if matches {
            slot.take()
        } else {
            None
        }
    }

    /// Block until the newest scan answers. Used by the tests that drive state
    /// directly instead of through the frame loop; production never waits.
    #[cfg(test)]
    pub(crate) fn wait_for_latest(&self) -> Option<RecentScanOutcome> {
        let (lock, ready) = &*self.done;
        let mut slot = lock.lock().ok()?;
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(outcome) = slot.as_ref() {
                if outcome.generation == self.generation.get() {
                    return slot.take();
                }
                *slot = None;
            }
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            let (guard, timeout) = ready.wait_timeout(slot, remaining).ok()?;
            slot = guard;
            if timeout.timed_out() {
                return None;
            }
        }
    }

    fn supersede(&self) -> u64 {
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        self.latest.store(generation, Ordering::SeqCst);
        generation
    }
}

fn publish_recent_scan(
    done: &Arc<(Mutex<Option<RecentScanOutcome>>, Condvar)>,
    generation: u64,
    root: String,
    rows: Vec<RecentFile>,
) {
    let (lock, ready) = &**done;
    if let Ok(mut slot) = lock.lock() {
        *slot = Some(RecentScanOutcome {
            generation,
            root,
            rows,
        });
        ready.notify_all();
    }
}

fn spawn_recent_worker(
    latest: Arc<AtomicU64>,
    done: Arc<(Mutex<Option<RecentScanOutcome>>, Condvar)>,
) -> Option<Sender<RecentScanJob>> {
    let (jobs, inbox) = mpsc::channel::<RecentScanJob>();
    std::thread::Builder::new()
        .name("goble-recent-files".to_string())
        .spawn(move || {
            while let Ok(mut job) = inbox.recv() {
                while let Ok(newer) = inbox.try_recv() {
                    job = newer;
                }
                latest.fetch_max(job.generation, Ordering::SeqCst);
                let cancelled = || latest.load(Ordering::SeqCst) != job.generation;
                let rows = scan_recent_files_cancellable(&job.root, &cancelled);
                if !cancelled() {
                    publish_recent_scan(&done, job.generation, job.root, rows);
                }
            }
        })
        .ok()
        .map(|_| jobs)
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
    fn the_recent_scan_worker_answers_the_newest_root() {
        let first = tempfile::tempdir().expect("first workspace");
        let second = tempfile::tempdir().expect("second workspace");
        std::fs::write(first.path().join("first.txt"), "a").unwrap();
        std::fs::write(second.path().join("second.txt"), "b").unwrap();
        let first_root = first.path().to_string_lossy().to_string();
        let second_root = second.path().to_string_lossy().to_string();

        let worker = RecentScanWorker::new();
        worker.scan(&first_root);
        worker.scan(&second_root);
        let outcome = worker.wait_for_latest().expect("the newest scan answers");
        assert_eq!(outcome.root, second_root);
        let names: Vec<&str> = outcome.rows.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names, vec!["second.txt"], "only the newest root's rows");

        worker.cancel();
        assert!(
            worker.take().is_none(),
            "a cancelled scan has no result to collect"
        );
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
