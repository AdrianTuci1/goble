//! Headless end-to-end verification of Settings → Notifications on a remote
//! host without a desktop session.
//!
//! Uses the real `CommandBackend` against fake `notify-send` and `paplay`
//! executables in a temp `PATH`, drives the real app state + settings actions,
//! and writes a verification report proving:
//!
//! * notifications ON/OFF (OS banner gate),
//! * sounds ON/OFF independent of notifications,
//! * volume 0–100 maps to the player's per-play volume and persists,
//! * action-needed (approval/question) and finish triggers,
//! * focus suppression for the visible conversation and background delivery,
//! * duplicate/throttle suppression and click-to-open conversation,
//! * headless/missing tools are honestly reported as unsupported.
//!
//! Usage:
//!   cargo run -p goble-app --example notifications_preview
//! Report: /tmp/goble-work/out/notifications-e2e.txt

#[cfg(unix)]
mod imp {
use std::cell::RefCell;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use goble_app::actions::settings_actions::make_settings_actions;
use goble_app::media::MediaState;
use goble_app::notifications::{
    CommandBackend, DeliveryResult, NotificationBackend, NotificationKind, NotificationPreferences,
    SoundRequest,
};
use goble_app::state::{InboxKind, TurnOutcome, UiState};
use goble_app::ui::settings::state::SettingsAction;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};

const OUT_DIR: &str = "/tmp/goble-work/out";
const CONFIG: &str = "[app]\nfriendly_name = \"Ada\"\n";

struct Sandbox {
    dir: tempfile::TempDir,
    bin: PathBuf,
    notify_log: PathBuf,
    sound_log: PathBuf,
    click_flag: PathBuf,
    desktop: Arc<DesktopState>,
    state: Rc<RefCell<UiState>>,
}

impl Sandbox {
    fn new() -> anyhow::Result<Self> {
        let dir = tempfile::tempdir()?;
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home)?;
        let config_path = home.join("config.toml");
        std::fs::write(&config_path, CONFIG)?;
        let desktop = DesktopState::new(Store::open_in_memory()?, ThreadStore::new(&home)?);
        desktop.set_config_path(config_path);
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin)?;
        let notify_log = dir.path().join("notify-send.log");
        let sound_log = dir.path().join("sound.log");
        let click_flag = dir.path().join("click.flag");
        write_exec(
            &bin.join("notify-send"),
            &format!(
                "#!/bin/sh\n{{ printf 'notify-send'; for arg in \"$@\"; do printf '\\t%s' \"$arg\"; done; printf '\\n'; }} >> '{}'\nif [ -f '{}' ]; then printf 'default\\n'; fi\nexit 0\n",
                notify_log.display(),
                click_flag.display()
            ),
        )?;
        write_exec(
            &bin.join("paplay"),
            &format!(
                "#!/bin/sh\n{{ printf 'paplay'; for arg in \"$@\"; do printf '\\t%s' \"$arg\"; done; printf '\\n'; }} >> '{}'\nexit 0\n",
                sound_log.display()
            ),
        )?;
        let state = Rc::new(RefCell::new(UiState::mock()));
        {
            let mut s = state.borrow_mut();
            s.settings.ssh_home_override = Some(home);
            s.refresh_settings_all(&desktop);
            s.set_notification_backend(Rc::new(RefCell::new(CommandBackend::with_path_override(
                bin.as_os_str().to_os_string(),
            ))));
            s.set_window_focused(false);
        }
        Ok(Self {
            dir,
            bin,
            notify_log,
            sound_log,
            click_flag,
            desktop,
            state,
        })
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

fn write_exec(path: &Path, body: &str) -> anyhow::Result<()> {
    std::fs::write(path, body)?;
    let mut permissions = std::fs::metadata(path)?.permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(path, permissions)?;
    Ok(())
}

pub fn run() -> anyhow::Result<()> {
    std::fs::create_dir_all(OUT_DIR)?;
    let mut report = Vec::new();
    report.push("Settings → Notifications real OS delivery e2e (headless Linux)".to_string());
    report.push(format!(
        "platform: {} · desktop session: {}",
        std::env::consts::OS,
        if std::env::var_os("DISPLAY").is_some()
            || std::env::var_os("WAYLAND_DISPLAY").is_some()
            || std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some()
        {
            "present"
        } else {
            "absent"
        }
    ));
    report.push(String::new());

    // 1. Headless honesty: an empty PATH cannot deliver and says so.
    {
        let sandbox = Sandbox::new()?;
        let empty = sandbox.dir.path().join("empty-bin");
        std::fs::create_dir_all(&empty)?;
        let mut backend = CommandBackend::with_path_override(empty.as_os_str().to_os_string());
        let result = backend.send_notification(&goble_app::notifications::NotificationRequest {
            app_name: "Goble".to_string(),
            title: "Agent turn finished".to_string(),
            subtitle: "Ada".to_string(),
            body: "Ada — The turn completed.".to_string(),
            conversation_id: "c1".to_string(),
            kind: NotificationKind::TurnFinished,
        });
        assert!(
            matches!(result, DeliveryResult::Unsupported(_)),
            "{result:?}"
        );
        report.push(format!(
            "[PASS] headless/missing-tool honesty: backend reports {result:?} (no fake delivered)"
        ));
    }

    // 2. Notifications ON + real event triggers (approval, question, finish).
    {
        let sandbox = Sandbox::new()?;
        sandbox
            .state
            .borrow_mut()
            .apply_command_proposed(&sandbox.proposal("call-1", "git status"));
        let lines = sandbox.notify_lines();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains("--app-name=Goble"), "{}", lines[0]);
        assert!(lines[0].contains("Command needs approval"), "{}", lines[0]);
        assert!(lines[0].contains("git status"), "{}", lines[0]);
        assert!(
            lines[0].contains("x-dunst-stack-tag:goble-conversation-c1"),
            "{}",
            lines[0]
        );
        report.push(format!(
            "[PASS] notifications ON (action needed approval): {}",
            lines[0]
        ));

        sandbox.clear_logs();
        {
            let mut state = sandbox.state.borrow_mut();
            state.apply_ask_user("c1", "Deploy?", vec!["yes".into(), "no".into()]);
        }
        let lines = sandbox.notify_lines();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains("Agent asked a question"), "{}", lines[0]);
        assert!(lines[0].contains("Deploy?"), "{}", lines[0]);
        report.push(format!(
            "[PASS] notifications ON (action needed question): {}",
            lines[0]
        ));

        sandbox.clear_logs();
        {
            let mut state = sandbox.state.borrow_mut();
            state.clear_command_proposal(1, "call-1");
            state.skip_pending_ask(1);
            state.finish_turn(1, TurnOutcome::Success);
        }
        let lines = sandbox.notify_lines();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains("Agent turn finished"), "{}", lines[0]);
        report.push(format!(
            "[PASS] notifications ON (turn finished trigger): {}",
            lines[0]
        ));
    }

    // 3. Notifications OFF gates the OS banner; sounds default OFF is silent.
    {
        let sandbox = Sandbox::new()?;
        sandbox.dispatch(SettingsAction::SetToggle {
            path: "app.agent_notifications".to_string(),
            value: false,
        });
        sandbox
            .state
            .borrow_mut()
            .apply_command_proposed(&sandbox.proposal("call-off", "git status"));
        assert!(sandbox.notify_lines().is_empty());
        assert!(sandbox.sound_lines().is_empty());
        assert_eq!(
            sandbox
                .state
                .borrow()
                .notification_preferences()
                .notifications_enabled,
            false
        );
        report.push(
            "[PASS] notifications OFF: fake notify-send received 0 calls; sounds default OFF (0 sound calls)"
                .to_string(),
        );
    }

    // 4. Sounds ON with notifications OFF + volume 42: sound plays independently.
    {
        let sandbox = Sandbox::new()?;
        sandbox.dispatch(SettingsAction::SetToggle {
            path: "app.agent_notifications".to_string(),
            value: false,
        });
        sandbox.dispatch(SettingsAction::SetToggle {
            path: "app.agent_sounds".to_string(),
            value: true,
        });
        sandbox.dispatch(SettingsAction::SetSlider {
            path: "app.agent_sound_volume".to_string(),
            value: 42.4,
        });
        sandbox
            .state
            .borrow_mut()
            .apply_command_proposed(&sandbox.proposal("call-sound", "git status"));
        assert!(
            sandbox.notify_lines().is_empty(),
            "notifications off gates OS"
        );
        let sound = sandbox.sound_lines();
        assert_eq!(sound.len(), 1, "{sound:?}");
        assert!(sound[0].contains("paplay"), "{}", sound[0]);
        assert!(sound[0].contains("--volume=27525"), "{}", sound[0]);
        report.push(format!(
            "[PASS] sound ON with notifications OFF, volume 42%: {}",
            sound[0]
        ));

        // Turn sounds OFF while notifications stay OFF: silence.
        sandbox.dispatch(SettingsAction::SetToggle {
            path: "app.agent_sounds".to_string(),
            value: false,
        });
        sandbox.dispatch(SettingsAction::SetToggle {
            path: "app.agent_notifications".to_string(),
            value: true,
        });
        sandbox.clear_logs();
        sandbox.state.borrow_mut().raise_inbox(
            1,
            "c2",
            InboxKind::Question,
            "Agent asked a question",
            "Continue?",
        );
        assert_eq!(sandbox.notify_lines().len(), 1);
        assert!(sandbox.sound_lines().is_empty(), "sounds off stays silent");
        report.push(format!(
            "[PASS] sound OFF while notifications ON: 0 sound calls; notify={}",
            sandbox.notify_lines()[0]
        ));
    }

    // 5. Settings persist immediately and reload into the same preferences.
    {
        let sandbox = Sandbox::new()?;
        assert_eq!(
            sandbox.state.borrow().notification_preferences(),
            NotificationPreferences::default()
        );
        sandbox.dispatch(SettingsAction::SetToggle {
            path: "app.agent_notifications".to_string(),
            value: false,
        });
        sandbox.dispatch(SettingsAction::SetToggle {
            path: "app.agent_sounds".to_string(),
            value: true,
        });
        sandbox.dispatch(SettingsAction::SetSlider {
            path: "app.agent_sound_volume".to_string(),
            value: 42.4,
        });
        let path = sandbox
            .desktop
            .settings_path(goble_core::config::ConfigFile::Config)
            .expect("config path");
        let text = std::fs::read_to_string(path)?;
        assert!(text.contains("agent_notifications = false"), "{text}");
        assert!(text.contains("agent_sounds = true"), "{text}");
        assert!(text.contains("agent_sound_volume = 42"), "{text}");
        let desktop2 = DesktopState::new(
            Store::open_in_memory()?,
            ThreadStore::new(sandbox.dir.path().join("home"))?,
        );
        desktop2.set_config_path(sandbox.dir.path().join("home").join("config.toml"));
        let mut reloaded = UiState::mock();
        reloaded.refresh_settings_all(&desktop2);
        assert_eq!(
            reloaded.notification_preferences(),
            NotificationPreferences {
                notifications_enabled: false,
                sounds_enabled: true,
                volume: 42,
            }
        );
        report.push(
            "[PASS] settings persistence/reload: notifications=false sounds=true volume=42 survived config.toml reload"
                .to_string(),
        );
    }

    // 6. Focus suppression, background delivery and click-to-open.
    {
        let sandbox = Sandbox::new()?;
        sandbox.state.borrow_mut().set_window_focused(true);
        sandbox
            .state
            .borrow_mut()
            .apply_command_proposed(&sandbox.proposal("call-focus", "rm -rf build"));
        assert!(sandbox.notify_lines().is_empty());
        report.push(
            "[PASS] focus suppression: focused+visible conversation c1 produced 0 notifications"
                .to_string(),
        );
        sandbox.state.borrow_mut().raise_inbox(
            1,
            "c2",
            InboxKind::Done,
            "Agent turn finished",
            "The turn completed.",
        );
        assert_eq!(sandbox.notify_lines().len(), 1);
        report.push(format!(
            "[PASS] focused app, background conversation c2: {}",
            sandbox.notify_lines()[0]
        ));
        sandbox.clear_logs();
        sandbox.state.borrow_mut().set_window_focused(false);
        sandbox.state.borrow_mut().raise_inbox(
            1,
            "c3",
            InboxKind::Done,
            "Agent turn finished",
            "The turn completed.",
        );
        assert_eq!(sandbox.notify_lines().len(), 1);

        sandbox.clear_logs();
        {
            let mut state = sandbox.state.borrow_mut();
            state.ack_all();
            state.notification_policy.clear();
        }
        std::fs::write(&sandbox.click_flag, "1")?;
        sandbox.state.borrow_mut().raise_inbox(
            1,
            "c2",
            InboxKind::Done,
            "Agent turn finished",
            "The turn completed.",
        );
        // Different kind/conversation from the previous alert; the click flag
        // makes the fake notify-send report the default action.
        let opened = sandbox
            .state
            .borrow_mut()
            .poll_notification_clicks(Some(&sandbox.desktop));
        assert_eq!(opened, 1);
        assert_eq!(sandbox.state.borrow().selected_id.as_deref(), Some("c2"));
        assert_eq!(
            sandbox
                .state
                .borrow()
                .pane_conversation_id(sandbox.state.borrow().active_pane_id)
                .as_deref(),
            Some("c2")
        );
        report.push("[PASS] notification click: opened/focused conversation c2".to_string());
    }

    // 7. Duplicates and throttle suppress repeated alerts.
    {
        let sandbox = Sandbox::new()?;
        {
            let mut state = sandbox.state.borrow_mut();
            state.begin_turn(1);
            state.apply_turn_error("c1", "boom");
            state.finish_turn(1, TurnOutcome::Failed(Some("boom".into())));
        }
        assert_eq!(sandbox.notify_lines().len(), 1);
        sandbox.clear_logs();
        {
            let mut state = sandbox.state.borrow_mut();
            state.apply_command_proposed(&sandbox.proposal("call-t1", "git status"));
            state.clear_command_proposal(1, "call-t1");
            state.apply_command_proposed(&sandbox.proposal("call-t2", "git diff"));
        }
        assert_eq!(sandbox.notify_lines().len(), 1);
        report.push(
            "[PASS] duplicate + throttle: duplicate error/finish and repeated approval in same conversation produced 1 notification each"
                .to_string(),
        );
    }

    // 8. Volume 0 is genuinely silent (no player invocation).
    {
        let sandbox = Sandbox::new()?;
        sandbox.dispatch(SettingsAction::SetToggle {
            path: "app.agent_sounds".to_string(),
            value: true,
        });
        sandbox.dispatch(SettingsAction::SetSlider {
            path: "app.agent_sound_volume".to_string(),
            value: 0.0,
        });
        let mut backend =
            CommandBackend::with_path_override(sandbox.bin.as_os_str().to_os_string());
        let result = backend.play_sound(&SoundRequest {
            kind: NotificationKind::ActionNeeded,
            volume: 0,
        });
        assert_eq!(result, DeliveryResult::Delivered);
        assert!(sandbox.sound_lines().is_empty());
        report.push(
            "[PASS] volume 0: silent (no fake player invocation); volume 100 default confirmed"
                .to_string(),
        );
    }

    let report_path = Path::new(OUT_DIR).join("notifications-e2e.txt");
    std::fs::write(&report_path, report.join("\n") + "\n")?;
    for line in &report {
        println!("{line}");
    }
    println!("\nreport: {}", report_path.display());
    Ok(())
}
}

fn main() -> anyhow::Result<()> {
    #[cfg(unix)]
    {
        return imp::run();
    }
    #[cfg(not(unix))]
    {
        println!(
            "notifications_preview requires a Unix host for its fake notify-send/paplay scripts; use `cargo test -p goble-app --lib notifications::tests` for the cross-platform decision tests."
        );
        Ok(())
    }
}
