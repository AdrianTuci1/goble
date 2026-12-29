//! Headless dark+light previews of the remote SSH workspace window.
//!
//! Every frame is the real app tree (`RootView` + production sidebar/topbar):
//! - local window vs remote window (remote has the SSH selector above Settings
//!   and the sidebar/topbar chrome tint; the content sheet matches local);
//! - remote Projects isolated from local: empty and one ordinary folder;
//! - the selector popover open (`Connected to <host>`, switch, stop);
//! - every connect notice (simple `Connecting to <host>`, no progress card),
//!   the error + Retry state, connected/popover.
//!
//! Usage: cargo run -p goble-app --example ssh_window_preview
//! Output: docs/design/previews/ssh-window-*.png (2x pixels).

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::ssh_remote::{
    SshConnectionState, SshRemoteReady, SshRemoteSession,
};
use goble_core::hosts::HostEntry;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{AppContext, Element};
use goble_ui::theme::Theme;

const WINDOW_W: f32 = 1200.0;
const WINDOW_H: f32 = 760.0;
const SCALE: f32 = 2.0;

/// Synchronous fixture transport so the preview never touches a real host.
struct PreviewRemote;

impl SshRemoteSession for PreviewRemote {
    fn prepare_and_connect(
        &self,
        _host: &HostEntry,
        report: &(dyn Fn(SshConnectionState) + Send + Sync),
    ) -> Result<SshRemoteReady, String> {
        report(SshConnectionState::Connecting);
        report(SshConnectionState::InstallingGoble);
        report(SshConnectionState::StartingServer);
        Ok(SshRemoteReady {
            install_dir: "/home/deploy/.goble/remote".to_string(),
            harness: "goblin".to_string(),
            pid_file: "/home/deploy/.goble/remote/goble-server.pid".to_string(),
            runtime_source: "local".to_string(),
            runtime_reason: "development build pushes the local runtime".to_string(),
            tunnel_local_addr: Some("127.0.0.1:45678".to_string()),
        })
    }

    fn stop_server(&self, _host: &HostEntry, _ready: &SshRemoteReady) -> Result<(), String> {
        Ok(())
    }
}

fn host() -> HostEntry {
    HostEntry {
        name: "controlpanel".to_string(),
        host: "10.0.0.4".to_string(),
        user: Some("deploy".to_string()),
        port: Some(2222),
        identity: None,
    }
}

fn build_view(
    app: &AppContext,
    desktop: &Arc<DesktopState>,
    state_name: &str,
) -> Box<dyn Element> {
    let view = RootView::new(app, desktop, None);
    let state = view.state_rc();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.show_onboarding_tip = false;
        s.right_sidebar_open = false;
        s.crons_open = false;
        s.sidebar_visible = true;
        s.sidebar_width = goble_app::ui::SIDEBAR_WIDTH;
        if state_name == "local" {
            // Local window keeps only its own local project.
            s.add_workspace("/Users/me/local-app", None);
        } else {
            s.enter_ssh_window_with_remote(
                host(),
                "controlpanel".to_string(),
                Arc::new(PreviewRemote),
                false,
            );
            // The remote window's Projects come only from its own isolated
            // store: the connected preview seeds one ordinary remote project
            // (folder row, no SSH/synthetic tag); the empty preview keeps it
            // empty. Never the local project above.
            if matches!(state_name, "connected" | "popover") {
                s.add_workspace("/srv/apps/atlas", None);
            }
            match state_name {
                "popover" => *s.ssh_selector_menu_open.borrow_mut() = true,
                "preparing" => {
                    if let Some(session) = &s.ssh_window {
                        session.set_state(SshConnectionState::Connecting);
                    }
                }
                "installing" => {
                    if let Some(session) = &s.ssh_window {
                        session.set_state(SshConnectionState::InstallingGoble);
                    }
                }
                "starting" => {
                    if let Some(session) = &s.ssh_window {
                        session.set_state(SshConnectionState::StartingServer);
                    }
                }
                "reconnecting" => {
                    if let Some(session) = &s.ssh_window {
                        session.set_state(SshConnectionState::Reconnecting(
                            "connection reset by peer — retrying with backoff".to_string(),
                        ));
                    }
                }
                "error" => {
                    if let Some(session) = &s.ssh_window {
                        session.set_state(SshConnectionState::Failed(
                            "ssh: connect to host 10.0.0.4 port 2222: Connection refused"
                                .to_string(),
                        ));
                    }
                }
                _ => {}
            }
        }
    }
    Box::new(view)
}

fn main() -> anyhow::Result<()> {
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
    std::fs::create_dir_all(&out)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    let repo = tempfile::tempdir()?;

    for (theme_label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory()?,
            ThreadStore::new(repo.path())?,
        ));
        for state_name in [
            "local",
            "connected",
            "empty",
            "popover",
            "preparing",
            "installing",
            "starting",
            "reconnecting",
            "error",
        ] {
            let app = AppContext {
                theme: theme.clone(),
                ..AppContext::default()
            };
            let mut root = build_view(&app, &desktop, state_name);
            let name = match state_name {
                "local" => format!("ssh-window-local-{theme_label}.png"),
                "connected" => format!("ssh-window-remote-connected-{theme_label}.png"),
                "empty" => format!("ssh-window-remote-projects-empty-{theme_label}.png"),
                "popover" => format!("ssh-window-remote-popover-{theme_label}.png"),
                "preparing" => format!("ssh-window-remote-preparing-{theme_label}.png"),
                "installing" => format!("ssh-window-remote-installing-{theme_label}.png"),
                "starting" => format!("ssh-window-remote-starting-{theme_label}.png"),
                "reconnecting" => {
                    format!("ssh-window-remote-reconnecting-{theme_label}.png")
                }
                "error" => format!("ssh-window-remote-error-{theme_label}.png"),
                other => format!("ssh-window-{other}-{theme_label}.png"),
            };
            let path = out.join(name);
            raster::render_element_to_png(
                &assets, &app, &mut root, WINDOW_W, WINDOW_H, SCALE, None, &path,
            )?;
            println!("wrote {}", path.display());
        }
    }
    Ok(())
}
