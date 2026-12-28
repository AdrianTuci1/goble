//! The sidebar's Workspaces rows: the durable list of directories the user
//! added with the header's "+", the group rows' tray state, the "Rename
//! workspace" dialog, and the actions that write them through.
//!
//! A Workspace row in the sidebar is a directory (DSH's `Workspace`): the
//! Workspaces header's "+" opens the platform's directory picker, the picked
//! path becomes a row, and the row's hover controls create conversations inside
//! it, rename it, or delete it. The list is real durable state — it rides the
//! same `ui.*` setting blob the persisted pane layout and custom environments
//! use (`ui.workspaces`, see `DesktopState::get_ui_workspaces`) — so a
//! workspace with no conversations yet still comes back on the next launch.
//!
//! Conversations are grouped by the last segment of their `working_dir`
//! ([`conversation_group`](super::refresh::conversation_group)), which is the
//! same value [`SidebarWorkspace::folder`] derives, so a workspace's stored
//! title lands on the folder group its sessions form.

use super::*;

/// One Workspace the sidebar lists: the directory the user added and the title
/// they renamed it to, if they did. A workspace with no conversations still
/// draws its row (that is what the "+" is for); a folder group with sessions but
/// no stored workspace is listed from its sessions alone, with no delete action.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SidebarWorkspace {
    /// The absolute directory the user picked.
    pub path: String,
    /// The display title the user renamed the workspace to. Empty means the
    /// row reads the folder's own name (the directory's last segment).
    #[serde(default)]
    pub title: String,
    /// Where the workspace runs: empty/"local" for a local directory, or
    /// `ssh:<alias|user@host:port>` for a remote target. Old records have no
    /// field and migrate as local.
    #[serde(default)]
    pub target: String,
    /// The folders attached to this project. Absent means the workspace's own
    /// `path`; `Some([])` is a project whose folders were all removed.
    #[serde(default)]
    pub folders: Option<Vec<String>>,
    /// The project's plugin rows. Absent means the built-in global plugins.
    #[serde(default)]
    pub plugins: Option<Vec<crate::ui::settings::state::ProjectPlugin>>,
    /// The project's token-usage customizations. Absent is the honest empty
    /// shape (zero tokens, no recorded breakdowns).
    #[serde(default)]
    pub customizations: Option<crate::ui::settings::state::ProjectCustomizations>,
}

impl SidebarWorkspace {
    /// A workspace over `path`, titled by its folder.
    pub fn new(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            title: String::new(),
            target: "local".to_string(),
            folders: None,
            plugins: None,
            customizations: None,
        }
    }

    /// The project's folders as Settings → Projects shows them.
    pub fn project_folders(&self) -> Vec<String> {
        match &self.folders {
            Some(folders) => folders.clone(),
            None => {
                if self.path.trim().is_empty() {
                    Vec::new()
                } else {
                    vec![self.path.clone()]
                }
            }
        }
    }

    /// The project's plugin rows, defaulting to the built-in global set.
    pub fn project_plugins(&self) -> Vec<crate::ui::settings::state::ProjectPlugin> {
        match &self.plugins {
            Some(plugins) => plugins.clone(),
            None => crate::ui::settings::state::default_project_plugins(),
        }
    }

    /// The project's customization token breakdown.
    pub fn project_customizations(
        &self,
    ) -> crate::ui::settings::state::ProjectCustomizations {
        self.customizations
            .clone()
            .unwrap_or_else(crate::ui::settings::state::ProjectCustomizations::empty)
    }

    /// The settings-page projection of this workspace.
    pub fn settings_project(&self) -> crate::ui::settings::state::SettingsProject {
        crate::ui::settings::state::SettingsProject {
            id: self.path.clone(),
            name: self.display_title(),
            folders: self.project_folders(),
            plugins: self.project_plugins(),
            customizations: self.project_customizations(),
            remote_target: self.remote_target().map(str::to_string),
        }
    }

    /// The group section's folder name: the directory's last segment, the value
    /// the sidebar groups sessions by (`conversation_group`).
    pub fn folder(&self) -> String {
        super::refresh::conversation_group(Some(&self.path))
    }

    /// The label the row draws: the stored title, else the folder's name.
    pub fn display_title(&self) -> String {
        let title = self.title.trim();
        if title.is_empty() {
            self.folder()
        } else {
            title.to_string()
        }
    }

    /// Whether this workspace runs somewhere other than this machine.
    pub fn is_remote(&self) -> bool {
        self.target.starts_with("ssh:")
    }

    /// The remote target's label (`ssh:<alias>` stripped), for the row badge.
    pub fn remote_target(&self) -> Option<&str> {
        self.target
            .strip_prefix("ssh:")
            .filter(|target| !target.is_empty())
    }
}

/// The "Rename workspace" dialog's state: the workspace it names, the draft,
/// whether the field has the focus, and an inline error kept on failure. The
/// dialog is the same one the session rename uses (title/field copy aside).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidebarWorkspaceRename {
    /// The workspace's directory: the durable identity of the entry.
    pub path: String,
    /// The draft the field shows.
    pub draft: String,
    /// Whether the field holds the keyboard focus.
    pub focused: bool,
    /// The write failure, kept on the dialog while it is up.
    pub error: Option<String>,
}

impl UiState {
    /// Reload the durable Workspaces list from the store. Called with the other
    /// per-launch refreshes; a fresh install has none and the sidebar lists only
    /// the folders its conversations imply.
    pub fn refresh_workspaces(&mut self, desktop: &DesktopState) {
        let parsed = if let Some(ssh) = &self.ssh_window {
            // A remote SSH window reads its own project list, never the local
            // window's `ui.workspaces` rows.
            desktop
                .get_ui_remote_workspaces(&ssh.scope_key())
                .and_then(|json| serde_json::from_str::<Vec<SidebarWorkspace>>(&json).ok())
        } else {
            desktop
                .get_ui_workspaces()
                .and_then(|json| serde_json::from_str::<Vec<SidebarWorkspace>>(&json).ok())
        };
        self.sidebar_workspaces = parsed.unwrap_or_default();
        // A row's tray cannot outlive the row it belongs to.
        let folders: Vec<String> = self
            .sidebar_workspaces
            .iter()
            .map(|workspace| workspace.folder())
            .collect();
        self.sidebar_group_ui
            .borrow_mut()
            .retain(|key, _| folders.iter().any(|folder| folder == key));
        self.sync_settings_projects();
    }

    /// Rebuild the settings rail's Projects list and open project page source
    /// from the durable Workspaces records.
    pub fn sync_settings_projects(&mut self) {
        self.settings.projects = self
            .sidebar_workspaces
            .iter()
            .map(SidebarWorkspace::settings_project)
            .collect();
        if let Some(open) = &self.settings.open_project {
            if !self.sidebar_workspaces.iter().any(|workspace| &workspace.path == open) {
                self.settings.open_project = None;
                self.settings.project_name_editing = false;
                self.settings.project_name_focused = false;
            }
        }
    }

    /// Rename a project by its workspace path (the individual project page's
    /// editable name). A blank name is refused with an error sentence.
    pub fn rename_project(
        &mut self,
        path: &str,
        name: &str,
        desktop: Option<&DesktopState>,
    ) -> Result<(), String> {
        let title = name.trim();
        if title.is_empty() {
            return Err("The project name can’t be empty.".to_string());
        }
        let Some(workspace) = self
            .sidebar_workspaces
            .iter_mut()
            .find(|workspace| workspace.path == path)
        else {
            return Err("This project is no longer available.".to_string());
        };
        let folder = super::refresh::conversation_group(Some(path));
        workspace.title = if title == folder { String::new() } else { title.to_string() };
        self.persist_workspaces(desktop);
        self.sync_settings_projects();
        Ok(())
    }

    /// Add one folder to a project, deduplicated.
    pub fn add_project_folder(
        &mut self,
        path: &str,
        folder: &str,
        desktop: Option<&DesktopState>,
    ) -> bool {
        let folder = goble_ui::path_util::trim_trailing_separators(folder.trim()).to_string();
        if folder.is_empty() {
            return false;
        }
        let Some(workspace) = self
            .sidebar_workspaces
            .iter_mut()
            .find(|workspace| workspace.path == path)
        else {
            return false;
        };
        let mut folders = workspace.project_folders();
        if folders.iter().any(|existing| existing == &folder) {
            return false;
        }
        folders.push(folder);
        workspace.folders = Some(folders);
        self.persist_workspaces(desktop);
        self.sync_settings_projects();
        true
    }

    /// Remove one folder from a project.
    pub fn remove_project_folder(
        &mut self,
        path: &str,
        folder: &str,
        desktop: Option<&DesktopState>,
    ) -> bool {
        let Some(workspace) = self
            .sidebar_workspaces
            .iter_mut()
            .find(|workspace| workspace.path == path)
        else {
            return false;
        };
        let mut folders = workspace.project_folders();
        let before = folders.len();
        folders.retain(|existing| existing != folder);
        if folders.len() == before {
            return false;
        }
        workspace.folders = Some(folders);
        self.persist_workspaces(desktop);
        self.sync_settings_projects();
        true
    }

    /// Toggle/enable one project plugin row.
    pub fn toggle_project_plugin(
        &mut self,
        path: &str,
        plugin_id: &str,
        desktop: Option<&DesktopState>,
    ) -> bool {
        let Some(workspace) = self
            .sidebar_workspaces
            .iter_mut()
            .find(|workspace| workspace.path == path)
        else {
            return false;
        };
        let mut plugins = workspace.project_plugins();
        let Some(plugin) = plugins.iter_mut().find(|plugin| plugin.id == plugin_id) else {
            return false;
        };
        plugin.enabled = !plugin.enabled;
        workspace.plugins = Some(plugins);
        self.persist_workspaces(desktop);
        self.sync_settings_projects();
        true
    }

    /// Duplicate one project plugin row under a new id.
    pub fn copy_project_plugin(
        &mut self,
        path: &str,
        plugin_id: &str,
        desktop: Option<&DesktopState>,
    ) -> bool {
        let Some(workspace) = self
            .sidebar_workspaces
            .iter_mut()
            .find(|workspace| workspace.path == path)
        else {
            return false;
        };
        let mut plugins = workspace.project_plugins();
        let Some(source) = plugins.iter().find(|plugin| plugin.id == plugin_id).cloned() else {
            return false;
        };
        let base = source.id.clone();
        let mut index = 2;
        let mut id = format!("{base}-copy");
        while plugins.iter().any(|plugin| plugin.id == id) {
            id = format!("{base}-copy-{index}");
            index += 1;
        }
        let copy = crate::ui::settings::state::ProjectPlugin {
            id,
            name: format!("{} copy", source.name),
            description: source.description,
            global: source.global,
            enabled: source.enabled,
        };
        plugins.push(copy);
        workspace.plugins = Some(plugins);
        self.persist_workspaces(desktop);
        self.sync_settings_projects();
        true
    }

    /// Delete one project plugin row.
    pub fn delete_project_plugin(
        &mut self,
        path: &str,
        plugin_id: &str,
        desktop: Option<&DesktopState>,
    ) -> bool {
        let Some(workspace) = self
            .sidebar_workspaces
            .iter_mut()
            .find(|workspace| workspace.path == path)
        else {
            return false;
        };
        let mut plugins = workspace.project_plugins();
        let before = plugins.len();
        plugins.retain(|plugin| plugin.id != plugin_id);
        if plugins.len() == before {
            return false;
        }
        workspace.plugins = Some(plugins);
        self.persist_workspaces(desktop);
        self.sync_settings_projects();
        true
    }

    /// Persist the Workspaces list through the desktop service (a tests-only
    /// state has no store and keeps the list in memory).
    fn persist_workspaces(&self, desktop: Option<&DesktopState>) {
        let Some(desktop) = desktop else {
            return;
        };
        match serde_json::to_string(&self.sidebar_workspaces) {
            Ok(json) => {
                let result = if let Some(ssh) = &self.ssh_window {
                    desktop.set_ui_remote_workspaces(&ssh.scope_key(), &json)
                } else {
                    desktop.set_ui_workspaces(&json)
                };
                if let Err(error) = result {
                    log::warn!("persist workspaces failed: {error}");
                }
            }
            Err(error) => log::warn!("serializing the Workspaces list failed: {error}"),
        }
    }

    /// The stored workspace for a group section, if the user added one.
    pub fn workspace_for_folder(&self, folder: &str) -> Option<&SidebarWorkspace> {
        self.sidebar_workspaces
            .iter()
            .find(|workspace| workspace.folder() == folder)
    }

    /// The stored workspace over exactly `path`, if any.
    fn workspace_over_path(&mut self, path: &str) -> Option<&mut SidebarWorkspace> {
        self.sidebar_workspaces
            .iter_mut()
            .find(|workspace| workspace.path == path)
    }

    /// Adopt the directory the platform's picker returned as a Workspace (the
    /// Workspaces header "+", DSH's add flow). The path is deduplicated: adding
    /// the same directory twice keeps the one row. Returns the row it created,
    /// or `None` when the answer was an empty path.
    pub fn add_workspace(
        &mut self,
        path: &str,
        desktop: Option<&DesktopState>,
    ) -> Option<SidebarWorkspace> {
        let path = goble_ui::path_util::trim_trailing_separators(path.trim()).to_string();
        if path.is_empty() {
            return None;
        }
        if self
            .sidebar_workspaces
            .iter()
            .any(|workspace| workspace.path == path)
        {
            return None;
        }
        let workspace = SidebarWorkspace::new(path);
        self.sidebar_workspaces.push(workspace.clone());
        self.persist_workspaces(desktop);
        self.sync_settings_projects();
        Some(workspace)
    }

    /// Adopt a remote SSH target as a Workspace. The path is the target's own
    /// URI (`ssh://alias`), which keeps the folder group stable and distinct
    /// from a local directory of the same name.
    pub fn add_ssh_workspace(
        &mut self,
        target: &str,
        title: &str,
        desktop: Option<&DesktopState>,
    ) -> Option<SidebarWorkspace> {
        let target = target.trim();
        if target.is_empty() {
            return None;
        }
        let path = format!("ssh://{target}");
        if self
            .sidebar_workspaces
            .iter()
            .any(|workspace| workspace.path == path)
        {
            return None;
        }
        let workspace = SidebarWorkspace {
            path,
            title: title.trim().to_string(),
            target: format!("ssh:{target}"),
            ..SidebarWorkspace::default()
        };
        self.sidebar_workspaces.push(workspace.clone());
        self.persist_workspaces(desktop);
        self.sync_settings_projects();
        Some(workspace)
    }

    /// Open the "Open SSH Host" overlay and read its config. The input starts
    /// focused, the way the reference's field does.
    pub fn open_ssh_target(&mut self) {
        self.ssh_target_open = true;
        self.ssh_target_focused = true;
        self.ssh_target_error = None;
        if self.ssh_config_path.trim().is_empty() {
            self.ssh_config_path = crate::state::home_directory()
                .map(|home| goble_ui::path_util::join(&home, ".ssh/config"))
                .unwrap_or_else(|| "~/.ssh/config".to_string());
        }
        self.reload_ssh_config_hosts();
    }

    pub fn close_ssh_target(&mut self) {
        self.ssh_target_open = false;
        self.ssh_target_focused = false;
        self.ssh_target_error = None;
        self.ssh_connect_progress = None;
        self.ssh_connect_status_file = None;
        self.ssh_connect_status_checked = None;
    }

    pub fn set_ssh_target_draft(&mut self, draft: String) {
        self.ssh_target_draft = draft;
        self.ssh_target_error = None;
    }

    pub fn set_ssh_target_focus(&mut self, focused: bool) {
        self.ssh_target_focused = focused;
    }

    /// Point the overlay at another config file (the "Choose File..." action).
    pub fn choose_ssh_config(&mut self, path: String) {
        self.ssh_config_path = path;
        self.reload_ssh_config_hosts();
    }

    /// Read `~/.ssh/config` once for the composer's SSH submenu, without
    /// opening the overlay. A config that genuinely declares no hosts is
    /// remembered as read, so the frame loop does not reparse it every tick.
    pub fn ensure_ssh_config_hosts(&mut self) {
        if self.ssh_config_hosts_loaded {
            return;
        }
        if self.ssh_config_path.trim().is_empty() {
            self.ssh_config_path = crate::state::home_directory()
                .map(|home| goble_ui::path_util::join(&home, ".ssh/config"))
                .unwrap_or_else(|| "~/.ssh/config".to_string());
        }
        self.reload_ssh_config_hosts();
    }

    /// Re-read the chosen config. A missing file is an empty list, not a
    /// fabricated host; a read error is kept as the honest error line.
    fn reload_ssh_config_hosts(&mut self) {
        self.ssh_config_hosts_loaded = true;
        let path = self.ssh_config_path.clone();
        let text = std::fs::read_to_string(&path);
        match text {
            Ok(text) => {
                self.ssh_config_hosts = goble_core::ssh_hosts::parse_ssh_config(
                    &text,
                    &goble_core::ssh_hosts::current_user(),
                );
                self.ssh_target_error = None;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                self.ssh_config_hosts.clear();
            }
            Err(error) => {
                self.ssh_config_hosts.clear();
                self.ssh_target_error = Some(format!("Could not read {path}: {error}"));
            }
        }
    }

    /// Reload the durable recent-SSH-host list from the store.
    pub fn refresh_ssh_recents(&mut self, desktop: &DesktopState) {
        let parsed = desktop
            .get_ui_ssh_recents()
            .and_then(|json| serde_json::from_str::<Vec<String>>(&json).ok());
        self.ssh_recent_hosts = parsed.unwrap_or_default();
        self.ssh_recent_hosts
            .retain(|alias| !alias.trim().is_empty());
        self.ssh_recent_hosts.truncate(8);
    }

    /// Record `alias` as the most recently chosen SSH host and persist the
    /// list (`ui.ssh_recents`) so the submenu's Recent group survives restart.
    pub fn note_ssh_recent(&mut self, alias: &str, desktop: Option<&DesktopState>) {
        let alias = alias.trim();
        if alias.is_empty() {
            return;
        }
        self.ssh_recent_hosts.retain(|entry| entry != alias);
        self.ssh_recent_hosts.insert(0, alias.to_string());
        self.ssh_recent_hosts.truncate(8);
        if let Some(desktop) = desktop {
            match serde_json::to_string(&self.ssh_recent_hosts) {
                Ok(json) => {
                    if let Err(error) = desktop.set_ui_ssh_recents(&json) {
                        log::warn!("set_ui_ssh_recents failed: {error}");
                    }
                }
                Err(error) => log::warn!("serialize ssh recents failed: {error}"),
            }
        }
    }

    /// Parse the typed target into a connectable host. `[user@]host[:port]`,
    /// with no invented values; a config alias resolves to its block.
    fn typed_ssh_host(&self) -> Result<goble_core::hosts::HostEntry, String> {
        let typed = self.ssh_target_draft.trim();
        if typed.is_empty() {
            return Err("Enter a host to connect to.".to_string());
        }
        if let Some(host) = self
            .ssh_config_hosts
            .iter()
            .find(|host| host.alias == typed || host.target() == typed)
        {
            return Ok(goble_core::hosts::HostEntry {
                name: host.alias.clone(),
                host: host.hostname.clone(),
                user: Some(host.user.clone()).filter(|user| !user.is_empty()),
                port: Some(host.port),
                identity: host.identity_files.first().cloned(),
            });
        }
        let (user, rest) = match typed.rsplit_once('@') {
            Some((user, rest)) if !user.is_empty() => (Some(user.to_string()), rest),
            _ => (None, typed),
        };
        let (host, port) = match rest.rsplit_once(':') {
            Some((host, port)) if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) => {
                let port: u16 = port
                    .parse()
                    .map_err(|_| "The port must be between 1 and 65535.".to_string())?;
                if port == 0 {
                    return Err("The port must be between 1 and 65535.".to_string());
                }
                (host, Some(port))
            }
            Some(_) => return Err("The port must be between 1 and 65535.".to_string()),
            None => (rest, None),
        };
        if host.trim().is_empty() || host.chars().any(char::is_whitespace) {
            return Err("Enter a host name such as worker2 or deploy@host:22.".to_string());
        }
        Ok(goble_core::hosts::HostEntry {
            name: host.to_string(),
            host: host.to_string(),
            user,
            port,
            identity: None,
        })
    }

    /// Create the remote workspace from the typed target and return the host
    /// the caller opens. Invalid targets leave an error on the overlay.
    pub fn connect_ssh_target(
        &mut self,
        _desktop: Option<&DesktopState>,
    ) -> Option<goble_core::hosts::HostEntry> {
        match self.typed_ssh_host() {
            Ok(host) => {
                // Keep the overlay open: its one-line status shows the
                // connection progress. Opening an SSH workspace never adds a
                // project row to either window's Projects list.
                self.ssh_target_focused = false;
                self.ssh_target_error = None;
                let label = self
                    .ssh_config_hosts
                    .iter()
                    .find(|candidate| candidate.alias == host.name)
                    .map(|candidate| candidate.alias.clone())
                    .unwrap_or_else(|| self.ssh_target_draft.trim().to_string());
                self.ssh_target_draft = label;
                Some(host)
            }
            Err(error) => {
                self.ssh_target_error = Some(error);
                None
            }
        }
    }

    /// The label a connect flow uses for the host it just resolved: a config
    /// alias stays the alias, a typed target keeps what the user typed, and a
    /// saved host falls back to its own name.
    pub fn ssh_target_label(&self, host: &goble_core::hosts::HostEntry) -> String {
        if let Some(candidate) = self
            .ssh_config_hosts
            .iter()
            .find(|candidate| candidate.alias == host.name)
        {
            return candidate.alias.clone();
        }
        let typed = self.ssh_target_draft.trim();
        if !typed.is_empty() && host.name != typed {
            return typed.to_string();
        }
        host.name.clone()
    }

    /// Resolve a stored remote workspace's `ssh:` target to a connectable host.
    /// The overlay's parsed config is preferred; `hosts.toml` is the fallback.
    /// `None` is the honest "not available" case.
    pub fn ssh_workspace_host(&self, target: &str) -> Option<goble_core::hosts::HostEntry> {
        let alias = target.strip_prefix("ssh:")?;
        self.ssh_config_hosts
            .iter()
            .find(|host| host.alias == alias)
            .map(|host| goble_core::hosts::HostEntry {
                name: host.alias.clone(),
                host: host.hostname.clone(),
                user: Some(host.user.clone()).filter(|user| !user.is_empty()),
                port: Some(host.port),
                identity: host.identity_files.first().cloned(),
            })
            .or_else(|| {
                self.ssh_host_entries
                    .iter()
                    .find(|host| host.name == alias)
                    .cloned()
            })
    }

    /// Connect one row of the parsed config.
    pub fn pick_ssh_config_host(
        &mut self,
        index: usize,
        _desktop: Option<&DesktopState>,
    ) -> Option<goble_core::hosts::HostEntry> {
        let host = self.ssh_config_hosts.get(index)?.clone();
        self.ssh_target_focused = false;
        self.ssh_target_error = None;
        self.ssh_target_draft = host.alias.clone();
        Some(goble_core::hosts::HostEntry {
            name: host.alias,
            host: host.hostname,
            user: Some(host.user).filter(|user| !user.is_empty()),
            port: Some(host.port),
            identity: host.identity_files.first().cloned(),
        })
    }

    /// Delete a Workspace from the list (DSH's "Delete workspace": the folder
    /// and the conversations in it are kept — they simply fall back to their
    /// folder group, since the sidebar derives folders from sessions too).
    pub fn delete_workspace(&mut self, path: &str, desktop: Option<&DesktopState>) {
        let before = self.sidebar_workspaces.len();
        self.sidebar_workspaces
            .retain(|workspace| workspace.path != path);
        if self.sidebar_workspaces.len() == before {
            return;
        }
        let folder = super::refresh::conversation_group(Some(path));
        if let Some(ui) = self.sidebar_group_ui.borrow().get(&folder) {
            ui.borrow_mut().close_menu();
        }
        self.persist_workspaces(desktop);
        self.sync_settings_projects();
    }

    /// Reveal a Workspace's directory in the platform's file manager — DSH's
    /// "Show in Finder" workspace menu row. The platform call is the real one
    /// (`NSWorkspace` on macOS, the desktop's file manager elsewhere); when it
    /// cannot reveal the folder the transient notice says so instead of
    /// pretending the folder opened.
    pub fn reveal_workspace_in_file_manager(&mut self, path: &str) {
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return;
        }
        if goble_ui::platform::current::reveal_in_file_manager(trimmed) {
            return;
        }
        self.show_toast(super::ToastKind::RevealFailed);
    }

    /// Open the "Rename workspace" dialog for the group section `folder`. A
    /// folder that only exists through its conversations has no stored entry
    /// yet; the commit adopts one, which is what makes its rename durable.
    pub fn begin_workspace_rename(&mut self, path: &str, current_title: &str) {
        self.sidebar_workspace_rename = Some(SidebarWorkspaceRename {
            path: path.to_string(),
            draft: current_title.to_string(),
            focused: true,
            error: None,
        });
    }

    /// The rename field's draft changed.
    pub fn workspace_rename_draft(&mut self, draft: String) {
        if let Some(rename) = self.sidebar_workspace_rename.as_mut() {
            rename.draft = draft;
            rename.error = None;
        }
    }

    /// Leave the rename dialog without writing anything.
    pub fn cancel_workspace_rename(&mut self) {
        self.sidebar_workspace_rename = None;
    }

    /// Write the rename: the row's folder group is titled `draft` and the entry
    /// is created if the folder was only implied by its sessions (adopting it
    /// into the durable list).
    pub fn commit_workspace_rename(&mut self, desktop: Option<&DesktopState>) {
        let Some(rename) = self.sidebar_workspace_rename.clone() else {
            return;
        };
        let title = rename.draft.trim().to_string();
        if title.is_empty() {
            if let Some(open) = self.sidebar_workspace_rename.as_mut() {
                open.error = Some("The workspace name can’t be empty.".to_string());
            }
            return;
        }
        let folder = super::refresh::conversation_group(Some(&rename.path));
        let stored_title = if title == folder {
            String::new()
        } else {
            title
        };
        match self.workspace_over_path(&rename.path) {
            Some(workspace) => workspace.title = stored_title,
            None => self.sidebar_workspaces.push(SidebarWorkspace {
                path: rename.path.clone(),
                title: stored_title,
                target: "local".to_string(),
                ..SidebarWorkspace::default()
            }),
        }
        self.persist_workspaces(desktop);
        self.sync_settings_projects();
        self.sidebar_workspace_rename = None;
    }

    /// Make `open` the one open workspace tray (or close every tray when it is
    /// `None`). The session rows' trays are put away too: one menu is open at a
    /// time, the same rule DSH's context-menu registry enforces.
    pub fn set_workspace_menu(&mut self, open: Option<&str>) {
        for (key, ui) in self.sidebar_group_ui.borrow().iter() {
            let mut ui = ui.borrow_mut();
            if Some(key.as_str()) != open {
                ui.close_menu();
            }
        }
        for card in self.agent_cards.values() {
            card.borrow_mut().close_menu();
        }
        if let Some(key) = open {
            let ui = self
                .sidebar_group_ui
                .borrow()
                .get(key)
                .cloned()
                .unwrap_or_default();
            ui.borrow_mut().menu_open = true;
            self.sidebar_group_ui
                .borrow_mut()
                .entry(key.to_string())
                .or_insert(ui);
        }
    }

    /// The group row's tray state cell for `section`, created on first use and
    /// shared with the element tree (the rows are rebuilt every frame).
    pub fn group_ui(
        &self,
        section: &str,
    ) -> Rc<RefCell<goble_ui::elements::conversation_list_item::SidebarGroupUi>> {
        self.sidebar_group_ui
            .borrow_mut()
            .entry(section.to_string())
            .or_default()
            .clone()
    }

    /// Every group section's tray state cell, keyed by section.
    pub fn group_uis(
        &self,
    ) -> std::collections::HashMap<
        String,
        Rc<RefCell<goble_ui::elements::conversation_list_item::SidebarGroupUi>>,
    > {
        self.sidebar_group_ui.borrow().clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> UiState {
        UiState::mock()
    }

    /// The add flow adopts the picked directory: the row appears, its folder is
    /// the directory's last segment, and its display title is the folder until
    /// the user renames it.
    #[test]
    fn adding_a_workspace_appends_the_picked_directory() {
        let mut state = state();
        assert!(state.sidebar_workspaces.is_empty());
        let added = state
            .add_workspace("/Users/someone/Projects/goble/", None)
            .expect("the picked directory becomes a workspace");
        assert_eq!(added.path, "/Users/someone/Projects/goble");
        assert_eq!(added.folder(), "goble");
        assert_eq!(added.display_title(), "goble");
        assert_eq!(state.sidebar_workspaces.len(), 1);
    }

    /// Windows drive and UNC workspace paths keep their own separators and
    /// derive the folder from the last component, with trailing backslashes
    /// dropped like trailing slashes.
    #[test]
    fn windows_workspace_paths_keep_their_folder_name() {
        let mut state = state();
        let added = state
            .add_workspace(r"C:\Users\me\Projects\goble\", None)
            .expect("a Windows folder picker result becomes a workspace");
        assert_eq!(added.path, r"C:\Users\me\Projects\goble");
        assert_eq!(added.folder(), "goble");
        assert_eq!(
            state
                .add_workspace(r"\\server\share\team\project", None)
                .expect("a UNC path becomes a workspace")
                .folder(),
            "project"
        );
        assert!(state.add_project_folder(
            r"C:\Users\me\Projects\goble",
            r"C:\Users\me\Projects\extra\",
            None
        ));
        let folders = state.sidebar_workspaces[0].project_folders();
        assert_eq!(folders, vec![r"C:\Users\me\Projects\goble".to_string(), r"C:\Users\me\Projects\extra".to_string()]);
    }

    /// Adding the same directory twice keeps one row.
    #[test]
    fn adding_the_same_workspace_twice_keeps_one_row() {
        let mut state = state();
        assert!(state.add_workspace("/tmp/alpha", None).is_some());
        assert!(state.add_workspace("/tmp/alpha", None).is_none());
        assert_eq!(state.sidebar_workspaces.len(), 1);
    }

    /// An empty pick (the picker was cancelled, or the platform has none) adds
    /// nothing.
    #[test]
    fn a_cancelled_pick_adds_no_workspace() {
        let mut state = state();
        assert!(state.add_workspace("   ", None).is_none());
        assert!(state.sidebar_workspaces.is_empty());
    }

    /// Renaming writes a display title that outlives the folder's own name; a
    /// rename back to the folder's name drops the override.
    #[test]
    fn renaming_a_workspace_stores_its_title() {
        let mut state = state();
        state.add_workspace("/tmp/alpha", None).expect("added");
        state.begin_workspace_rename("/tmp/alpha", "alpha");
        state.workspace_rename_draft("Alpha App".to_string());
        state.commit_workspace_rename(None);
        let workspace = state
            .workspace_for_folder("alpha")
            .expect("the stored workspace");
        assert_eq!(workspace.display_title(), "Alpha App");
        assert!(state.sidebar_workspace_rename.is_none());

        state.begin_workspace_rename("/tmp/alpha", "Alpha App");
        state.workspace_rename_draft("alpha".to_string());
        state.commit_workspace_rename(None);
        assert_eq!(
            state.workspace_for_folder("alpha").unwrap().title,
            "",
            "renaming back to the folder drops the override"
        );
    }

    /// A blank name keeps the dialog open with an error and writes nothing.
    #[test]
    fn a_blank_rename_is_refused() {
        let mut state = state();
        state.add_workspace("/tmp/alpha", None).expect("added");
        state.begin_workspace_rename("/tmp/alpha", "alpha");
        state.workspace_rename_draft("  ".to_string());
        state.commit_workspace_rename(None);
        let open = state
            .sidebar_workspace_rename
            .as_ref()
            .expect("the dialog stays open");
        assert!(open.error.is_some());
        assert_eq!(state.workspace_for_folder("alpha").unwrap().title, "");
    }

    /// Deleting drops the row (and only that row); renaming a folder the user
    /// never added adopts it into the durable list.
    #[test]
    fn deleting_and_adopting_workspaces() {
        let mut state = state();
        state.add_workspace("/tmp/alpha", None).expect("added");
        state.add_workspace("/tmp/beta", None).expect("added");
        state.delete_workspace("/tmp/alpha", None);
        assert!(state.workspace_for_folder("alpha").is_none());
        assert!(state.workspace_for_folder("beta").is_some());

        // A folder with sessions but no stored workspace: the rename adopts it.
        state.begin_workspace_rename("/tmp/gamma", "gamma");
        state.workspace_rename_draft("Gamma".to_string());
        state.commit_workspace_rename(None);
        assert_eq!(state.workspace_for_folder("gamma").unwrap().title, "Gamma");
    }

    /// "Show in Finder" is the real platform reveal, not a fake: on this test
    /// thread AppKit refuses to run, and the action reports that failure with
    /// the warning notice instead of pretending the folder opened. The
    /// workspace list is untouched (revealing is a read-only action).
    #[test]
    fn showing_a_workspace_in_finder_reports_the_platform_outcome() {
        let mut state = state();
        state.add_workspace("/tmp/alpha", None).expect("added");
        state.reveal_workspace_in_file_manager("/tmp/alpha");
        assert!(
            matches!(
                state.toast.as_ref().map(|notice| &notice.kind),
                Some(crate::state::ToastKind::RevealFailed)
            ),
            "the worker thread's refused AppKit call is reported: {:?}",
            state.toast
        );
        assert_eq!(
            state.sidebar_workspaces.len(),
            1,
            "revealing changes no row"
        );

        // A row with no directory has nothing to reveal, so it raises nothing.
        state.dismiss_toast();
        state.reveal_workspace_in_file_manager("   ");
        assert!(state.toast.is_none());
    }

    /// One workspace tray at a time: opening one closes the others (and the
    /// session rows' trays), which is what "an open menu" must mean app-wide.
    #[test]
    fn opening_a_workspace_tray_closes_every_other_menu() {
        let mut state = state();
        let first = state.group_ui("alpha");
        let second = state.group_ui("beta");
        state.set_workspace_menu(Some("alpha"));
        assert!(first.borrow().menu_open);
        assert!(!second.borrow().menu_open);
        state.set_workspace_menu(Some("beta"));
        assert!(!first.borrow().menu_open);
        assert!(second.borrow().menu_open);
        state.set_workspace_menu(None);
        assert!(!second.borrow().menu_open);
    }
}
#[cfg(test)]
mod ssh_workspace_tests {
    use super::*;

    fn desktop() -> (std::sync::Arc<DesktopState>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let desktop = DesktopState::new(
            goble_core::store::Store::open_in_memory().unwrap(),
            goble_desktop_service::ThreadStore::new(dir.path()).unwrap(),
        );
        (desktop, dir)
    }

    /// Old `ui.workspaces` records have no `target`; they migrate as local
    /// rows instead of being dropped or guessed remote.
    #[test]
    fn old_workspace_records_migrate_as_local() {
        let (desktop, _dir) = desktop();
        desktop
            .set_ui_workspaces(r#"[{"path":"/tmp/legacy","title":"Legacy"}]"#)
            .unwrap();
        let mut state = UiState::mock();
        state.refresh_workspaces(desktop.as_ref());
        let workspace = &state.sidebar_workspaces[0];
        assert_eq!(workspace.path, "/tmp/legacy");
        assert_eq!(workspace.title, "Legacy");
        assert_eq!(workspace.target, "");
        assert!(!workspace.is_remote());
    }

    /// A remote workspace persists its `ssh:` target, keeps the alias as its
    /// label, and comes back after a restart.
    #[test]
    fn an_ssh_workspace_persists_its_target_and_badge() {
        let (desktop, _dir) = desktop();
        let mut state = UiState::mock();
        let added = state
            .add_ssh_workspace("controlpanel", "controlpanel", Some(&desktop))
            .expect("the SSH target becomes a workspace");
        assert_eq!(added.path, "ssh://controlpanel");
        assert_eq!(added.target, "ssh:controlpanel");
        assert_eq!(added.remote_target(), Some("controlpanel"));
        assert_eq!(added.display_title(), "controlpanel");
        assert!(desktop
            .get_ui_workspaces()
            .unwrap()
            .contains("ssh:controlpanel"));

        let restarted = UiState::from_desktop(&desktop);
        let workspace = restarted
            .workspace_for_folder("controlpanel")
            .expect("the remote row comes back");
        assert_eq!(workspace.target, "ssh:controlpanel");
        assert!(workspace.is_remote());
    }

    /// The overlay parses the chosen config, ignoring wildcard/negated blocks,
    /// and a host row resolves to a real connect target.
    #[test]
    fn the_ssh_overlay_parses_a_config_and_picks_a_host() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config");
        std::fs::write(
            &path,
            "Host controlpanel\n    HostName 10.0.0.4\n    User deploy\n    Port 2222\n\n\
             Host worker2\n    HostName worker2.internal\n\n\
             Host *\n    ServerAliveInterval 30\n\n\
             Host !bad *.wild\n    User ignored\n",
        )
        .unwrap();
        let (desktop, _repo) = desktop();
        let mut state = UiState::mock();
        state.open_ssh_target();
        state.choose_ssh_config(path.to_string_lossy().to_string());
        let aliases: Vec<&str> = state
            .ssh_config_hosts
            .iter()
            .map(|host| host.alias.as_str())
            .collect();
        assert_eq!(aliases, vec!["controlpanel", "worker2"]);
        let host = state
            .pick_ssh_config_host(0, Some(desktop.as_ref()))
            .expect("the row resolves");
        assert_eq!(host.name, "controlpanel");
        assert_eq!(host.host, "10.0.0.4");
        assert_eq!(host.user.as_deref(), Some("deploy"));
        assert_eq!(host.port, Some(2222));
        assert!(
            state.sidebar_workspaces.is_empty(),
            "picking an SSH host must not add a project row to the local sidebar"
        );
        assert!(
            state.ssh_target_open,
            "the overlay stays open to show the one-line connection status"
        );
    }

    /// A stored remote workspace routes through its parsed config by alias;
    /// an unknown target resolves to `None` (the caller shows "not available"
    /// rather than opening a local shell).
    #[test]
    fn a_remote_workspace_routes_through_its_parsed_config() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config");
        std::fs::write(
            &path,
            "Host controlpanel\n    HostName 10.0.0.4\n    User deploy\n    Port 2222\n",
        )
        .unwrap();
        let mut state = UiState::mock();
        state.choose_ssh_config(path.to_string_lossy().to_string());
        let host = state
            .ssh_workspace_host("ssh:controlpanel")
            .expect("the alias resolves");
        assert_eq!(host.host, "10.0.0.4");
        assert_eq!(host.user.as_deref(), Some("deploy"));
        assert_eq!(host.port, Some(2222));
        assert!(state.ssh_workspace_host("ssh:missing").is_none());
        assert!(state.ssh_workspace_host("/tmp/local").is_none());
    }

    /// A malformed target is rejected on the overlay and adds nothing; a typed
    /// `user@host:port` resolves without inventing values.
    #[test]
    fn a_typed_ssh_target_is_validated_before_it_creates_a_workspace() {
        let mut state = UiState::mock();
        state.open_ssh_target();
        state.ssh_target_draft = "deploy@example.com:0".to_string();
        assert!(state.connect_ssh_target(None).is_none());
        assert!(state
            .ssh_target_error
            .as_deref()
            .unwrap_or_default()
            .contains("port"));
        assert!(state.sidebar_workspaces.is_empty());

        state.ssh_target_draft = "deploy@example.com:2222".to_string();
        let host = state.connect_ssh_target(None).expect("a valid target");
        assert_eq!(host.name, "example.com");
        assert_eq!(host.host, "example.com");
        assert_eq!(host.user.as_deref(), Some("deploy"));
        assert_eq!(host.port, Some(2222));
        assert!(
            state.ssh_target_open,
            "the overlay stays open to show the one-line connection status"
        );
        assert!(
            state.sidebar_workspaces.is_empty(),
            "connecting to an SSH host must not add a project row to the local sidebar"
        );
    }
}
