//! The rich input's working-directory and git-branch menus.
//!
//! Both are the warp-new model: the menu is a window onto the real machine, and
//! a selection is a real shell command run in the pane's own pty — the
//! directory pill browses the filesystem (`cd`), the branch pill lists the
//! repository's local branches (`git checkout`). Nothing here mutates app
//! state: it reads the disk and the repository, and hands the app the labels to
//! draw and the ids to act on.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::git_process::{git_output_read, run_git};

use goble_ui::elements::diff::{parse_unified_diff, DiffLine, DiffLineKind, Hunk, PreparedDiff};
use goble_ui::elements::{DiffFileStat, DiffSummary};

/// How long the diff control reuses a working-tree read. The control is on
/// screen all the time (unlike the picker menus, which are read only while
/// open), so this is the one place the read is throttled instead of gated.
const DIFF_CACHE_TTL: Duration = Duration::from_millis(1500);
/// A repository with a very large untracked tree would make the frame wait on
/// the disk; the control counts what it can and leaves the rest for the next
/// read.
const MAX_UNTRACKED_FILES: usize = 400;
/// The largest untracked file whose lines are counted. A larger file still
/// counts as changed, with zero counted lines.
const MAX_UNTRACKED_BYTES: u64 = 512 * 1024;
/// The bytes one refresh may read from untracked files in total. A tree with
/// hundreds of new files is common right after a branch switch; the read stays
/// bounded rather than walking all of it while a frame waits.
const MAX_UNTRACKED_TOTAL_BYTES: u64 = 2 * 1024 * 1024;
/// The most of a tracked diff a panel reads. A generated file can produce a
/// diff larger than the whole window; the panel keeps what fits in memory and
/// says the tail was cut.
const MAX_DIFF_DETAIL_BYTES: usize = 8 * 1024 * 1024;

/// One row of the working-directory menu: the label drawn, the absolute
/// directory it stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectoryRow {
    pub label: String,
    pub path: String,
}

/// One row of the branch menu: the branch name and whether it is checked out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchRow {
    pub name: String,
    pub current: bool,
}

/// The label the parent row carries, spelled out the way warp-new spells it.
pub const PARENT_LABEL: &str = ".. (Parent Directory)";

/// The directories directly under `cwd`: hidden entries skipped, alphabetical,
/// with the parent directory as the last row. Unreadable directories yield the
/// parent row alone rather than an error — a menu that cannot list is still a
/// menu that can go up.
pub fn directory_rows(cwd: &str) -> Vec<DirectoryRow> {
    let mut rows: Vec<DirectoryRow> = Vec::new();
    let dir = Path::new(cwd);
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let is_dir = entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false);
            if !is_dir {
                continue;
            }
            let path = entry.path();
            rows.push(DirectoryRow {
                label: name,
                path: goble_ui::path_util::normalize(&path.to_string_lossy()),
            });
        }
    }
    rows.sort_by(|a, b| {
        a.label
            .to_lowercase()
            .cmp(&b.label.to_lowercase())
            .then_with(|| a.label.cmp(&b.label))
    });
    if let Some(parent) = goble_ui::path_util::parent(cwd) {
        rows.push(DirectoryRow {
            label: PARENT_LABEL.to_string(),
            path: parent,
        });
    }
    rows
}

/// The local branches of the repository `cwd` sits in, most recently committed
/// first (warp-new's `git branch --sort=-committerdate`), with the checked-out
/// branch hoisted to the top so the menu opens on the state the pane is in.
/// Empty when `cwd` is not in a repository or git is unavailable.
pub fn branch_rows(cwd: &str) -> Vec<BranchRow> {
    branch_rows_cancellable(cwd, None)
}

fn branch_rows_cancellable(cwd: &str, cancel: Option<&AtomicBool>) -> Vec<BranchRow> {
    let Some(output) = git_output_read(
        cwd,
        &["branch", "--no-color", "--sort=-committerdate"],
        cancel,
    ) else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut rows = Vec::new();
    for line in text.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            continue;
        }
        let (current, name) = match line.strip_prefix("* ") {
            Some(name) => (true, name),
            None => (false, line.trim_start_matches("  ")),
        };
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        rows.push(BranchRow {
            name: name.to_string(),
            current,
        });
    }
    rows.sort_by_key(|row| !row.current);
    rows
}

/// The changed files in `cwd`'s working tree, tracked and untracked, with the
/// line counts the rich input's diff control draws. `None` outside a git
/// repository; `Some` with no files for a clean one.
///
/// Tracked files are read from `git diff --numstat HEAD`, which folds staged
/// and unstaged changes into one comparison against the last commit. A
/// repository with no commit yet falls back to its two staging areas. Untracked
/// files are not in any diff, so they are listed with `git ls-files` and their
/// lines counted directly.
pub fn diff_summary(cwd: &str) -> Option<DiffSummary> {
    diff_summary_cancellable(cwd, None)
}

fn diff_summary_cancellable(cwd: &str, cancel: Option<&AtomicBool>) -> Option<DiffSummary> {
    let root = repo_root_cancellable(cwd, cancel)?;
    let mut counts = BTreeMap::new();
    if let Some(output) = numstat(cwd, &["diff", "--numstat", "HEAD", "--"], cancel) {
        collect_numstat(&mut counts, &output);
    } else {
        for args in [
            &["diff", "--numstat", "--"][..],
            &["diff", "--numstat", "--cached", "--"][..],
        ] {
            if let Some(output) = numstat(cwd, args, cancel) {
                collect_numstat(&mut counts, &output);
            }
        }
    }
    let mut files: Vec<DiffFileStat> = counts
        .into_iter()
        .map(|(path, (added, removed))| DiffFileStat::new(path, added, removed))
        .collect();
    files.extend(untracked_files(&root, cancel));
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Some(DiffSummary::new(files))
}

/// One changed file as the review panel draws it: its path, its line counts
/// and the parsed hunks of its unified diff.
#[derive(Clone, Debug, Default)]
pub struct DiffFileDetail {
    /// The path as git reports it, relative to the repository root.
    pub path: String,
    /// The path on disk, which "Open" hands to a file pane.
    pub absolute_path: String,
    pub added: u32,
    pub removed: u32,
    /// Shared, so the per-frame rebuild clones a pointer rather than every
    /// line of the file's diff.
    pub hunks: Rc<Vec<Hunk>>,
    /// The rows and syntax runs, built once when the diff is read.
    pub prepared: PreparedDiff,
    /// A binary file has no textual hunks; the entry is still listed so the
    /// file count matches the working tree.
    pub binary: bool,
    /// The file was past the read cap, so the panel shows its name and counts
    /// without the diff body.
    pub truncated: bool,
    /// The file has changes staged in the index (`git diff --cached`).
    pub staged: bool,
    /// The file has changes in the working tree (`git diff`), or is untracked.
    /// A file edited after it was staged is both staged and unstaged.
    pub unstaged: bool,
}

/// The working tree's changed files with their full diffs, plus the branch
/// they sit on. What the review pane draws.
#[derive(Clone, Debug, Default)]
pub struct DiffDetail {
    pub branch: String,
    pub root: String,
    pub files: Vec<DiffFileDetail>,
}

impl DiffDetail {
    pub fn files_changed(&self) -> usize {
        self.files.len()
    }

    pub fn added(&self) -> u64 {
        self.files.iter().map(|file| u64::from(file.added)).sum()
    }

    pub fn removed(&self) -> u64 {
        self.files.iter().map(|file| u64::from(file.removed)).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}

/// A working-tree read in the form the background thread can build and send:
/// the same data as [`DiffDetail`], without the shared handles the UI adds.
/// Parsing runs here too, so a periodic refresh costs the frame nothing.
struct GitDiff {
    branch: String,
    root: String,
    files: Vec<GitDiffFile>,
}

#[derive(Default)]
struct GitDiffFile {
    path: String,
    absolute_path: String,
    added: u32,
    removed: u32,
    hunks: Vec<Hunk>,
    binary: bool,
    truncated: bool,
    staged: bool,
    unstaged: bool,
}

/// Read the working tree's changed files together with their unified diffs.
///
/// Tracked changes come from one `git diff HEAD` (or the two staging areas
/// when the repository has no commit yet), split into one section per file.
/// Untracked files are not in any diff, so each one is rendered as a new-file
/// hunk from its own text, under the same size caps the summary uses.
pub fn diff_detail(cwd: &str) -> Option<DiffDetail> {
    diff_detail_with(cwd, None, None)
}

/// The same read, carrying a file's prepared rows into the fresh read when its
/// hunks did not move — a periodic refresh then costs the cards on screen no
/// re-preparation.
fn diff_detail_with(
    cwd: &str,
    previous: Option<&DiffDetail>,
    cancel: Option<&AtomicBool>,
) -> Option<DiffDetail> {
    Some(assemble_detail(git_diff(cwd, cancel)?, previous))
}

fn git_diff(cwd: &str, cancel: Option<&AtomicBool>) -> Option<GitDiff> {
    let root = repo_root_cancellable(cwd, cancel)?;
    // Which side of the index a change lives on. `git diff HEAD` can fold the
    // two areas into one comparison, so the rail asks the index and the
    // working tree directly; a partially staged file is honestly both.
    let (staged_paths, unstaged_paths) = change_paths(&root, cancel);
    let mut sections: BTreeMap<String, RawDiffSection> = BTreeMap::new();
    collect_tracked_sections(&root, &mut sections, cancel);

    let mut files: Vec<GitDiffFile> = sections
        .into_iter()
        .map(|(path, section)| {
            let hunks = parse_unified_diff(&section.text);
            let added = hunks.iter().map(Hunk::added).sum::<usize>() as u32;
            let removed = hunks.iter().map(Hunk::removed).sum::<usize>() as u32;
            GitDiffFile {
                absolute_path: goble_ui::path_util::join(
                    &root.to_string_lossy(),
                    &path,
                ),
                staged: staged_paths.contains(&path),
                unstaged: unstaged_paths.contains(&path),
                path,
                added,
                removed,
                hunks,
                binary: section.binary,
                truncated: false,
            }
        })
        .collect();

    let tracked: std::collections::BTreeSet<String> =
        files.iter().map(|file| file.path.clone()).collect();
    for path in untracked_paths(&root, cancel) {
        if !tracked.contains(&path) {
            files.push(untracked_detail(&root, &path));
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));

    Some(GitDiff {
        branch: branch_name(&root, cancel),
        root: root.to_string_lossy().to_string(),
        files,
    })
}

/// Wrap a worker's read in the handles the review panel draws. A file whose
/// hunks are byte-for-byte the ones already prepared keeps its coloured runs,
/// so the periodic re-read costs no highlighting for the cards on screen.
fn assemble_detail(read: GitDiff, previous: Option<&DiffDetail>) -> DiffDetail {
    let files = read
        .files
        .into_iter()
        .map(|file| {
            let hunks = Rc::new(file.hunks);
            let prepared = previous
                .and_then(|previous| {
                    previous
                        .files
                        .iter()
                        .find(|old| old.path == file.path && old.hunks == hunks)
                })
                .map(|old| old.prepared.clone())
                .unwrap_or_else(|| PreparedDiff::rows_only(&hunks));
            DiffFileDetail {
                absolute_path: file.absolute_path,
                path: file.path,
                added: file.added,
                removed: file.removed,
                hunks,
                prepared,
                binary: file.binary,
                truncated: file.truncated,
                staged: file.staged,
                unstaged: file.unstaged,
            }
        })
        .collect();
    DiffDetail {
        branch: read.branch,
        root: read.root,
        files,
    }
}

/// One file's section of `git diff` output, before it is parsed.
#[derive(Default)]
struct RawDiffSection {
    text: String,
    binary: bool,
}

/// Read the tracked diff and split it into one section per file. The `HEAD`
/// comparison folds staged and unstaged changes together; without a commit
/// the two staging areas are read one after the other.
fn collect_tracked_sections(
    root: &Path,
    sections: &mut BTreeMap<String, RawDiffSection>,
    cancel: Option<&AtomicBool>,
) {
    let args = [
        "diff",
        "--no-color",
        "--no-ext-diff",
        "--unified=3",
        "HEAD",
        "--",
    ];
    if let Some(output) = git_output(&root.to_string_lossy(), &args, cancel) {
        absorb_diff(&output.stdout, sections);
        return;
    }
    for args in [
        &["diff", "--no-color", "--no-ext-diff", "--unified=3", "--"][..],
        &[
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--unified=3",
            "--cached",
            "--",
        ][..],
    ] {
        if let Some(output) = git_output(&root.to_string_lossy(), args, cancel) {
            absorb_diff(&output.stdout, sections);
        }
    }
}

/// Split `git diff` output at its `diff --git` headers and merge sections that
/// name the same file (the no-`HEAD` path can produce two, one per staging
/// area).
fn absorb_diff(bytes: &[u8], sections: &mut BTreeMap<String, RawDiffSection>) {
    let bytes = &bytes[..bytes.len().min(MAX_DIFF_DETAIL_BYTES)];
    let text = String::from_utf8_lossy(bytes);
    let mut current: Option<(String, RawDiffSection)> = None;
    let finish = |current: &mut Option<(String, RawDiffSection)>,
                  sections: &mut BTreeMap<String, RawDiffSection>| {
        if let Some((path, section)) = current.take() {
            let entry = sections.entry(path).or_default();
            entry.text.push_str(&section.text);
            entry.binary |= section.binary;
        }
    };

    for line in text.lines() {
        if line.starts_with("diff --git ") {
            finish(&mut current, sections);
            current = Some((String::new(), RawDiffSection::default()));
        }
        let Some((path, section)) = current.as_mut() else {
            continue;
        };
        if path.is_empty() {
            if let Some(found) =
                diff_header_path(line, "+++ ").or_else(|| diff_header_path(line, "--- "))
            {
                *path = found;
            }
        }
        if line.starts_with("Binary files ") || line == "GIT binary patch" {
            section.binary = true;
        }
        section.text.push_str(line);
        section.text.push('\n');
    }
    finish(&mut current, sections);
}

/// The file a `---`/`+++` header names, without git's `a/`/`b/` prefix.
fn diff_header_path(line: &str, prefix: &str) -> Option<String> {
    let value = line.strip_prefix(prefix)?.trim_end();
    let value = value
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .unwrap_or(value);
    let value = value
        .strip_prefix("b/")
        .or_else(|| value.strip_prefix("a/"))
        .unwrap_or(value);
    (!value.is_empty() && value != "/dev/null").then(|| value.to_string())
}

/// The checked-out branch, or empty for a repository with no commit.
fn branch_name(root: &Path, cancel: Option<&AtomicBool>) -> String {
    git_output(
        &root.to_string_lossy(),
        &["rev-parse", "--abbrev-ref", "HEAD"],
        cancel,
    )
    .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
    .filter(|branch| !branch.is_empty() && branch != "HEAD")
    .unwrap_or_default()
}

/// An untracked file as a new-file hunk. A binary or oversized file keeps its
/// name and is marked so the panel can say why it has no body.
fn untracked_detail(root: &Path, path: &str) -> GitDiffFile {
    let absolute = root.join(path);
    let mut file = GitDiffFile {
        path: path.to_string(),
        absolute_path: goble_ui::path_util::join(&root.to_string_lossy(), path),
        unstaged: true,
        ..GitDiffFile::default()
    };
    let Ok(metadata) = std::fs::metadata(&absolute) else {
        file.truncated = true;
        return file;
    };
    if !metadata.is_file() || metadata.len() > MAX_UNTRACKED_BYTES {
        file.truncated = true;
        return file;
    }
    let Ok(bytes) = std::fs::read(&absolute) else {
        file.truncated = true;
        return file;
    };
    if bytes.iter().take(8192).any(|byte| *byte == 0) {
        file.binary = true;
        return file;
    }
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() {
        return file;
    }
    let count = lines.len() as u32;
    file.added = count;
    file.hunks = vec![Hunk {
        old_start: 0,
        old_count: 0,
        new_start: 1,
        new_count: count,
        section: String::new(),
        lines: lines
            .into_iter()
            .enumerate()
            .map(|(index, text)| DiffLine {
                kind: DiffLineKind::Added,
                old_line: None,
                new_line: Some(index as u32 + 1),
                text: text.to_string(),
            })
            .collect(),
    }];
    file
}

/// Build a [`DiffSummary`] from a remote `ChangedFiles` reply.
pub fn diff_summary_from_remote(value: &serde_json::Value) -> Option<DiffSummary> {
    let files = value.get("files")?.as_array()?;
    let stats = files
        .iter()
        .filter_map(|file| {
            let path = file.get("path")?.as_str()?.to_string();
            let added = file.get("added").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let removed = file.get("removed").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            Some(DiffFileStat::new(path, added, removed))
        })
        .collect::<Vec<_>>();
    Some(DiffSummary::new(stats))
}

/// Build a [`DiffDetail`] from the worker's `Diff` reply JSON, parsing each
/// file's unified diff into the hunks the review pane draws.
pub fn diff_detail_from_remote(
    value: &serde_json::Value,
    previous: Option<&DiffDetail>,
) -> Option<DiffDetail> {
    let root = value.get("root")?.as_str()?.to_string();
    let branch = value
        .get("branch")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let files = value.get("files")?.as_array()?;
    let mut out = Vec::new();
    for file in files {
        let path = file
            .get("path")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if path.is_empty() {
            continue;
        }
        let absolute_path = file
            .get("absolute_path")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| goble_ui::path_util::join(&root, &path));
        let diff_text = file.get("diff").and_then(|v| v.as_str()).unwrap_or("");
        let hunks = parse_unified_diff(diff_text);
        let added = file
            .get("added")
            .and_then(|v| v.as_u64())
            .map(|v| v as u32)
            .unwrap_or_else(|| hunks.iter().map(Hunk::added).sum::<usize>() as u32);
        let removed = file
            .get("removed")
            .and_then(|v| v.as_u64())
            .map(|v| v as u32)
            .unwrap_or_else(|| hunks.iter().map(Hunk::removed).sum::<usize>() as u32);
        out.push(GitDiffFile {
            path,
            absolute_path,
            added,
            removed,
            hunks,
            binary: file.get("binary").and_then(|v| v.as_bool()).unwrap_or(false),
            truncated: file
                .get("truncated")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            staged: file.get("staged").and_then(|v| v.as_bool()).unwrap_or(false),
            unstaged: file
                .get("unstaged")
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
        });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Some(assemble_detail(
        GitDiff {
            branch,
            root,
            files: out,
        },
        previous,
    ))
}

/// The branch menu's "Work in a New Worktree" row id. It is not a branch, so
/// the selection handler recognises it before the checkout path.
pub(crate) const NEW_WORKTREE_ROW: &str = "\u{0}goble-new-worktree";

/// The composer folder menu's sentinel rows: New Project opens the modal and
/// No Project clears the folder. Neither is a path.
pub(crate) const NEW_PROJECT_ROW: &str = "\u{0}goble-new-project";
pub(crate) const NO_PROJECT_ROW: &str = "\u{0}goble-no-project";

/// How long a directory's repository-root answer is reused. A worktree does not
/// change repositories under the app between frames, and the git probe is only
/// needed when a directory is first seen or after this window.
const REPO_ROOT_CACHE_TTL: Duration = Duration::from_secs(10);
/// The most directories the root cache holds; oldest entries are dropped.
const MAX_REPO_ROOT_ENTRIES: usize = 64;

#[derive(Default)]
struct RepoRootCache {
    entries: HashMap<String, (Instant, Option<PathBuf>)>,
    /// How many times the git probe actually ran, so a cache hit is
    /// distinguishable from a repeated probe in tests.
    probes: usize,
}

impl RepoRootCache {
    fn root_at(&mut self, cwd: &str, now: Instant) -> Option<PathBuf> {
        if let Some((at, root)) = self.entries.get(cwd) {
            if now.saturating_duration_since(*at) < REPO_ROOT_CACHE_TTL {
                return root.clone();
            }
        }
        self.probes += 1;
        let root = probe_repo_root(cwd);
        if !self.entries.contains_key(cwd) && self.entries.len() >= MAX_REPO_ROOT_ENTRIES {
            if let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, (at, _))| *at)
                .map(|(path, _)| path.clone())
            {
                self.entries.remove(&oldest);
            }
        }
        self.entries.insert(cwd.to_string(), (now, root.clone()));
        root
    }
}

thread_local! {
    /// The repository root each working directory resolved to, with when it was
    /// probed. Thread-local so the frame thread and the diff worker each keep
    /// their own without a lock on the hot path.
    static REPO_ROOT_CACHE: std::cell::RefCell<RepoRootCache> =
        std::cell::RefCell::new(RepoRootCache::default());
}

/// The repository root `cwd` sits in, or `None` outside a work tree.
pub(crate) fn repo_root(cwd: &str) -> Option<PathBuf> {
    repo_root_at(cwd, Instant::now())
}

/// The clock-driven form of [`repo_root`], so the cache window is testable
/// without sleeping.
pub(crate) fn repo_root_at(cwd: &str, now: Instant) -> Option<PathBuf> {
    if cwd.trim().is_empty() {
        return None;
    }
    REPO_ROOT_CACHE.with(|cache| cache.borrow_mut().root_at(cwd, now))
}

fn probe_repo_root(cwd: &str) -> Option<PathBuf> {
    let output = git_output(cwd, &["rev-parse", "--show-toplevel"], None)?;
    let text = String::from_utf8_lossy(&output.stdout);
    let root = text.trim();
    (!root.is_empty()).then(|| PathBuf::from(root))
}

/// [`repo_root`] with a cancellation flag and the bounded read timeout.
pub(crate) fn repo_root_cancellable(
    cwd: &str,
    cancel: Option<&AtomicBool>,
) -> Option<PathBuf> {
    if cwd.trim().is_empty() {
        return None;
    }
    let output = git_output(cwd, &["rev-parse", "--show-toplevel"], cancel)?;
    let text = String::from_utf8_lossy(&output.stdout);
    let root = text.trim();
    (!root.is_empty()).then(|| PathBuf::from(root))
}

/// `git diff --numstat` output, or `None` when git refused (no repository, no
/// `HEAD`, or no git at all).
fn numstat(cwd: &str, args: &[&str], cancel: Option<&AtomicBool>) -> Option<String> {
    let output = git_output(cwd, args, cancel)?;
    Some(String::from_utf8_lossy(&output.stdout).to_string())
}

/// Run git in `cwd` and return its output only when it succeeded.
fn git_output(cwd: &str, args: &[&str], cancel: Option<&AtomicBool>) -> Option<std::process::Output> {
    git_output_read(cwd, args, cancel)
}

/// The paths whose changes sit in the index, and the paths whose changes sit
/// in the working tree. Both reads are plain `git diff` names, so they answer
/// for staged-only, unstaged-only and partially staged files alike; an unborn
/// branch's staged files still appear because `--cached` compares against the
/// empty tree. Untracked files are not in either diff and are added by the
/// caller as unstaged.
fn change_paths(root: &Path, cancel: Option<&AtomicBool>) -> (HashSet<String>, HashSet<String>) {
    let staged = diff_name_paths(
        root,
        &["diff", "--cached", "--name-only", "-z", "--"],
        cancel,
    );
    let unstaged = diff_name_paths(root, &["diff", "--name-only", "-z", "--"], cancel);
    (staged, unstaged)
}

fn diff_name_paths(
    root: &Path,
    args: &[&str],
    cancel: Option<&AtomicBool>,
) -> HashSet<String> {
    let Some(output) = git_output(&root.to_string_lossy(), args, cancel) else {
        return HashSet::new();
    };
    output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|raw| !raw.is_empty())
        .map(|raw| String::from_utf8_lossy(raw).to_string())
        .collect()
}

/// One row of `--numstat` output: `added\tremoved\tpath`, where a binary file
/// spells both counts as `-`. Renames carry `old => new` in the path, which is
/// what the menu reads.
fn collect_numstat(counts: &mut BTreeMap<String, (u32, u32)>, output: &str) {
    for line in output.lines() {
        let mut parts = line.splitn(3, '\t');
        let Some(added) = parts.next() else {
            continue;
        };
        let Some(removed) = parts.next() else {
            continue;
        };
        let Some(path) = parts.next() else {
            continue;
        };
        let path = path.trim_end_matches('\r').trim();
        if path.is_empty() {
            continue;
        }
        let added = added.parse::<u32>().unwrap_or(0);
        let removed = removed.parse::<u32>().unwrap_or(0);
        let entry = counts.entry(path.to_string()).or_insert((0, 0));
        entry.0 = entry.0.saturating_add(added);
        entry.1 = entry.1.saturating_add(removed);
    }
}

/// The repository's untracked files, each counted as additions. The listing
/// runs at the root so it covers the whole tree, the way the tracked diff from
/// a subdirectory does; paths are root-relative, so reading one joins the root.
fn untracked_files(root: &Path, cancel: Option<&AtomicBool>) -> Vec<DiffFileStat> {
    let mut budget = MAX_UNTRACKED_TOTAL_BYTES;
    untracked_paths(root, cancel)
        .into_iter()
        .map(|path| {
            let added = count_lines(&root.join(&path), &mut budget);
            DiffFileStat::new(path, added, 0)
        })
        .collect()
}

/// The root-relative paths git reports as untracked, in git's order.
fn untracked_paths(root: &Path, cancel: Option<&AtomicBool>) -> Vec<String> {
    let root_arg = root.to_string_lossy();
    let Some(output) = git_output(
        &root_arg,
        &[
            "ls-files",
            "--others",
            "--exclude-standard",
            "--full-name",
            "-z",
        ],
        cancel,
    ) else {
        return Vec::new();
    };
    let mut paths = Vec::new();
    for raw in output.stdout.split(|byte| *byte == 0) {
        if raw.is_empty() {
            continue;
        }
        if paths.len() >= MAX_UNTRACKED_FILES {
            break;
        }
        paths.push(String::from_utf8_lossy(raw).to_string());
    }
    paths
}

/// Count a file's lines for the untracked side of the summary. Binary files and
/// files past the size caps count as zero: the file is still shown, so the
/// control's file count stays true.
fn count_lines(path: &Path, budget: &mut u64) -> u32 {
    let Ok(metadata) = std::fs::metadata(path) else {
        return 0;
    };
    if !metadata.is_file() || metadata.len() > MAX_UNTRACKED_BYTES || metadata.len() > *budget {
        return 0;
    }
    *budget = budget.saturating_sub(metadata.len());
    let Ok(bytes) = std::fs::read(path) else {
        return 0;
    };
    if bytes.is_empty() || bytes.iter().take(8192).any(|byte| *byte == 0) {
        return 0;
    }
    let mut lines = bytes.iter().filter(|byte| **byte == b'\n').count() as u32;
    if !bytes.ends_with(b"\n") {
        lines = lines.saturating_add(1);
    }
    lines
}

/// The directory `path` lives in, for a shell command that has to run there.
pub fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

/// `cd` into `path`, as the shell would be told to do it: the directory pill
/// runs this in the pane's pty rather than setting a variable, so the shell's
/// own idea of where it is moves with it.
pub fn change_directory_command(path: &str) -> String {
    format!("cd {}", shell_quote(path))
}

/// Check `branch` out, the way warp-new's branch pill does.
pub fn checkout_branch_command(branch: &str) -> String {
    format!("git checkout {}", shell_quote(branch))
}

/// Create a new git worktree for the repository at `cwd` and return
/// `(path, branch)`. The original checkout is untouched: `git worktree add`
/// creates a sibling directory and checks out a new branch there, leaving the
/// repository's own HEAD and files exactly where they were.
pub fn create_worktree(cwd: &str) -> Result<(String, String), String> {
    create_worktree_cancellable(cwd, None)
}

/// [`create_worktree`] with an optional cancellation flag; every git child is
/// bounded, prompt-free and process-group killed on timeout/cancel.
pub(crate) fn create_worktree_cancellable(
    cwd: &str,
    cancel: Option<&AtomicBool>,
) -> Result<(String, String), String> {
    let repo = std::path::Path::new(cwd);
    if !repo.join(".git").exists() {
        return Err("This project is not a git repository.".to_string());
    }
    let current = run_git(
        cwd,
        &["rev-parse", "--abbrev-ref", "HEAD"],
        cancel,
    )
    .ok()
    .filter(|out| out.status.success())
    .and_then(|out| String::from_utf8(out.stdout).ok())
    .map(|name| name.trim().to_string())
    .filter(|name| !name.is_empty() && name != "HEAD")
    .ok_or_else(|| "Could not read the repository's branch.".to_string())?;
    let parent = repo
        .parent()
        .ok_or_else(|| "The repository has no parent directory.".to_string())?;
    let name = repo
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "worktree".to_string());
    // A deterministic sibling with a numeric suffix when it already exists;
    // the branch gets the same suffix so choosing the action twice never
    // collides.
    let mut attempt = 1usize;
    loop {
        let suffix = if attempt == 1 {
            String::new()
        } else {
            format!("-{attempt}")
        };
        let path = parent.join(format!("{name}-worktree{suffix}"));
        let branch = format!("{current}-worktree{suffix}");
        if !path.exists() {
            let output = run_git(
                cwd,
                &[
                    "worktree",
                    "add",
                    "-b",
                    &branch,
                    &path.to_string_lossy(),
                    "HEAD",
                ],
                cancel,
            )
            .map_err(|error| format!("Could not run git worktree add: {error}"))?;
            if output.status.success() {
                return Ok((path.to_string_lossy().to_string(), branch));
            }
            return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
        }
        attempt += 1;
        if attempt > 64 {
            return Err("Could not find a free worktree path.".to_string());
        }
    }
}

/// The rows both menus were last built from, kept per rebuild so an open menu
/// is not re-read from the disk on every frame while a closed one costs
/// nothing. Keyed by the directory they describe: a pane that moved lists its
/// new home the moment the menu opens again.
#[derive(Default)]
pub struct PickerCache {
    directories: Option<(String, Vec<DirectoryRow>)>,
    branches: Option<(String, Vec<BranchRow>)>,
    /// The working tree's changed files per directory, with when each was
    /// read. One slot would make two panes on different trees re-read each
    /// other's tree on every frame.
    diff: HashMap<String, (Instant, Option<DiffSummary>)>,
    /// The review pane's full diffs per directory: the pane's refresh
    /// generation and when the read happened. The panel is rebuilt every
    /// frame, so this is throttled like the summary; a generation bump asks
    /// the worker for the fresh read and serves the last answer until it lands.
    detail: HashMap<String, (u64, Instant, Option<Rc<DiffDetail>>)>,
    /// The thread that refreshes the two reads beside the frame. A periodic
    /// `git diff` costs a window's worth of paint, so it runs here and the
    /// stale answer is served until the fresh one lands.
    reader: Option<DiffReader>,
    /// The directories whose summary is being read, so a stale entry asks the
    /// worker once rather than on every frame.
    summary_pending: HashSet<String>,
    /// The generation of the review read in flight, per directory.
    detail_pending: HashMap<String, u64>,
    /// Window-scoped cancellation flag shared with the diff reader and first
    /// reads; dropping the cache cancels any in-flight git process group.
    cancel: Arc<AtomicBool>,
    /// The thread that lists directories/branches while their menus open. A
    /// listing is a disk read or a `git branch`; it runs beside the frame and
    /// the menu shows its rows as soon as they land.
    list_reader: Option<PickerListReader>,
    /// The directory/branch request in flight, with the listing generation that
    /// asked for it, so a closed menu's late answer is dropped.
    directory_pending: Option<(String, u64)>,
    branch_pending: Option<(String, u64)>,
    list_generation: u64,
}

impl Drop for PickerCache {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

/// The most directories the two diff caches keep. A workspace has a handful of
/// panes and composers; past this the tree read longest ago is dropped.
const MAX_DIFF_DIRECTORIES: usize = 8;

/// The two reads a background thread refreshes.
enum ReadWork {
    Summary(String),
    Detail { cwd: String, generation: u64 },
}

enum ReadAnswer {
    Summary {
        cwd: String,
        summary: Option<DiffSummary>,
    },
    Detail {
        cwd: String,
        generation: u64,
        read: Option<GitDiff>,
    },
}

/// What the directory/branch listing worker reads.
enum ListWork {
    Directories { cwd: String, generation: u64 },
    Branches { cwd: String, generation: u64 },
}

enum ListAnswer {
    Directories {
        cwd: String,
        generation: u64,
        rows: Vec<DirectoryRow>,
    },
    Branches {
        cwd: String,
        generation: u64,
        rows: Vec<BranchRow>,
    },
}

/// The thread that keeps `read_dir` and `git branch` off the frame while a
/// composer pill menu is open. Jobs are answered in order; the UI drops an
/// answer whose menu closed or moved on.
struct PickerListReader {
    jobs: Option<Sender<ListWork>>,
    results: Receiver<ListAnswer>,
    cancel: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    done: Receiver<()>,
}

impl PickerListReader {
    fn spawn() -> Self {
        let (jobs, incoming) = mpsc::channel::<ListWork>();
        let (answers, results) = mpsc::channel::<ListAnswer>();
        let (done_tx, done) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let thread_cancel = Arc::clone(&cancel);
        let thread = std::thread::Builder::new()
            .name("goble-picker-lists".to_string())
            .spawn(move || {
                while !thread_cancel.load(Ordering::Relaxed) {
                    let Ok(work) = incoming.recv() else {
                        break;
                    };
                    if thread_cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let answer = match work {
                        ListWork::Directories { cwd, generation } => ListAnswer::Directories {
                            rows: directory_rows(&cwd),
                            cwd,
                            generation,
                        },
                        ListWork::Branches { cwd, generation } => ListAnswer::Branches {
                            rows: branch_rows(&cwd),
                            cwd,
                            generation,
                        },
                    };
                    if answers.send(answer).is_err() {
                        break;
                    }
                }
                let _ = done_tx.send(());
            })
            .ok();
        Self {
            jobs: Some(jobs),
            results,
            cancel,
            thread,
            done,
        }
    }

    fn send(&self, work: ListWork) -> bool {
        self.jobs
            .as_ref()
            .is_some_and(|jobs| jobs.send(work).is_ok())
    }
}

impl Drop for PickerListReader {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
        self.jobs.take();
        crate::preview::join_worker(
            self.thread.take(),
            &self.done,
            crate::preview::WORKER_JOIN_GRACE,
        );
    }
}

/// The thread that keeps the working-tree reads out of the frame. It reads in
/// the order asked and sends the answer back; the frame that asked serves its
/// last answer until this one lands.
struct DiffReader {
    jobs: Option<Sender<ReadWork>>,
    results: Receiver<ReadAnswer>,
    thread: Option<std::thread::JoinHandle<()>>,
    done: Receiver<()>,
}

impl DiffReader {
    fn spawn(cancel: Arc<AtomicBool>) -> Self {
        let (jobs, incoming) = mpsc::channel::<ReadWork>();
        let (answers, results) = mpsc::channel::<ReadAnswer>();
        let (done_tx, done) = mpsc::channel();
        let thread_cancel = Arc::clone(&cancel);
        let thread = std::thread::Builder::new()
            .name("goble-diff-reader".to_string())
            .spawn(move || {
                while !thread_cancel.load(Ordering::Relaxed) {
                    let Ok(work) = incoming.recv() else {
                        break;
                    };
                    if thread_cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let answer = match work {
                        ReadWork::Summary(cwd) => ReadAnswer::Summary {
                            summary: diff_summary_cancellable(&cwd, Some(cancel.as_ref())),
                            cwd,
                        },
                        ReadWork::Detail { cwd, generation } => ReadAnswer::Detail {
                            read: git_diff(&cwd, Some(cancel.as_ref())),
                            cwd,
                            generation,
                        },
                    };
                    if answers.send(answer).is_err() {
                        break;
                    }
                }
                let _ = done_tx.send(());
            })
            .ok();
        Self {
            jobs: Some(jobs),
            results,
            thread,
            done,
        }
    }

    fn send(&self, work: ReadWork) -> bool {
        self.jobs
            .as_ref()
            .is_some_and(|jobs| jobs.send(work).is_ok())
    }
}

impl Drop for DiffReader {
    fn drop(&mut self) {
        // Dropping the job sender ends the worker's `recv` loop; the shared
        // cancellation flag bounds any git command it is still running.
        self.jobs.take();
        crate::preview::join_worker(
            self.thread.take(),
            &self.done,
            crate::preview::WORKER_JOIN_GRACE,
        );
    }
}

impl PickerCache {
    /// The working-directory rows for `cwd`. Only an open menu pays for the
    /// listing, the read runs on the list worker beside the frame, and the
    /// listing is dropped when the menu closes so it is fresh every time it is
    /// opened.
    pub fn directories(&mut self, cwd: &str, open: bool) -> Vec<DirectoryRow> {
        self.collect_list_reads();
        if !open {
            self.directories = None;
            self.directory_pending = None;
            return Vec::new();
        }
        if let Some((cached, rows)) = &self.directories {
            if cached == cwd {
                return rows.clone();
            }
        }
        if self.directory_pending.as_ref().map(|(pending, _)| pending.as_str()) != Some(cwd) {
            self.list_generation = self.list_generation.wrapping_add(1);
            let generation = self.list_generation;
            self.directory_pending = Some((cwd.to_string(), generation));
            if !self.request_list(ListWork::Directories {
                cwd: cwd.to_string(),
                generation,
            }) {
                self.directory_pending = None;
                let rows = directory_rows(cwd);
                self.directories = Some((cwd.to_string(), rows.clone()));
                return rows;
            }
        }
        Vec::new()
    }

    /// The branch rows for the repository `cwd` sits in, under the same rules.
    pub fn branches(&mut self, cwd: &str, open: bool) -> Vec<BranchRow> {
        self.collect_list_reads();
        if !open {
            self.branches = None;
            self.branch_pending = None;
            return Vec::new();
        }
        if let Some((cached, rows)) = &self.branches {
            if cached == cwd {
                return rows.clone();
            }
        }
        if self.branch_pending.as_ref().map(|(pending, _)| pending.as_str()) != Some(cwd) {
            self.list_generation = self.list_generation.wrapping_add(1);
            let generation = self.list_generation;
            self.branch_pending = Some((cwd.to_string(), generation));
            if !self.request_list(ListWork::Branches {
                cwd: cwd.to_string(),
                generation,
            }) {
                self.branch_pending = None;
                let rows = branch_rows(cwd);
                self.branches = Some((cwd.to_string(), rows.clone()));
                return rows;
            }
        }
        Vec::new()
    }

    fn request_list(&mut self, work: ListWork) -> bool {
        let reader = self.list_reader.get_or_insert_with(PickerListReader::spawn);
        if reader.send(work) {
            true
        } else {
            self.list_reader = None;
            false
        }
    }

    fn collect_list_reads(&mut self) {
        let mut landed = Vec::new();
        if let Some(reader) = &self.list_reader {
            while let Ok(answer) = reader.results.try_recv() {
                landed.push(answer);
            }
        }
        for answer in landed {
            self.apply_list_answer(answer);
        }
    }

    fn apply_list_answer(&mut self, answer: ListAnswer) {
        match answer {
            ListAnswer::Directories {
                cwd,
                generation,
                rows,
            } => {
                if self.directory_pending.as_ref()
                    == Some(&(cwd.clone(), generation))
                {
                    self.directory_pending = None;
                    self.directories = Some((cwd, rows));
                }
            }
            ListAnswer::Branches {
                cwd,
                generation,
                rows,
            } => {
                if self.branch_pending.as_ref() == Some(&(cwd.clone(), generation)) {
                    self.branch_pending = None;
                    self.branches = Some((cwd, rows));
                }
            }
        }
    }

    /// Deterministic test hook: wait for the directory/branch worker's answers
    /// instead of racing the thread.
    #[cfg(test)]
    pub(crate) fn wait_for_list_reads(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.directory_pending.is_some() || self.branch_pending.is_some() {
            let Some(reader) = &self.list_reader else {
                break;
            };
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            match reader.results.recv_timeout(remaining) {
                Ok(answer) => self.apply_list_answer(answer),
                Err(_) => break,
            }
        }    }

    /// The working tree's changed files for `cwd`. Unlike the pickers this is
    /// read while the control is visible, so the answer is reused for
    /// [`DIFF_CACHE_TTL`] instead of every frame. Both the first read and a
    /// periodic refresh run on the reader thread: the control serves the last
    /// answer (or `None` until the first lands) and no frame pays for `git diff`.
    pub fn diff(&mut self, cwd: &str) -> Option<DiffSummary> {
        self.collect_reads();
        if let Some((at, summary)) = self.diff.get(cwd) {
            let cached = summary.clone();
            if at.elapsed() < DIFF_CACHE_TTL {
                return cached;
            }
            if !self.summary_pending.contains(cwd) {
                self.request_summary(cwd);
            }
            return cached;
        }
        if !self.summary_pending.contains(cwd) {
            self.request_summary(cwd);
        }
        None
    }

    /// The review pane's diffs for `cwd`, read at most once per
    /// [`DIFF_CACHE_TTL`] or when `generation` changes.
    ///
    /// The first read, a generation bump and the periodic refresh all run on
    /// the reader thread. While a fresh read is in flight the card list keeps
    /// drawing the last answer it has, and the fresh read replaces it when it
    /// lands; opening or refreshing the pane never waits on git.
    pub fn diff_detail(&mut self, cwd: &str, generation: u64) -> Option<Rc<DiffDetail>> {
        self.collect_reads();
        let cached = self
            .detail
            .get(cwd)
            .map(|(cached_generation, at, detail)| (*cached_generation, *at, detail.clone()));
        if let Some((cached_generation, at, detail)) = cached {
            if cached_generation == generation && at.elapsed() < DIFF_CACHE_TTL {
                return detail;
            }
            if self.detail_pending.get(cwd) != Some(&generation) {
                self.request_detail(cwd, generation);
            }
            return detail;
        }
        if self.detail_pending.get(cwd) != Some(&generation) {
            self.request_detail(cwd, generation);
        }
        None
    }

    /// Whether a review read for `cwd` has completed at least once. While it
    /// has not, the pane paints its loading state instead of claiming there is
    /// no working tree.
    pub fn diff_detail_ready(&self, cwd: &str) -> bool {
        self.detail.contains_key(cwd)
    }

    /// Take every finished background read and put it where the frame looks.
    fn collect_reads(&mut self) {
        let mut landed = Vec::new();
        if let Some(reader) = &self.reader {
            while let Ok(answer) = reader.results.try_recv() {
                landed.push(answer);
            }
        }
        for answer in landed {
            match answer {
                ReadAnswer::Summary { cwd, summary } => {
                    self.summary_pending.remove(&cwd);
                    self.diff.insert(cwd, (Instant::now(), summary));
                    self.trim_summaries();
                }
                ReadAnswer::Detail {
                    cwd,
                    generation,
                    read,
                } => {
                    // An answer for a generation the pane moved past is stale.
                    if self.detail_pending.get(&cwd) != Some(&generation) {
                        continue;
                    }
                    self.detail_pending.remove(&cwd);
                    let previous = self
                        .detail
                        .get(&cwd)
                        .and_then(|(_, _, detail)| detail.clone());
                    let detail =
                        read.map(|read| Rc::new(assemble_detail(read, previous.as_deref())));
                    self.detail
                        .insert(cwd, (generation, Instant::now(), detail));
                    self.trim_details();
                }
            }
        }
    }

    fn request_summary(&mut self, cwd: &str) {
        self.summary_pending.insert(cwd.to_string());
        let reader = self
            .reader
            .get_or_insert_with(|| DiffReader::spawn(Arc::clone(&self.cancel)));
        if !reader.send(ReadWork::Summary(cwd.to_string())) {
            self.reader = None;
            self.summary_pending.remove(cwd);
        }
    }

    fn request_detail(&mut self, cwd: &str, generation: u64) {
        self.detail_pending.insert(cwd.to_string(), generation);
        let reader = self
            .reader
            .get_or_insert_with(|| DiffReader::spawn(Arc::clone(&self.cancel)));
        let work = ReadWork::Detail {
            cwd: cwd.to_string(),
            generation,
        };
        if !reader.send(work) {
            self.reader = None;
            self.detail_pending.remove(cwd);
        }
    }

    fn trim_summaries(&mut self) {
        while self.diff.len() > MAX_DIFF_DIRECTORIES {
            let Some(oldest) = self
                .diff
                .iter()
                .min_by_key(|(_, (at, _))| *at)
                .map(|(path, _)| path.clone())
            else {
                break;
            };
            self.diff.remove(&oldest);
        }
    }

    fn trim_details(&mut self) {
        while self.detail.len() > MAX_DIFF_DIRECTORIES {
            let Some(oldest) = self
                .detail
                .iter()
                .min_by_key(|(_, (_, at, _))| *at)
                .map(|(path, _)| path.clone())
            else {
                break;
            };
            self.detail.remove(&oldest);
        }
    }
}

/// The absolute path a directory row points at, resolved against `cwd`.
pub fn resolve(cwd: &str, target: &str) -> String {
    if target.is_empty() {
        return cwd.to_string();
    }
    if goble_ui::path_util::is_absolute(target) {
        target.to_string()
    } else {
        goble_ui::path_util::join(cwd, target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_directory_menu_lists_its_subdirectories_and_the_parent_last() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir(dir.path().join("zeta")).unwrap();
        std::fs::create_dir(dir.path().join("Alpha")).unwrap();
        std::fs::create_dir(dir.path().join(".hidden")).unwrap();
        std::fs::write(dir.path().join("file.txt"), "not a directory").unwrap();

        let rows = directory_rows(&dir.path().to_string_lossy());
        let labels: Vec<&str> = rows.iter().map(|row| row.label.as_str()).collect();
        assert_eq!(
            labels,
            vec!["Alpha", "zeta", PARENT_LABEL],
            "directories only, case-insensitively sorted, parent last"
        );
        assert!(
            rows[0].path.ends_with("/Alpha"),
            "rows carry absolute paths"
        );
    }

    #[test]
    fn a_directory_that_cannot_be_listed_still_offers_the_way_up() {
        let rows = directory_rows("/definitely/not/a/real/directory");
        assert_eq!(rows.len(), 1, "one row: {rows:?}");
        assert_eq!(rows[0].label, PARENT_LABEL);
    }

    #[test]
    fn the_parent_row_points_at_the_directory_above() {
        let rows = directory_rows("/Users/example/project");
        let parent = rows.last().expect("a parent row");
        assert_eq!(parent.path, "/Users/example");
        assert_eq!(
            resolve("/Users/example/project", &parent.path),
            "/Users/example"
        );
    }

    #[test]
    fn a_missing_windows_directory_still_offers_its_parent_row() {
        let rows = directory_rows(r"C:\definitely\not\a\real\directory");
        assert_eq!(rows.len(), 1, "one parent row: {rows:?}");
        assert_eq!(rows[0].label, PARENT_LABEL);
        assert_eq!(rows[0].path, r"C:\definitely\not\a\real");

        let rows = directory_rows(r"\\server\share\team\missing");
        assert_eq!(rows.last().expect("parent row").path, r"\\server\share\team");
    }

    #[test]
    fn directory_targets_resolve_windows_drive_unc_and_mixed_separators() {
        assert_eq!(
            resolve(r"C:\Users\example\project", r"src\ui"),
            r"C:\Users\example\project\src\ui"
        );
        assert_eq!(
            resolve(r"C:\Users\example\project", r"D:\other"),
            r"D:\other"
        );
        assert_eq!(
            resolve(r"C:\Users\example\project", r"\\server\share\docs"),
            r"\\server\share\docs"
        );
        assert_eq!(
            resolve(r"C:\Users\example\project", ".."),
            r"C:\Users\example\project\.."
        );
    }

    #[test]
    fn the_selection_commands_are_shell_quoted() {
        assert_eq!(
            change_directory_command("/Users/me/My Project"),
            "cd '/Users/me/My Project'"
        );
        assert_eq!(
            checkout_branch_command("feature/x"),
            "git checkout 'feature/x'"
        );
        assert_eq!(
            checkout_branch_command("it's"),
            r"git checkout 'it'\''s'",
            "a quote in a name cannot end the command"
        );
    }

    #[test]
    fn a_closed_menu_lists_nothing_and_is_not_cached() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir(dir.path().join("child")).unwrap();
        let cwd = dir.path().to_string_lossy().to_string();

        let mut cache = PickerCache::default();
        assert!(cache.directories(&cwd, false).is_empty(), "closed: no rows");

        let open = cache.directories(&cwd, true);
        assert!(
            open.is_empty(),
            "the first frame returns at once while the listing worker runs"
        );
        cache.wait_for_list_reads();
        let open = cache.directories(&cwd, true);
        assert!(open.iter().any(|row| row.label == "child"));

        // A directory created after the listing shows up the next time the menu
        // opens, because a closed menu drops the cache.
        std::fs::create_dir(dir.path().join("later")).unwrap();
        assert!(cache.directories(&cwd, false).is_empty());
        let reopened = cache.directories(&cwd, true);
        assert!(reopened.is_empty());
        cache.wait_for_list_reads();
        let reopened = cache.directories(&cwd, true);
        assert!(
            reopened.iter().any(|row| row.label == "later"),
            "the reopened menu is re-read: {reopened:?}"
        );
    }

    #[test]
    fn a_directory_outside_a_repository_has_no_branches() {
        let dir = tempfile::tempdir().expect("temp dir");
        assert!(branch_rows(&dir.path().to_string_lossy()).is_empty());
    }

    #[test]
    fn a_branch_menu_lists_branches_from_the_background_worker() {
        if !git_available() {
            return;
        }
        let repo = repository();
        let cwd = repo.path().to_string_lossy().to_string();
        let mut cache = PickerCache::default();
        assert!(
            cache.branches(&cwd, true).is_empty(),
            "the first frame returns at once while the worker lists branches"
        );
        cache.wait_for_list_reads();
        let rows = cache.branches(&cwd, true);
        assert!(!rows.is_empty(), "the repository's branch is listed");
        assert_eq!(
            rows.iter().filter(|row| row.current).count(),
            1,
            "exactly the checked-out branch is marked current: {rows:?}"
        );
    }

    #[test]
    fn repo_root_is_cached_per_directory_with_a_bounded_window() {
        if !git_available() {
            return;
        }
        let dir = tempfile::tempdir().expect("temp dir");
        let cwd = dir.path().to_string_lossy().to_string();
        let t0 = Instant::now();
        assert!(repo_root_at(&cwd, t0).is_none(), "not a repository yet");
        git(dir.path(), &["init", "-q"]);
        assert!(
            repo_root_at(&cwd, t0 + Duration::from_secs(1)).is_none(),
            "the negative answer is reused inside the window"
        );
        let root = repo_root_at(&cwd, t0 + REPO_ROOT_CACHE_TTL + Duration::from_millis(1))
            .expect("the repository is found after the window");
        let expected = std::fs::canonicalize(dir.path())
            .unwrap_or_else(|_| dir.path().to_path_buf());
        let actual = std::fs::canonicalize(&root).unwrap_or(root);
        assert_eq!(actual, expected);
        assert!(
            REPO_ROOT_CACHE.with(|cache| cache.borrow().probes) >= 2,
            "the initial miss and the expiry each probed once"
        );
    }

    #[test]
    fn numstat_rows_keep_paths_and_treat_binary_counts_as_zero() {
        let mut counts = BTreeMap::new();
        collect_numstat(
            &mut counts,
            "12\t3\tsrc/lib.rs\n-\t-\tassets/logo.png\n4\t1\told.rs => new.rs\n",
        );
        assert_eq!(counts.get("src/lib.rs"), Some(&(12, 3)));
        assert_eq!(counts.get("assets/logo.png"), Some(&(0, 0)));
        assert_eq!(counts.get("old.rs => new.rs"), Some(&(4, 1)));
    }

    fn git_available() -> bool {
        Command::new("git")
            .arg("--version")
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    }

    fn git(dir: &Path, args: &[&str]) {
        let output = Command::new("git")
            .current_dir(dir)
            .args(args)
            .output()
            .expect("git runs");
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn repository() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("temp dir");
        git(dir.path(), &["init", "-q"]);
        git(dir.path(), &["config", "user.email", "test@example.com"]);
        git(dir.path(), &["config", "user.name", "Test"]);
        std::fs::write(dir.path().join("tracked.txt"), "one\n").unwrap();
        git(dir.path(), &["add", "."]);
        git(dir.path(), &["commit", "-q", "-m", "initial"]);
        dir
    }

    /// Poll the cache the way the frame loop does until the worker answer
    /// satisfies `ready`, with a bounded deadline so a broken worker fails the
    /// test instead of hanging it.
    fn wait_summary(
        cache: &mut PickerCache,
        cwd: &str,
        ready: impl Fn(&DiffSummary) -> bool,
    ) -> DiffSummary {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(summary) = cache.diff(cwd) {
                if ready(&summary) {
                    return summary;
                }
            }
            assert!(
                Instant::now() < deadline,
                "the background diff summary lands"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn wait_detail(
        cache: &mut PickerCache,
        cwd: &str,
        generation: u64,
        ready: impl Fn(&DiffDetail) -> bool,
    ) -> Rc<DiffDetail> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(detail) = cache.diff_detail(cwd, generation) {
                if ready(&detail) {
                    return detail;
                }
            }
            assert!(
                Instant::now() < deadline,
                "the background diff detail lands"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_diff_summary_counts_tracked_and_untracked_files() {
        if !git_available() {
            return;
        }
        let repo = repository();
        let cwd = repo.path().to_string_lossy().to_string();
        assert!(
            diff_summary(&cwd).expect("a repository").is_empty(),
            "a fresh commit is clean"
        );

        std::fs::write(repo.path().join("tracked.txt"), "one\ntwo\nthree\n").unwrap();
        std::fs::write(repo.path().join("new.txt"), "a\nb").unwrap();

        let summary = diff_summary(&cwd).expect("a repository");
        let mut rows: Vec<(String, u32, u32)> = summary
            .files
            .iter()
            .map(|file| (file.path.clone(), file.added, file.removed))
            .collect();
        rows.sort();
        assert_eq!(
            rows,
            vec![
                ("new.txt".to_string(), 2, 0),
                ("tracked.txt".to_string(), 2, 0),
            ],
            "untracked lines are additions and tracked changes compare against HEAD"
        );
        assert_eq!(summary.files_changed(), 2);
        assert_eq!(summary.added(), 4);
        assert_eq!(summary.removed(), 0);
    }

    #[test]
    fn a_directory_outside_a_repository_has_no_diff() {
        let dir = tempfile::tempdir().expect("temp dir");
        assert!(diff_summary(&dir.path().to_string_lossy()).is_none());
    }

    #[test]
    fn the_diff_detail_parses_tracked_changes_and_new_files() {
        if !git_available() {
            return;
        }
        let repo = repository();
        let cwd = repo.path().to_string_lossy().to_string();
        std::fs::write(repo.path().join("tracked.txt"), "one\ntwo\nthree\n").unwrap();
        std::fs::write(repo.path().join("new.txt"), "a\nb\n").unwrap();

        let detail = diff_detail(&cwd).expect("a repository");
        assert!(!detail.branch.is_empty(), "the pane names the branch");
        assert_eq!(detail.files_changed(), 2);
        assert_eq!(detail.added(), 4);
        assert_eq!(detail.removed(), 0);

        let paths: Vec<&str> = detail.files.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(paths, vec!["new.txt", "tracked.txt"], "sorted by path");

        let tracked = &detail.files[1];
        assert_eq!((tracked.added, tracked.removed), (2, 0));
        assert!(!tracked.binary && !tracked.truncated);
        assert!(
            !tracked.hunks.is_empty(),
            "the change is parsed into hunks: {tracked:?}"
        );
        assert!(
            Path::new(&tracked.absolute_path).exists(),
            "Open hands the file pane a path on disk: {}",
            tracked.absolute_path
        );
        assert!(tracked.absolute_path.ends_with("tracked.txt"));

        let untracked = &detail.files[0];
        assert_eq!((untracked.added, untracked.removed), (2, 0));
        let hunk = untracked
            .hunks
            .first()
            .expect("a synthesized new-file hunk");
        assert_eq!((hunk.old_start, hunk.new_start), (0, 1));
        assert!(
            hunk.lines
                .iter()
                .all(|line| line.kind == DiffLineKind::Added),
            "every line of a new file is an addition"
        );
    }

    #[test]
    fn the_diff_detail_marks_staged_and_unstaged_changes() {
        if !git_available() {
            return;
        }
        let repo = repository();
        let cwd = repo.path().to_string_lossy().to_string();

        // A staged edit and an untracked file are on opposite sides of the
        // index; the rail reads the real diff names, not a guess from status.
        std::fs::write(repo.path().join("tracked.txt"), "one\ntwo\n").unwrap();
        git(repo.path(), &["add", "tracked.txt"]);
        std::fs::write(repo.path().join("new.txt"), "gamma\n").unwrap();

        let detail = diff_detail(&cwd).expect("a repository");
        let tracked = detail
            .files
            .iter()
            .find(|file| file.path == "tracked.txt")
            .expect("the staged file");
        assert!(tracked.staged, "the index holds the edit");
        assert!(!tracked.unstaged, "the working tree matches the index");

        let untracked = detail
            .files
            .iter()
            .find(|file| file.path == "new.txt")
            .expect("the untracked file");
        assert!(!untracked.staged, "an untracked file is not in the index");
        assert!(untracked.unstaged, "an untracked file is a working-tree change");

        // Editing the staged file again gives it a second, unstaged diff.
        std::fs::write(repo.path().join("tracked.txt"), "one\ntwo\nthree\n").unwrap();
        let detail = diff_detail(&cwd).expect("a repository");
        let tracked = detail
            .files
            .iter()
            .find(|file| file.path == "tracked.txt")
            .expect("the partially staged file");
        assert!(
            tracked.staged && tracked.unstaged,
            "a file edited after staging has both sides: {tracked:?}"
        );
    }

    #[test]
    fn a_binary_and_a_deleted_file_are_listed_without_textual_lines() {
        if !git_available() {
            return;
        }
        let repo = repository();
        let cwd = repo.path().to_string_lossy().to_string();
        std::fs::write(repo.path().join("image.bin"), [0u8, 1, 2, 3]).unwrap();
        std::fs::remove_file(repo.path().join("tracked.txt")).unwrap();

        let detail = diff_detail(&cwd).expect("a repository");
        let binary = detail
            .files
            .iter()
            .find(|file| file.path == "image.bin")
            .expect("the binary file is listed");
        assert!(binary.binary, "a NUL byte marks the file binary");
        assert!(binary.hunks.is_empty());

        let deleted = detail
            .files
            .iter()
            .find(|file| file.path == "tracked.txt")
            .expect("a deleted file keeps its pre-image path");
        assert_eq!((deleted.added, deleted.removed), (0, 1));
        assert!(!deleted.hunks.is_empty());
    }

    #[test]
    fn the_diff_detail_reads_again_only_when_the_generation_changes() {
        if !git_available() {
            return;
        }
        let repo = repository();
        let cwd = repo.path().to_string_lossy().to_string();

        let mut cache = PickerCache::default();
        assert!(
            wait_detail(&mut cache, &cwd, 0, |detail| detail.is_empty()).is_empty(),
            "a fresh commit is clean"
        );
        std::fs::write(repo.path().join("new.txt"), "line\n").unwrap();
        assert!(
            cache
                .diff_detail(&cwd, 0)
                .expect("the cached read is served")
                .is_empty(),
            "the same generation serves the cached read"
        );
        // The bump asks the worker and serves the previous answer immediately;
        // the fresh tree arrives on a later pass, never on the frame's thread.
        assert!(
            cache
                .diff_detail(&cwd, 1)
                .expect("the previous answer is still drawn")
                .is_empty(),
            "a generation bump does not block the frame on git"
        );
        assert_eq!(
            wait_detail(&mut cache, &cwd, 1, |detail| detail.files_changed() == 1).files_changed(),
            1,
            "a refresh reads the tree again on the worker"
        );
    }

    /// First reads are worker work too: the getters return before git has run
    /// and the answers land through the same poll the frame loop uses.
    #[test]
    fn the_first_diff_reads_run_off_the_frame_thread() {
        if !git_available() {
            return;
        }
        let repo = repository();
        let cwd = repo.path().to_string_lossy().to_string();
        std::fs::write(repo.path().join("new.txt"), "line\n").unwrap();

        let mut cache = PickerCache::default();
        let started = Instant::now();
        assert!(
            cache.diff(&cwd).is_none(),
            "the first summary is requested, not read inline"
        );
        assert!(
            cache.summary_pending.contains(&cwd),
            "the summary is queued for the worker"
        );
        assert!(
            cache.diff_detail(&cwd, 0).is_none(),
            "the first detail is requested, not read inline"
        );
        assert!(
            started.elapsed() < Duration::from_millis(250),
            "asking for the first reads returns immediately: {:?}",
            started.elapsed()
        );
        assert_eq!(
            cache.detail_pending.get(&cwd),
            Some(&0),
            "the detail is queued for the worker"
        );

        assert_eq!(
            wait_summary(&mut cache, &cwd, |summary| summary.files_changed() == 1).files_changed(),
            1
        );
        assert_eq!(
            wait_detail(&mut cache, &cwd, 0, |detail| detail.files_changed() == 1).files_changed(),
            1
        );
    }

    #[test]
    fn the_diff_header_path_strips_prefixes_and_ignores_dev_null() {
        assert_eq!(
            diff_header_path("+++ b/src/lib.rs", "+++ "),
            Some("src/lib.rs".to_string())
        );
        assert_eq!(
            diff_header_path("--- \"a/space name.rs\"", "--- "),
            Some("space name.rs".to_string())
        );
        assert_eq!(diff_header_path("+++ /dev/null", "+++ "), None);
        assert_eq!(diff_header_path("--- /dev/null", "--- "), None);
    }

    /// A periodic refresh runs on the reader thread: the stale answer is served
    /// first, so the frame never waits on `git diff`, and the fresh one lands a
    /// frame or two later.
    #[test]
    fn a_periodic_diff_refresh_is_read_beside_the_frame() {
        if !git_available() {
            return;
        }
        let repo = repository();
        let cwd = repo.path().to_string_lossy().to_string();
        let mut cache = PickerCache::default();
        assert!(wait_detail(&mut cache, &cwd, 0, |detail| detail.is_empty()).is_empty());

        std::fs::write(repo.path().join("new.txt"), "line\n").unwrap();
        // Age the entry past the TTL instead of sleeping the suite.
        if let Some((_, at, _)) = cache.detail.get_mut(&cwd) {
            *at = Instant::now() - DIFF_CACHE_TTL - Duration::from_millis(1);
        }
        assert!(
            cache.diff_detail(&cwd, 0).expect("repository").is_empty(),
            "the stale read is served while the worker refreshes"
        );

        let start = Instant::now();
        loop {
            let detail = cache.diff_detail(&cwd, 0).expect("repository");
            if detail.files_changed() == 1 {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "the worker's read lands"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Two review panes on different trees each keep their own read: one slot
    /// would make every frame re-read the other pane's tree.
    #[test]
    fn the_diff_detail_cache_keeps_each_directory() {
        if !git_available() {
            return;
        }
        let first = repository();
        let second = repository();
        let first_cwd = first.path().to_string_lossy().to_string();
        let second_cwd = second.path().to_string_lossy().to_string();
        std::fs::write(second.path().join("now.txt"), "line\n").unwrap();

        let mut cache = PickerCache::default();
        let first_read = wait_detail(&mut cache, &first_cwd, 0, |detail| detail.is_empty());
        let second_read =
            wait_detail(&mut cache, &second_cwd, 0, |detail| detail.files_changed() == 1);
        assert_eq!(second_read.files_changed(), 1);
        let first_again = cache.diff_detail(&first_cwd, 0).expect("repository");
        assert!(
            Rc::ptr_eq(&first_read, &first_again),
            "the first tree's read survives the second's"
        );
        let second_again = cache.diff_detail(&second_cwd, 0).expect("repository");
        assert!(
            Rc::ptr_eq(&second_read, &second_again),
            "and each pane keeps its own"
        );
    }

    #[test]
    fn the_diff_cache_is_keyed_by_the_directory() {
        if !git_available() {
            return;
        }
        let first = repository();
        let second = repository();
        let first_cwd = first.path().to_string_lossy().to_string();
        let second_cwd = second.path().to_string_lossy().to_string();
        std::fs::write(second.path().join("now.txt"), "line\n").unwrap();

        let mut cache = PickerCache::default();
        assert!(wait_summary(&mut cache, &first_cwd, |s| s.is_empty()).is_empty());
        assert_eq!(
            wait_summary(&mut cache, &second_cwd, |s| s.files_changed() == 1).files_changed(),
            1,
            "a pane that moves to another directory reads it on the worker"
        );
        assert!(
            cache.diff(&first_cwd).expect("repository").is_empty(),
            "and coming back serves the first directory's cached read"
        );
    }
}
