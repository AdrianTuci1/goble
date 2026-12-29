//! SSH-window wiring to the remote daemon transport: the window connects to
//! the tunnel endpoint produced by `prepare_and_connect`, syncs remote
//! snapshot/state, sends remote turns, previews remote media and drives remote
//! PTYs; transport failures surface honestly.

use super::helpers::*;
use super::*;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use goble_core::hosts::HostEntry;
use goble_core::store::Store;
use goble_daemon_client::remote::{RemoteClient, RemoteConfig};
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::Element;
use goble_ui::geometry::vec2f;
use goble_ui::theme::Theme;

use crate::remote_backend::test_support::MockWorker;
use crate::remote_backend::RemoteBackend;
use crate::root_view::RootView;
use crate::ssh_remote::{
    NullTunnel, RealSshRemote, RemoteTransportConnector, SshConnectionState, SshRemoteReady,
    SshRemoteSession, SshRunner, SshTunnel, SshTunnelOpener, START_SCRIPT,
};

fn test_window() -> goble_ui::geometry::Vector2F {
    vec2f(1200.0, 900.0)
}

fn text_origins(commands: &[RenderCommand], wanted: &str) -> Vec<goble_ui::geometry::Vector2F> {
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == wanted => Some(*origin),
            _ => None,
        })
        .collect()
}

fn sidebar_text(
    commands: &[RenderCommand],
    wanted: &str,
) -> Option<goble_ui::geometry::Vector2F> {
    commands.iter().find_map(|command| match command {
        RenderCommand::DrawText { text, origin, .. }
            if text == wanted && origin.x < crate::ui::SIDEBAR_WIDTH =>
        {
            Some(*origin)
        }
        _ => None,
    })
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

struct FakeRunner {
    outputs: Mutex<VecDeque<String>>,
    scripts: Mutex<Vec<String>>,
}

impl FakeRunner {
    fn new(outputs: Vec<&str>) -> Self {
        Self {
            outputs: Mutex::new(outputs.into_iter().map(str::to_string).collect()),
            scripts: Mutex::new(Vec::new()),
        }
    }

    fn scripts(&self) -> Vec<String> {
        self.scripts.lock().unwrap().clone()
    }
}

impl SshRunner for FakeRunner {
    fn run(&self, _host: &HostEntry, script: &str) -> Result<String, String> {
        self.scripts.lock().unwrap().push(script.to_string());
        self.outputs
            .lock()
            .unwrap()
            .pop_front()
            .ok_or_else(|| "fake ssh runner has no scripted output left".to_string())
    }
}

struct FixedTunnelOpener {
    addr: String,
}

impl SshTunnelOpener for FixedTunnelOpener {
    fn open(&self, _host: &HostEntry) -> Result<Arc<dyn SshTunnel>, String> {
        Ok(Arc::new(NullTunnel::new(Some(self.addr.clone()))))
    }
}

struct RecordingConnector {
    seen: Mutex<Vec<Option<String>>>,
    fail: bool,
    calls: AtomicBool,
}

impl RecordingConnector {
    fn working() -> Arc<Self> {
        Arc::new(Self {
            seen: Mutex::new(Vec::new()),
            fail: false,
            calls: AtomicBool::new(false),
        })
    }

    fn failing() -> Arc<Self> {
        Arc::new(Self {
            seen: Mutex::new(Vec::new()),
            fail: true,
            calls: AtomicBool::new(false),
        })
    }
}

impl RemoteTransportConnector for RecordingConnector {
    fn connect(
        &self,
        ready: &SshRemoteReady,
    ) -> Result<Arc<RemoteBackend>, String> {
        self.calls.store(true, Ordering::SeqCst);
        self.seen.lock().unwrap().push(ready.tunnel_local_addr.clone());
        if self.fail {
            return Err("open remote daemon transport: connection refused".to_string());
        }
        let addr = ready
            .tunnel_local_addr
            .clone()
            .ok_or_else(|| "the SSH tunnel has no local endpoint".to_string())?;
        let config = RemoteConfig::for_tunnel(&addr)
            .with_timeouts(Duration::from_secs(2), Duration::from_secs(5));
        let client = RemoteClient::connect_blocking(config).map_err(|error| error.to_string())?;
        Ok(RemoteBackend::from_client(client, &addr))
    }
}

fn probe_output() -> String {
    format!(
        "GOBLE_PROBE_OS={}\nGOBLE_PROBE_ARCH={}\nGOBLE_HARNESS_READY\nGOBLE_INSTALLED=1\nGOBLE_INSTALLED_VERSION=goblin 9.9.9\nGOBLE_INSTALLED_MTIME=200\nGOBLE_INSTALLED_SIZE=100",
        std::env::consts::OS,
        std::env::consts::ARCH
    )
}

fn render_until(
    root: &mut Box<dyn Element>,
    app: &AppContext,
    timeout: Duration,
    mut done: impl FnMut() -> bool,
) -> Vec<RenderCommand> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        let commands = render_element(root, test_window(), app);
        if done() {
            return commands;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for the remote window frame"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn ssh_window_uses_tunnel_endpoint_and_drives_remote_backend() {
    let mut app = AppContext::default();
    app.theme = Theme::dark();
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory().unwrap(),
        ThreadStore::in_memory(),
    ));
    let server = MockWorker::start(false);
    let tunnel_addr = server.endpoint();
    let runner = Arc::new(FakeRunner::new(vec![
        &probe_output(),
        "GOBLE_SERVER_STARTED:123",
        "GOBLE_SERVER_STOPPED",
    ]));
    let remote = Arc::new(
        RealSshRemote::with_runner(runner.clone()).with_tunnel_opener(Arc::new(
            FixedTunnelOpener {
                addr: tunnel_addr.clone(),
            },
        )),
    );
    let connector = RecordingConnector::working();
    let mut view = RootView::new(&app, &desktop, None);
    let state = view.state_rc();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.show_onboarding_tip = false;
        s.right_sidebar_open = false;
        s.crons_open = false;
    }
    view.enter_ssh_window_with_transport_for_test(
        &app,
        controlpanel(),
        "controlpanel".to_string(),
        remote.clone(),
        Some(connector.clone()),
        false,
    );
    assert!(
        connector.calls.load(Ordering::SeqCst),
        "the SSH window built the remote transport"
    );
    assert_eq!(
        connector.seen.lock().unwrap().as_slice(),
        &[Some(tunnel_addr.clone())],
        "the window handed the tunnel endpoint from SshRemoteReady to the transport"
    );
    assert_eq!(
        state.borrow().ssh_window_state(),
        Some(SshConnectionState::Connected)
    );
    assert!(
        runner
            .scripts()
            .contains(&crate::ssh_remote::PROBE_SCRIPT.to_string()),
        "the fake SSH runner drove probe/start"
    );

    // Rendering pumps the remote backend: the worker's snapshot fills the
    // mirrored conversations/projects and the workspace cwd.
    let mut root: Box<dyn Element> = Box::new(view);
    let commands = render_until(&mut root, &app, Duration::from_secs(5), || {
        state
            .borrow()
            .conversations
            .iter()
            .any(|conversation| conversation.name == "Remote chat")
    });
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. } if text == "Remote chat"
        )),
        "the remote conversation renders in the SSH window"
    );
    assert!(sidebar_text(&commands, "Connected").is_some());
    assert_eq!(
        state.borrow().pane_sessions.get(&1).map(|s| s.path.as_str()),
        Some("/srv/mock/workspace"),
        "the remote workspace root becomes the pane cwd"
    );
    assert!(
        state
            .borrow()
            .sidebar_workspaces
            .iter()
            .any(|workspace| workspace.path == "/srv/mock/workspace"),
        "the worker's project is listed in the remote window's isolated Projects"
    );

    // Sending a prompt in the SSH window goes over RunAgentForThreadReply, not
    // the local daemon; the worker's reply folds back into the transcript.
    let media = Rc::new(RefCell::new(crate::media::MediaState::from_desktop(&desktop)));
    let sent = crate::actions::prompt::send_agent_prompt_with_attachments(
        &mut state.borrow_mut(),
        Some(&desktop),
        &media,
        "hello remote prompt",
        1,
        &[],
    );
    assert!(
        sent,
        "remote prompt starts a remote turn (backend={}, phase={:?}, toast={:?})",
        state.borrow().remote_backend().is_some(),
        state.borrow().remote_backend().map(|b| b.phase()),
        state.borrow().toast.as_ref().map(|t| t.kind.clone())
    );
    let frame = server
        .wait_for_frame(Duration::from_secs(2), |msg| {
            matches!(msg, goble_core::protocol::DesktopMessage::RunAgentForThreadReply { prompt, .. } if prompt == "hello remote prompt")
        })
        .expect("RunAgentForThreadReply reached the worker");
    let chat_id = match frame {
        goble_core::protocol::DesktopMessage::RunAgentForThreadReply { thread_id, .. } => {
            thread_id
        }
        _ => unreachable!(),
    };
    render_until(&mut root, &app, Duration::from_secs(5), || {
        desktop
            .list_chat_messages(&chat_id)
            .map(|messages| messages.iter().any(|m| m.content == "remote ok"))
            .unwrap_or(false)
    });
    assert!(
        desktop
            .list_chat_messages(&chat_id)
            .unwrap()
            .iter()
            .any(|m| m.role == "assistant" && m.content == "remote ok"),
        "the worker's ThreadAgentReply appeared in the mirrored transcript"
    );

    // Image preview fetches the photo over the transport and decodes it.
    state
        .borrow_mut()
        .open_media_preview("/srv/mock/workspace/photo.png".to_string());
    render_until(&mut root, &app, Duration::from_secs(5), || {
        state
            .borrow()
            .preview_tabs
            .iter()
            .any(|tab| tab.data.borrow().image.is_some())
    });
    assert!(state
        .borrow()
        .preview_tabs
        .iter()
        .all(|tab| tab.data.borrow().remote_error.is_none()));

    // The changed-file/file tab reads the remote file and stays read-only.
    state
        .borrow_mut()
        .open_file_side("/srv/mock/workspace/hello.txt".to_string());
    render_until(&mut root, &app, Duration::from_secs(5), || {
        state
            .borrow()
            .file_buffers
            .contains_key(&(crate::state::SIDE_FILE_PANE_ID, "/srv/mock/workspace/hello.txt".to_string()))
    });
    let read_only = state
        .borrow()
        .file_buffers
        .get(&(crate::state::SIDE_FILE_PANE_ID, "/srv/mock/workspace/hello.txt".to_string()))
        .and_then(|buffer| buffer.borrow().read_only().map(str::to_string));
    assert_eq!(
        read_only.as_deref(),
        Some("on the remote worker"),
        "remote files are not silently writable to a local path"
    );

    // Terminal panes drive the remote worker's PTY.
    state
        .borrow()
        .terminal
        .borrow_mut()
        .ensure_session(1, "/srv/mock/workspace");
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let _ = render_element(&mut root, test_window(), &app);
        state.borrow().terminal.borrow_mut().pump_sessions();
        let ready = state
            .borrow()
            .terminal
            .borrow()
            .sessions
            .get(&1)
            .map(|session| {
                session
                    .snapshot(10)
                    .lines
                    .iter()
                    .any(|line| line.contains("remote-shell-ready"))
            })
            .unwrap_or(false);
        if ready {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "remote PTY output never arrived");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(server
        .wait_for_frame(Duration::from_secs(2), |msg| matches!(
            msg,
            goble_core::protocol::DesktopMessage::OpenPty { pane_id, .. } if pane_id == "pane-1"
        ))
        .is_some());

    // Closing/stopping cleans up remote PTYs and the SSH server/tunnel.
    state.borrow_mut().shutdown_ssh_window();
    assert_eq!(
        state.borrow().ssh_window_state(),
        Some(SshConnectionState::Stopped)
    );
    assert!(runner.scripts().contains(&START_SCRIPT.to_string()));
}

#[test]
fn ssh_window_reports_transport_failure_instead_of_faking_connected() {
    let app = AppContext::default();
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory().unwrap(),
        ThreadStore::in_memory(),
    ));
    let runner = Arc::new(FakeRunner::new(vec![
        &probe_output(),
        "GOBLE_SERVER_STARTED:123",
        "GOBLE_SERVER_STOPPED",
    ]));
    let remote = Arc::new(
        RealSshRemote::with_runner(runner).with_tunnel_opener(Arc::new(FixedTunnelOpener {
            addr: "127.0.0.1:9".to_string(),
        })),
    );
    let connector = RecordingConnector::failing();
    let mut view = RootView::new(&app, &desktop, None);
    let state = view.state_rc();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.show_onboarding_tip = false;
        s.right_sidebar_open = false;
        s.crons_open = false;
    }
    view.enter_ssh_window_with_transport_for_test(
        &app,
        controlpanel(),
        "controlpanel".to_string(),
        remote,
        Some(connector.clone()),
        false,
    );
    assert_eq!(
        connector.seen.lock().unwrap().as_slice(),
        &[Some("127.0.0.1:9".to_string())]
    );
    match state.borrow().ssh_window_state() {
        Some(SshConnectionState::Failed(message)) => {
            assert!(message.contains("connection refused"), "{message}");
        }
        other => panic!("transport failure must be Failed, got {other:?}"),
    }
    assert!(
        state.borrow().remote_backend().is_none(),
        "a failed transport exposes no backend"
    );
    let mut root: Box<dyn Element> = Box::new(view);
    let commands = render_element(&mut root, test_window(), &app);
    assert!(sidebar_text(&commands, "Connection failed").is_some());
    assert!(
        !text_origins(&commands, "Couldn't connect to controlpanel").is_empty(),
        "the error surface names the failed host: {:?}",
        drawn_texts(&commands)
    );
    state.borrow_mut().shutdown_ssh_window();
    assert_eq!(
        state.borrow().ssh_window_state(),
        Some(SshConnectionState::Stopped)
    );
}

/// The remote reconnect state is rendered honestly (never as a fake prompt):
/// sidebar and connect surface both name the reconnect and its error.
#[test]
fn ssh_window_renders_reconnecting_state() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root_for(&app);
    {
        let mut s = state.borrow_mut();
        s.enter_ssh_window_with_remote(
            controlpanel(),
            "controlpanel".to_string(),
            Arc::new(SimpleConnectedRemote),
            false,
        );
        s.ssh_window
            .as_ref()
            .unwrap()
            .set_state(SshConnectionState::Reconnecting(
                "connection reset by peer".to_string(),
            ));
    }
    let commands = render_element(&mut root, test_window(), &app);
    assert!(
        sidebar_text(&commands, "Reconnecting…").is_some(),
        "sidebar shows reconnecting"
    );
    assert!(
        !text_origins(&commands, "Reconnecting to controlpanel").is_empty(),
        "connect surface shows the reconnecting host: {:?}",
        drawn_texts(&commands)
    );
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. }
                if text.contains("connection reset by peer")
        )),
        "the reconnect surface names the transport error: {:?}",
        drawn_texts(&commands)
    );
}

struct SimpleConnectedRemote;

impl SshRemoteSession for SimpleConnectedRemote {
    fn prepare_and_connect(
        &self,
        _host: &HostEntry,
        _report: &(dyn Fn(SshConnectionState) + Send + Sync),
    ) -> Result<SshRemoteReady, String> {
        Ok(SshRemoteReady {
            install_dir: "/home/deploy/.goble/remote".to_string(),
            harness: "goblin".to_string(),
            pid_file: "/home/deploy/.goble/remote/goble-server.pid".to_string(),
            runtime_source: "release".to_string(),
            runtime_reason: "fixture".to_string(),
            tunnel_local_addr: Some("127.0.0.1:45678".to_string()),
        })
    }

    fn stop_server(&self, _host: &HostEntry, _ready: &SshRemoteReady) -> Result<(), String> {
        Ok(())
    }
}
