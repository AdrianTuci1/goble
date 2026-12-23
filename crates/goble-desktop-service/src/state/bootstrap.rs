use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Context;
use goble_core::config::ConfigFile;
use goble_core::mcp_manager::McpManager;
use goble_core::store::Store;
use goble_core::vault::CredentialVault;
use goble_harness_types::SessionId;
use parking_lot::Mutex;
use serde::Serialize;

use crate::event_bus::{emit_value, EventBus, NoOpEventBus};
use crate::thread_store::ThreadStore;

use super::DesktopState;

/// Copy legacy state into the new `~/.goble` home the first time it appears, so
/// an existing installation is not left behind. Legacy store was a bare relative
/// path (`goble_store.sqlite` in the CWD) and threads lived in
/// `dirs::data_dir()/com.goble.desktop/threads`. A migration only runs when the
/// new home file/dir is absent, so it never clobbers a fresh home.
fn migrate_legacy_home(home: &goble_core::app_home::GobleHome) {
    let legacy_store = Path::new("goble_store.sqlite");
    if legacy_store.exists() && !home.store_path().exists() {
        if let Err(e) = fs::copy(legacy_store, home.store_path()) {
            log::warn!("migrate store failed: {e}");
        } else {
            record_migration(home, "store", &legacy_store.to_string_lossy());
        }
    }

    let legacy_threads = dirs::data_dir()
        .map(|d| d.join("com.goble.desktop").join("threads"));
    if let Some(src) = legacy_threads {
        if src.is_dir() && !home.threads_dir().exists() {
            if let Err(e) = copy_dir_all(&src, &home.threads_dir()) {
                log::warn!("migrate threads failed: {e}");
            } else {
                record_migration(home, "threads", &src.to_string_lossy());
            }
        }
    }
}

fn record_migration(home: &goble_core::app_home::GobleHome, kind: &str, source: &str) {
    let note = home.root().join("last-copy.txt");
    let mut text = std::fs::read_to_string(&note).unwrap_or_default();
    text.push_str(&format!("{kind}: {source}\n"));
    let _ = std::fs::write(&note, text);
}

fn copy_dir_all(src: &Path, dst: &Path) -> anyhow::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_all(&from, &to)?;
        } else {
            fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

/// A name made safe to be one directory: lowercase alphanumerics, every run of
/// anything else folded to a single `-`. A workflow is named by a human
/// ("Daily report"), a chat by an id; both have to become a path component.
fn workspace_slug(name: &str) -> String {
    let mut slug = String::with_capacity(name.len());
    let mut separator = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            if separator && !slug.is_empty() {
                slug.push('-');
            }
            separator = false;
            slug.push(ch.to_ascii_lowercase());
        } else {
            separator = true;
        }
    }
    if slug.is_empty() {
        "workspace".to_string()
    } else {
        slug
    }
}

impl DesktopState {
    pub fn open_default() -> anyhow::Result<Arc<Self>> {
        let home = goble_core::app_home::GobleHome::locate()?;
        // Every user gets the base home (identity/auth/config/sessions/logs).
        // The workspace payload (bundled tooling, worktrees, threads) and a local
        // store are only materialized when the workspace runs on this machine.
        // Routing is not wired yet, so today every deployment is local; when it
        // lands, a remote-only workspace skips `ensure_workspace()` and the local
        // store and runs as a thin client against the remote worker.
        home.ensure_base()?;
        home.ensure_workspace()?;
        migrate_legacy_home(&home);
        let store = Store::open(home.store_path())?;
        let thread_store = ThreadStore::new(home.threads_dir())?;
        let state = Self::new(store, thread_store);
        state.set_environment_path(home.environment_path());
        state.set_config_path(home.config_path());
        state.set_worktrees_root(home.worktrees_dir());
        let _ = state.reload_config(&home.config_path());
        let _ = state.load_from_store();
        // The settings files: tighten them to 0600, run the one-time store
        // imports once, sync the MCP declarations into the runtime registry,
        // and watch the three files for external edits.
        state.bootstrap_settings_files();
        state.start_settings_watcher();
        // A run the previous process left as running is not this process's:
        // settle it as interrupted so the dock never spins on a dead run.
        state.settle_interrupted_runs();
        // Make the reversibility ledger durable: persist settled checkpoints to
        // SQLite and seed the daemon's ledgers from anything persisted before, so
        // rewind/fork/replay survive a restart. The daemon keeps the store alive
        // via the checkpoint sink.
        let checkpoint_path = home.root().join("checkpoints.sqlite");
        match goble_persistence::CheckpointStore::open(&checkpoint_path) {
            Ok(store) => {
                let store = Arc::new(store);
                for session in store.list_checkpoint_sessions().unwrap_or_default() {
                    if let Some(cp) = store.load_checkpoint(&session).unwrap_or(None) {
                        state.daemon_state.restore_checkpoint(&cp);
                    }
                }
                state.daemon_state.set_checkpoint_sink(Some(
                    Arc::clone(&store) as Arc<dyn goble_replay::CheckpointSink>,
                ));
                // The same file holds the durable projects and the sandbox a
                // project's remote work runs in, so a deploy reads and writes
                // the store the checkpoints already open.
                state.set_sandbox_store(Arc::clone(&store));
                // Seed the durable Project/Session/Task entities alongside the
                // checkpoints so a restart rehydrates the workspace metadata.
                for p in store.list_projects().unwrap_or_default() {
                    state.projects.lock().insert(p.project_id.clone(), p);
                }
                for s in store.list_sessions().unwrap_or_default() {
                    state.sessions.lock().insert(s.session_id.clone(), s);
                }
                for t in store.list_tasks().unwrap_or_default() {
                    state.tasks.lock().insert(t.task_id.clone(), t);
                }
            }
            Err(e) => log::warn!("replay checkpoint store unavailable: {e}"),
        }
        // Start the production idle reaper on the state's own runtime. It
        // checks once immediately (so a sandbox left idle by a previous run is
        // released at startup) and then periodically; the task holds a weak
        // reference and stops when the state is dropped.
        super::start_remote_reaper(&state);
        Ok(state)
    }

    /// Load `~/.goble/config.toml` into memory. A missing file leaves the
    /// in-memory config as it is; a file that is not TOML at all is logged and
    /// reported, and the running config is kept — a bad edit must not wipe the
    /// models the app is configured with. A section that does not parse costs
    /// only itself; the sections around it are kept.
    pub fn reload_config(&self, path: &Path) -> anyhow::Result<()> {
        // The settings editor is the one reader when this state has one (the
        // running app, and any test that pinned a config path): it holds the
        // revision and parses the same document the writes use.
        if let Some(editor) = self.settings_editor() {
            if editor.path(ConfigFile::Config) == path {
                let document = editor
                    .load(ConfigFile::Config)
                    .map_err(|error| anyhow::anyhow!("{error}"))?;
                for problem in document.problems() {
                    log::error!("{}: {}", path.display(), problem.line());
                }
                let config = document
                    .typed_config()
                    .map_err(|error| anyhow::anyhow!("{error}"))?;
                *self.config.lock() = config;
                return Ok(());
            }
        }
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => {
                log::error!("cannot read {}: {e}", path.display());
                return Err(anyhow::Error::new(e).context(format!("read {}", path.display())));
            }
        };
        match goble_core::config::GobleConfig::load_toml(&text) {
            Ok((config, problems)) => {
                for problem in &problems {
                    log::error!("{}: {problem}", path.display());
                }
                *self.config.lock() = config;
                Ok(())
            }
            Err(e) => {
                log::error!(
                    "{} is not valid TOML, keeping the running config: {e}",
                    path.display()
                );
                Err(e)
            }
        }
    }

    /// The agent-visible configuration, resolved from `~/.goble/config.toml`.
    pub fn config(&self) -> goble_core::config::GobleConfig {
        self.config.lock().clone()
    }

    /// Persist the config to this state's `config.toml` and update the in-memory
    /// copy. A legacy `[llm]` section is folded into `[model.*]` / `[models]`
    /// here, so every save writes the adopted schema.
    ///
    /// A state built with [`DesktopState::new`] has no home, so this refuses
    /// rather than guessing one: a save is what a running app does, and a state
    /// whose home nobody named is a test or a tool that must say where it writes.
    pub fn save_config(&self, config: &goble_core::config::GobleConfig) -> anyhow::Result<()> {
        let Some(path) = self.config_path() else {
            anyhow::bail!(
                "this state has no config path: pin one with `set_config_path` (the running app gets it from `open_default`)"
            );
        };
        let mut config = config.clone();
        config.absorb_legacy();
        if let Some(editor) = self.settings_editor() {
            if editor.path(ConfigFile::Config) == path {
                // The one writer: lock, revision fence, refusal of an
                // unparseable file, validation and the atomic 0600 rename. This
                // legacy shim still reserializes the whole typed config (new
                // settings writes use path ops so comments survive), but it can
                // no longer interleave with a settings edit or leave a 0644 file.
                editor
                    .save_typed_config(&config, None)
                    .map_err(|error| anyhow::anyhow!("{error}"))?;
                *self.config.lock() = config;
                return Ok(());
            }
        }
        let toml = config.to_toml()?;
        fs::write(&path, toml).with_context(|| format!("write {}", path.display()))?;
        *self.config.lock() = config;
        Ok(())
    }

    /// The `config.toml` this state saves to, or `None` when it was built
    /// without a home.
    pub fn config_path(&self) -> Option<PathBuf> {
        self.config_path.lock().clone()
    }

    /// Point the config accessors at `path` instead of `~/.goble/config.toml`.
    pub fn set_config_path(&self, path: impl Into<PathBuf>) {
        *self.config_path.lock() = Some(path.into());
    }

    /// Point agent-run workspaces at `root` instead of `~/.goble/worktrees`.
    pub fn set_worktrees_root(&self, root: impl Into<PathBuf>) {
        *self.worktrees_root.lock() = Some(root.into());
    }

    /// Point the durable projects and the sandbox bindings at `store`. The
    /// running app pins the same store its checkpoints live in; a state with no
    /// store cannot record a deploy.
    pub fn set_sandbox_store(&self, store: Arc<goble_persistence::CheckpointStore>) {
        *self.sandbox_store.lock() = Some(store);
    }

    /// The persistence store projects and sandbox bindings are read from and
    /// written to, or `None` when this state has no home of its own (a test
    /// that did not pin one).
    pub fn sandbox_store(&self) -> Option<Arc<goble_persistence::CheckpointStore>> {
        self.sandbox_store.lock().clone()
    }

    /// The managed agent-run workspace root, or `None` when this state has no
    /// home of its own (a test).
    pub fn worktrees_root(&self) -> Option<PathBuf> {
        self.worktrees_root.lock().clone()
    }

    /// The directory one agent run works in: `<worktrees>/<kind>/<name>`,
    /// created on demand. Workflow turns ask for `workflows`, a chat with no
    /// pane directory of its own for `chats`. Keeping these under the app home
    /// is what stops an agent's relative writes from landing in the checkout the
    /// app was launched from — the same place grok-build keeps its worktrees.
    /// `None` when the state has no home, which leaves the harness on its own
    /// workspace.
    pub fn agent_workspace(&self, kind: &str, name: &str) -> Option<PathBuf> {
        let dir = self.worktrees_root()?.join(kind).join(workspace_slug(name));
        if let Err(error) = fs::create_dir_all(&dir) {
            log::warn!("agent workspace {} unavailable: {error}", dir.display());
            return None;
        }
        Some(dir)
    }

    pub fn new(store: Store, thread_store: ThreadStore) -> Arc<Self> {
        let (tx, _) = tokio::sync::broadcast::channel(256);
        let sink: Arc<dyn goble_daemon::DaemonEventSink> =
            Arc::new(goble_daemon_client::BroadcastSink::new(tx.clone()));
        let daemon_state = goble_daemon::DaemonState::new(
            goble_harness_runtime::HarnessRegistry::new(),
            sink,
        );
        let daemon: Arc<dyn goble_daemon_client::DaemonClient> =
            Arc::new(goble_daemon_client::InProcessClient::new(daemon_state.clone(), tx));
        Arc::new(Self {
            store: Arc::new(Mutex::new(store)),
            workers: Arc::new(Mutex::new(HashMap::new())),
            chats: Arc::new(Mutex::new(Vec::new())),
            messages: Arc::new(Mutex::new(HashMap::new())),
            agents: Arc::new(Mutex::new(HashMap::new())),
            workflows: Arc::new(Mutex::new(HashMap::new())),
            teams: Arc::new(Mutex::new(HashMap::new())),
            projects: Arc::new(Mutex::new(HashMap::new())),
            sessions: Arc::new(Mutex::new(HashMap::new())),
            tasks: Arc::new(Mutex::new(HashMap::new())),
            executions: Arc::new(Mutex::new(HashMap::new())),
            vault: Arc::new(Mutex::new(CredentialVault::new())),
            vault_passphrase: Mutex::new(Vec::new()),
            logs: Arc::new(Mutex::new(Vec::new())),
            clients: Arc::new(Mutex::new(HashMap::new())),
            mcp_manager: McpManager::new(),
            event_bus: Mutex::new(Arc::new(NoOpEventBus)),
            cluster_identity: Mutex::new(None),
            thread_store: Arc::new(thread_store),
            config: parking_lot::Mutex::new(goble_core::config::GobleConfig::default()),
            config_path: Mutex::new(None),
            sandbox_store: Mutex::new(None),
            worktrees_root: Mutex::new(None),
            environment: Mutex::new(super::environment::EnvironmentCache::default()),
            settings_editor: Mutex::new(None),
            settings_watch: Mutex::new(None),
            daemon_state,
            daemon,
            translator_spawned: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            tool_in_flight: Arc::new(Mutex::new(HashMap::new())),
            skill_catalog: Mutex::new(None),
        })
    }

    pub fn thread_store(&self) -> Arc<ThreadStore> {
        Arc::clone(&self.thread_store)
    }

    /// The daemon the desktop service drives, as a [`DaemonClient`] so the GUI
    /// (a thin client) never reaches into daemon internals.
    pub fn daemon_client(&self) -> Arc<dyn goble_daemon_client::DaemonClient> {
        Arc::clone(&self.daemon)
    }

    /// Rewind a settled session's transcript to keep `at` turns, dropping the
    /// tail. Reversibility operates on the recorded transcript, so it works with
    /// any harness the daemon drives.
    pub fn rewind(&self, session_id: &SessionId, at: usize) -> anyhow::Result<usize> {
        self.daemon.rewind(session_id, at)
    }

    /// Fork a fresh session from a checkpoint index, carrying the recorded prefix.
    pub fn fork(
        &self,
        session_id: &SessionId,
        at: usize,
        new_session_id: SessionId,
    ) -> anyhow::Result<SessionId> {
        self.daemon.fork(session_id, at, new_session_id)
    }

    /// Re-emit a session's recorded transcript from checkpoint `at` onward.
    pub fn replay(
        &self,
        session_id: &SessionId,
        at: usize,
    ) -> anyhow::Result<Vec<goble_daemon_protocol::DaemonEvent>> {
        self.daemon.replay(session_id, at)
    }

    /// List a session's per-turn checkpoints.
    pub fn checkpoints(&self, session_id: &SessionId) -> anyhow::Result<Vec<goble_daemon::Checkpoint>> {
        self.daemon.checkpoints(session_id)
    }

    /// Register an external (BYOH) harness so the daemon can drive it alongside
    /// the internal harness. Registrations are keyed by the harness's id;
    /// re-registering an id replaces it. The harness is any
    /// [`goble_harness_runtime::HarnessRuntime`], e.g. a `goble_harness_cli` CLI
    /// adapter wrapping an external binary.
    pub fn register_harness(&self, harness: Arc<dyn goble_harness_runtime::HarnessRuntime>) {
        self.daemon_state.register(harness);
    }

    pub fn set_event_bus(&self, bus: Arc<dyn EventBus>) {
        *self.event_bus.lock() = bus;
    }

    pub fn emit<T: Serialize>(&self, event: &str, payload: T) {
        emit_value(&**self.event_bus.lock(), event, payload);
    }
}
