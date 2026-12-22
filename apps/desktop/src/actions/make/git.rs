//! Git jobs and linked worktrees behind the review pane's tools.

use super::*;
use std::sync::atomic::AtomicBool;

use crate::git_process::{
    run_gh, run_git, GitJobFinishGuard, GitJobHandle,
};

/// One git job the review pane can start. The commit carries the message the
/// bar held when the user pressed Commit.
pub(super) enum GitJob {
    Commit(String),
    Push,
    CreatePr,
    Revert(String),
}

/// Run `job` in `cwd` on its own thread and put its word in `result`. A push
/// or a pull request waits on the network, so the frame must not. Every child
/// is bounded, prompt-free and killed as a process group on timeout, cancel or
/// pane/window close.
pub(super) fn spawn_git_job(
    cwd: String,
    job: GitJob,
    result: DiffGitResult,
    handle: Option<GitJobHandle>,
) {
    std::thread::spawn(move || {
        let _finish = handle.clone().map(GitJobFinishGuard);
        let cancel = handle.as_ref().map(GitJobHandle::shared_flag);
        let outcome = run_git_job(&cwd, job, cancel.as_deref());
        if let Ok(mut slot) = result.lock() {
            *slot = Some(outcome);
        }
    });
}

fn run_git_job(
    cwd: &str,
    job: GitJob,
    cancel: Option<&AtomicBool>,
) -> Result<String, String> {
    match job {
        GitJob::Commit(message) => {
            let add = git(cwd, &["add", "-A"], cancel)?;
            if !add.status.success() {
                return Err(git_failure(&add));
            }
            let commit = git(cwd, &["commit", "-m", &message], cancel)?;
            if !commit.status.success() {
                return Err(git_failure(&commit));
            }
            Ok("Committed".to_string())
        }
        GitJob::Push => {
            push_branch(cwd, cancel)?;
            Ok("Pushed".to_string())
        }
        GitJob::CreatePr => {
            // `gh` asks a terminal where to push a branch that has no upstream,
            // and a worker has no terminal. Pushing first makes the branch's
            // remote explicit, so the pull request is the only question left.
            push_branch(cwd, cancel)?;
            let output = run_gh(cwd, &["pr", "create", "--fill"], cancel)?;
            if !output.status.success() {
                return Err(git_failure(&output));
            }
            Ok(first_line(&output.stdout).unwrap_or_else(|| "Pull request created".to_string()))
        }
        GitJob::Revert(path) => {
            let tracked = git(cwd, &["ls-files", "--error-unmatch", "--", &path], cancel)?;
            let output = if tracked.status.success() {
                git(cwd, &["checkout", "HEAD", "--", &path], cancel)?
            } else {
                // An untracked file has no `HEAD` version to restore; its whole
                // content is the change, so reverting removes it.
                git(cwd, &["clean", "-f", "--", &path], cancel)?
            };
            if !output.status.success() {
                return Err(git_failure(&output));
            }
            Ok(format!("Reverted {path}"))
        }
    }
}

/// Create a linked git worktree of the repository `cwd` sits in, under
/// `worktrees_root`, on a fresh branch. The current checkout is not touched:
/// `git worktree add` writes the repository's metadata and a second checkout.
/// The new worktree's absolute path is the success value.
pub(crate) fn create_linked_worktree(
    cwd: &str,
    worktrees_root: &std::path::Path,
) -> Result<String, String> {
    create_linked_worktree_cancellable(cwd, worktrees_root, None)
}

/// [`create_linked_worktree`] with a cancellation flag, bounded by the git job
/// timeout and prompt-free.
pub(crate) fn create_linked_worktree_cancellable(
    cwd: &str,
    worktrees_root: &std::path::Path,
    cancel: Option<&AtomicBool>,
) -> Result<String, String> {
    let root = crate::ui::pickers::repo_root_cancellable(cwd, cancel)
        .ok_or_else(|| "the current folder is not a git repository".to_string())?;
    let repo_name = root
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "repo".to_string());
    let slug: String = repo_name
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
        .collect();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0);
    std::fs::create_dir_all(worktrees_root)
        .map_err(|error| format!("could not create the worktrees folder: {error}"))?;
    let root_text = root.to_string_lossy().to_string();
    for attempt in 0..64u32 {
        let suffix = if attempt == 0 {
            String::new()
        } else {
            format!("-{attempt}")
        };
        let dest = worktrees_root.join(format!("{slug}-{stamp}{suffix}"));
        if dest.exists() {
            continue;
        }
        let branch = format!("goble/{slug}-{stamp}{suffix}");
        let dest_text = dest.to_string_lossy().to_string();
        let output = git(
            &root_text,
            &["worktree", "add", "-b", &branch, &dest_text, "HEAD"],
            cancel,
        )?;
        if output.status.success() {
            return Ok(dest_text);
        }
        return Err(git_failure(&output));
    }
    Err("could not find a free worktree name".to_string())
}

/// Push the checked-out branch. A branch that was never pushed has no
/// upstream; the first push creates one. Any other refusal is reported as it
/// came.
fn push_branch(cwd: &str, cancel: Option<&AtomicBool>) -> Result<(), String> {
    let push = git(cwd, &["push"], cancel)?;
    if push.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&push.stderr);
    if !stderr.contains("no upstream") && !stderr.contains("set-upstream") {
        return Err(git_failure(&push));
    }
    let set = git(cwd, &["push", "--set-upstream", "origin", "HEAD"], cancel)?;
    if !set.status.success() {
        return Err(git_failure(&set));
    }
    Ok(())
}

fn git(
    cwd: &str,
    args: &[&str],
    cancel: Option<&AtomicBool>,
) -> Result<std::process::Output, String> {
    run_git(cwd, args, cancel)
}

/// The one line a failure is reported by: the last non-empty line git wrote,
/// which is the reason rather than the hint above it.
fn git_failure(output: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    last_line(&stderr)
        .or_else(|| last_line(&String::from_utf8_lossy(&output.stdout)))
        .unwrap_or_else(|| "git failed".to_string())
}

fn first_line(bytes: &[u8]) -> Option<String> {
    String::from_utf8_lossy(bytes)
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_string)
}

fn last_line(text: &str) -> Option<String> {
    text.lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_string)
}
