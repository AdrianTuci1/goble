//! UiState bindings for the desktop git-job cancellation registry and the
//! background git tasks that must not run on the frame's thread.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;

use super::*;
use crate::actions::make::git::create_linked_worktree_cancellable;
use crate::git_process::{GitJobFinishGuard, GitJobHandle};
use crate::ui::pickers::create_worktree_cancellable;

/// One finished background git task waiting to be folded into the app state.
enum GitTaskResult {
    /// The repository and git-relative path a file context menu's Revert row
    /// refers to, resolved off the frame so opening the menu never runs git.
    RevertTarget {
        request: u64,
        path: String,
        target: Option<FileRevertTarget>,
    },
    /// A worktree creation finished; `toast_on_error` is true for the branch
    /// menu's action, whose failure the user sees as a toast.
    Worktree {
        pane_id: u64,
        cwd: String,
        result: Result<String, String>,
        toast_on_error: bool,
    },
}

/// Shared state between the UI thread and the background git tasks it starts.
pub(crate) struct GitTaskState {
    results: Arc<Mutex<Vec<GitTaskResult>>>,
    file_menu_request: u64,
}

impl Default for GitTaskState {
    fn default() -> Self {
        Self {
            results: Arc::new(Mutex::new(Vec::new())),
            file_menu_request: 0,
        }
    }
}

impl UiState {
    /// Register a new git job tied to `pane_id` (or only to the window) and
    /// return its cancellation/completion handle.
    pub fn start_git_job(&mut self, pane_id: Option<u64>) -> GitJobHandle {
        self.git_jobs.borrow_mut().register(pane_id)
    }

    /// Cancel every git job a closing pane started.
    pub fn cancel_git_jobs_for_pane(&mut self, pane_id: u64) {
        self.git_jobs.borrow_mut().cancel_pane(pane_id);
    }

    /// Cancel every in-flight git job when the window shuts down.
    pub fn shutdown_git_jobs(&self) {
        self.git_jobs.borrow_mut().cancel_all();
    }

    /// The window-wide cancellation flag used by synchronous git reads that
    /// are not attached to a single job handle (file menu).
    pub(crate) fn git_window_cancel(&self) -> Arc<AtomicBool> {
        self.git_jobs.borrow().window_cancel()
    }

    /// Resolve the file context menu's git backend on a worker thread. The
    /// answer updates the menu only if it is still open for this request.
    pub(crate) fn resolve_file_menu_revert(&mut self, path: String) {
        self.git_tasks.file_menu_request = self.git_tasks.file_menu_request.wrapping_add(1);
        let request = self.git_tasks.file_menu_request;
        let cancel = self.git_window_cancel();
        let results = Arc::clone(&self.git_tasks.results);
        let spawned = std::thread::Builder::new()
            .name("goble-git-revert-target".to_string())
            .spawn(move || {
                let target = super::file_menu::file_revert_target(&path, Some(cancel.as_ref()));
                if let Ok(mut slot) = results.lock() {
                    slot.push(GitTaskResult::RevertTarget {
                        request,
                        path,
                        target,
                    });
                }
            });
        if let Err(error) = spawned {
            log::warn!("could not start the revert-target lookup: {error}");
        }
    }

    /// Start creating a sibling worktree for the pane's checkout, off the UI
    /// thread; the pane moves when the completion is folded in by
    /// [`Self::poll_git_tasks`].
    pub(crate) fn start_sibling_worktree(&mut self, pane_id: u64, cwd: String) {
        self.spawn_worktree_task(pane_id, cwd, None);
    }

    /// Start creating a linked worktree under `root` for the branch menu's
    /// "Work in a New Worktree" row, off the UI thread.
    pub(crate) fn start_linked_worktree(&mut self, pane_id: u64, cwd: String, root: PathBuf) {
        self.spawn_worktree_task(pane_id, cwd, Some(root));
    }

    fn spawn_worktree_task(&mut self, pane_id: u64, cwd: String, root: Option<PathBuf>) {
        let handle = self.start_git_job(Some(pane_id));
        let results = Arc::clone(&self.git_tasks.results);
        let toast_on_error = root.is_some();
        let spawned = std::thread::Builder::new()
            .name("goble-worktree".to_string())
            .spawn(move || {
                let _finish = GitJobFinishGuard(handle.clone());
                let cancel = handle.shared_flag();
                let result = match root {
                    Some(root) => create_linked_worktree_cancellable(
                        &cwd,
                        &root,
                        Some(cancel.as_ref()),
                    ),
                    None => create_worktree_cancellable(&cwd, Some(cancel.as_ref()))
                        .map(|(path, _branch)| path),
                };
                if let Ok(mut slot) = results.lock() {
                    slot.push(GitTaskResult::Worktree {
                        pane_id,
                        cwd,
                        result,
                        toast_on_error,
                    });
                }
            });
        if let Err(error) = spawned {
            log::warn!("could not start the worktree worker: {error}");
        }
    }

    /// Fold every finished background git task into the app state. Called by
    /// the frame loop before the snapshot reads pane paths and the open menu.
    pub fn poll_git_tasks(&mut self, desktop: Option<&DesktopState>) {
        let results = {
            let mut slot = match self.git_tasks.results.lock() {
                Ok(slot) => slot,
                Err(poisoned) => poisoned.into_inner(),
            };
            std::mem::take(&mut *slot)
        };
        for result in results {
            match result {
                GitTaskResult::RevertTarget {
                    request,
                    path,
                    target,
                } => {
                    if request != self.git_tasks.file_menu_request {
                        continue;
                    }
                    if let Some(menu) = self.file_menu.borrow_mut().as_mut() {
                        if menu.path == path {
                            menu.revert = target;
                        }
                    }
                }
                GitTaskResult::Worktree {
                    pane_id,
                    cwd,
                    result,
                    toast_on_error,
                } => match result {
                    Ok(path) => {
                        // A pane closed while git was creating the worktree no
                        // longer exists to move.
                        if !self.pane_sessions.contains_key(&pane_id) {
                            continue;
                        }
                        let chat = self.pane_conversation_id(pane_id);
                        self.set_pane_path(pane_id, path.clone());
                        if let (Some(chat), Some(desktop)) = (chat, desktop) {
                            if let Err(error) = desktop.set_chat_working_dir(&chat, &path) {
                                log::warn!("set_chat_working_dir failed: {error}");
                            }
                        }
                    }
                    Err(reason) => {
                        log::warn!("create_worktree failed for {cwd}: {reason}");
                        if toast_on_error {
                            self.show_toast(crate::state::ToastKind::WorktreeFailed { reason });
                        }
                    }
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use goble_ui::geometry::vec2f;

    fn git(cwd: &std::path::Path, args: &[&str]) -> bool {
        std::process::Command::new("git")
            .arg("-C")
            .arg(cwd)
            .args(args)
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    }

    fn repo_with_file(name: &str) -> Option<(tempfile::TempDir, std::path::PathBuf, std::path::PathBuf)> {
        let dir = tempfile::tempdir().expect("temp dir");
        let repo = dir.path().join(name);
        std::fs::create_dir_all(repo.join("src")).expect("repo dir");
        if !git(&repo, &["init", "-q", "--initial-branch=main"]) {
            return None;
        }
        if !git(
            &repo,
            &[
                "-c",
                "user.email=test@example.com",
                "-c",
                "user.name=Test",
                "commit",
                "--allow-empty",
                "-m",
                "init",
            ],
        ) {
            return None;
        }
        let file = repo.join("src").join("main.rs");
        std::fs::write(&file, "fn main() {}\n").expect("file");
        Some((dir, repo, file))
    }

    /// Worktree creation runs on a worker thread: the click returns with the
    /// pane still on the old checkout, and the move lands through the frame
    /// poll once git finishes.
    #[test]
    fn linked_worktree_creation_is_async_and_applies_on_poll() {
        let Some((dir, repo, _file)) = repo_with_file("fsd-carla") else {
            return;
        };
        let repo_text = repo.to_string_lossy().to_string();
        let root = dir.path().join("worktrees");
        let mut state = UiState::mock();
        state.set_pane_path(1, repo_text.clone());

        let started = std::time::Instant::now();
        state.start_linked_worktree(1, repo_text.clone(), root);
        assert!(
            started.elapsed() < std::time::Duration::from_millis(250),
            "starting worktree creation does not block the frame: {:?}",
            started.elapsed()
        );
        assert_eq!(
            state.pane_sessions.get(&1).map(|s| s.path.as_str()),
            Some(repo_text.as_str()),
            "the pane does not move synchronously"
        );

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let path = loop {
            state.poll_git_tasks(None);
            let path = state
                .pane_sessions
                .get(&1)
                .map(|s| s.path.clone())
                .expect("pane path");
            if path != repo_text {
                break path;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the worktree completion lands"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        assert!(
            std::path::Path::new(&path).is_dir(),
            "the new worktree exists: {path}"
        );
        assert_eq!(
            std::process::Command::new("git")
                .arg("-C")
                .arg(&repo)
                .args(["rev-parse", "--abbrev-ref", "HEAD"])
                .output()
                .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
                .unwrap_or_default(),
            "main",
            "the original checkout stays untouched"
        );
    }

    /// A sibling worktree uses the same worker path.
    #[test]
    fn sibling_worktree_creation_is_async_and_applies_on_poll() {
        let Some((_dir, repo, _file)) = repo_with_file("sibling") else {
            return;
        };
        let repo_text = repo.to_string_lossy().to_string();
        let mut state = UiState::mock();
        state.set_pane_path(1, repo_text.clone());
        let started = std::time::Instant::now();
        state.start_sibling_worktree(1, repo_text.clone());
        assert!(started.elapsed() < std::time::Duration::from_millis(250));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            state.poll_git_tasks(None);
            let path = state.pane_sessions.get(&1).map(|s| s.path.clone()).unwrap_or_default();
            if path != repo_text {
                assert!(std::path::Path::new(&path).is_dir(), "sibling exists: {path}");
                assert!(path.contains("-worktree"), "sibling name: {path}");
                break;
            }
            assert!(std::time::Instant::now() < deadline, "sibling completion lands");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    /// Opening the file menu stores the target immediately with no Revert row
    /// yet; the real git resolution is a worker task whose answer fills the
    /// menu on the next poll.
    #[test]
    fn file_menu_revert_target_resolves_off_the_frame_thread() {
        let Some((_dir, repo, file)) = repo_with_file("menu") else {
            return;
        };
        let file_text = file.to_string_lossy().to_string();
        let mut state = UiState::mock();
        let started = std::time::Instant::now();
        state.open_file_menu(file_text.clone(), "src/main.rs".to_string(), vec2f(40.0, 40.0));
        assert!(
            started.elapsed() < std::time::Duration::from_millis(250),
            "opening the file menu does not wait on git: {:?}",
            started.elapsed()
        );
        {
            let menu = state.file_menu.borrow();
            let menu = menu.as_ref().expect("the menu is open");
            assert_eq!(menu.path, file_text);
            assert!(
                menu.revert.is_none(),
                "the revert row appears when the worker answers, not inline"
            );
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let target = loop {
            state.poll_git_tasks(None);
            if let Some(target) = state
                .file_menu
                .borrow()
                .as_ref()
                .and_then(|menu| menu.revert.clone())
            {
                break target;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the revert target lands"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        assert_eq!(
            target.repo,
            std::fs::canonicalize(&repo)
                .expect("canonical repo")
                .to_string_lossy()
                .to_string()
        );
        assert_eq!(target.git_path, "src/main.rs");
    }
}
