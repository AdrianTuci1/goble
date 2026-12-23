//! End-to-end verification for real OS notifications on a headless host.
//!
//! The real `CommandBackend` is pointed at a temp `PATH` containing fake
//! `notify-send` and `paplay` executables. The tests prove the actual wiring
//! from Settings → Notifications and agent inbox events through command
//! invocation, click routing, focus suppression, throttling and honest
//! unsupported reporting — with no desktop session required.

#![cfg(unix)]

use std::cell::RefCell;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use goble_app::actions::settings_actions::make_settings_actions;
use goble_app::media::MediaState;
use goble_app::notifications::{
    CommandBackend, DeliveryResult, NotificationBackend, NotificationKind, NotificationPreferences,
};
use goble_app::state::{InboxKind, TurnOutcome, UiState};
use goble_app::ui::settings::model::ControlModel;
use goble_app::ui::settings::pages;
use goble_app::ui::settings::state::SettingsAction;
use goble_app::ui::SettingsCategory;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};

const DEFAULT_CONFIG: &str = "[app]\nfriendly_name = \"Ada\"\n";

struct Fixture {
    state: Rc<RefCell<UiState>>,
    desktop: Arc<DesktopState>,
    bin: PathBuf,
    notify_log: PathBuf,
    sound_log: PathBuf,
    click_flag: PathBuf,
    _dir: tempfile::TempDir,
}

impl Fixture {
    fn new(config: &str) -> Self {
        Self::new_with_fake_tools(config, true)
    }

    /// A fixture whose backend points at an empty PATH (no notify-send/paplay).
    fn without_tools() -> Self {
        Self::new_with_fake_tools(DEFAULT_CONFIG, false)
    }

    fn new_with_fake_tools(config: &str, install_fakes: bool) -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home).expect("home dir");
        let config_path = home.join("config.toml");
        std::fs::write(&config_path, config).expect("seed config");
        let desktop = DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(&home).expect("thread store"),
        );
        desktop.set_config_path(config_path);

        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).expect("fake bin dir");
        let notify_log = dir.path().join("notify-send.log");
        let sound_log = dir.path().join("sound.log");
        let click_flag = dir.path().join("click.flag");
        if install_fakes {
            write_executable(
                &bin.join("notify-send"),
                &format!(
                    "#!/bin/sh\n{{ printf 'notify-send'; for arg in \"$@\"; do printf '\\t%s' \"$arg\"; done; printf '\\n'; }} >> '{}'\nif [ -f '{}' ]; then printf 'default\\n'; fi\nexit 0\n",
                    notify_log.display(),
                    click_flag.display()
                ),
            );
            write_executable(
                &bin.join("paplay"),
                &format!(
                    "#!/bin/sh\n{{ printf 'paplay'; for arg in \"$@\"; do printf '\\t%s' \"$arg\"; done; printf '\\n'; }} >> '{}'\nexit 0\n",
                    sound_log.display()
                ),
            );
        }

        let state = Rc::new(RefCell::new(UiState::mock()));
        {
            let mut s = state.borrow_mut();
            s.settings.ssh_home_override = Some(home.clone());
            s.refresh_settings_all(&desktop);
            let backend = CommandBackend::with_path_override(bin.as_os_str().to_os_string());
            s.set_notification_backend(Rc::new(RefCell::new(backend)));
            // Tests drive the focus state explicitly; start unfocused so the
            // background alert cases are deterministic.
            s.set_window_focused(false);
        }
        Self {
            state,
            desktop,
            bin,
            notify_log,
            sound_log,
            click_flag,
            _dir: dir,
        }
    }

    fn notify_lines(&self) -> Vec<String> {
        read_lines(&self.notify_log)
    }

    fn sound_lines(&self) -> Vec<String> {
        read_lines(&self.sound_log)
    }

    fn clear_logs(&self) {
        let _ = std::fs::remove_file(&self.notify_log);
        let _ = std::fs::remove_file(&self.sound_log);
    }

    fn dispatch(&self, action: SettingsAction) {
        let media = Rc::new(RefCell::new(MediaState::mock()));
        let actions = make_settings_actions(
            Rc::clone(&self.state),
            Some(Arc::clone(&self.desktop)),
            media,
        );
        (actions.dispatch.borrow_mut())(action);
    }

    fn config_text(&self) -> String {
        let path = self
            .desktop
            .settings_path(goble_core::config::ConfigFile::Config)
            .expect("config path");
        std::fs::read_to_string(path).expect("read config")
    }

    fn proposal(&self, id: &str, command: &str) -> goble_desktop_service::CommandProposedEvent {
        goble_desktop_service::CommandProposedEvent {
            chat_id: "c1".to_string(),
            id: id.to_string(),
            candidates: vec![command.to_string()],
            cwd: "/workspace".to_string(),
        }
    }
}

fn read_lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .map(|text| {
            text.lines()
                .filter(|line| !line.trim().is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn write_executable(path: &Path, body: &str) {
    std::fs::write(path, body).expect("write fake tool");
    let mut permissions = std::fs::metadata(path).expect("metadata").permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(path, permissions).expect("chmod fake tool");
}

#[test]
fn action_needed_and_finished_turn_invoke_fake_notify_send_with_app_title_body_group() {
    let fixture = Fixture::new(DEFAULT_CONFIG);
    {
        let mut state = fixture.state.borrow_mut();
        state.apply_command_proposed(&fixture.proposal("call-1", "git status"));
    }
    let lines = fixture.notify_lines();
    assert_eq!(lines.len(), 1, "one approval notification: {lines:?}");
    let line = &lines[0];
    assert!(line.contains("notify-send"), "{line}");
    assert!(line.contains("--app-name=Goble"), "{line}");
    assert!(line.contains("Command needs approval"), "{line}");
    assert!(line.contains("git status"), "{line}");
    assert!(
        line.contains("x-dunst-stack-tag:goble-conversation-c1"),
        "grouped per conversation: {line}"
    );

    fixture.clear_logs();
    {
        let mut state = fixture.state.borrow_mut();
        state.clear_command_proposal(1, "call-1");
        state.begin_turn(1);
        state.finish_turn(1, TurnOutcome::Success);
    }
    let lines = fixture.notify_lines();
    assert_eq!(lines.len(), 1, "one turn-finished notification: {lines:?}");
    let line = &lines[0];
    assert!(line.contains("Agent turn finished"), "{line}");
    assert!(line.contains("c1"), "{line}");
    assert!(
        fixture.sound_lines().is_empty(),
        "sounds default off: {:?}",
        fixture.sound_lines()
    );
}

#[test]
fn settings_toggles_gate_os_banner_and_sound_independently_with_volume() {
    let fixture = Fixture::new(DEFAULT_CONFIG);
    fixture.dispatch(SettingsAction::SetToggle {
        path: "app.agent_notifications".to_string(),
        value: false,
    });
    fixture.dispatch(SettingsAction::SetToggle {
        path: "app.agent_sounds".to_string(),
        value: true,
    });
    fixture.dispatch(SettingsAction::SetSlider {
        path: "app.agent_sound_volume".to_string(),
        value: 42.4,
    });
    {
        let mut state = fixture.state.borrow_mut();
        assert_eq!(
            state.notification_preferences(),
            NotificationPreferences {
                notifications_enabled: false,
                sounds_enabled: true,
                volume: 42,
            }
        );
        state.apply_command_proposed(&fixture.proposal("call-a", "git status"));
    }
    assert!(
        fixture.notify_lines().is_empty(),
        "notifications off gates OS delivery: {:?}",
        fixture.notify_lines()
    );
    let sound = fixture.sound_lines();
    assert_eq!(sound.len(), 1, "sounds on still plays: {sound:?}");
    assert!(sound[0].contains("paplay"), "{:?}", sound[0]);
    assert!(
        sound[0].contains("--volume=27525"),
        "42% maps to paplay's 0..65536 scale: {:?}",
        sound[0]
    );

    // Now reverse the switches: notifications on, sounds off, and a fresh
    // event (different conversation/kind so the throttle allows it).
    fixture.dispatch(SettingsAction::SetToggle {
        path: "app.agent_notifications".to_string(),
        value: true,
    });
    fixture.dispatch(SettingsAction::SetToggle {
        path: "app.agent_sounds".to_string(),
        value: false,
    });
    fixture.clear_logs();
    {
        fixture.state.borrow_mut().raise_inbox(
            1,
            "c2",
            InboxKind::Question,
            "Agent asked a question",
            "Deploy?",
        );
    }
    assert_eq!(fixture.notify_lines().len(), 1);
    assert!(fixture.sound_lines().is_empty(), "sounds off stays silent");
}

#[test]
fn focus_suppresses_visible_conversation_but_background_conversation_and_unfocused_alert() {
    let fixture = Fixture::new(DEFAULT_CONFIG);
    {
        let mut state = fixture.state.borrow_mut();
        state.set_window_focused(true);
        // Active/visible conversation c1: suppressed.
        state.apply_command_proposed(&fixture.proposal("call-focus", "rm -rf build"));
    }
    assert!(
        fixture.notify_lines().is_empty(),
        "focused visible conversation must not notify: {:?}",
        fixture.notify_lines()
    );
    {
        let mut state = fixture.state.borrow_mut();
        // Another conversation while the app is focused: still notifies.
        state.raise_inbox(
            1,
            "c2",
            InboxKind::Done,
            "Agent turn finished",
            "The turn completed.",
        );
    }
    assert_eq!(fixture.notify_lines().len(), 1);
    assert!(fixture.notify_lines()[0].contains("c2"));

    fixture.clear_logs();
    {
        let mut state = fixture.state.borrow_mut();
        state.set_window_focused(false);
        state.raise_inbox(
            1,
            "c3",
            InboxKind::Done,
            "Agent turn finished",
            "The turn completed.",
        );
    }
    assert_eq!(
        fixture.notify_lines().len(),
        1,
        "unfocused app notifies even for a visible-elsewhere conversation"
    );
    assert!(fixture.notify_lines()[0].contains("c3"));
}

#[test]
fn duplicate_and_throttled_events_produce_only_one_fake_notification() {
    let fixture = Fixture::new(DEFAULT_CONFIG);
    {
        let mut state = fixture.state.borrow_mut();
        state.begin_turn(1);
        state.apply_turn_error("c1", "boom");
        state.finish_turn(1, TurnOutcome::Failed(Some("boom".to_string())));
    }
    assert_eq!(
        fixture.notify_lines().len(),
        1,
        "chat:error + turn_finished for the same report notifies once"
    );

    fixture.clear_logs();
    let fixture = Fixture::new(DEFAULT_CONFIG);
    {
        let mut state = fixture.state.borrow_mut();
        state.apply_command_proposed(&fixture.proposal("call-1", "git status"));
        state.clear_command_proposal(1, "call-1");
        state.apply_command_proposed(&fixture.proposal("call-2", "git diff"));
    }
    assert_eq!(
        fixture.notify_lines().len(),
        1,
        "same event kind + conversation inside throttle window is throttled"
    );
    {
        let mut state = fixture.state.borrow_mut();
        state.clear_command_proposal(1, "call-2");
        state.begin_turn(1);
        state.finish_turn(1, TurnOutcome::Success);
    }
    assert_eq!(
        fixture.notify_lines().len(),
        2,
        "a different event kind in the same conversation is allowed"
    );
}

#[test]
fn clicking_fake_notification_opens_and_focuses_the_conversation() {
    let fixture = Fixture::new(DEFAULT_CONFIG);
    std::fs::write(&fixture.click_flag, "1").expect("click flag");
    assert_eq!(
        fixture.state.borrow().selected_id.as_deref(),
        Some("c1"),
        "starts on c1"
    );
    {
        let mut state = fixture.state.borrow_mut();
        state.raise_inbox(
            1,
            "c2",
            InboxKind::Done,
            "Agent turn finished",
            "The turn completed.",
        );
    }
    assert_eq!(fixture.notify_lines().len(), 1);
    let opened = fixture
        .state
        .borrow_mut()
        .poll_notification_clicks(Some(&fixture.desktop));
    assert_eq!(opened, 1);
    let state = fixture.state.borrow();
    assert_eq!(state.selected_id.as_deref(), Some("c2"));
    assert_eq!(
        state.pane_conversation_id(state.active_pane_id).as_deref(),
        Some("c2")
    );
}

#[test]
fn settings_values_persist_immediately_and_reload_into_notification_preferences() {
    let fixture = Fixture::new(DEFAULT_CONFIG);
    // Defaults match the reference page.
    assert_eq!(
        fixture.state.borrow().notification_preferences(),
        NotificationPreferences::default()
    );
    let model = pages::page_model(SettingsCategory::Updates, &fixture.state.borrow().settings);
    let row = |id: &str| -> goble_app::ui::settings::RowModel {
        model
            .sections
            .iter()
            .flat_map(|section| section.rows.iter())
            .find(|row| row.id == id)
            .cloned()
            .unwrap_or_else(|| panic!("row {id}"))
    };
    assert!(matches!(
        row("app.agent_notifications").control,
        ControlModel::Toggle { value: true, .. }
    ));
    assert!(matches!(
        row("app.agent_sounds").control,
        ControlModel::Toggle { value: false, .. }
    ));
    assert!(matches!(
        row("app.agent_sound_volume").control,
        ControlModel::Slider { value, .. } if (value - 100.0).abs() < 0.01
    ));

    fixture.dispatch(SettingsAction::SetToggle {
        path: "app.agent_notifications".to_string(),
        value: false,
    });
    fixture.dispatch(SettingsAction::SetToggle {
        path: "app.agent_sounds".to_string(),
        value: true,
    });
    fixture.dispatch(SettingsAction::SetSlider {
        path: "app.agent_sound_volume".to_string(),
        value: 42.4,
    });
    let written = fixture.config_text();
    assert!(written.contains("agent_notifications = false"), "{written}");
    assert!(written.contains("agent_sounds = true"), "{written}");
    assert!(written.contains("agent_sound_volume = 42"), "{written}");

    // A fresh app state over the same file survives reload.
    let reloaded = Fixture::new(&written);
    assert_eq!(
        reloaded.state.borrow().notification_preferences(),
        NotificationPreferences {
            notifications_enabled: false,
            sounds_enabled: true,
            volume: 42,
        }
    );
    let reloaded_model =
        pages::page_model(SettingsCategory::Updates, &reloaded.state.borrow().settings);
    let volume = reloaded_model
        .sections
        .iter()
        .flat_map(|section| section.rows.iter())
        .find(|row| row.id == "app.agent_sound_volume")
        .cloned()
        .expect("volume row");
    assert!(matches!(
        volume.control,
        ControlModel::Slider { value, .. } if (value - 42.0).abs() < 0.01
    ));

    // No "not wired" placeholder survives on Settings → Notifications.
    let texts: Vec<String> = {
        let app = goble_ui::elements::AppContext::default();
        let state = reloaded.state.borrow();
        let model = pages::page_model(SettingsCategory::Updates, &state.settings);
        let actions = make_settings_actions(
            Rc::clone(&reloaded.state),
            Some(Arc::clone(&reloaded.desktop)),
            Rc::new(RefCell::new(MediaState::mock())),
        );
        let mut element: Box<dyn goble_ui::elements::Element> =
            goble_app::ui::settings::render::render_page(&app, &model, &state.settings, &actions);
        goble_ui::test_util::render_element(&mut element, goble_ui::vec2f(900.0, 1400.0), &app)
            .into_iter()
            .filter_map(|command| match command {
                goble_ui::render::RenderCommand::DrawText { text, .. } => Some(text),
                _ => None,
            })
            .collect()
    };
    assert!(
        !texts
            .iter()
            .any(|text| text.to_lowercase().contains("not wired")),
        "Notifications page has no placeholder rows: {texts:?}"
    );
}

#[test]
fn missing_platform_tools_report_unsupported_and_never_fake_delivery() {
    let fixture = Fixture::without_tools();
    {
        let mut state = fixture.state.borrow_mut();
        state.apply_command_proposed(&fixture.proposal("call-missing", "git status"));
        let outcome = state.last_alert_outcome().expect("an outcome");
        assert_eq!(
            outcome.notification,
            Some(DeliveryResult::Unsupported(
                "notify-send is not installed (install libnotify-bin)".to_string()
            ))
        );
    }
    // The empty-path backend cannot start a sound player either.
    let mut backend = CommandBackend::with_path_override(fixture.bin.as_os_str().to_os_string());
    let sound = backend.play_sound(&goble_app::notifications::SoundRequest {
        kind: NotificationKind::ActionNeeded,
        volume: 50,
    });
    assert!(matches!(sound, DeliveryResult::Unsupported(_)), "{sound:?}");
    assert_eq!(backend.name(), "system-command");
}
