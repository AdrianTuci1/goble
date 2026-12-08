//! Worktree tests for the git helpers.

use super::git::create_linked_worktree;
use super::*;

#[cfg(test)]
mod worktree_tests {
    use super::*;

    fn git(cwd: &std::path::Path, args: &[&str]) -> bool {
        Command::new("git")
            .arg("-C")
            .arg(cwd)
            .args(args)
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    }

    /// The branch menu's Work in a New Worktree row creates a linked checkout
    /// under the worktrees root and leaves the repository's current checkout
    /// on its original branch.
    #[test]
    fn a_new_worktree_leaves_the_checkout_untouched() {
        let dir = tempfile::tempdir().expect("temp dir");
        let repo = dir.path().join("fsd-carla");
        std::fs::create_dir_all(&repo).expect("repo dir");
        if !git(&repo, &["init", "--initial-branch=main"]) {
            return; // no git on this machine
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
            return;
        }
        let before = std::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(["rev-parse", "HEAD"])
            .output()
            .expect("git head");
        let root = dir.path().join("worktrees");
        let worktree = create_linked_worktree(&repo.to_string_lossy(), &root)
            .expect("the worktree is created");
        let worktree = std::path::PathBuf::from(worktree);
        assert!(
            worktree.is_dir(),
            "the linked checkout exists: {worktree:?}"
        );
        assert!(
            worktree.join(".git").exists(),
            "the linked checkout has its own git pointer: {worktree:?}"
        );
        assert_ne!(worktree, repo, "the current checkout is not reused");

        // The original repository still points at main and the same commit.
        let branch = std::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(["branch", "--show-current"])
            .output()
            .expect("git branch");
        assert_eq!(
            String::from_utf8_lossy(&branch.stdout).trim(),
            "main",
            "the current checkout is untouched"
        );
        let after = std::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(["rev-parse", "HEAD"])
            .output()
            .expect("git head");
        assert_eq!(
            before.stdout, after.stdout,
            "the checkout's HEAD did not move"
        );
        assert!(git(&repo, &["worktree", "list"]));
    }
}
