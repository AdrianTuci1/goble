//! Setup conversations and their status brief.

use super::spaces::create_conversation_space;
use super::*;

/// What a setup conversation reads before it starts: Remote's tables and the
/// hub's file, plus which provider keys this machine's environment carries.
pub(super) fn setup_status(desktop: &DesktopState) -> goble_core::config::SetupStatus {
    let config = desktop.config();
    let home = goble_core::app_home::GobleHome::locate().ok();
    let config_path = desktop
        .config_path()
        .or_else(|| home.as_ref().map(|home| home.config_path()));
    let hub_path = home.as_ref().map(|home| home.hub_config_path());
    let hub = hub_path
        .as_ref()
        .and_then(|path| goble_core::config::HubConfig::load(path).ok().flatten());
    let env: std::collections::BTreeMap<String, String> = std::env::vars().collect();
    let fallback_config = std::path::PathBuf::from("~/.goble/config.toml");
    let fallback_hub = std::path::PathBuf::from("~/.goble/hub.toml");
    goble_core::config::SetupStatus::from_config(
        &config,
        config_path.as_deref().unwrap_or(&fallback_config),
        hub_path.as_deref().unwrap_or(&fallback_hub),
        hub.as_ref(),
        &env,
    )
}

/// Open a conversation whose first message is the setup brief for `target`.
///
/// The brief carries the current state, the providers and the exact
/// `goble-cli setup` commands, so the agent asks for the missing values and
/// writes them through the CLI rather than rewriting the config by hand.
pub(crate) fn open_setup_conversation(
    state: &mut UiState,
    desktop: Option<&Arc<DesktopState>>,
    media: &Rc<RefCell<MediaState>>,
    target: goble_core::config::SetupTarget,
) {
    let Some(desktop) = desktop else {
        return;
    };
    let cli = goble_core::binaries::goble_cli().display().to_string();
    let brief = setup_status(desktop).brief(target, &cli);
    let title = match target {
        goble_core::config::SetupTarget::Remote => "Remote setup",
        goble_core::config::SetupTarget::Hub => "Hub setup",
    };
    create_conversation_space(state, media, Some(desktop), title, None);
    let pane_id = state.active_pane_id;
    if !send_agent_prompt(state, Some(desktop), media, &brief, pane_id) {
        log::warn!("the setup conversation could not start a turn");
    }
}
