//! Remote SSH window: connect opens a separate window/session, the sidebar
//! workspace selector and popover, Switch To This Computer, Stop SSH Server,
//! and the remote-only sidebar/topbar chrome tint in dark and light.

use super::helpers::*;
use super::*;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use goble_core::hosts::HostEntry;
use goble_ui::elements::LayoutContext;
use goble_ui::geometry::vec2f;
use goble_ui::theme::Theme;

use crate::root_view::RootView;
use crate::ssh_remote::{SshConnectionState, SshRemoteReady, SshRemoteSession};
use crate::ui::remote_tint;

/// A remote transport fixture: remembers the stop call and answers prepare
/// immediately so a window can be rendered in its final state.
struct MockRemote {
    fail: Option<String>,
    /// When true the first attempt fails and later attempts connect (Retry).
    fail_first_only: bool,
    attempts: AtomicUsize,
    stop_called: AtomicBool,
    prepare_states: Mutex<Vec<SshConnectionState>>,
}

impl MockRemote {
    fn connected() -> Arc<Self> {
        Arc::new(Self {
            fail: None,
            fail_first_only: false,
            attempts: AtomicUsize::new(0),
            stop_called: AtomicBool::new(false),
            prepare_states: Mutex::new(Vec::new()),
        })
    }

    fn failing(message: &str) -> Arc<Self> {
        Arc::new(Self {
            fail: Some(message.to_string()),
            fail_first_only: false,
            attempts: AtomicUsize::new(0),
            stop_called: AtomicBool::new(false),
            prepare_states: Mutex::new(Vec::new()),
        })
    }

    fn failing_once(message: &str) -> Arc<Self> {
        Arc::new(Self {
            fail: Some(message.to_string()),
            fail_first_only: true,
            attempts: AtomicUsize::new(0),
            stop_called: AtomicBool::new(false),
            prepare_states: Mutex::new(Vec::new()),
        })
    }

    fn stop_called(&self) -> bool {
        self.stop_called.load(Ordering::SeqCst)
    }

    fn attempts(&self) -> usize {
        self.attempts.load(Ordering::SeqCst)
    }
}

impl SshRemoteSession for MockRemote {
    fn prepare_and_connect(
        &self,
        _host: &HostEntry,
        report: &(dyn Fn(SshConnectionState) + Send + Sync),
    ) -> Result<SshRemoteReady, String> {
        let attempt = self.attempts.fetch_add(1, Ordering::SeqCst);
        self.prepare_states
            .lock()
            .unwrap()
            .push(SshConnectionState::Connecting);
        report(SshConnectionState::Connecting);
        if let Some(message) = &self.fail {
            if !self.fail_first_only || attempt == 0 {
                return Err(message.clone());
            }
        }
        self.prepare_states
            .lock()
            .unwrap()
            .push(SshConnectionState::InstallingGoble);
        report(SshConnectionState::InstallingGoble);
        self.prepare_states
            .lock()
            .unwrap()
            .push(SshConnectionState::StartingServer);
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
        self.stop_called.store(true, Ordering::SeqCst);
        Ok(())
    }
}

/// A transport fixture that can hold its first connection "in flight" until
/// cancelled, so close/quit/retry tests exercise worker cancellation and the
/// cleanup stop call deterministically.
struct ControlledRemote {
    state: Mutex<ControlledState>,
    signal: Condvar,
    block_first: bool,
    attempts: AtomicUsize,
    stop_calls: AtomicUsize,
    cancel_calls: AtomicUsize,
}

struct ControlledState {
    cancelled: bool,
    released: bool,
}

impl ControlledRemote {
    fn new(block_first: bool) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(ControlledState {
                cancelled: false,
                released: false,
            }),
            signal: Condvar::new(),
            block_first,
            attempts: AtomicUsize::new(0),
            stop_calls: AtomicUsize::new(0),
            cancel_calls: AtomicUsize::new(0),
        })
    }

    fn attempts(&self) -> usize {
        self.attempts.load(Ordering::SeqCst)
    }

    fn stop_calls(&self) -> usize {
        self.stop_calls.load(Ordering::SeqCst)
    }

    fn cancel_calls(&self) -> usize {
        self.cancel_calls.load(Ordering::SeqCst)
    }

}

impl SshRemoteSession for ControlledRemote {
    fn prepare_and_connect(
        &self,
        _host: &HostEntry,
        report: &(dyn Fn(SshConnectionState) + Send + Sync),
    ) -> Result<SshRemoteReady, String> {
        let attempt = self.attempts.fetch_add(1, Ordering::SeqCst);
        report(SshConnectionState::Connecting);
        if self.block_first && attempt == 0 {
            let mut state = self.state.lock().unwrap();
            while !state.released && !state.cancelled {
                state = self.signal.wait(state).unwrap();
            }
            report(SshConnectionState::StartingServer);
            return Ok(SshRemoteReady {
                install_dir: "/home/deploy/.goble/remote".to_string(),
                harness: "goblin".to_string(),
                pid_file: "/home/deploy/.goble/remote/goble-server.pid".to_string(),
                runtime_source: "local".to_string(),
                runtime_reason: "test-controlled connection".to_string(),
                tunnel_local_addr: Some("127.0.0.1:45678".to_string()),
            });
        }
        report(SshConnectionState::InstallingGoble);
        report(SshConnectionState::StartingServer);
        Ok(SshRemoteReady {
            install_dir: "/home/deploy/.goble/remote".to_string(),
            harness: "goblin".to_string(),
            pid_file: "/home/deploy/.goble/remote/goble-server.pid".to_string(),
            runtime_source: "local".to_string(),
            runtime_reason: "test-controlled connection".to_string(),
            tunnel_local_addr: Some("127.0.0.1:45678".to_string()),
        })
    }

    fn stop_server(&self, _host: &HostEntry, _ready: &SshRemoteReady) -> Result<(), String> {
        self.stop_calls.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn cancel(&self) {
        self.cancel_calls.fetch_add(1, Ordering::SeqCst);
        let mut state = self.state.lock().unwrap();
        state.cancelled = true;
        self.signal.notify_all();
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

fn remote_spawn_root(
    app: &AppContext,
    desktop: &Arc<DesktopState>,
    remote: Arc<dyn SshRemoteSession>,
) -> (Box<dyn Element>, Rc<RefCell<UiState>>, tempfile::TempDir) {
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
            true,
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
        sidebar_text(&commands, "Connection failed").is_some(),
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
    assert!(
        wait_until(|| state.borrow().ssh_window_should_close()),
        "Stop SSH Server closes the remote window once the server stopped"
    );
    // Rendering the remote frame asks the platform window to close (the local
    // window is a separate RootView/AppContext and is not asked to close).
    let _ = render_element(&mut root, window(), &app);
    assert!(
        app.window_control.close_requested(),
        "the remote window received a close request"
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
        #[cfg(not(target_os = "macos"))]
        let titlebar_fill = |commands: &[RenderCommand], color: goble_ui::ColorU| {
            commands.iter().any(|command| match command {
                RenderCommand::FillRect { rect, color: c, .. } => {
                    *c == color
                        && rect.min_x() <= 0.01
                        && rect.width() >= window().x - 1.0
                        && rect.min_y() <= 0.01
                        && (rect.height() - crate::ui::chrome::TITLE_BAR_HEIGHT).abs() < 0.51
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
        #[cfg(not(target_os = "macos"))]
        {
            assert!(
                titlebar_fill(&local_commands, local_surface),
                "local title bar uses the plain Surface token in {}",
                theme.name
            );
            assert!(
                !titlebar_fill(&remote_commands, local_surface),
                "remote title bar is tinted in {}",
                theme.name
            );
            assert!(
                titlebar_fill(&remote_commands, remote_surface),
                "remote title bar uses the remote chrome tint in {}",
                theme.name
            );
        }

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

/// During connect/progress the remote window shows a simple notice
/// (`Connecting to <host>`) and NO step/progress checklist card; the sidebar
/// reflects only the connection notice until connected. Connected replaces the
/// notice with the workspace and reads Connected, dark and light.
#[test]
fn ssh_connect_phases_show_simple_notice_without_progress_card_dark_and_light() {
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
        let remote = MockRemote::connected();
        let (mut root, state, _dir) = remote_root(&app, &desktop, remote);
        // Connected draws the workspace, not the connect notice.
        let connected_commands = render_element(&mut root, window(), &app);
        assert!(sidebar_text(&connected_commands, "Connected").is_some());
        assert!(
            text_origins(&connected_commands, "Connecting to controlpanel").is_empty(),
            "connected window shows the workspace in {}",
            theme.name
        );

        for state_value in [
            SshConnectionState::Connecting,
            SshConnectionState::InstallingGoble,
            SshConnectionState::StartingServer,
        ] {
            state
                .borrow()
                .ssh_window
                .as_ref()
                .expect("session")
                .set_state(state_value.clone());
            let commands = render_element(&mut root, window(), &app);
            assert!(
                sidebar_text(&commands, "Connecting to controlpanel…").is_some(),
                "sidebar shows the simple connecting notice in {}",
                theme.name
            );
            let notice_origins = text_origins(&commands, "Connecting to controlpanel");
            assert!(
                notice_origins
                    .iter()
                    .any(|origin| origin.x >= crate::ui::SIDEBAR_WIDTH),
                "connect surface shows `Connecting to controlpanel` in {}: {:?}",
                theme.name,
                drawn_texts(&commands)
            );
            let texts = drawn_texts(&commands);
            for gone in [
                "Installing Goble to remote host",
                "Installing Goble to remote host…",
                "Starting Goble server on remote...",
                "Starting Goble server on remote…",
                "Preparing SSH connection",
            ] {
                assert!(
                    !texts.iter().any(|text| text == gone),
                    "remote window has no step/progress line {gone:?} in {}: {texts:?}",
                    theme.name
                );
            }
            // No progress checklist card: SurfaceRaised bordered card with
            // status-running/check step glyphs must not be painted in the main
            // pane during progress.
            let step_icons = commands.iter().filter(|command| match command {
                RenderCommand::DrawIcon { name, origin, .. } => {
                    origin.x >= crate::ui::SIDEBAR_WIDTH
                        && matches!(name.as_str(), "status-running" | "check")
                }
                _ => false,
            }).count();
            assert_eq!(
                step_icons, 0,
                "no checklist/step progress icons in the remote window in {}",
                theme.name
            );
        }
    }
}

/// LY/LZ: connecting over SSH never injects a project into the local sidebar;
/// remote Projects come only from the remote window's own isolated store
/// (empty or ordinary folders), and local/remote never list each other's
/// projects, dark and light.
#[test]
fn ssh_projects_are_isolated_between_local_and_remote_windows_dark_and_light() {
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
        // Local window starts with one local project (`local-app`).
        let local_view = RootView::new(&app, &desktop, None);
        let local_state = local_view.state_rc();
        {
            let mut s = local_state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.show_onboarding_tip = false;
            s.right_sidebar_open = false;
            s.crons_open = false;
            s.sidebar_visible = true;
            s.sidebar_width = crate::ui::SIDEBAR_WIDTH;
            s.add_workspace("/Users/me/local-app", Some(&desktop));
        }
        assert_eq!(local_state.borrow().sidebar_workspaces.len(), 1);
        let mut local_root: Box<dyn Element> = Box::new(local_view);
        let before_commands = render_element(&mut local_root, window(), &app);
        let before_local_texts: Vec<String> = before_commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if origin.x < crate::ui::SIDEBAR_WIDTH =>
                {
                    Some(text.clone())
                }
                _ => None,
            })
            .collect();
        assert!(before_local_texts.iter().any(|text| text == "local-app"));

        // Connect to an SSH host from the local window's Open SSH Host overlay.
        let config = tempfile::tempdir().unwrap();
        let config_path = config.path().join("ssh_config");
        std::fs::write(
            &config_path,
            "Host controlpanel\n    HostName 10.0.0.4\n    User deploy\n    Port 2222\n",
        )
        .unwrap();
        {
            let mut s = local_state.borrow_mut();
            s.choose_ssh_config(config_path.to_string_lossy().to_string());
            s.ssh_target_draft = "controlpanel".to_string();
            s.open_ssh_target();
        }
        let commands = render_element(&mut local_root, window(), &app);
        let connect = text_origins(&commands, "Connect")
            .into_iter()
            .next()
            .expect("Connect button");
        click(&mut local_root, &app, connect + vec2f(16.0, 6.0));

        // Local Projects stayed exactly as they were: only local-app.
        {
            let s = local_state.borrow();
            assert_eq!(s.sidebar_workspaces.len(), 1, "local Projects unchanged");
            assert_eq!(s.sidebar_workspaces[0].folder(), "local-app");
            assert_eq!(s.sidebar_workspaces[0].target, "local");
            assert_eq!(s.ssh_window_launch_requests.len(), 1);
            assert!(
                s.ssh_connect_progress.is_some(),
                "the overlay shows the connect status line"
            );
        }
        let after_commands = render_element(&mut local_root, window(), &app);
        let after_local_projects: Vec<String> = after_commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if origin.x < crate::ui::SIDEBAR_WIDTH
                        && origin.y > crate::ui::shell::TOPBAR_HEIGHT =>
                {
                    Some(text.clone())
                }
                _ => None,
            })
            .collect();
        assert!(after_local_projects.iter().any(|text| text == "local-app"));
        assert!(
            !after_local_projects.iter().any(|text| text == "controlpanel"),
            "SSH connection adds no project row to LOCAL Projects: {after_local_projects:?}"
        );

        // Remote window with no remote projects: Projects is empty (no
        // synthetic controlpanel row, no local project).
        let remote = MockRemote::connected();
        let (mut remote_root_view, remote_state, _rdir) =
            remote_root(&app, &desktop, remote);
        assert!(remote_state.borrow().sidebar_workspaces.is_empty());
        let remote_commands = render_element(&mut remote_root_view, window(), &app);
        let remote_texts: Vec<String> = remote_commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if origin.x < crate::ui::SIDEBAR_WIDTH
                        && origin.y > crate::ui::shell::TOPBAR_HEIGHT =>
                {
                    Some(text.clone())
                }
                _ => None,
            })
            .collect();
        assert!(remote_texts.iter().any(|text| text == "Projects"));
        assert!(!remote_texts.iter().any(|text| text == "controlpanel"));
        assert!(!remote_texts.iter().any(|text| text == "local-app"));

        // A project created/used in the remote window is an ordinary folder row
        // in remote Projects, never in the local window.
        {
            let mut s = remote_state.borrow_mut();
            let added = s
                .add_workspace("/srv/apps/atlas", Some(&desktop))
                .expect("remote project added");
            assert_eq!(added.folder(), "atlas");
            assert_eq!(added.target, "local", "ordinary folder, not an SSH special entry");
            assert!(!added.is_remote());
        }
        let remote_commands = render_element(&mut remote_root_view, window(), &app);
        let atlas_origin = sidebar_text(&remote_commands, "atlas")
            .expect("remote Projects lists the remote project as an ordinary folder");
        assert!(
            remote_commands.iter().any(|command| match command {
                RenderCommand::DrawIcon { name, origin, .. } => {
                    origin.x < crate::ui::SIDEBAR_WIDTH
                        && (origin.y - atlas_origin.y).abs() < 28.0
                        && matches!(name.as_str(), "folder-open" | "folder-close")
                }
                _ => false,
            }),
            "the remote project row uses the ordinary folder icon in {}: {:?}",
            theme.name,
            drawn_texts(&remote_commands)
        );
        // A conversation in the remote project nests under the ordinary
        // folder row exactly like a local project conversation.
        remote_state.borrow_mut().conversations.push(
            goble_ui::elements::ConversationEntry::new(
                "remote-chat",
                "Remote atlas chat",
                "Working on the remote host",
                "10:42",
            )
            .with_folder("atlas")
            .with_has_agent_reply(true),
        );
        let remote_commands = render_element(&mut remote_root_view, window(), &app);
        let nested = sidebar_text(&remote_commands, "Remote atlas chat")
            .expect("remote conversation listed under the remote project");
        assert!(
            nested.y > atlas_origin.y,
            "remote conversation nests under its project folder in {}: atlas={atlas_origin:?} nested={nested:?}",
            theme.name
        );
        assert!(!sidebar_commands_contain(&remote_commands, "local-app"));
        // Local window still lists only local-app.
        local_state.borrow_mut().refresh_from_desktop(&desktop);
        let local_state_ws = local_state.borrow().sidebar_workspaces.clone();
        assert_eq!(local_state_ws.len(), 1);
        assert_eq!(local_state_ws[0].folder(), "local-app");
        let local_commands = render_element(&mut local_root, window(), &app);
        assert!(sidebar_text(&local_commands, "local-app").is_some());
        assert!(!sidebar_commands_contain(&local_commands, "atlas"));

        // A fresh remote window for the same host reloads only its own remote
        // project (persisted in the remote scope), never local-app.
        let fresh_view = RootView::new(&app, &desktop, None);
        let fresh_state = fresh_view.state_rc();
        {
            let mut s = fresh_state.borrow_mut();
            s.enter_ssh_window_with_remote(
                controlpanel(),
                "controlpanel".to_string(),
                MockRemote::connected(),
                false,
            );
            s.refresh_workspaces(&desktop);
        }
        let fresh_folders: Vec<String> = fresh_state
            .borrow()
            .sidebar_workspaces
            .iter()
            .map(|workspace| workspace.folder())
            .collect();
        assert_eq!(
            fresh_folders,
            vec!["atlas"],
            "remote window reloads only its own remote Projects in {}",
            theme.name
        );
    }
}

fn sidebar_commands_contain(commands: &[RenderCommand], wanted: &str) -> bool {
    commands.iter().any(|command| match command {
        RenderCommand::DrawText { text, origin, .. } => {
            text == wanted && origin.x < crate::ui::SIDEBAR_WIDTH
        }
        _ => false,
    })
}

/// A remote SSH window is ONE pane: the connect surface fills the single
/// workspace sheet (no split, no second empty pane), connecting from a split
/// local layout resets to one Chat pane, and the connected workspace and local
/// window stay single-pane too — dark and light.
#[test]
fn ssh_window_layout_is_one_pane_without_split_dark_and_light() {
    fn assert_one_chat_pane(state: &UiState, label: &str) {
        assert_eq!(
            state.spaces.len(),
            1,
            "{label}: the window has one space, not a second split space"
        );
        match &state.spaces[0].root {
            Pane::Leaf { id, kind } => {
                assert_eq!(*id, 1, "{label}: the single pane keeps id 1");
                assert!(matches!(kind, PaneKind::Chat), "{label}: one Chat pane");
            }
            Pane::Split { .. } => panic!("{label}: the window must not be split"),
        }
        let mut leaves = Vec::new();
        state.spaces[0].root.leaves(&mut leaves);
        assert_eq!(leaves.len(), 1, "{label}: the tree has exactly one leaf");
        assert_eq!(state.active_pane_id, 1, "{label}: active pane is the single pane");
        assert!(state.pane_sessions.contains_key(&1), "{label}: pane 1 session");
        assert!(!state.right_sidebar_open, "{label}: no side panel split");
        assert!(!state.side_panel_maximized, "{label}: side panel not maximized");
        assert!(state.maximized_pane.is_none(), "{label}: no stale maximized pane");
    }

    fn assert_single_sheet(
        commands: &[RenderCommand],
        app: &AppContext,
        theme: &Theme,
        label: &str,
    ) -> RectF {
        let sheet = workspace_sheet(commands, app, window());
        let available = window().y - sheet_top() - 2.0 * shell::WORKSPACE_MARGIN;
        assert!(
            sheet.height() > available * 0.85,
            "{label}: the single workspace sheet spans the body, got {sheet:?} in {}",
            theme.name
        );
        let content = theme
            .secondary
            .unwrap_or_else(|| theme.color(ColorToken::Surface));
        let sheets: Vec<RectF> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    color,
                    corner_radius,
                } if *color == content
                    && (*corner_radius - shell::WORKSPACE_RADIUS).abs() < 0.01
                    && rect.width() > window().x * 0.4
                    && rect.height() > 40.0 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            sheets.len(),
            1,
            "{label}: exactly one workspace sheet / no second pane card in {}: {sheets:?}",
            theme.name
        );
        sheet
    }

    fn composer_placeholders(commands: &[RenderCommand]) -> usize {
        commands
            .iter()
            .filter(|command| {
                matches!(command, RenderCommand::DrawText { text, .. } if text == "Ask anything...")
            })
            .count()
    }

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

        // The local window remains a single pane and a single full-height sheet.
        let (mut local_root, local_state, _local_dir) = app_root_for(&app);
        assert_one_chat_pane(&local_state.borrow(), "local");
        let local_commands = render_element(&mut local_root, window(), &app);
        assert_single_sheet(&local_commands, &app, &theme, "local");

        // A remote window resets even a split local layout to ONE Chat pane
        // before its connect surface or connected workspace is drawn.
        let remote = MockRemote::connected();
        let view = RootView::new(&app, &desktop, None);
        let state = view.state_rc();
        install_vertical_split(&state, 0.5);
        {
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.show_onboarding_tip = false;
            s.crons_open = false;
            s.enter_ssh_window_with_remote(
                controlpanel(),
                "controlpanel".to_string(),
                remote,
                false,
            );
        }
        assert_one_chat_pane(&state.borrow(), "remote connected");
        let remote_pane_ids: Vec<u64> = state
            .borrow()
            .pane_sessions
            .keys()
            .copied()
            .filter(|id| *id != crate::state::SIDE_AGENT_PANE_ID)
            .collect();
        assert_eq!(
            remote_pane_ids,
            vec![1],
            "resetting to the remote window drops the split's pane sessions"
        );
        let mut remote_root: Box<dyn Element> = Box::new(view);
        let commands = render_element(&mut remote_root, window(), &app);
        assert_single_sheet(&commands, &app, &theme, "remote connected");
        assert_eq!(
            composer_placeholders(&commands),
            1,
            "connected remote window shows one normal agent composer in {}",
            theme.name
        );
        assert!(sidebar_text(&commands, "SSH: controlpanel").is_some());
        assert!(sidebar_text(&commands, "Connected").is_some());
        let remote_surface = remote_tint::remote_chrome_surface(&theme);
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { rect, color, .. }
                    if *color == remote_surface
                        && rect.min_x() == 0.0
                        && rect.max_x() >= crate::ui::SIDEBAR_WIDTH - 1.0
                        && rect.max_y() >= window().y - 0.5
            )),
            "the remote sidebar keeps its chrome tint during connect in {}",
            theme.name
        );

        for state_value in [
            SshConnectionState::Connecting,
            SshConnectionState::InstallingGoble,
            SshConnectionState::StartingServer,
        ] {
            state
                .borrow()
                .ssh_window
                .as_ref()
                .expect("session")
                .set_state(state_value);
            let commands = render_element(&mut remote_root, window(), &app);
            assert_one_chat_pane(&state.borrow(), "remote connecting");
            assert_single_sheet(&commands, &app, &theme, "remote connecting");
            assert_eq!(
                composer_placeholders(&commands),
                0,
                "no empty agent pane is drawn behind the connect surface in {}",
                theme.name
            );
            assert!(sidebar_text(&commands, "SSH: controlpanel").is_some());
        }

        state
            .borrow()
            .ssh_window
            .as_ref()
            .expect("session")
            .set_state(SshConnectionState::Failed(
                "ssh: connection refused".to_string(),
            ));
        let commands = render_element(&mut remote_root, window(), &app);
        assert_one_chat_pane(&state.borrow(), "remote error");
        assert_single_sheet(&commands, &app, &theme, "remote error");
        assert_eq!(
            composer_placeholders(&commands),
            0,
            "the error state owns the single pane; no empty pane below in {}",
            theme.name
        );
        assert!(sidebar_text(&commands, "SSH: controlpanel").is_some());
    }
}

/// The failed state shows the error and a clear Retry button; clicking Retry
/// starts a fresh connection attempt in the same remote window and finishes
/// the sequence.
#[test]
fn ssh_error_state_offers_retry_and_retry_reconnects() {
    let mut app = AppContext::default();
    app.theme = goble_ui::theme::Theme::dark();
    let desktop = Arc::new(DesktopState::new(
        goble_core::store::Store::open_in_memory().unwrap(),
        ThreadStore::new(tempfile::tempdir().unwrap().path()).unwrap(),
    ));
    let remote = MockRemote::failing_once("ssh: connection refused");
    let (mut root, state, _dir) = remote_root(&app, &desktop, remote.clone());
    assert_eq!(
        state.borrow().ssh_window_state(),
        Some(SshConnectionState::Failed("ssh: connection refused".to_string()))
    );
    assert_eq!(remote.attempts(), 1);
    let commands = render_element(&mut root, window(), &app);
    assert!(
        sidebar_text(&commands, "Connection failed").is_some(),
        "sidebar shows the failure"
    );
    assert!(
        !text_origins(&commands, "Couldn't connect to controlpanel").is_empty(),
        "the surface names the failed host: {:?}",
        drawn_texts(&commands)
    );
    assert!(
        !text_origins(&commands, "Connection failed").is_empty(),
        "the error card titles the failure"
    );
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, color, .. }
                if text.contains("ssh: connection refused") && *color == app.theme.color(ColorToken::Error)
        )),
        "the error message uses the error token"
    );
    let retry = text_origins(&commands, "Retry")
        .into_iter()
        .next()
        .expect("Retry button label");
    click(&mut root, &app, retry + vec2f(8.0, 8.0));
    assert_eq!(
        state.borrow().ssh_window_state(),
        Some(SshConnectionState::Connected),
        "Retry started a fresh attempt that connected"
    );
    assert_eq!(remote.attempts(), 2);
    let commands = render_element(&mut root, window(), &app);
    assert!(sidebar_text(&commands, "Connected").is_some());
    assert!(text_origins(&commands, "Retry").is_empty());
    assert!(text_origins(&commands, "Couldn't connect to controlpanel").is_empty());
}

/// Stop SSH Server... closes the remote window (and asks its window control to
/// close) while the local window stays open with its own state; asking the
/// local window to reconnect opens a fresh remote connection/window.
#[test]
fn stop_ssh_server_closes_remote_window_but_leaves_local_window_open() {
    let local_app = AppContext::default();
    let remote_app = AppContext::default();
    let desktop = Arc::new(DesktopState::new(
        goble_core::store::Store::open_in_memory().unwrap(),
        ThreadStore::new(tempfile::tempdir().unwrap().path()).unwrap(),
    ));
    let (mut local_root, local_state, _local_dir) = app_root_for(&local_app);
    let remote = MockRemote::connected();
    let (mut remote_root_view, remote_state, _remote_dir) =
        remote_root(&remote_app, &desktop, remote.clone());

    remote_state.borrow_mut().stop_ssh_server();
    assert!(
        wait_until(|| remote.stop_called()),
        "Stop SSH Server stops the remote Goble server"
    );
    assert!(
        wait_until(|| remote_state.borrow().ssh_window_state() == Some(SshConnectionState::Stopped)),
        "remote server stopped"
    );
    let _ = render_element(&mut remote_root_view, window(), &remote_app);
    assert!(
        remote_app.window_control.close_requested(),
        "the remote window closes"
    );

    // The local window is untouched and stays open.
    let local_commands = render_element(&mut local_root, window(), &local_app);
    assert!(!local_app.window_control.close_requested(), "local window stays open");
    assert!(local_state.borrow().ssh_window.is_none());
    assert!(sidebar_text(&local_commands, "SSH: controlpanel").is_none());

    // Reconnecting from the local window requests a fresh remote window/session.
    let before = local_state.borrow().ssh_window_launch_requests.len();
    local_state
        .borrow_mut()
        .request_ssh_window(controlpanel(), "controlpanel".to_string())
        .expect("launch requested");
    assert_eq!(
        local_state.borrow().ssh_window_launch_requests.len(),
        before + 1,
        "reconnect launches a fresh SSH window"
    );
    let fresh_remote = MockRemote::connected();
    let fresh_app = AppContext::default();
    let (mut fresh_root, fresh_state, _fresh_dir) =
        remote_root(&fresh_app, &desktop, fresh_remote.clone());
    assert_eq!(
        fresh_state.borrow().ssh_window_state(),
        Some(SshConnectionState::Connected),
        "the fresh window connects over a new connection"
    );
    assert_eq!(fresh_remote.attempts(), 1);
    assert!(!fresh_app.window_control.close_requested());
    let fresh_commands = render_element(&mut fresh_root, window(), &fresh_app);
    assert!(sidebar_text(&fresh_commands, "Connected").is_some());
}

/// Closing the SSH window (or quitting the app) runs the same safe remote stop
/// as Stop SSH Server: the remote server is stopped, the window state reports
/// Stopped, and the local window is untouched.
#[test]
fn closing_or_quitting_an_ssh_window_stops_the_remote_server() {
    let app = AppContext::default();
    let desktop = Arc::new(DesktopState::new(
        goble_core::store::Store::open_in_memory().unwrap(),
        ThreadStore::new(tempfile::tempdir().unwrap().path()).unwrap(),
    ));
    let (mut local_root, local_state, _local_dir) = app_root_for(&app);
    let remote = MockRemote::connected();
    let (root, state, _dir) = remote_root(&app, &desktop, remote.clone());
    assert_eq!(
        state.borrow().ssh_window_state(),
        Some(SshConnectionState::Connected)
    );
    assert!(!remote.stop_called(), "connected server runs before close");

    // main calls this after the event loop exits on window close or app quit.
    state.borrow().shutdown_ssh_window();
    assert!(
        remote.stop_called(),
        "closing/quitting stops the remote Goble server synchronously"
    );
    assert_eq!(
        state.borrow().ssh_window_state(),
        Some(SshConnectionState::Stopped)
    );
    assert!(
        state.borrow().ssh_window_should_close(),
        "the remote window is marked for close"
    );
    // Local window stays exactly local and open.
    let local_commands = render_element(&mut local_root, window(), &app);
    assert!(local_state.borrow().ssh_window.is_none());
    assert!(sidebar_text(&local_commands, "SSH: controlpanel").is_none());
}

/// Quitting while an SSH connection is still in flight cancels the worker,
/// aborts its child work, and stops any server the worker had prepared before
/// exiting (no hang, no leaked remote server).
#[test]
fn quitting_with_an_in_flight_ssh_connection_cancels_and_stops_the_server() {
    let app = AppContext::default();
    let desktop = Arc::new(DesktopState::new(
        goble_core::store::Store::open_in_memory().unwrap(),
        ThreadStore::new(tempfile::tempdir().unwrap().path()).unwrap(),
    ));
    let remote = ControlledRemote::new(true);
    let (_root, state, _dir) = remote_spawn_root(&app, &desktop, remote.clone());
    assert!(
        wait_until(|| remote.attempts() >= 1),
        "the in-flight connection worker started"
    );
    assert_eq!(
        state.borrow().ssh_window_state(),
        Some(SshConnectionState::Connecting)
    );

    let started = std::time::Instant::now();
    state.borrow().shutdown_ssh_window();
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "shutdown joined the cancelled worker promptly: {:?}",
        started.elapsed()
    );
    assert!(
        remote.cancel_calls() >= 1,
        "the in-flight worker/child was cancelled"
    );
    assert!(
        remote.stop_calls() >= 1,
        "the server prepared by the cancelled worker was stopped"
    );
    assert_eq!(
        state.borrow().ssh_window_state(),
        Some(SshConnectionState::Stopped)
    );
}

/// Retrying a connection aborts the previous in-flight worker, stops any
/// server it prepared, and only then connects again without letting the stale
/// worker publish over the new attempt.
#[test]
fn retry_aborts_the_previous_in_flight_worker_and_stops_its_server() {
    let app = AppContext::default();
    let desktop = Arc::new(DesktopState::new(
        goble_core::store::Store::open_in_memory().unwrap(),
        ThreadStore::new(tempfile::tempdir().unwrap().path()).unwrap(),
    ));
    let remote = ControlledRemote::new(true);
    let (_root, state, _dir) = remote_spawn_root(&app, &desktop, remote.clone());
    assert!(wait_until(|| remote.attempts() == 1));
    assert_eq!(
        state.borrow().ssh_window_state(),
        Some(SshConnectionState::Connecting)
    );

    state.borrow_mut().retry_ssh_connection();
    assert!(
        wait_until(|| state.borrow().ssh_window_state() == Some(SshConnectionState::Connected)),
        "the fresh attempt connected: {:?}",
        state.borrow().ssh_window_state()
    );
    assert!(wait_until(|| remote.attempts() == 2));
    assert!(
        remote.cancel_calls() >= 1,
        "retry cancels the in-flight attempt"
    );
    assert!(
        remote.stop_calls() >= 1,
        "retry stops the server the cancelled attempt prepared"
    );
}

/// Dropping the SSH session without the explicit app-exit hook still requests
/// the safe remote stop (the safety net for non-main/test drop paths).
#[test]
fn dropping_the_ssh_session_requests_the_remote_stop() {
    let app = AppContext::default();
    let desktop = Arc::new(DesktopState::new(
        goble_core::store::Store::open_in_memory().unwrap(),
        ThreadStore::new(tempfile::tempdir().unwrap().path()).unwrap(),
    ));
    let remote = MockRemote::connected();
    let (_root, state, _dir) = remote_root(&app, &desktop, remote.clone());
    assert!(!remote.stop_called());
    // Drop the session itself (the same path as an OS window close whose
    // RootView is dropped without the explicit main-exit hook).
    let session = state.borrow_mut().ssh_window.take().expect("ssh session");
    drop(session);
    assert!(
        wait_until(|| remote.stop_called()),
        "dropping the SSH window session still stops the remote server"
    );
}
