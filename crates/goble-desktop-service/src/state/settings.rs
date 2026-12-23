use chrono::Utc;
use goble_core::harness::WebSearchConfig;

use super::{DesktopState, LogEntry};

impl DesktopState {
    pub fn add_log(&self, message: impl Into<String>) {
        let entry = LogEntry {
            id: format!("{}", uuid::Uuid::new_v4()),
            timestamp: Utc::now().to_rfc3339(),
            message: message.into(),
        };
        self.logs.lock().push(entry);
        self.emit("logs:updated", ());
    }

    pub fn get_logs(&self) -> Vec<LogEntry> {
        self.logs.lock().clone()
    }

    /// Whether the agent auto-approves `ask_user` questions instead of
    /// suspending on them. Persisted under a dedicated settings key.
    pub fn get_auto_approve(&self) -> bool {
        self.store
            .lock()
            .get_setting("auto_approve")
            .ok()
            .flatten()
            .map(|v| v == "1")
            .unwrap_or(false)
    }

    pub fn set_auto_approve(&self, enabled: bool) -> anyhow::Result<()> {
        self.store
            .lock()
            .set_setting("auto_approve", if enabled { "1" } else { "0" })?;
        Ok(())
    }

    /// Whether the turn on `chat_id` runs the harness's thinking loop: the
    /// composer's thinking level, held per conversation. Unset means on — the
    /// harness plans a turn in explicit steps unless the user turned it off.
    pub fn get_chat_reasoning(&self, chat_id: &str) -> bool {
        if let Some(level) = self.get_chat_thinking_level(chat_id) {
            return level != "off";
        }
        self.store
            .lock()
            .get_setting(&format!("chat.{chat_id}.reasoning"))
            .ok()
            .flatten()
            .map(|value| value != "off")
            .unwrap_or(true)
    }

    /// The exact thinking level a conversation last picked, by the id its
    /// model/integration advertises (`off`, `on`, `low`, `high`, …). `None`
    /// when no level has been stored, so the caller can fall back to the
    /// legacy on/off reasoning flag.
    pub fn get_chat_thinking_level(&self, chat_id: &str) -> Option<String> {
        self.store
            .lock()
            .get_setting(&format!("chat.{chat_id}.thinking"))
            .ok()
            .flatten()
            .filter(|value| !value.trim().is_empty())
    }

    /// The composer model selection persisted for `chat_id`, if any. The
    /// harness variant travels with the thinking level stored beside it.
    pub fn get_chat_selected_model(&self, chat_id: &str) -> Option<String> {
        self.store
            .lock()
            .get_setting(&format!("chat.{chat_id}.model"))
            .ok()
            .flatten()
            .filter(|value| !value.trim().is_empty())
    }

    /// Persist the composer model selection for `chat_id`, so reopening the
    /// conversation restores the same model (and, with the thinking level, the
    /// same harness variant).
    pub fn set_chat_selected_model(&self, chat_id: &str, model: &str) -> anyhow::Result<()> {
        self.store
            .lock()
            .set_setting(&format!("chat.{chat_id}.model"), model.trim())?;
        Ok(())
    }

    /// Persist the exact thinking level the composer picked for `chat_id`, so
    /// the next turn and the reopened tray read the same level the user chose.
    pub fn set_chat_thinking_level(&self, chat_id: &str, level: &str) -> anyhow::Result<()> {
        self.store
            .lock()
            .set_setting(&format!("chat.{chat_id}.thinking"), level.trim())?;
        Ok(())
    }

    /// Persist the legacy boolean reasoning view of a thinking level, so an
    /// older reader still sees the off/on state it understands.
    pub fn set_chat_reasoning(&self, chat_id: &str, enabled: bool) -> anyhow::Result<()> {
        self.store.lock().set_setting(
            &format!("chat.{chat_id}.reasoning"),
            if enabled { "on" } else { "off" },
        )?;
        Ok(())
    }

    /// Whether the agent runs with agent teamwork enabled. The model
    /// popover's first-level switch reads this, so the choice is restored on
    /// the next launch and is the same for every pane.
    pub fn get_agent_teamwork(&self) -> bool {
        self.store
            .lock()
            .get_setting("agent_teamwork")
            .ok()
            .flatten()
            .map(|value| value == "1" || value == "true")
            .unwrap_or(false)
    }

    /// Persist the agent-teamwork switch from the model popover.
    pub fn set_agent_teamwork(&self, enabled: bool) -> anyhow::Result<()> {
        self.store
            .lock()
            .set_setting("agent_teamwork", if enabled { "1" } else { "0" })?;
        Ok(())
    }

    /// How a proposed command reaches the shell, app-wide. The stored value is
    /// the approval mode's label; an unset key means no choice has been made
    /// yet, so the caller can fall back to its own default.
    pub fn get_approval_mode(&self) -> Option<String> {
        self.store
            .lock()
            .get_setting("approval_mode")
            .ok()
            .flatten()
            .filter(|value| !value.trim().is_empty())
    }

    /// Persist the app-wide approval mode. Every pane reads the same value on
    /// the next frame and a restart restores it.
    pub fn set_approval_mode(&self, mode: &str) -> anyhow::Result<()> {
        self.store
            .lock()
            .set_setting("approval_mode", mode.trim())?;
        Ok(())
    }

    /// The programs a prior "always allow" decision put in the app-wide
    /// policy. Stored as a JSON array under `approval_allowlist`.
    pub fn get_approval_allowlist(&self) -> Vec<String> {
        self.store
            .lock()
            .get_setting("approval_allowlist")
            .ok()
            .flatten()
            .and_then(|value| serde_json::from_str::<Vec<String>>(&value).ok())
            .unwrap_or_default()
    }

    /// Persist the app-wide always-allow policy, so the programs a user chose
    /// stop asking on the next launch too.
    pub fn set_approval_allowlist(&self, programs: &[String]) -> anyhow::Result<()> {
        let value = serde_json::to_string(programs)?;
        self.store
            .lock()
            .set_setting("approval_allowlist", &value)?;
        Ok(())
    }

    /// The friendly name the onboarding flow asked for. Empty until the user
    /// gives one.
    pub fn get_friendly_name(&self) -> String {
        self.store
            .lock()
            .get_setting("friendly_name")
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    pub fn set_friendly_name(&self, name: &str) -> anyhow::Result<()> {
        self.store
            .lock()
            .set_setting("friendly_name", name.trim())?;
        Ok(())
    }

    /// What the user said they use Goble for, as the onboarding cards name it.
    pub fn get_usage(&self) -> String {
        self.store
            .lock()
            .get_setting("usage")
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    pub fn set_usage(&self, usage: &str) -> anyhow::Result<()> {
        self.store.lock().set_setting("usage", usage.trim())?;
        Ok(())
    }

    /// Whether modal (vim) editing is on for the rich input. Off unless the
    /// user turned it on; the setting persists across restarts.
    pub fn get_vim_mode(&self) -> bool {
        self.store
            .lock()
            .get_setting("vim_mode")
            .ok()
            .flatten()
            .map(|v| v == "1")
            .unwrap_or(false)
    }

    pub fn set_vim_mode(&self, enabled: bool) -> anyhow::Result<()> {
        self.store
            .lock()
            .set_setting("vim_mode", if enabled { "1" } else { "0" })?;
        Ok(())
    }

    /// Whether closing a file pane with unsaved edits saves it first instead
    /// of asking. Off by default: a close that discards work asks first.
    pub fn get_auto_save_on_close(&self) -> bool {
        self.store
            .lock()
            .get_setting("auto_save_on_close")
            .ok()
            .flatten()
            .map(|v| v == "1")
            .unwrap_or(false)
    }

    pub fn set_auto_save_on_close(&self, enabled: bool) -> anyhow::Result<()> {
        self.store
            .lock()
            .set_setting("auto_save_on_close", if enabled { "1" } else { "0" })?;
        Ok(())
    }

    /// Whether code in the diff and standalone file views wraps long lines
    /// instead of clipping or scrolling sideways. On by default; the choice is
    /// shared by both surfaces and survives a restart.
    pub fn get_word_wrap(&self) -> bool {
        self.store
            .lock()
            .get_setting("word_wrap")
            .ok()
            .flatten()
            .map(|v| v != "0")
            .unwrap_or(true)
    }

    pub fn set_word_wrap(&self, enabled: bool) -> anyhow::Result<()> {
        self.store
            .lock()
            .set_setting("word_wrap", if enabled { "1" } else { "0" })?;
        Ok(())
    }

    /// The side panel's tabs/layout for one conversation, persisted in the
    /// store so each conversation reopens with its own windows.
    pub fn get_ui_side_panel(&self, chat_id: &str) -> Option<String> {
        self.store
            .lock()
            .get_setting(&format!("ui.side_panel.{chat_id}"))
            .ok()
            .flatten()
    }

    pub fn set_ui_side_panel(&self, chat_id: &str, json: &str) -> anyhow::Result<()> {
        self.store
            .lock()
            .set_setting(&format!("ui.side_panel.{chat_id}"), json)?;
        Ok(())
    }

    /// Conversations the reader has opened, as a JSON array, so the sidebar's
    /// unread green dot survives a restart.
    pub fn get_ui_read_chats(&self) -> Option<String> {
        self.store
            .lock()
            .get_setting("ui.read_chats")
            .ok()
            .flatten()
    }

    pub fn set_ui_read_chats(&self, json: &str) -> anyhow::Result<()> {
        self.store.lock().set_setting("ui.read_chats", json)?;
        Ok(())
    }

    /// The persisted native-UI pane layout (spaces + active space/pane) as a
    /// JSON blob, if a previous run saved one. `None` when never saved or on a
    /// fresh install.
    pub fn get_ui_panes(&self) -> Option<String> {
        self.store.lock().get_setting("ui.panes").ok().flatten()
    }

    /// Persist the native-UI pane layout as a JSON blob, replacing any prior one.
    pub fn set_ui_panes(&self, json: &str) -> anyhow::Result<()> {
        self.store.lock().set_setting("ui.panes", json)?;
        Ok(())
    }

    /// The user-added environment mediums (id, label) a previous run persisted,
    /// as a JSON blob. `None` when the user has never added a custom medium.
    pub fn get_ui_mediums(&self) -> Option<String> {
        self.store.lock().get_setting("ui.mediums").ok().flatten()
    }

    /// Persist the user-added environment mediums as a JSON blob, replacing any
    /// prior one. The built-in Local/Remote mediums are not persisted here; only
    /// the custom mediums a user added via the topbar "+" menu are.
    pub fn set_ui_mediums(&self, json: &str) -> anyhow::Result<()> {
        self.store.lock().set_setting("ui.mediums", json)?;
        Ok(())
    }

    /// The sidebar's Workspaces list — the directories the user added with the
    /// Workspaces header's "+" — as a JSON blob of `{ path, title }` rows.
    /// `None` when the user has never added one.
    ///
    /// This is the durable half of the add-workspace flow: a Workspace row in
    /// the sidebar is a real directory the user picked, so it must come back on
    /// the next launch even when no conversation has run in it yet (the folder
    /// groups the sidebar derives from `chats.working_dir` only cover
    /// directories that already hold sessions).
    /// The custom shortcut chords, as a JSON object keyed by binding label.
    pub fn get_ui_shortcuts(&self) -> Option<String> {
        self.store.lock().get_setting("ui.shortcuts").ok().flatten()
    }

    pub fn set_ui_shortcuts(&self, json: &str) -> anyhow::Result<()> {
        self.store.lock().set_setting("ui.shortcuts", json)?;
        Ok(())
    }

    /// Whether the sidebar was open on the last run. `None` on a fresh
    /// install (the first launch starts closed).
    pub fn get_ui_sidebar_visible(&self) -> Option<bool> {
        self.store
            .lock()
            .get_setting("ui.sidebar_visible")
            .ok()
            .flatten()
            .map(|value| value == "true")
    }

    pub fn set_ui_sidebar_visible(&self, visible: bool) -> anyhow::Result<()> {
        self.store
            .lock()
            .set_setting("ui.sidebar_visible", if visible { "true" } else { "false" })?;
        Ok(())
    }

    /// 528: the sidebar width persists across launches.
    pub fn get_ui_sidebar_width(&self) -> Option<f32> {
        self.store
            .lock()
            .get_setting("ui.sidebar_width")
            .ok()
            .flatten()
            .and_then(|value| value.parse::<f32>().ok())
            .filter(|width| width.is_finite())
    }

    pub fn set_ui_sidebar_width(&self, width: f32) -> anyhow::Result<()> {
        self.store
            .lock()
            .set_setting("ui.sidebar_width", &format!("{width:.1}"))?;
        Ok(())
    }

    pub fn get_ui_workspaces(&self) -> Option<String> {
        self.store
            .lock()
            .get_setting("ui.workspaces")
            .ok()
            .flatten()
    }

    /// Persist the sidebar's Workspaces list as a JSON blob, replacing any
    /// prior one.
    pub fn set_ui_workspaces(&self, json: &str) -> anyhow::Result<()> {
        self.store.lock().set_setting("ui.workspaces", json)?;
        Ok(())
    }

    /// The Workspaces list belonging to one remote SSH window scope (host
    /// label), stored under its own key so a remote window's projects never
    /// mix with the local window's `ui.workspaces` list.
    pub fn get_ui_remote_workspaces(&self, scope: &str) -> Option<String> {
        self.store
            .lock()
            .get_setting(&format!("ui.remote_workspaces.{scope}"))
            .ok()
            .flatten()
    }

    /// Persist one remote SSH window scope's Workspaces list, isolated from
    /// the local window's list.
    pub fn set_ui_remote_workspaces(&self, scope: &str, json: &str) -> anyhow::Result<()> {
        self.store
            .lock()
            .set_setting(&format!("ui.remote_workspaces.{scope}"), json)?;
        Ok(())
    }

    /// The composer's recently chosen SSH hosts, as a JSON array of aliases.
    pub fn get_ui_ssh_recents(&self) -> Option<String> {
        self.store
            .lock()
            .get_setting("ui.ssh_recents")
            .ok()
            .flatten()
    }

    /// Persist the composer's recent SSH host list (most recent first).
    pub fn set_ui_ssh_recents(&self, json: &str) -> anyhow::Result<()> {
        self.store.lock().set_setting("ui.ssh_recents", json)?;
        Ok(())
    }

    /// Whether the user has completed (or dismissed) the first-run onboarding
    /// flow. A returning run skips the onboarding overlays and the
    /// getting-started tip when this is set.
    pub fn onboarding_done(&self) -> bool {
        self.store
            .lock()
            .get_setting("onboarding.done")
            .ok()
            .flatten()
            .as_deref()
            == Some("1")
    }

    /// Mark the first-run onboarding complete so a returning run skips it.
    pub fn set_onboarding_done(&self) -> anyhow::Result<()> {
        self.store.lock().set_setting("onboarding.done", "1")?;
        Ok(())
    }

    /// Web-search backend (hosted xAI-style endpoint + API key + optional model),
    /// persisted alongside the LLM/model settings. When neither key nor URL is
    /// set, the harness falls back to DuckDuckGo for the `web_search` tool. The
    /// selected Plugins → Search mode rides the same config.
    pub fn get_web_search_setting(&self) -> WebSearchConfig {
        let mode = self.config().web_search_mode();
        let store = self.store.lock();
        let api_key = store
            .get_setting("web_search_api_key")
            .ok()
            .flatten()
            .unwrap_or_default();
        let base_url = store
            .get_setting("web_search_base_url")
            .ok()
            .flatten()
            .unwrap_or_default();
        let model = store
            .get_setting("web_search_model")
            .ok()
            .flatten()
            .unwrap_or_default();
        WebSearchConfig {
            api_key,
            base_url,
            model,
            mode,
        }
    }

    pub fn set_web_search_setting(
        &self,
        api_key: &str,
        base_url: &str,
        model: &str,
    ) -> anyhow::Result<()> {
        let store = self.store.lock();
        store.set_setting("web_search_api_key", api_key)?;
        store.set_setting("web_search_base_url", base_url)?;
        store.set_setting("web_search_model", model)?;
        Ok(())
    }
}
