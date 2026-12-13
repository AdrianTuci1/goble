use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::config::GobleConfig;
use crate::docs;
use crate::environment::EnvironmentFile;
use crate::principal::PrincipalId;

/// Directories that every user's home has, regardless of whether their workspace
/// is local or remote: identity/auth, config, sessions, client logs, per-principal
/// context, bundled docs, and the two directories crash reporting writes to
/// (`crashes` for reports a user can attach to an issue, `telemetry-queue` for
/// what is waiting to be uploaded).
const BASE_DIRS: &[&str] = &[
    "sessions",
    "logs",
    "principals",
    "docs/user-guide",
    "relocations",
    "crashes",
    "telemetry-queue",
];

/// Directories that only materialize when the workspace runs **on this machine**
/// (local / self-as-worker): bundled tooling, worktrees, the thread server,
/// downloaded binaries and user-installed plugins/skills/workflows. A remote-only
/// user's home stays minimal — a thin client holding identity + essentials.
const WORKSPACE_DIRS: &[&str] = &[
    "bundled/agents",
    "bundled/roles",
    "bundled/personas",
    "bundled/skills",
    "worktrees",
    "threads",
    "downloads",
    "bin",
    "completions",
    "vendor",
    "marketplace-cache",
    "plugins",
    "skills",
    "workflows",
];

/// Goble's per-machine workspace home directory. The home mirrors the `~/.grok`
/// layout so a machine/VM/cluster — which is one workspace — has a single hidden
/// folder holding config, docs, bundled tooling, sessions, worktrees, logs and
/// per-principal data.
pub fn home_dir() -> Result<PathBuf> {
    let home = dirs::home_dir().context("cannot determine home directory")?;
    Ok(home.join(".goble"))
}

/// A handle to the resolved workspace home. `locate()` resolves the default
/// `~/.goble`; tests can build one against an arbitrary root with `at()`.
pub struct GobleHome {
    root: PathBuf,
}

impl GobleHome {
    #[cfg(test)]
    pub fn at(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn locate() -> Result<Self> {
        Ok(Self { root: home_dir()? })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn store_path(&self) -> PathBuf {
        self.root.join("goble_store.sqlite")
    }

    pub fn config_path(&self) -> PathBuf {
        self.root.join("config.toml")
    }

    /// The environment groups Settings -> Environment reads and writes.
    pub fn environment_path(&self) -> PathBuf {
        self.root.join("environment.toml")
    }

    /// The saved SSH hosts the host picker offers (Cmd+Shift+N).
    pub fn hosts_path(&self) -> PathBuf {
        self.root.join(crate::hosts::HOSTS_FILE_NAME)
    }

    /// The hub's own settings: the SQLite file, the relay it dials, the token
    /// its API accepts and the workflow directory.
    pub fn hub_config_path(&self) -> PathBuf {
        self.root.join("hub.toml")
    }

    pub fn threads_dir(&self) -> PathBuf {
        self.root.join("threads")
    }

    /// The worktrees root: the working directories agent runs get of their own —
    /// a workflow's turns, a sub-agent's. Mirrors `~/.grok/worktrees`, so an
    /// agent's scratch files land under the app home instead of the checkout the
    /// app was launched from.
    pub fn worktrees_dir(&self) -> PathBuf {
        self.root.join("worktrees")
    }

    pub fn principals_dir(&self) -> PathBuf {
        self.root.join("principals")
    }

    /// The user's own skill catalog: every `<name>/SKILL.md` here is a skill
    /// the harness can load. It wins over a bundled skill of the same name.
    pub fn skills_dir(&self) -> PathBuf {
        self.root.join("skills")
    }

    /// The bundled skill catalog materialized from the binary's embedded
    /// assets. Rewritten when the bundled contents change; user overrides live
    /// in [`Self::skills_dir`], never here.
    pub fn bundled_skills_dir(&self) -> PathBuf {
        self.root.join("bundled/skills")
    }

    /// The roots the harness reads skills from, nearest first: the user's
    /// catalog, then the bundled catalog.
    pub fn skill_roots(&self) -> Vec<PathBuf> {
        vec![self.skills_dir(), self.bundled_skills_dir()]
    }

    /// The user-guide docs directory. Seeded on first launch from `docs::USER_GUIDE`.
    pub fn docs_user_guide_dir(&self) -> PathBuf {
        self.root.join("docs/user-guide")
    }

    /// Every user's home. Always run: seeds identity/auth/config/sessions/logs so
    /// even a remote-only user has identity + essential data locally. Idempotent.
    pub fn ensure_base(&self) -> Result<()> {
        for d in BASE_DIRS {
            fs::create_dir_all(self.root.join(d))
                .with_context(|| format!("create home base dir {d}"))?;
        }
        self.seed_config_if_missing()?;
        self.seed_environment_if_missing()?;
        self.seed_file_if_missing(crate::hosts::HOSTS_FILE_NAME, &crate::hosts::empty_toml())?;
        self.seed_file_if_missing(
            "README.md",
            "# Goble home\n\nUser home on this machine. Mirrors the `~/.grok` structure.\n",
        )?;
        self.seed_file_if_missing(
            "version.json",
            &format!("{{\"version\": \"{}\"}}\n", env!("CARGO_PKG_VERSION")),
        )?;
        self.seed_file_if_missing("principal_id", &PrincipalId::default_user().0)?;
        self.seed_file_if_missing("auth.json", "{}\n")?;
        self.seed_docs()?;
        Ok(())
    }

    /// The workspace payload, only created when the workspace runs on this machine
    /// (local / self-as-worker). A remote-only user never materializes this.
    pub fn ensure_workspace(&self) -> Result<()> {
        for d in WORKSPACE_DIRS {
            fs::create_dir_all(self.root.join(d))
                .with_context(|| format!("create workspace dir {d}"))?;
        }
        // The skills Octomus ships with are app assets, not UI fixtures: put
        // them on disk so the harness can discover and load them exactly like
        // a user skill. A user skill of the same name still wins in discovery.
        crate::bundled_skills::materialize(&self.bundled_skills_dir())?;
        Ok(())
    }

    /// Full local workspace home: base + workspace payload.
    pub fn ensure(&self) -> Result<()> {
        self.ensure_base()?;
        self.ensure_workspace()
    }

    fn seed_config_if_missing(&self) -> Result<()> {
        let path = self.config_path();
        if path.exists() {
            return Ok(());
        }
        // The same writer a save uses (`GobleConfig::to_toml`), so the seeded
        // file and every later save carry the same header.
        let toml = GobleConfig::default().to_toml()?;
        fs::write(&path, toml).context("write default config.toml")?;
        Ok(())
    }

    fn seed_environment_if_missing(&self) -> Result<()> {
        let path = self.environment_path();
        if path.exists() {
            return Ok(());
        }
        crate::environment::save(&path, &EnvironmentFile::new())
            .context("write environment.toml")?;
        Ok(())
    }

    fn seed_file_if_missing(&self, name: &str, contents: &str) -> Result<()> {
        let path = self.root.join(name);
        if path.exists() {
            return Ok(());
        }
        fs::write(&path, contents).with_context(|| format!("write {name}"))?;
        Ok(())
    }

    /// Seed `~/.goble/docs/user-guide/` from the embedded user guide. Only writes
    /// files that are missing so it never clobbers the user's edits.
    fn seed_docs(&self) -> Result<()> {
        let dir = self.docs_user_guide_dir();
        fs::create_dir_all(&dir).with_context(|| format!("create docs dir {}", dir.display()))?;
        for (name, contents) in docs::USER_GUIDE {
            let path = dir.join(name);
            if path.exists() {
                continue;
            }
            fs::write(&path, contents).with_context(|| format!("write user guide doc {name}"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ensure_scaffolds_tree_and_seeds_config() {
        let tmp = tempfile::TempDir::new().unwrap();
        let home = GobleHome::at(tmp.path().to_path_buf());
        home.ensure().unwrap();

        let store_marker = home.store_path();
        assert_eq!(store_marker.file_name().unwrap(), "goble_store.sqlite");
        assert!(home.config_path().exists());
        assert!(home.threads_dir().is_dir());
        assert!(home.principals_dir().is_dir());
        assert!(home.root().join("bundled/skills").is_dir());
        assert_eq!(
            crate::bundled_skills::BUNDLED_SKILLS.len(),
            16,
            "the workspace ships the sixteen bundled skills"
        );
        assert!(home
            .bundled_skills_dir()
            .join("octomus-guide")
            .join("SKILL.md")
            .is_file());
        assert!(home.root().join("docs/user-guide").is_dir());
        assert!(home.root().join("README.md").exists());
        assert!(home.root().join("version.json").exists());
        assert!(home.root().join("principal_id").exists());
        assert!(home.root().join("auth.json").exists());

        // Config round-trips from the seeded TOML, which is the grok layout: a
        // model catalog under `[model.<slug>]` and goble's own `[theme]`, with no
        // `version` or `[llm]` section.
        let toml = fs::read_to_string(home.config_path()).unwrap();
        let parsed = GobleConfig::from_toml(&toml).unwrap();
        assert_eq!(parsed, GobleConfig::default());
        assert!(toml.contains("[theme]"));
        assert!(!toml.contains("[llm]"));
        assert!(!toml.contains("version"));
    }

    #[test]
    fn ensure_base_is_minimal_for_remote_only_users() {
        let tmp = tempfile::TempDir::new().unwrap();
        let home = GobleHome::at(tmp.path().to_path_buf());
        home.ensure_base().unwrap();

        // Base is present for every user.
        assert!(home.config_path().exists());
        assert!(home.root().join("principal_id").exists());
        assert!(home.root().join("auth.json").exists());
        assert!(home.root().join("sessions").is_dir());
        assert!(home.root().join("principals").is_dir());
        assert!(home.root().join("docs/user-guide").is_dir());

        // The workspace payload is NOT materialized for a remote-only user.
        assert!(!home.root().join("bundled/skills").exists());
        assert!(!home.root().join("worktrees").exists());
        assert!(!home.root().join("threads").exists());
        assert!(!home.root().join("plugins").exists());
    }

    #[test]
    fn home_dir_resolves_to_dot_goble() {
        let path = home_dir().unwrap();
        assert!(path.ends_with(".goble"));
    }

    #[test]
    fn ensure_is_idempotent_and_preserves_existing_config() {
        let tmp = tempfile::TempDir::new().unwrap();
        let home = GobleHome::at(tmp.path().to_path_buf());
        home.ensure().unwrap();
        // Overwrite config with a marker and ensure() must not clobber it.
        fs::write(home.config_path(), "version = 99\n").unwrap();
        home.ensure().unwrap();
        let toml = fs::read_to_string(home.config_path()).unwrap();
        assert!(toml.contains("version = 99"));
    }

    #[test]
    fn ensure_workspace_materializes_sixteen_bundled_skills_once() {
        let tmp = tempfile::TempDir::new().unwrap();
        let home = GobleHome::at(tmp.path().to_path_buf());
        home.ensure_workspace().unwrap();
        home.ensure_workspace().unwrap();

        let dir = home.bundled_skills_dir();
        let mut names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.path().is_dir())
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        let mut expected: Vec<String> = crate::bundled_skills::BUNDLED_SKILLS
            .iter()
            .map(|skill| skill.name.to_string())
            .collect();
        expected.sort();
        assert_eq!(names, expected, "sixteen skills, no duplicates");
        for name in &names {
            assert!(dir.join(name).join("SKILL.md").is_file());
        }
        assert!(
            !home.skills_dir().join("octomus-guide").exists(),
            "bundled assets never shadow the user's own catalog"
        );
    }

    #[test]
    fn ensure_workspace_leaves_a_user_override_untouched() {
        let tmp = tempfile::TempDir::new().unwrap();
        let home = GobleHome::at(tmp.path().to_path_buf());
        fs::create_dir_all(home.skills_dir().join("octomus-guide")).unwrap();
        fs::write(
            home.skills_dir().join("octomus-guide").join("SKILL.md"),
            "---\nname: octomus-guide\ndescription: mine\n---\nuser body\n",
        )
        .unwrap();
        home.ensure_workspace().unwrap();
        let user = fs::read_to_string(home.skills_dir().join("octomus-guide").join("SKILL.md"))
            .unwrap();
        assert!(user.contains("user body"));
    }

    #[test]
    fn ensure_base_seeds_environment_with_the_header() {
        let tmp = tempfile::TempDir::new().unwrap();
        let home = GobleHome::at(tmp.path().to_path_buf());
        home.ensure_base().unwrap();

        let path = home.environment_path();
        assert_eq!(path.file_name().unwrap(), "environment.toml");
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.starts_with(crate::environment::ENVIRONMENT_HEADER));
        assert!(crate::environment::load_toml(&text).unwrap().is_empty());
    }

    #[test]
    fn ensure_base_does_not_touch_an_existing_environment_file() {
        let tmp = tempfile::TempDir::new().unwrap();
        let home = GobleHome::at(tmp.path().to_path_buf());
        home.ensure_base().unwrap();

        let mine = "[groups.mine]\nKEEP = \"yes\"\n";
        fs::write(home.environment_path(), mine).unwrap();
        home.ensure_base().unwrap();

        assert_eq!(fs::read_to_string(home.environment_path()).unwrap(), mine);
    }

    #[test]
    fn ensure_base_seeds_user_guide_docs() {
        let tmp = tempfile::TempDir::new().unwrap();
        let home = GobleHome::at(tmp.path().to_path_buf());
        home.ensure_base().unwrap();

        let dir = home.docs_user_guide_dir();
        assert!(dir.is_dir());
        for (name, _) in docs::USER_GUIDE {
            assert!(dir.join(name).exists(), "missing seeded doc {name}");
        }
        let content = fs::read_to_string(dir.join("01-getting-started.md")).unwrap();
        assert!(content.contains("# Getting Started"));
    }

    #[test]
    fn ensure_base_does_not_clobber_user_guide_edits() {
        let tmp = tempfile::TempDir::new().unwrap();
        let home = GobleHome::at(tmp.path().to_path_buf());
        home.ensure_base().unwrap();

        let doc = home.docs_user_guide_dir().join("07-mobile-access.md");
        fs::write(&doc, "# My custom edit\n").unwrap();
        home.ensure_base().unwrap();

        let content = fs::read_to_string(&doc).unwrap();
        assert_eq!(content, "# My custom edit\n");
    }
}
