//! Remote SSH window: connect opens a separate window/session, the sidebar
//! workspace selector and popover, Switch To This Computer, Stop SSH Server,
//! and the remote-only sidebar/topbar chrome tint in dark and light.

use super::helpers::*;
use super::*;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use goble_core::hosts::HostEntry;
use goble_ui::elements::LayoutContext;
use goble_ui::geometry::vec2f;

use crate::root_view::RootView;
use crate::ssh_remote::{SshConnectionState, SshRemoteReady, SshRemoteSession};
use crate::ui::remote_tint;

/// A remote transport fixture: remembers the stop call and answers prepare
/// immediately so a window can be rendered in its final state.
struct MockRemote {
    fail: Option<String>,
    stop_called: AtomicBool,
    prepare_states: Mutex<Vec<SshConnectionState>>,
}

impl MockRemote {
    fn connected() -> Arc<Self> {
        Arc::new(Self {
            fail: None,
            stop_called: AtomicBool::new(false),
            prepare_states: Mutex::new(Vec::new()),
        })
    }

    fn failing(message: &str) -> Arc<Self> {
        Arc::new(Self {
            fail: Some(message.to_string()),
            stop_called: AtomicBool::new(false),
            prepare_states: Mutex::new(Vec::new()),
        })
    }

    fn stop_called(&self) -> bool {
        self.stop_called.load(Ordering::SeqCst)
    }
}

impl SshRemoteSession for MockRemote {
    fn prepare_and_connect(
        &self,
        _host: &HostEntry,
        report: &(dyn Fn(SshConnectionState) + Send + Sync),
    ) -> Result<SshRemoteReady, String> {
        self.prepare_states
            .lock()
            .unwrap()
            .push(SshConnectionState::Connecting);
        report(SshConnectionState::Connecting);
        if let Some(message) = &self.fail {
            return Err(message.clone());
        }
        self.prepare_states
            .lock()
            .unwrap()
            .push(SshConnectionState::PreparingHarness);
        report(SshConnectionState::PreparingHarness);
        Ok(SshRemoteReady {
            install_dir: "/home/deploy/.goble/remote".to_string(),
            harness: "goblin".to_string(),
            pid_file: "/home/deploy/.goble/remote/goble-server.pid".to_string(),
        })
    }

    fn stop_server(&self, _host: &HostEntry, _ready: &SshRemoteReady) -> Result<(), String> {
        self.stop_called.store(true, Ordering::SeqCst);
        Ok(())
    }
}

fn controlpanel() -> HostEntry {
    HostEntry {
        name: "controlpanel".to_string(),
        host: "10.0.0.4".to_string(),
        user: Some("deploy".to_string()),
        port: Some(2222),
        identity: None,
    }
}

fn remote_root(
    app: &AppContext,
    desktop: &Arc<DesktopState>,
    remote: Arc<MockRemote>,
) -> (
    Box<dyn Element>,
    Rc<RefCell<UiState>>,
    tempfile::TempDir,
) {
    let dir = tempfile::tempdir().expect("temp thread-store dir");
    let view = RootView::new(app, desktop, None);
    let state = view.state_rc();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.show_onboarding_tip = false;
        s.right_sidebar_open = false;
        s.crons_open = false;
        s.enter_ssh_window_with_remote(
            controlpanel(),
            "controlpanel".to_string(),
            remote,
            false,
        );
    }
    (Box::new(view), state, dir)
}

fn wait_until(mut condition: impl FnMut() -> bool) -> bool {
    for _ in 0..200 {
        if condition() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    false
}

fn text_origins(commands: &[RenderCommand], wanted: &str) -> Vec<Vector2F> {
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == wanted => Some(*origin),
            _ => None,
        })
        .collect()
}

fn sidebar_text(commands: &[RenderCommand], wanted: &str) -> Option<Vector2F> {
    commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == wanted && origin.x < crate::ui::SIDEBAR_WIDTH =>
            {
                Some(*origin)
            }
            _ => None,
        })
}

/// The workspace selector sits directly above Settings in the remote sidebar
/// and the local sidebar draws no SSH selector or connection state.
#[test]
fn the_remote_sidebar_shows_the_ssh_selector_above_settings_and_local_does_not() {
    let app = AppContext::default();
    let desktop = Arc::new(DesktopState::new(
        goble_core::store::Store::open_in_memory().unwrap(),
        ThreadStore::new(tempfile::tempdir().unwrap().path()).unwrap(),
    ));
    let remote = MockRemote::connected();

    let (mut local_root, local_state, _dir) = app_root_for(&app);
    let local_commands = render_element(&mut local_root, window(), &app);
    assert!(
        sidebar_text(&local_commands, "SSH: controlpanel").is_none(),
        "the local window draws no SSH workspace selector"
    );
    assert!(sidebar_text(&local_commands, "Settings").is_some());
    assert!(local_state.borrow().ssh_window.is_none());

    let (mut root, state, _dir) = remote_root(&app, &desktop, remote);
    assert_eq!(
        state.borrow().ssh_window_state(),
        Some(SshConnectionState::Connected)
    );
    let commands = render_element(&mut root, window(), &app);
    let selector = sidebar_text(&commands, "SSH: controlpanel")
        .expect("remote sidebar draws the SSH selector");
    let settings = sidebar_text(&commands, "Settings").expect("Settings row");
    assert!(
        selector.y < settings.y,
        "SSH selector sits above Settings: selector {selector:?} settings {settings:?}"
    );
    assert!(
        (settings.y - selector.y) < 64.0,
        "SSH selector sits directly above Settings: selector {selector:?} settings {settings:?}"
    );
    assert!(
        sidebar_text(&commands, "Connected").is_some(),
        "the remote window shows its connection state"
    );
    // Terminal glyph and chevron are drawn on the selector row.
    let terminal = commands.iter().any(|command| match command {
        RenderCommand::DrawIcon { name, origin, .. } => {
            name == "terminal-input" && origin.x < crate::ui::SIDEBAR_WIDTH && origin.y > selector.y - 24.0 && origin.y < selector.y + 24.0
        }
        _ => false,
    });
    let chevron = commands.iter().any(|command| match command {
        RenderCommand::DrawIcon { name, origin, .. } => {
            name == "chevron-down" && origin.x < crate::ui::SIDEBAR_WIDTH && origin.y > selector.y - 24.0 && origin.y < selector.y + 24.0
        }
        _ => false,
    });
    assert!(terminal, "the selector has the terminal icon");
    assert!(chevron, "the selector has the chevron");
}

/// Connecting over SSH asks for a NEW window with its own session; the local
/// window stays on This Computer, with no new pane and no navigation.
#[test]
fn connecting_over_ssh_requests_a_second_window_and_leaves_local_untouched() {
    let app = AppContext::default();
    let (mut root, state, dir, desktop) = app_root_for_with_desktop(&app);
    let config = dir.path().join("ssh_config");
    std::fs::write(
        &config,
        "Host controlpanel\n    HostName 10.0.0.4\n    User deploy\n    Port 2222\n",
    )
    .expect("fixture config");
    {
        let mut s = state.borrow_mut();
        s.choose_ssh_config(config.to_string_lossy().to_string());
        s.ssh_target_draft = "controlpanel".to_string();
        s.open_ssh_target();
        s.ssh_target_focused = true;
    }
    let before_spaces = state.borrow().spaces.len();
    let before_pane = state.borrow().active_pane_id;
    let before_conversations = state.borrow().conversations.len();
    let _ = &desktop;

    let commands = render_element(&mut root, window(), &app);
    let connect = text_origins(&commands, "Connect")
        .into_iter()
        .next()
        .expect("the Connect button");
    click(&mut root, &app, connect + vec2f(16.0, 6.0));

    {
        let s = state.borrow();
        assert_eq!(
            s.ssh_window_launch_requests.len(),
            1,
            "the connect flow requests one new SSH window"
        );
        let (host, label) = &s.ssh_window_launch_requests[0];
        assert_eq!(label, "controlpanel");
        assert_eq!(host.host, "10.0.0.4");
        assert_eq!(host.user.as_deref(), Some("deploy"));
        assert_eq!(host.port, Some(2222));
        assert!(
            s.ssh_window.is_none(),
            "the local window itself is not turned into the remote window"
        );
        assert_eq!(
            s.spaces.len(),
            before_spaces,
            "connecting over SSH does not split/open a pane in the local window"
        );
        assert_eq!(
            s.active_pane_id, before_pane,
            "the local active pane is not navigated"
        );
        assert_eq!(
            s.conversations.len(),
            before_conversations,
            "the local sidebar stays as it was"
        );
    }
    // The local frame still has no SSH selector and no remote tint.
    let commands = render_element(&mut root, window(), &app);
    assert!(sidebar_text(&commands, "SSH: controlpanel").is_none());
    assert!(sidebar_text(&commands, "This Computer").is_none());
}

/// The second window has its own state and connection lifecycle; a failure
/// surfaces as a connection-state error instead of pretending connected.
#[test]
fn an_ssh_window_has_its_own_session_and_shows_the_connection_state() {
    let app = AppContext::default();
    let desktop = Arc::new(DesktopState::new(
        goble_core::store::Store::open_in_memory().unwrap(),
        ThreadStore::new(tempfile::tempdir().unwrap().path()).unwrap(),
    ));

    let remote = MockRemote::connected();
    let (mut local_root, local_state, _local_dir) = app_root_for(&app);
    let (mut remote_root_view, remote_state, _remote_dir) = remote_root(&app, &desktop, remote.clone());
    assert_eq!(
        remote_state.borrow().ssh_window_state(),
        Some(SshConnectionState::Connected)
    );
    assert!(local_state.borrow().ssh_window.is_none());
    // Two genuinely distinct UiState values: changing the remote one does not
    // move the local one.
    let local_active = local_state.borrow().active_pane_id;
    remote_state.borrow_mut().active_pane_id = 99;
    assert_eq!(local_state.borrow().active_pane_id, local_active);
    remote_state.borrow_mut().active_pane_id = 1;

    let remote_commands = render_element(&mut remote_root_view, window(), &app);
    assert!(sidebar_text(&remote_commands, "Connected").is_some());
    assert!(sidebar_text(&remote_commands, "SSH: controlpanel").is_some());
    let local_commands = render_element(&mut local_root, window(), &app);
    assert!(sidebar_text(&local_commands, "Connected").is_none());
    assert!(sidebar_text(&local_commands, "SSH: controlpanel").is_none());

    // A failed connection keeps the remote window honest with the error state.
    let failing = MockRemote::failing("ssh: connection refused");
    let (mut failed_root, failed_state, _dir) = remote_root(&app, &desktop, failing);
    {
        let s = failed_state.borrow();
        assert_eq!(
            s.ssh_window_state(),
            Some(SshConnectionState::Failed(
                "ssh: connection refused".to_string()
            ))
        );
    }
    let commands = render_element(&mut failed_root, window(), &app);
    assert!(
        sidebar_text(&commands, "Connection failed: ssh: connection refused").is_some(),
        "the failed state is shown in the remote sidebar"
    );
}

/// The popover shows the connected host with a check, separator, Switch To /
/// This Computer, separator, Stop SSH Server...; Stop stops the server and
/// Switch turns the window into This Computer.
#[test]
fn the_selector_popover_connects_switches_and_stops_the_ssh_server() {
    let app = AppContext::default();
    let desktop = Arc::new(DesktopState::new(
        goble_core::store::Store::open_in_memory().unwrap(),
        ThreadStore::new(tempfile::tempdir().unwrap().path()).unwrap(),
    ));

    // Open the popover through the selector row.
    let remote = MockRemote::connected();
    let (mut root, state, _dir) = remote_root(&app, &desktop, remote.clone());
    let commands = render_element(&mut root, window(), &app);
    let selector = sidebar_text(&commands, "SSH: controlpanel").expect("selector");
    click(&mut root, &app, selector + vec2f(20.0, 6.0));
    assert!(*state.borrow().ssh_selector_menu_open.borrow(), "clicking the selector opens the popover");
    let commands = render_element(&mut root, window(), &app);
    for label in [
        "Connected to controlpanel",
        "Switch To",
        "This Computer",
        "Stop SSH Server...",
    ] {
        assert!(
            text_origins(&commands, label)
                .iter()
                .any(|origin| origin.x < crate::ui::SIDEBAR_WIDTH + 200.0),
            "the selector popover draws {label:?}: {:?}",
            drawn_texts(&commands)
        );
    }
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if name == "check"
        )),
        "the connected row carries its check"
    );

    // Stop SSH Server... stops the remote server and closes the popover.
    let stop = text_origins(&commands, "Stop SSH Server...")
        .into_iter()
        .next()
        .expect("Stop row");
    click(&mut root, &app, stop + vec2f(24.0, 6.0));
    assert!(!*state.borrow().ssh_selector_menu_open.borrow());
    assert!(
        wait_until(|| remote.stop_called()),
        "Stop SSH Server calls the remote stop"
    );
    assert!(
        wait_until(|| state.borrow().ssh_window_state() == Some(SshConnectionState::Stopped)),
        "the window reports the stopped state: {:?}",
        state.borrow().ssh_window_state()
    );

    // Switch To This Computer turns a connected remote window back local and
    // stops the remote server as it leaves. A fresh AppContext starts with no
    // menu registered from the Stop scenario above.
    let app2 = AppContext::default();
    let remote2 = MockRemote::connected();
    let (mut root, state, _dir) = remote_root(&app2, &desktop, remote2.clone());
    let commands = render_element(&mut root, window(), &app2);
    let selector = sidebar_text(&commands, "SSH: controlpanel").expect("selector");
    click(&mut root, &app2, selector + vec2f(20.0, 6.0));
    assert!(*state.borrow().ssh_selector_menu_open.borrow());
    let commands = render_element(&mut root, window(), &app2);
    let this_computer = text_origins(&commands, "This Computer")
        .into_iter()
        .find(|origin| origin.x < 200.0)
        .expect("This Computer row in the sidebar popover");
    click(&mut root, &app2, this_computer + vec2f(24.0, 6.0));
    assert!(
        state.borrow().ssh_window.is_none(),
        "This Computer switches the window back to local"
    );
    assert!(!*state.borrow().ssh_selector_menu_open.borrow());
    assert!(wait_until(|| remote2.stop_called()));
    let commands = render_element(&mut root, window(), &app2);
    assert!(sidebar_text(&commands, "SSH: controlpanel").is_none());
    assert!(sidebar_text(&commands, "Connected").is_none());
}

/// The remote window tints only sidebar/topbar chrome; content surfaces match
/// the local window in both dark and light themes.
#[test]
fn the_remote_tint_is_chrome_only_and_readable_dark_and_light() {
    for theme in [
        goble_ui::theme::Theme::dark(),
        goble_ui::theme::Theme::light(),
    ] {
        let mut app = AppContext::default();
        app.theme = theme.clone();
        let desktop = Arc::new(DesktopState::new(
            goble_core::store::Store::open_in_memory().unwrap(),
            ThreadStore::new(tempfile::tempdir().unwrap().path()).unwrap(),
        ));
        let (mut local_root, _local_state, _dir) = app_root_for(&app);
        let remote = MockRemote::connected();
        let (mut remote_root_view, _remote_state, _rdir) = remote_root(&app, &desktop, remote);

        let local_commands = render_element(&mut local_root, window(), &app);
        let remote_commands = render_element(&mut remote_root_view, window(), &app);
        let local_surface = theme.color(ColorToken::Surface);
        let remote_surface = remote_tint::remote_chrome_surface(&theme);
        assert_ne!(local_surface, remote_surface);
        assert_eq!(
            remote_surface,
            theme.color(ColorToken::Surface).mix(&theme.live_accent(), 0.12),
            "the tint is derived from theme tokens"
        );

        let sidebar_fill = |commands: &[RenderCommand], color: goble_ui::ColorU| {
            commands.iter().any(|command| match command {
                RenderCommand::FillRect { rect, color: c, .. } => {
                    *c == color
                        && rect.min_x() == 0.0
                        && rect.max_x() >= crate::ui::SIDEBAR_WIDTH - 1.0
                        && rect.max_y() >= window().y - 0.5
                }
                _ => false,
            })
        };
        let topbar_fill = |commands: &[RenderCommand], color: goble_ui::ColorU| {
            commands.iter().any(|command| match command {
                RenderCommand::FillRect { rect, color: c, .. } => {
                    *c == color
                        && rect.min_x() == 0.0
                        && rect.width() >= window().x - 1.0
                        && rect.height() >= crate::ui::chrome::CHROME_HEIGHT - 1.0
                }
                _ => false,
            })
        };
        assert!(
            sidebar_fill(&local_commands, local_surface),
            "local sidebar uses the plain Surface token in {}",
            theme.name
        );
        assert!(
            !sidebar_fill(&remote_commands, local_surface),
            "remote sidebar is tinted in {}",
            theme.name
        );
        assert!(
            sidebar_fill(&remote_commands, remote_surface),
            "remote sidebar uses the remote chrome tint in {}",
            theme.name
        );
        assert!(
            topbar_fill(&local_commands, local_surface),
            "local topbar uses the plain Surface token in {}",
            theme.name
        );
        assert!(
            topbar_fill(&remote_commands, remote_surface),
            "remote topbar uses the remote chrome tint in {}",
            theme.name
        );

        // The content sheet (theme.secondary) paints the same colour in both.
        let sheet_fill = |commands: &[RenderCommand]| {
            commands.iter().any(|command| match command {
                RenderCommand::FillRect { rect, color, corner_radius } => {
                    *color == theme.color(ColorToken::ContentBg)
                        || *color == theme.secondary.unwrap_or(local_surface)
                            && *corner_radius >= crate::ui::shell::WORKSPACE_RADIUS - 0.01
                            && rect.min_x() <= crate::ui::SIDEBAR_WIDTH + 1.0
                            && rect.width() > window().x * 0.5
                }
                _ => false,
            })
        };
        assert!(sheet_fill(&local_commands), "local content sheet in {}", theme.name);
        assert!(sheet_fill(&remote_commands), "remote content sheet in {}", theme.name);
        let text = theme.color(ColorToken::Text);
        assert!(
            remote_surface.contrast_ratio(&text) >= 4.5,
            "remote chrome text stays readable in {}",
            theme.name
        );
    }
}
