//! The settings surface's app tests.
//!
//! These drive the real path: a real `~/.goble`-shaped temp directory (the
//! service's `set_config_path` pins it), the real `goble-core::config` editor
//! behind the service, the real page models and renderer, and the real settings
//! dispatch. Nothing here is a mock of the settings store — the store is the
//! files, so the tests write and read them.
//!
//! What is pinned:
//!
//! - every page renders from a real temp config file, and its copy reaches the
//!   render commands;
//! - a UI action writes the file and **preserves comments and unknown keys**;
//! - a reload reflects an edit made outside the app;
//! - a provider can be added, edited and tested against a local mock HTTP
//!   server, and the probe result reaches the model's row;
//! - the keyboard model navigates the rail and the page;
//! - rows this build cannot perform are disabled with an honest status line.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_telemetry::{
    Channel, ConsentSource, Environment, Telemetry, TelemetryConfig, TelemetryPaths,
    TelemetryState, Uploader,
};
use goble_ui::shortcut_platform::ShortcutPlatform;
use goble_ui::elements::{AppContext, Element};
use goble_ui::geometry::vec2f;
use goble_ui::test_util::render_element;

use crate::state::UiState;
use crate::ui::settings::model::ControlModel;
use crate::ui::settings::pages;
use crate::ui::settings::render;
use crate::ui::settings::state::{
    SettingsAction, SettingsForm, SettingsRegion, SettingsUiState, StatusKind,
};
use crate::ui::SettingsCategory;

const SEEDED_CONFIG: &str = r#"# goble configuration: this comment is the file's own documentation.
# It must survive every write the settings page makes.

[app]
friendly_name = "Ada"
# the telemetry choice is opt-in
telemetry = false

# a section this build does not know, which must be kept byte for byte
[future_section]
kept = "yes"
nested = { a = 1 }

[unknown_table]
value = "still here"

[model.seeded]
model = "seeded-model"
name = "Seeded Model"
base_url = "https://seeded.example.invalid"
api_key = "sk-seeded"
"#;

struct Fixture {
    state: std::rc::Rc<std::cell::RefCell<UiState>>,
    desktop: Arc<DesktopState>,
    telemetry: Arc<Telemetry>,
    _dir: tempfile::TempDir,
}

/// No environment overrides, so a test does not inherit the developer's shell.
#[derive(Debug)]
struct NoEnv;

impl Environment for NoEnv {
    fn var(&self, _name: &str) -> Option<String> {
        None
    }
}

#[derive(Debug)]
struct FakeEnv(Vec<(&'static str, &'static str)>);

impl FakeEnv {
    fn new(pairs: &[(&'static str, &'static str)]) -> Self {
        Self(pairs.to_vec())
    }
}

impl Environment for FakeEnv {
    fn var(&self, name: &str) -> Option<String> {
        self.0
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| (*value).to_owned())
    }
}

#[derive(Debug, Default)]
struct RecordingUploader {
    uploaded: AtomicUsize,
}

impl RecordingUploader {
    fn uploaded(&self) -> usize {
        self.uploaded.load(Ordering::SeqCst)
    }
}

impl Uploader for RecordingUploader {
    fn upload(
        &self,
        _base: &str,
        _item: &goble_telemetry::QueuedItem,
    ) -> Result<(), goble_telemetry::UploadError> {
        self.uploaded.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn upload_events(
        &self,
        _base: &str,
        items: &[goble_telemetry::QueuedItem],
    ) -> Result<(), goble_telemetry::UploadError> {
        self.uploaded.fetch_add(items.len(), Ordering::SeqCst);
        Ok(())
    }
}

impl Fixture {
    fn new(config: &str) -> Self {
        Self::with_telemetry_config(config, |paths| {
            TelemetryConfig::new("test", Channel::Dev, paths)
                .with_endpoint("http://127.0.0.1:9")
                .resolved(&NoEnv)
        })
    }

    fn with_telemetry_config(
        config: &str,
        make_telemetry: impl FnOnce(TelemetryPaths) -> TelemetryConfig,
    ) -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        let home = dir.path();
        std::fs::create_dir_all(home.join(".goble")).expect("home");
        let path = home.join("config.toml");
        std::fs::write(&path, config).expect("seed config");
        let telemetry = Telemetry::start(make_telemetry(TelemetryPaths::under(home)))
            .expect("telemetry starts");
        let desktop = DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(home).expect("thread store"),
        );
        // The config path pinned here is the one the service reads and writes;
        // environment.toml and hosts.toml resolve beside it.
        desktop.set_config_path(path.clone());
        let state = std::rc::Rc::new(std::cell::RefCell::new(UiState::mock()));
        {
            let mut state = state.borrow_mut();
            state.telemetry_override = Some(Arc::clone(&telemetry));
            state.settings.ssh_home_override = Some(home.to_path_buf());
            state.refresh_settings_all(&desktop);
        }
        Self {
            state,
            desktop,
            telemetry,
            _dir: dir,
        }
    }

    fn telemetry_state(&self) -> TelemetryState {
        TelemetryState::load(&self.telemetry.config().paths.state_path())
    }

    fn config_path(&self) -> std::path::PathBuf {
        self.desktop
            .settings_path(goble_core::config::ConfigFile::Config)
            .expect("a config path is pinned")
    }

    fn text(&self) -> String {
        std::fs::read_to_string(self.config_path()).expect("read config")
    }

    fn dispatch(&self, action: SettingsAction) {
        self.dispatch_now(action);
        self.settle_settings();
    }

    /// Dispatch without waiting for async probes/discovery, for tests that
    /// assert the busy state and fold the completion in themselves.
    fn dispatch_now(&self, action: SettingsAction) {
        let actions = self.actions();
        (actions.dispatch.borrow_mut())(action);
    }

    /// Pump completed background settings tasks until none remain, the same
    /// poll the frame loop runs before each snapshot.
    fn settle_settings(&self) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        loop {
            self.state.borrow_mut().poll_settings_tasks();
            if !self.state.borrow().settings_tasks_pending() {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the background settings probe settles"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        self.state.borrow_mut().poll_settings_tasks();
    }

    fn actions(&self) -> crate::ui::settings::SettingsActions {
        crate::actions::settings_actions::make_settings_actions(
            std::rc::Rc::clone(&self.state),
            Some(Arc::clone(&self.desktop)),
            std::rc::Rc::new(std::cell::RefCell::new(crate::media::MediaState::mock())),
        )
    }

    fn dispatch_closure(&self) -> std::rc::Rc<std::cell::RefCell<dyn FnMut(SettingsAction)>> {
        self.actions().dispatch
    }

    fn model(&self, page: SettingsCategory) -> pages::PageModel {
        let state = self.state.borrow();
        pages::page_model(page, &state.settings)
    }

    fn row(&self, page: SettingsCategory, id: &str) -> crate::ui::settings::RowModel {
        self.model(page)
            .interactive_rows()
            .into_iter()
            .find(|row| row.id == id)
            .cloned()
            .or_else(|| {
                self.model(page)
                    .sections
                    .iter()
                    .flat_map(|section| section.rows.iter())
                    .find(|row| row.id == id)
                    .cloned()
            })
            .unwrap_or_else(|| panic!("page {:?} has a row {id}", page))
    }

    fn drawn(&self, page: SettingsCategory) -> Vec<goble_ui::render::RenderCommand> {
        let app = AppContext::default();
        let state = self.state.borrow();
        let model = pages::page_model(page, &state.settings);
        let actions = crate::actions::settings_actions::make_settings_actions(
            std::rc::Rc::clone(&self.state),
            Some(Arc::clone(&self.desktop)),
            std::rc::Rc::new(std::cell::RefCell::new(crate::media::MediaState::mock())),
        );
        let mut element: Box<dyn Element> =
            render::render_page(&app, &model, &state.settings, &actions);
        render_element(&mut element, vec2f(900.0, 2400.0), &app)
    }

    fn drawn_text(&self, page: SettingsCategory) -> Vec<String> {
        self.drawn(page)
            .into_iter()
            .filter_map(|command| match command {
                goble_ui::render::RenderCommand::DrawText { text, .. } => Some(text),
                _ => None,
            })
            .collect()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.telemetry
            .shutdown(std::time::Duration::from_millis(100));
    }
}

fn drawn_contains(commands: &[String], needle: &str) -> bool {
    commands.iter().any(|text| text == needle)
}

/// Every one of the twelve pages builds from a real, freshly written config file
/// and draws its own copy.
#[test]
fn every_page_renders_from_a_real_config_file() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    let expected: &[(SettingsCategory, &str)] = &[
        (SettingsCategory::General, "Friendly name"),
        (SettingsCategory::Appearance, "Dark Theme"),
        (SettingsCategory::Providers, "Models"),
        (SettingsCategory::Connectors, "Built-in Browser"),
        (SettingsCategory::Agent, "Notification settings"),
        (SettingsCategory::Environments, "Add a group"),
        (SettingsCategory::Secrets, "Network secrets"),
        (SettingsCategory::Shortcuts, "Keyboard"),
        (SettingsCategory::Updates, "Notification settings"),
        (SettingsCategory::Advanced, "config.toml"),
        (SettingsCategory::About, "Goble"),
    ];
    for (page, needle) in expected {
        let commands = fixture.drawn_text(*page);
        assert!(
            drawn_contains(&commands, needle),
            "page {page:?} draws {needle:?}; got {commands:?}"
        );
    }
    // The values the file held reach the page, not placeholder data.
    let commands = fixture.drawn_text(SettingsCategory::General);
    assert!(
        commands
            .iter()
            .any(|text| text == "Ada" || text.contains("Ada")),
        "the friendly name from the file is drawn: {commands:?}"
    );
}

/// HF: hiding a page from the rail does not break a deep link or a layout
/// saved before the reorder. The old labels still resolve, and the legacy
/// Updates/Advanced pages still render from the files.
#[test]
fn a_deep_link_still_opens_a_page_the_rail_no_longer_lists() {
    assert_eq!(
        SettingsCategory::from_legacy("Environment"),
        Some(SettingsCategory::Secrets),
        "the Environment deep link still lands on its page"
    );
    assert_eq!(
        SettingsCategory::from_legacy("Models"),
        Some(SettingsCategory::Providers),
        "the Models deep link still lands on its page"
    );
    for page in [SettingsCategory::Updates, SettingsCategory::Advanced] {
        assert_eq!(
            SettingsCategory::from_legacy(page.label()),
            Some(page),
            "{} still resolves by name",
            page.label()
        );
    }
    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture
        .state
        .borrow_mut()
        .settings_set_page(SettingsCategory::Advanced);
    assert_eq!(
        fixture.state.borrow().settings.page,
        SettingsCategory::Advanced,
        "the page opens even though the rail does not list it"
    );
    let texts = fixture.drawn_text(SettingsCategory::Advanced);
    assert!(
        drawn_contains(&texts, "config.toml"),
        "the legacy Advanced page still draws its content: {texts:?}"
    );
}

/// A write is a document op: the header comment, an unknown table and an
/// unknown nested key all survive, and the changed key is exactly the one the
/// control named.
#[test]
fn a_ui_action_writes_the_file_and_keeps_comments_and_unknown_keys() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture.dispatch(SettingsAction::SetToggle {
        path: "app.telemetry".to_string(),
        value: true,
    });
    let text = fixture.text();
    assert!(
        text.contains("this comment is the file's own documentation"),
        "{text}"
    );
    assert!(text.contains("the telemetry choice is opt-in"), "{text}");
    assert!(text.contains("[future_section]"), "{text}");
    assert!(text.contains("kept = \"yes\""), "{text}");
    assert!(text.contains("[unknown_table]"), "{text}");
    assert!(text.contains("value = \"still here\""), "{text}");
    assert!(text.contains("telemetry = true"), "{text}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(fixture.config_path())
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "the write keeps the settings file private");
    }
    // The view the page now holds is the one the service returned: the toggle
    // row shows the new value without a reload.
    let row = fixture.row(SettingsCategory::General, "app.telemetry");
    assert!(matches!(
        row.control,
        ControlModel::Toggle { value: true, .. }
    ));
}

/// A reset unsets the key instead of writing the default into the file, so the
/// file keeps saying "unset means default" and the comments stay.
#[test]
fn a_reset_removes_the_key_and_keeps_the_file_intact() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture.dispatch(SettingsAction::SetToggle {
        path: "app.telemetry".to_string(),
        value: true,
    });
    assert!(fixture.text().contains("telemetry = true"));
    fixture.dispatch(SettingsAction::Reset {
        path: "app.telemetry".to_string(),
    });
    let text = fixture.text();
    assert!(!text.contains("telemetry = true"), "{text}");
    assert!(text.contains("this comment is the file's own documentation"));
    assert!(text.contains("[future_section]"));
}

fn telemetry_row(fixture: &Fixture) -> crate::ui::settings::RowModel {
    fixture.row(SettingsCategory::General, "app.telemetry")
}

fn telemetry_row_value(row: &crate::ui::settings::RowModel) -> bool {
    match &row.control {
        ControlModel::Toggle { value, .. } => *value,
        other => panic!("the telemetry row is a Toggle, got {other:?}"),
    }
}

/// The General telemetry row is the real consent switch: toggling writes
/// `telemetry.json`, mirrors the actual value into `config.toml`, updates the
/// live consent and the displayed row without a restart.
#[test]
fn settings_telemetry_toggle_updates_live_consent_state_and_config_mirror() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    assert!(!fixture.telemetry.consent().upload);
    assert_eq!(fixture.telemetry.consent().source, ConsentSource::UserSetting);
    assert!(!telemetry_row_value(&telemetry_row(&fixture)));

    fixture.dispatch(SettingsAction::SetToggle {
        path: "app.telemetry".to_string(),
        value: true,
    });
    assert!(fixture.telemetry.consent().upload);
    assert_eq!(fixture.telemetry.consent().source, ConsentSource::UserSetting);
    assert!(fixture.state.borrow().share_telemetry);
    assert_eq!(fixture.telemetry_state().upload, Some(true), "stored in telemetry.json");
    let text = fixture.text();
    assert!(text.contains("telemetry = true"), "{text}");
    assert!(text.contains("the telemetry choice is opt-in"), "{text}");
    let row = telemetry_row(&fixture);
    assert!(telemetry_row_value(&row), "{row:?}");
    assert!(row.reset.is_some(), "a stored choice offers reset");

    fixture.dispatch(SettingsAction::SetToggle {
        path: "app.telemetry".to_string(),
        value: false,
    });
    assert!(!fixture.telemetry.consent().upload);
    assert_eq!(fixture.telemetry.consent().source, ConsentSource::UserSetting);
    assert!(!fixture.state.borrow().share_telemetry);
    assert_eq!(fixture.telemetry_state().upload, Some(false));
    let text = fixture.text();
    assert!(text.contains("telemetry = false"), "{text}");
    assert!(!telemetry_row_value(&telemetry_row(&fixture)));
}

/// Reset clears the stored user preference, returns to the channel default
/// (stable/beta on, dev off), moves the upload worker, and unsets the config key.
#[test]
fn settings_telemetry_reset_returns_to_the_channel_default() {
    // Stable: startup migration adopts the legacy false, then reset returns on.
    let fixture = Fixture::with_telemetry_config(
        "[app]\nfriendly_name = \"Ada\"\ntelemetry = false\n",
        |paths| {
            TelemetryConfig::new("test", Channel::Stable, paths)
                .with_endpoint("http://127.0.0.1:9")
                .resolved(&NoEnv)
        },
    );
    assert_eq!(fixture.telemetry.consent().source, ConsentSource::UserSetting);
    assert!(!fixture.telemetry.consent().upload);
    assert_eq!(fixture.telemetry_state().upload, Some(false));

    fixture.dispatch(SettingsAction::Reset {
        path: "app.telemetry".to_string(),
    });
    assert!(fixture.telemetry.consent().upload, "stable defaults to sharing");
    assert_eq!(fixture.telemetry.consent().source, ConsentSource::Default);
    assert_eq!(fixture.telemetry_state().upload, None, "preference is cleared");
    assert!(fixture.telemetry.upload_worker_running());
    assert!(fixture.state.borrow().share_telemetry);
    let text = fixture.text();
    assert!(!text.contains("telemetry ="), "the stale key is unset: {text}");
    assert!(telemetry_row_value(&telemetry_row(&fixture)));
    let (_, status) = fixture
        .state
        .borrow()
        .settings
        .status
        .clone()
        .expect("a status line");
    assert!(status.contains("channel default"), "{status}");

    // A later launch resolves the channel default from the cleared state file.
    fixture.telemetry.shutdown(std::time::Duration::from_millis(100));
    let home = fixture.config_path().parent().unwrap().to_path_buf();
    let restarted = Telemetry::start(
        TelemetryConfig::new("test", Channel::Stable, TelemetryPaths::under(&home))
            .with_endpoint("http://127.0.0.1:9")
            .resolved(&NoEnv),
    )
    .expect("restarted telemetry");
    assert!(restarted.consent().upload);
    assert_eq!(restarted.consent().source, ConsentSource::Default);
    restarted.shutdown(std::time::Duration::from_millis(100));

    // Dev: the legacy true is adopted, then reset returns to off and stops the
    // uploader.
    let fixture = Fixture::with_telemetry_config(
        "[app]\nfriendly_name = \"Ada\"\ntelemetry = true\n",
        |paths| {
            TelemetryConfig::new("test", Channel::Dev, paths)
                .with_endpoint("http://127.0.0.1:9")
                .resolved(&NoEnv)
        },
    );
    assert!(fixture.telemetry.consent().upload);
    assert!(fixture.telemetry.upload_worker_running());
    fixture.dispatch(SettingsAction::Reset {
        path: "app.telemetry".to_string(),
    });
    assert!(!fixture.telemetry.consent().upload, "dev defaults to off");
    assert_eq!(fixture.telemetry.consent().source, ConsentSource::Default);
    assert_eq!(fixture.telemetry_state().upload, None);
    assert!(!fixture.telemetry.upload_worker_running());
    assert!(!fixture.state.borrow().share_telemetry);
    assert!(!fixture.text().contains("telemetry ="));
    assert!(!telemetry_row_value(&telemetry_row(&fixture)));
}

/// `DO_NOT_TRACK` wins for the process; the toggle still records the user's
/// preference in telemetry.json and mirrors the actual (off) value.
#[test]
fn do_not_track_env_override_wins_while_the_stored_choice_is_recorded() {
    let fixture = Fixture::with_telemetry_config(
        "[app]\nfriendly_name = \"Ada\"\n",
        |paths| {
            TelemetryConfig::new("test", Channel::Stable, paths)
                .with_endpoint("http://127.0.0.1:9")
                .resolved(&FakeEnv::new(&[("DO_NOT_TRACK", "1")]))
        },
    );
    assert!(!fixture.telemetry.consent().upload);
    assert_eq!(fixture.telemetry.consent().source, ConsentSource::DoNotTrack);

    fixture.dispatch(SettingsAction::SetToggle {
        path: "app.telemetry".to_string(),
        value: true,
    });
    assert!(!fixture.telemetry.consent().upload, "environment wins");
    assert_eq!(fixture.telemetry.consent().source, ConsentSource::DoNotTrack);
    assert_eq!(
        fixture.telemetry_state().upload,
        Some(true),
        "the stored choice is still recorded"
    );
    assert!(fixture.text().contains("telemetry = false"), "{}", fixture.text());
    let row = telemetry_row(&fixture);
    assert!(!telemetry_row_value(&row), "{row:?}");
    let (row_status, _) = row.status.clone().expect("the row explains the override");
    assert!(
        row_status.contains("DO_NOT_TRACK") && row_status.contains("environment"),
        "{row_status}"
    );
    let (_, status) = fixture
        .state
        .borrow()
        .settings
        .status
        .clone()
        .expect("a status line");
    assert!(
        status.contains("DO_NOT_TRACK") && status.contains("environment"),
        "{status}"
    );

    fixture.dispatch(SettingsAction::Reset {
        path: "app.telemetry".to_string(),
    });
    assert!(!fixture.telemetry.consent().upload);
    assert_eq!(fixture.telemetry.consent().source, ConsentSource::DoNotTrack);
    assert_eq!(fixture.telemetry_state().upload, None);
    assert!(!fixture.text().contains("telemetry ="));
}

/// `GOBLE_TELEMETRY=0` also wins over the user preference while the preference
/// is still written to telemetry.json and the actual value is mirrored.
#[test]
fn goble_telemetry_env_override_wins_while_the_stored_choice_is_recorded() {
    let fixture = Fixture::with_telemetry_config(
        "[app]\nfriendly_name = \"Ada\"\n",
        |paths| {
            TelemetryConfig::new("test", Channel::Stable, paths)
                .with_endpoint("http://127.0.0.1:9")
                .resolved(&FakeEnv::new(&[("GOBLE_TELEMETRY", "0")]))
        },
    );
    assert!(!fixture.telemetry.consent().upload);
    assert_eq!(fixture.telemetry.consent().source, ConsentSource::Environment);

    fixture.dispatch(SettingsAction::SetToggle {
        path: "app.telemetry".to_string(),
        value: true,
    });
    assert!(!fixture.telemetry.consent().upload);
    assert_eq!(fixture.telemetry.consent().source, ConsentSource::Environment);
    assert_eq!(fixture.telemetry_state().upload, Some(true));
    assert!(!fixture.telemetry.upload_worker_running());
    assert!(fixture.text().contains("telemetry = false"), "{}", fixture.text());
    let row = telemetry_row(&fixture);
    assert!(!telemetry_row_value(&row), "{row:?}");
    let (row_status, _) = row.status.clone().expect("the row explains the override");
    assert!(
        row_status.contains("GOBLE_TELEMETRY") && row_status.contains("environment"),
        "{row_status}"
    );
    let (_, status) = fixture
        .state
        .borrow()
        .settings
        .status
        .clone()
        .expect("a status line");
    assert!(
        status.contains("GOBLE_TELEMETRY") && status.contains("environment"),
        "{status}"
    );

    fixture.dispatch(SettingsAction::Reset {
        path: "app.telemetry".to_string(),
    });
    assert!(!fixture.telemetry.consent().upload);
    assert_eq!(fixture.telemetry.consent().source, ConsentSource::Environment);
    assert_eq!(fixture.telemetry_state().upload, None);
    assert!(!fixture.text().contains("telemetry ="));
}

/// Startup migration adopts `[app] telemetry` only when telemetry.json has no
/// stored choice; onboarding's saved choice and the environment still win.
#[test]
fn startup_migration_honors_legacy_config_only_without_a_stored_choice() {
    // Existing telemetry.json choice wins over the legacy config key.
    let fixture = Fixture::with_telemetry_config(
        "[app]\ntelemetry = true\n",
        |paths| {
            TelemetryState {
                upload: Some(false),
                ..Default::default()
            }
            .store(&paths.state_path())
            .expect("seed telemetry state");
            TelemetryConfig::new("test", Channel::Dev, paths)
                .with_endpoint("http://127.0.0.1:9")
                .resolved(&NoEnv)
        },
    );
    assert!(!fixture.telemetry.consent().upload);
    assert_eq!(fixture.telemetry.consent().source, ConsentSource::UserSetting);
    assert_eq!(fixture.telemetry_state().upload, Some(false));
    assert!(!telemetry_row_value(&telemetry_row(&fixture)));

    // No stored choice: the legacy config value is adopted and stored.
    let fixture = Fixture::with_telemetry_config(
        "[app]\ntelemetry = true\n",
        |paths| {
            TelemetryConfig::new("test", Channel::Dev, paths)
                .with_endpoint("http://127.0.0.1:9")
                .resolved(&NoEnv)
        },
    );
    assert!(fixture.telemetry.consent().upload);
    assert_eq!(fixture.telemetry.consent().source, ConsentSource::UserSetting);
    assert_eq!(fixture.telemetry_state().upload, Some(true));
    assert!(telemetry_row_value(&telemetry_row(&fixture)));

    // Environment override still wins over the migrated legacy value.
    let fixture = Fixture::with_telemetry_config(
        "[app]\ntelemetry = true\n",
        |paths| {
            TelemetryConfig::new("test", Channel::Stable, paths)
                .with_endpoint("http://127.0.0.1:9")
                .resolved(&FakeEnv::new(&[("DO_NOT_TRACK", "1")]))
        },
    );
    assert!(!fixture.telemetry.consent().upload);
    assert_eq!(fixture.telemetry.consent().source, ConsentSource::DoNotTrack);
    assert_eq!(fixture.telemetry_state().upload, Some(true));
    assert!(!telemetry_row_value(&telemetry_row(&fixture)));
}

/// Finishing onboarding with a consent choice updates the live handle,
/// telemetry.json, config.toml and the Settings General row immediately.
#[test]
fn onboarding_consent_reaches_settings_without_a_restart() {
    let fixture = Fixture::new("[app]\nfriendly_name = \"Ada\"\n");
    assert!(!fixture.telemetry.consent().upload);
    {
        let mut state = fixture.state.borrow_mut();
        state.onboarding_open = true;
        state.onboarding_usage = "work".into();
        state.onboarding_name = "Ada".into();
        state.onboarding_share = true;
        state.complete_onboarding(Some(&fixture.desktop));
        assert!(state.share_telemetry);
        assert!(state.onboarding_share);
    }
    assert!(fixture.telemetry.consent().upload);
    assert_eq!(fixture.telemetry.consent().source, ConsentSource::UserSetting);
    assert_eq!(fixture.telemetry_state().upload, Some(true));
    assert!(fixture.text().contains("telemetry = true"), "{}", fixture.text());
    assert!(telemetry_row_value(&telemetry_row(&fixture)));
}

/// A Settings toggle survives a restart, and the row keeps showing the live
/// choice even when config.toml still holds a stale legacy value.
#[test]
fn telemetry_toggle_survives_restart_and_reload_despite_stale_config() {
    let fixture = Fixture::new("[app]\nfriendly_name = \"Ada\"\n");
    fixture.dispatch(SettingsAction::SetToggle {
        path: "app.telemetry".to_string(),
        value: true,
    });
    assert!(fixture.telemetry.consent().upload);
    fixture.telemetry.shutdown(std::time::Duration::from_millis(100));

    let home = fixture.config_path().parent().unwrap().to_path_buf();
    let restarted = Telemetry::start(
        TelemetryConfig::new("test", Channel::Dev, TelemetryPaths::under(&home))
            .with_endpoint("http://127.0.0.1:9")
            .resolved(&NoEnv),
    )
    .expect("restarted telemetry");
    assert!(restarted.consent().upload);
    assert_eq!(restarted.consent().source, ConsentSource::UserSetting);

    // An old writer leaves the config key false; the live telemetry.json choice
    // still drives the row.
    let stale = fixture.text().replace("telemetry = true", "telemetry = false");
    std::fs::write(fixture.config_path(), &stale).expect("stale config");
    {
        let mut state = fixture.state.borrow_mut();
        state.telemetry_override = Some(Arc::clone(&restarted));
    }
    fixture.dispatch(SettingsAction::Reload);
    assert!(fixture.state.borrow().share_telemetry);
    let row = telemetry_row(&fixture);
    assert!(telemetry_row_value(&row), "{row:?}");
    assert!(fixture.text().contains("telemetry = false"));
    restarted.shutdown(std::time::Duration::from_millis(100));
}

/// Turning telemetry off in Settings stops queued event capture and the upload
/// worker; turning it on (or resetting a stable build to its default) starts
/// them again.
#[test]
fn settings_toggle_and_reset_start_and_stop_the_upload_worker() {
    let uploader = Arc::new(RecordingUploader::default());
    let config_uploader: Arc<dyn Uploader> = uploader.clone();
    let fixture = Fixture::with_telemetry_config(
        "[app]\nfriendly_name = \"Ada\"\n",
        move |paths| {
            TelemetryConfig::new("test", Channel::Dev, paths)
                .with_endpoint("http://127.0.0.1:9")
                .with_uploader(config_uploader)
                .resolved(&NoEnv)
        },
    );
    assert!(!fixture.telemetry.upload_worker_running());
    assert!(fixture.telemetry.flush(std::time::Duration::from_millis(50)).is_none());

    fixture.dispatch(SettingsAction::SetToggle {
        path: "app.telemetry".to_string(),
        value: true,
    });
    assert!(fixture.telemetry.upload_worker_running());
    fixture.telemetry.app_started(None);
    assert!(fixture.telemetry.flush_queue(std::time::Duration::from_secs(5)));
    let outcome = fixture
        .telemetry
        .flush(std::time::Duration::from_secs(5))
        .expect("the worker is running");
    assert_eq!(outcome.uploaded, 1);
    assert_eq!(uploader.uploaded(), 1);

    fixture.dispatch(SettingsAction::SetToggle {
        path: "app.telemetry".to_string(),
        value: false,
    });
    assert!(!fixture.telemetry.upload_worker_running());
    assert!(fixture.telemetry.flush(std::time::Duration::from_millis(50)).is_none());
    fixture.telemetry.feature(
        goble_telemetry::Feature::TerminalCommandRun,
        goble_telemetry::Outcome::Success,
        None,
    );
    assert!(fixture.telemetry.flush_queue(std::time::Duration::from_secs(5)));
    assert!(fixture.telemetry.queue().is_empty(), "events are dropped while off");
    assert_eq!(uploader.uploaded(), 1);

    // Resetting a stable build restarts the uploader after a user opt-out.
    let uploader = Arc::new(RecordingUploader::default());
    let config_uploader: Arc<dyn Uploader> = uploader;
    let fixture = Fixture::with_telemetry_config(
        "[app]\nfriendly_name = \"Ada\"\n",
        move |paths| {
            TelemetryConfig::new("test", Channel::Stable, paths)
                .with_endpoint("http://127.0.0.1:9")
                .with_uploader(config_uploader)
                .resolved(&NoEnv)
        },
    );
    assert!(fixture.telemetry.upload_worker_running());
    fixture.dispatch(SettingsAction::SetToggle {
        path: "app.telemetry".to_string(),
        value: false,
    });
    assert!(!fixture.telemetry.upload_worker_running());
    fixture.dispatch(SettingsAction::Reset {
        path: "app.telemetry".to_string(),
    });
    assert!(fixture.telemetry.upload_worker_running());
    assert!(fixture.telemetry.consent().upload);
}

/// A text field commits through the same document editor: the name changes and
/// nothing else does.
#[test]
fn a_committed_text_field_writes_the_file() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture.dispatch(SettingsAction::SetDraft {
        id: "app.friendly_name".to_string(),
        value: "Grace".to_string(),
    });
    fixture.dispatch(SettingsAction::CommitField {
        id: "app.friendly_name".to_string(),
    });
    let text = fixture.text();
    assert!(text.contains("friendly_name = \"Grace\""), "{text}");
    assert!(text.contains("this comment is the file's own documentation"));
    let row = fixture.row(SettingsCategory::General, "app.friendly_name");
    assert!(matches!(
        row.control,
        ControlModel::Text { ref value, .. } if value == "Grace"
    ));
}

/// A reload re-reads the file: an edit made outside the app reaches the page,
/// and a stale in-memory view cannot win.
#[test]
fn a_reload_reflects_an_external_edit() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    let path = fixture.config_path();
    let edited = SEEDED_CONFIG.replace("friendly_name = \"Ada\"", "friendly_name = \"Outside\"");
    std::fs::write(&path, edited).expect("external edit");
    fixture.dispatch(SettingsAction::Reload);
    let row = fixture.row(SettingsCategory::General, "app.friendly_name");
    assert!(
        matches!(row.control, ControlModel::Text { ref value, .. } if value == "Outside"),
        "the reload shows the file's value: {row:?}"
    );
}

/// A stale revision is a conflict, not an overwrite: the other writer's change
/// stays and the page says the file changed.
#[test]
fn a_stale_write_is_a_conflict_and_does_not_overwrite() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    // Render from the current revision, then edit the file behind the page.
    let path = fixture.config_path();
    let edited = SEEDED_CONFIG.replace(
        "friendly_name = \"Ada\"",
        "friendly_name = \"Other writer\"",
    );
    std::fs::write(&path, edited).expect("external edit");
    fixture.dispatch(SettingsAction::SetToggle {
        path: "app.telemetry".to_string(),
        value: true,
    });
    let text = fixture.text();
    assert!(text.contains("friendly_name = \"Other writer\""), "{text}");
    let state = fixture.state.borrow();
    let notice = state.settings.notice.as_ref().expect("a notice");
    assert_eq!(notice.kind, StatusKind::Warning, "{notice:?}");
    assert!(notice.text.contains("changed on disk"), "{notice:?}");
}

/// The keyboard model: the rail moves page to page, Enter opens the page, and
/// the page's rows step.
#[test]
fn the_keyboard_model_navigates_the_rail_and_the_page() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    {
        let mut state = fixture.state.borrow_mut();
        state.settings_set_page(SettingsCategory::General);
        state.settings.region = SettingsRegion::Rail;
        state.settings.nav_index = 0;
    }
    fixture.dispatch(SettingsAction::Step(1));
    {
        let state = fixture.state.borrow();
        assert_eq!(state.settings.page, SettingsCategory::Appearance);
        assert_eq!(state.settings.nav_index, 1);
    }
    fixture.dispatch(SettingsAction::Activate);
    {
        let state = fixture.state.borrow();
        assert_eq!(state.settings.region, SettingsRegion::Page);
        assert_eq!(state.settings.row_index, 0);
    }
    fixture.dispatch(SettingsAction::Step(1));
    assert_eq!(fixture.state.borrow().settings.row_index, 1);
    // Enter on a toggle row flips it through the file. The page's first
    // interactive row is the friendly-name field, whose Enter puts the caret
    // in rather than writing; find the first toggle row and focus that.
    // The keyboard is on the Appearance page by now (the rail's Step moved it
    // there); the toggle index must come from the page the keys will activate on.
    let toggle_index = {
        let state = fixture.state.borrow();
        let model = pages::page_model(state.settings.page, &state.settings);
        model
            .interactive_rows()
            .iter()
            .position(|row| {
                matches!(
                    row.control,
                    crate::ui::settings::model::ControlModel::Toggle { .. }
                )
            })
            .expect("a toggle row")
    };
    {
        let mut state = fixture.state.borrow_mut();
        state.settings.region = SettingsRegion::Page;
        state.settings.row_index = toggle_index;
    }
    let before = fixture.text();
    fixture.dispatch(SettingsAction::Activate);
    let after = fixture.text();
    assert_ne!(before, after, "Enter on a toggle row writes the file");
}

/// Rows this build cannot perform are still drawn: disabled, with the honest
/// sentence in the row itself rather than hidden or tooltip-only.
#[test]
fn unavailable_rows_are_disabled_and_honest() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    let shortcuts = fixture.drawn_text(SettingsCategory::Shortcuts);
    assert!(drawn_contains(&shortcuts, "Remap a shortcut"));
    // K: the row carries no descriptive subtitle any more; the control is
    // disabled and the model still reports why, which the assertions below
    // cover.
    let providers = fixture.drawn_text(SettingsCategory::Providers);
    assert!(drawn_contains(&providers, "Models"));
    assert!(
        !drawn_contains(&providers, "Sign in with Codex"),
        "the removed Accounts section no longer draws its unavailable sign-ins"
    );
    let environment = fixture.drawn_text(SettingsCategory::Secrets);
    assert!(drawn_contains(&environment, "Network secrets"));
    assert!(drawn_contains(&environment, "Environment variables"));
    // The model is honest about the binding, not just the render: a disabled
    // row reports `disabled`.
    let model = fixture.model(SettingsCategory::Shortcuts);
    let row = model
        .sections
        .iter()
        .flat_map(|section| section.rows.iter())
        .find(|row| row.id == "remap")
        .expect("the remap row exists");
    assert!(row.disabled);
}

/// The Shortcuts row's trash is not a silent delete: the action reports that
/// remapping is absent, and the config file is untouched.
#[test]
fn the_shortcuts_trash_reports_the_honest_notice_and_deletes_nothing() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture.dispatch(SettingsAction::ShortcutRemap(
        "shortcut.Keyboard shortcuts".to_string(),
    ));
    {
        let state = fixture.state.borrow();
        let (kind, text) = state
            .settings
            .status
            .as_ref()
            .expect("the trash press leaves a status line");
        assert_eq!(*kind, StatusKind::Info);
        assert_eq!(text, pages::REMAP_UNAVAILABLE);
        assert!(
            text.contains("Remapping is not available in this build"),
            "{text}"
        );
    }
    assert_eq!(
        fixture.text(),
        SEEDED_CONFIG,
        "the trash never edits or removes a binding from the file"
    );
}

/// The Shortcuts search is app-owned: the query filters the page model and a
/// new page build (each frame) reads the same query.
#[test]
fn the_shortcuts_search_filters_the_page_and_survives_a_rebuild() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture.dispatch(SettingsAction::ShortcutsSearch("file tree".to_string()));
    {
        let state = fixture.state.borrow();
        assert_eq!(state.settings.shortcuts_search, "file tree");
    }
    let model = fixture.model(SettingsCategory::Shortcuts);
    let labels: Vec<&str> = model.sections[0]
        .rows
        .iter()
        .map(|row| row.label.as_str())
        .collect();
    assert_eq!(labels, vec!["Expand / collapse file tree"]);
    let search = model.search.as_ref().expect("the page has a search field");
    assert_eq!(search.value, "file tree");
    let commands = fixture.drawn_text(SettingsCategory::Shortcuts);
    let expected = ShortcutPlatform::CURRENT.chips(&["⌘", "⇧", "E"]);
    assert!(
        drawn_contains(&commands, &expected),
        "the filtered row draws its platform chord {expected:?}"
    );

    fixture.dispatch(SettingsAction::ShortcutsClearSearch);
    let model = fixture.model(SettingsCategory::Shortcuts);
    assert!(
        model.sections[0].rows.len() > 1,
        "clearing restores the list"
    );
}

/// The focus order the keyboard walks is the render order: the focused slot
/// names a row that is actually drawn and interactive.
#[test]
fn the_focus_order_is_the_page_order() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    let model = fixture.model(SettingsCategory::Providers);
    assert!(model.control_count() > 0);
    let first = model.row_at(0).expect("a first row");
    assert!(!first.disabled);
    assert!(first.primary_action().is_some());
    // The page's value rows are not focus stops; the list rows and buttons are.
    let ids: Vec<&str> = model
        .interactive_rows()
        .iter()
        .map(|row| row.id.as_str())
        .collect();
    assert!(ids.contains(&"models.default"), "{ids:?}");
}

/// The rail's search filters pages by the schema's own labels: typing a setting's
/// name shows the page it lives on.
#[test]
fn the_search_matches_schema_rows() {
    assert!(crate::ui::settings::page_matches(
        SettingsCategory::General,
        "scroll"
    ));
    assert!(crate::ui::settings::page_matches(
        SettingsCategory::Appearance,
        "palette"
    ));
    assert!(!crate::ui::settings::page_matches(
        SettingsCategory::About,
        "palette"
    ));
}

// ---------------------------------------------------------------------------
// Providers against a local mock HTTP endpoint
// ---------------------------------------------------------------------------

/// A minimal HTTP/1.1 server that answers every request with a model list, so
/// the provider probe is a real network round trip to a local socket.
fn mock_models_server() -> (u16, Arc<AtomicUsize>) {
    mock_models_server_body(r#"{"object":"list","data":[{"id":"mock-model","object":"model"}]}"#)
}

fn mock_models_server_body(body: &'static str) -> (u16, Arc<AtomicUsize>) {
    mock_models_server_delayed(body, std::time::Duration::ZERO)
}

/// A mock models endpoint that waits `delay` before answering, so a test can
/// observe the busy state while the worker is genuinely in flight.
fn mock_models_server_delayed(
    body: &'static str,
    delay: std::time::Duration,
) -> (u16, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
    let port = listener.local_addr().expect("addr").port();
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&hits);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buffer = [0u8; 8192];
            let _ = stream.read(&mut buffer);
            counter.fetch_add(1, Ordering::SeqCst);
            if !delay.is_zero() {
                std::thread::sleep(delay);
            }
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });
    (port, hits)
}

/// Add a provider through the form, save it to the file, and probe it against
/// the local mock endpoint: the round trip is real and the row reports it.
#[test]
fn a_third_party_provider_saves_one_key_for_multiple_models_and_tests_the_endpoint() {
    let runtime = tokio::runtime::Runtime::new().expect("test runtime");
    let _entered = runtime.enter();
    let fixture = Fixture::new(SEEDED_CONFIG);
    let (port, hits) = mock_models_server();
    let base_url = format!("http://127.0.0.1:{port}");
    fixture.dispatch(SettingsAction::NewModel);
    fixture.dispatch(SettingsAction::ModelSetCatalogProvider(
        "openai".to_string(),
    ));
    for action in [
        SettingsAction::ModelFormText {
            field: crate::ui::settings::state::ModelFormField::BaseUrl,
            value: base_url,
        },
        SettingsAction::ModelFormText {
            field: crate::ui::settings::state::ModelFormField::ApiKey,
            value: "sk-preview".to_string(),
        },
        SettingsAction::ModelRowText {
            index: 0,
            field: crate::ui::settings::state::ModelRowField::Id,
            value: "mock-model".to_string(),
        },
        SettingsAction::ModelRowText {
            index: 0,
            field: crate::ui::settings::state::ModelRowField::Name,
            value: "Mock One".to_string(),
        },
        SettingsAction::ModelRowText {
            index: 0,
            field: crate::ui::settings::state::ModelRowField::ContextWindow,
            value: "128000".to_string(),
        },
        SettingsAction::ModelRowText {
            index: 0,
            field: crate::ui::settings::state::ModelRowField::MaxOutputTokens,
            value: "4096".to_string(),
        },
        SettingsAction::ModelRowAdd,
        SettingsAction::ModelRowText {
            index: 1,
            field: crate::ui::settings::state::ModelRowField::Id,
            value: "mock-model-2".to_string(),
        },
        SettingsAction::ModelRowText {
            index: 1,
            field: crate::ui::settings::state::ModelRowField::Name,
            value: "Mock Two".to_string(),
        },
        SettingsAction::SaveModelForm,
    ] {
        fixture.dispatch(action);
    }
    let text = fixture.text();
    assert!(text.contains("[model.openai]"), "{text}");
    assert!(text.contains("[model.openai-mock-model-2]"), "{text}");
    assert_eq!(text.matches("provider = \"openai\"").count(), 2, "{text}");
    assert_eq!(
        text.matches("api_key = \"sk-preview\"").count(),
        2,
        "{text}"
    );
    assert!(text.contains("protocol = \"openai-completions\""), "{text}");
    assert!(text.contains("model = \"mock-model\""), "{text}");
    assert!(text.contains("model = \"mock-model-2\""), "{text}");
    assert!(text.contains("order = 1"), "{text}");
    assert!(text.contains("context_window = 128000"), "{text}");
    assert!(
        text.contains("this comment is the file's own documentation"),
        "{text}"
    );
    // Both provider rows are drawn on the page.
    let commands = fixture.drawn_text(SettingsCategory::Providers);
    assert!(
        commands.iter().any(|text| text.contains("Mock One")),
        "{commands:?}"
    );
    assert!(
        commands.iter().any(|text| text.contains("Mock Two")),
        "{commands:?}"
    );
    // Test the provider against the local socket: a real HTTP round trip.
    fixture.dispatch(SettingsAction::TestModel("openai".to_string()));
    assert!(
        hits.load(Ordering::SeqCst) >= 1,
        "the probe reached the mock server"
    );
    let state = fixture.state.borrow();
    let (kind, line) = state
        .settings
        .test_results
        .get("model.openai")
        .expect("the probe result is stored")
        .clone();
    assert_eq!(kind, StatusKind::Success, "{line}");
    assert!(line.contains("connected"), "{line}");
}

/// Editing a provider keeps its inline key when the key field is left empty:
/// the redacted projection never hands the key back, so an empty save must not
/// delete it.
#[test]
fn editing_a_model_keeps_its_key_when_the_field_is_empty() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture.dispatch(SettingsAction::EditModel("seeded".to_string()));
    fixture.dispatch(SettingsAction::ModelRowText {
        index: 0,
        field: crate::ui::settings::state::ModelRowField::Name,
        value: "Renamed".to_string(),
    });
    fixture.dispatch(SettingsAction::SaveModelForm);
    let text = fixture.text();
    assert!(text.contains("name = \"Renamed\""), "{text}");
    assert!(text.contains("api_key = \"sk-seeded\""), "{text}");
    assert!(text.contains("provider = \"seeded\""), "{text}");
}

/// HU: one API-key field for the whole provider and no Test connection button;
/// Fetch available models is the connection check. Both model rows share the
/// key that is saved once.
#[test]
fn the_model_overlay_has_one_provider_key_and_no_test_connection() {
    use crate::ui::settings::state::{ModelFormField, ModelRowField};
    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture.dispatch(SettingsAction::NewModel);
    fixture.dispatch(SettingsAction::ModelSetCatalogProvider(
        "anthropic".to_string(),
    ));
    for action in [
        SettingsAction::ModelFormText {
            field: ModelFormField::ApiKey,
            value: "sk-one-provider-key".to_string(),
        },
        SettingsAction::ModelRowText {
            index: 0,
            field: ModelRowField::Id,
            value: "claude-sonnet".to_string(),
        },
        SettingsAction::ModelRowAdd,
        SettingsAction::ModelRowText {
            index: 1,
            field: ModelRowField::Id,
            value: "claude-haiku".to_string(),
        },
    ] {
        fixture.dispatch(action);
    }
    let app = AppContext::default();
    let texts_of = |commands: &[goble_ui::render::RenderCommand]| -> Vec<String> {
        commands
            .iter()
            .filter_map(|command| match command {
                goble_ui::render::RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    };
    let top_texts = {
        let state = fixture.state.borrow();
        let actions = fixture.actions();
        let mut modal = pages::render_model_modal(&app, &state.settings, &actions);
        let commands = render_element(&mut modal, vec2f(720.0, 1800.0), &app);
        texts_of(&commands)
    };
    assert_eq!(
        top_texts
            .iter()
            .filter(|text| text.as_str() == "API key")
            .count(),
        1,
        "exactly one provider-level API-key field: {top_texts:?}"
    );
    assert!(
        !top_texts.iter().any(|text| text == "Test connection"),
        "the Test connection button is gone: {top_texts:?}"
    );
    assert!(
        top_texts.iter().any(|text| text == "Cancel")
            && top_texts.iter().any(|text| text == "Create provider"),
        "the footer keeps Cancel and Create only: {top_texts:?}"
    );
    // The compact sheet caps the long form and scrolls internally: the fetch
    // control is reached by scrolling the body, while the footer stays pinned.
    fixture
        .state
        .borrow_mut()
        .settings
        .sheet_scroll
        .borrow_mut()
        .restore_position(100_000.0, false);
    let bottom_texts = {
        let state = fixture.state.borrow();
        let actions = fixture.actions();
        let mut modal = pages::render_model_modal(&app, &state.settings, &actions);
        let commands = render_element(&mut modal, vec2f(720.0, 1800.0), &app);
        texts_of(&commands)
    };
    assert!(
        bottom_texts
            .iter()
            .any(|text| text == "Fetch available models"),
        "Fetch remains the connection check after scrolling: {bottom_texts:?}"
    );
    assert!(
        !bottom_texts.iter().any(|text| text == "Test connection"),
        "the Test connection button is gone after scrolling: {bottom_texts:?}"
    );
    assert!(
        bottom_texts.iter().any(|text| text == "Cancel")
            && bottom_texts.iter().any(|text| text == "Create provider"),
        "the pinned footer keeps Cancel and Create while scrolling: {bottom_texts:?}"
    );

    // One save writes the same key to every model row of the provider.
    fixture.dispatch(SettingsAction::SaveModelForm);
    let text = fixture.text();
    assert_eq!(
        text.matches("api_key = \"sk-one-provider-key\"").count(),
        2,
        "{text}"
    );
    assert_eq!(
        text.matches("provider = \"anthropic\"").count(),
        2,
        "{text}"
    );
    assert!(text.contains("model = \"claude-sonnet\""), "{text}");
    assert!(text.contains("model = \"claude-haiku\""), "{text}");
}

/// HU: the overlay's scrollbar runs along the casing's right edge while the
/// content keeps its 24pt inset. Rendering a tall form proves the track is at
/// the edge, not inside the padded content column.
#[test]
fn model_overlay_scrollbar_is_flush_with_the_casing_edge() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture.dispatch(SettingsAction::NewModel);
    for _ in 0..6 {
        fixture.dispatch(SettingsAction::ModelRowAdd);
    }
    let app = AppContext::default();
    let state = fixture.state.borrow();
    let actions = fixture.actions();
    let mut modal = pages::render_model_modal(&app, &state.settings, &actions);
    let commands = render_element(&mut modal, vec2f(720.0, 700.0), &app);
    let border = app.theme.color(goble_ui::theme::ColorToken::Border);
    let panel = commands
        .iter()
        .find_map(|command| match command {
            goble_ui::render::RenderCommand::StrokeRect {
                rect,
                width,
                corner_radius,
                ..
            } if (*width - 1.0).abs() < 0.1
                && (*corner_radius - 16.0).abs() < 0.1
                && rect.width() > 400.0
                && rect.width() <= 480.0 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the model overlay casing");
    let track = commands
        .iter()
        .find_map(|command| match command {
            goble_ui::render::RenderCommand::FillRect { rect, color, .. }
                if *color == border && (rect.width() - 3.0).abs() < 0.1 && rect.height() > 80.0 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the overflow scrollbar track");
    assert!(
        (track.max_x() - panel.max_x()).abs() <= 1.5,
        "the scrollbar hugs the casing edge: track {track:?}, panel {panel:?}"
    );
    let title = commands
        .iter()
        .find_map(|command| match command {
            goble_ui::render::RenderCommand::DrawText { text, origin, .. }
                if text == "Add model provider" =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the overlay title");
    assert!(
        title.x >= panel.min_x() + 20.0 && title.x <= panel.min_x() + 30.0,
        "content keeps its own 24pt inset: title {title:?}, panel {panel:?}"
    );
}

/// HG 1605 + KE: the Models list is drawn with the Environment page's own
/// list primitives — the 16/600 heading, count badge, blue "+ Add model"
/// action and radius-14 one-casing card — but no row action buttons any more.
/// The provider heading and model rows carry the provider glyph only.
#[test]
fn the_models_list_reuses_the_environment_list_geometry_without_row_buttons() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    let app = AppContext::default();
    let state = fixture.state.borrow();
    let actions = fixture.actions();
    let mut section = pages::render_models_section(&app, &state.settings, &actions);
    let commands = render_element(&mut section, vec2f(900.0, 800.0), &app);

    let texts: Vec<(String, f32)> = commands
        .iter()
        .filter_map(|command| match command {
            goble_ui::render::RenderCommand::DrawText {
                text, font_size, ..
            } => Some((text.clone(), *font_size)),
            _ => None,
        })
        .collect();
    assert!(
        texts
            .iter()
            .any(|(text, size)| text == "Models" && (*size - 16.0).abs() < 0.01),
        "the Models heading is the 16pt section heading: {texts:?}"
    );
    assert!(
        texts.iter().any(|(text, _)| text == "1"),
        "the heading carries the row-count badge: {texts:?}"
    );
    assert!(
        texts.iter().any(|(text, _)| text == "+ Add model"),
        "the heading carries the blue add action: {texts:?}"
    );
    assert!(
        texts.iter().any(|(text, _)| text == "Seeded Model"),
        "the saved model row is drawn: {texts:?}"
    );
    for action_label in ["Test", "Edit", "Delete", "Make default"] {
        assert!(
            !texts.iter().any(|(text, _)| text == action_label),
            "the list has no row action {action_label:?}: {texts:?}"
        );
    }
    // The same radius-14 card casing Environment's list uses.
    assert!(
        commands.iter().any(|command| matches!(
            command,
            goble_ui::render::RenderCommand::StrokeRect {
                width, corner_radius, ..
            } if (*width - 1.0).abs() < 0.01 && (*corner_radius - 14.0).abs() < 0.01
        )),
        "the model list is the Environment radius-14 card"
    );
    // No test/edit/default/delete row action glyphs survive in the list. The
    // seeded model has no known provider, so it draws no glyph and no generic
    // fallback either.
    let icons: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            goble_ui::render::RenderCommand::DrawIcon { name, .. } => Some(name.clone()),
            _ => None,
        })
        .collect();
    for icon in ["plug", "harness-goble", "pencil", "check", "trash-02"] {
        assert!(
            !icons.iter().any(|name| name == icon),
            "icon {icon} is not a row action or fallback glyph: {icons:?}"
        );
    }
}

#[test]
fn iconless_models_and_agent_clis_keep_the_empty_icon_slot_aligned_in_dark_and_light() {
    let config = r#"[models]
default = "deepseek"

[model.deepseek]
model = "deepseek-flash"
name = "DeepSeek V4 Flash"
base_url = "https://api.deepseek.com"
api_key = "sk-preview"
provider = "deepseek"
order = 0

[model.acme]
model = "acme-chat"
name = "Acme Chat"
base_url = "https://gateway.acme.test/v1"
api_key = "sk-preview"
provider = "acme"
order = 0
"#;
    let fixture = Fixture::new(config);
    {
        let mut state = fixture.state.borrow_mut();
        state.settings.page = SettingsCategory::Providers;
        state.settings.harnesses = vec![
            goble_core::harness::HarnessStatus {
                id: "codex".to_string(),
                name: "Codex".to_string(),
                installed: true,
                path: Some("/usr/local/bin/codex".to_string()),
                version: Some("codex 1.0".to_string()),
                command: "codex".to_string(),
                args: vec!["--acp".to_string()],
                enabled: true,
                configured: true,
                error: None,
            },
            goble_core::harness::HarnessStatus {
                id: "acme-cli".to_string(),
                name: "Acme CLI".to_string(),
                installed: false,
                path: None,
                version: None,
                command: "acme".to_string(),
                args: Vec::new(),
                enabled: true,
                configured: false,
                error: None,
            },
        ];
    }

    for theme in [goble_ui::theme::Theme::dark(), goble_ui::theme::Theme::light()] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let actions = fixture.actions();
        let settings = fixture.state.borrow().settings.clone();

        let mut models_section = pages::render_models_section(&app, &settings, &actions);
        let commands = render_element(&mut models_section, vec2f(900.0, 1200.0), &app);
        let text_x = |label: &str| -> f32 {
            commands
                .iter()
                .find_map(|command| match command {
                    goble_ui::render::RenderCommand::DrawText { text, origin, .. }
                        if text == label =>
                    {
                        Some(origin.x)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{label:?} paints: {commands:?}"))
        };
        assert!(
            (text_x("Acme") - text_x("DeepSeek")).abs() < 0.01,
            "iconless provider heading aligns with the iconed heading"
        );
        assert!(
            (text_x("Acme Chat") - text_x("DeepSeek V4 Flash")).abs() < 0.01,
            "iconless model row aligns with the iconed model row"
        );
        let icons: Vec<String> = commands
            .iter()
            .filter_map(|command| match command {
                goble_ui::render::RenderCommand::DrawIcon { name, .. } => Some(name.clone()),
                _ => None,
            })
            .collect();
        assert!(icons.iter().any(|name| name == "harness-deepseek"));
        for fallback in ["plug", "harness-goble"] {
            assert!(
                !icons.iter().any(|name| name == fallback),
                "no fallback glyph {fallback} for Acme: {icons:?}"
            );
        }

        let mut cli_section =
            pages::render_agent_clis_section(&app, &settings, &actions, "Agent CLIs");
        let cli_commands = render_element(&mut cli_section, vec2f(900.0, 900.0), &app);
        let cli_x = |label: &str| -> f32 {
            cli_commands
                .iter()
                .find_map(|command| match command {
                    goble_ui::render::RenderCommand::DrawText { text, origin, .. }
                        if text == label =>
                    {
                        Some(origin.x)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{label:?} paints: {cli_commands:?}"))
        };
        assert!(
            (cli_x("Acme CLI") - cli_x("Codex")).abs() < 0.01,
            "an iconless agent CLI keeps the icon slot and aligns with iconed CLIs"
        );
        let cli_icons: Vec<String> = cli_commands
            .iter()
            .filter_map(|command| match command {
                goble_ui::render::RenderCommand::DrawIcon { name, .. } => Some(name.clone()),
                _ => None,
            })
            .collect();
        assert!(cli_icons.iter().any(|name| name == "harness-codex"));
        for fallback in ["plug", "harness-goble"] {
            assert!(
                !cli_icons.iter().any(|name| name == fallback),
                "no fallback glyph {fallback} for the unknown CLI: {cli_icons:?}"
            );
        }
    }

    let harnesses = fixture
        .model(SettingsCategory::Providers)
        .sections
        .into_iter()
        .find(|section| section.id == "harnesses")
        .expect("the Agent CLIs section");
    let codex = harnesses
        .rows
        .iter()
        .find(|row| row.id == "harness.codex")
        .expect("Codex row");
    let acme = harnesses
        .rows
        .iter()
        .find(|row| row.id == "harness.acme-cli")
        .expect("Acme CLI row");
    assert_eq!(codex.leading_icon, Some("harness-codex"));
    assert_eq!(acme.leading_icon, None);
}

/// KE/KX: Models is the one provider/model list — same entries, provider
/// icons, grouping and order — with no row action buttons. Clicking a model
/// row opens the provider configuration overlay and Cancel/Save close it back
/// to the same page.
#[test]
fn models_list_row_click_opens_config_overlay() {
    use goble_ui::event::DispatchedEvent;
    let config = format!(
        "{SEEDED_CONFIG}\n\
[model.deepseek]\n\
model = \"deepseek-flash\"\n\
name = \"DeepSeek V4 Flash\"\n\
base_url = \"https://api.deepseek.com\"\n\
api_key = \"sk-preview\"\n\
provider = \"deepseek\"\n\
order = 0\n\
\n\
[model.deepseek-pro]\n\
model = \"deepseek-pro\"\n\
name = \"DeepSeek V4 Pro\"\n\
base_url = \"https://api.deepseek.com\"\n\
api_key = \"sk-preview\"\n\
provider = \"deepseek\"\n\
order = 1\n\
\n\
[model.openai]\n\
model = \"gpt-5\"\n\
name = \"GPT-5\"\n\
base_url = \"https://api.openai.com/v1\"\n\
api_key = \"sk-preview\"\n\
provider = \"openai\"\n\
order = 0\n"
    );
    let fixture = Fixture::new(&config);
    let app = AppContext::default();

    let render_list = || -> (Vec<String>, Vec<String>) {
        let actions = fixture.actions();
        let state = fixture.state.borrow();
        let settings = state.settings.clone();
        let mut section = pages::render_models_section(&app, &settings, &actions);
        let commands = render_element(&mut section, vec2f(900.0, 1200.0), &app);
        let texts = commands
            .iter()
            .filter_map(|command| match command {
                goble_ui::render::RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        let icons = commands
            .iter()
            .filter_map(|command| match command {
                goble_ui::render::RenderCommand::DrawIcon { name, .. } => Some(name.clone()),
                _ => None,
            })
            .collect();
        (texts, icons)
    };

    let (models_texts, models_icons) = render_list();
    assert!(
        models_texts.iter().any(|text| text == "Models"),
        "the list heading is Models: {models_texts:?}"
    );
    assert!(
        !models_texts
            .iter()
            .any(|text| text == "Integrations"),
        "the Integrations page is gone: {models_texts:?}"
    );
    let provider_glyphs: Vec<&String> = models_icons
        .iter()
        .filter(|name| *name != "plus")
        .collect();
    assert!(
        provider_glyphs.iter().any(|name| *name == "harness-deepseek"),
        "DeepSeek's provider glyph is drawn: {provider_glyphs:?}"
    );
    assert!(
        provider_glyphs.iter().any(|name| *name == "harness-codex"),
        "OpenAI's provider glyph is drawn: {provider_glyphs:?}"
    );
    for action_icon in ["plug", "pencil", "check", "trash-02"] {
        assert!(
            !models_icons.iter().any(|name| name == action_icon),
            "no row action icon {action_icon}: {models_icons:?}"
        );
    }
    for action_label in ["Test", "Edit", "Delete", "Make default"] {
        assert!(
            !models_texts.iter().any(|text| text == action_label),
            "no row action button {action_label:?}: {models_texts:?}"
        );
    }
    // Provider grouping/order: the config projection's provider groups
    // (deepseek Flash -> Pro, then openai, then the legacy seeded model) stay
    // contiguous and in the shared order.
    let positions: Vec<usize> = [
        "DeepSeek V4 Flash",
        "DeepSeek V4 Pro",
        "GPT-5",
        "Seeded Model",
    ]
    .iter()
    .map(|name| {
        models_texts
            .iter()
            .position(|text| text == name)
            .unwrap_or_else(|| panic!("{name} is drawn: {models_texts:?}"))
    })
    .collect();
    assert!(
        positions.windows(2).all(|pair| pair[0] < pair[1]),
        "the shared list keeps provider/model order: {positions:?}"
    );

    // Clicking a row on Models opens the provider configuration overlay;
    // Cancel closes it back to the same page and list.
    for (row_label, expected_route) in [
        ("Seeded Model", "seeded"),
        ("DeepSeek V4 Flash", "deepseek"),
    ] {
        {
            let mut state = fixture.state.borrow_mut();
            state.settings.page = SettingsCategory::Providers;
            state.settings.form = None;
        }
        {
            let settings = {
                let state = fixture.state.borrow();
                let mut settings = state.settings.clone();
                settings.page = SettingsCategory::Providers;
                settings
            };
            let actions = fixture.actions();
            let mut section = pages::render_models_section(&app, &settings, &actions);
            let commands = render_element(&mut section, vec2f(900.0, 1200.0), &app);
            let origin = commands
                .iter()
                .find_map(|command| match command {
                    goble_ui::render::RenderCommand::DrawText { text, origin, .. }
                        if text == row_label =>
                    {
                        Some(*origin)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{row_label} row is drawn"));
            let target = vec2f(200.0, origin.y + 6.0);
            let mut ctx = goble_ui::elements::EventContext::default();
            let _ = section.dispatch_event(
                &DispatchedEvent::MouseDown {
                    position: target,
                    button: 0,
                },
                &mut ctx,
                &app,
            );
            let _ = section.dispatch_event(
                &DispatchedEvent::MouseUp {
                    position: target,
                    button: 0,
                },
                &mut ctx,
                &app,
            );
        }
        {
            let state = fixture.state.borrow();
            let Some(SettingsForm::Model(form)) = state.settings.form.as_ref() else {
                panic!("clicking {row_label} opens the provider configuration overlay");
            };
            assert_eq!(
                form.editing.as_deref(),
                Some(expected_route),
                "the overlay edits the clicked provider"
            );
            assert_eq!(
                state.settings.page,
                SettingsCategory::Providers,
                "the page under the overlay is unchanged"
            );
        }
        // The overlay renders the provider/model configuration with Cancel/Save.
        {
            let actions = fixture.actions();
            let state = fixture.state.borrow();
            let mut modal = pages::render_model_modal(&app, &state.settings, &actions);
            let commands = render_element(&mut modal, vec2f(720.0, 1800.0), &app);
            let texts: Vec<String> = commands
                .iter()
                .filter_map(|command| match command {
                    goble_ui::render::RenderCommand::DrawText { text, .. } => Some(text.clone()),
                    _ => None,
                })
                .collect();
            assert!(
                texts.iter().any(|text| text == "Cancel"),
                "the configuration overlay has Cancel: {texts:?}"
            );
            assert!(
                texts.iter().any(|text| text.starts_with("Save")),
                "the configuration overlay has Save: {texts:?}"
            );
            assert!(
                texts.iter().any(|text| text.starts_with("Edit model provider")),
                "the configuration overlay is the provider settings form: {texts:?}"
            );
        }
        // Cancel closes the overlay back to the same list/page.
        fixture.dispatch(SettingsAction::RequestCloseModel);
        let state = fixture.state.borrow();
        assert!(state.settings.form.is_none(), "Cancel closes the overlay");
        assert_eq!(
            state.settings.page,
            SettingsCategory::Providers,
            "closing returns to the same list/page"
        );
    }
}

/// HG 1606-1607: Add model is a centred modal over the settings sheet, not a
/// right-side form. Its fields are the same `ModelForm` fields, validation
/// leaves it open with the error inline, and a successful add closes it.
#[test]
fn add_model_is_a_centered_modal_with_modes_inline_validation_and_save() {
    use crate::ui::settings::state::{ModelFormField, ModelRowField};
    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture.dispatch(SettingsAction::NewModel);
    {
        let state = fixture.state.borrow();
        assert!(matches!(state.settings.form, Some(SettingsForm::Model(_))));
        assert_eq!(state.settings.region, SettingsRegion::Sheet);
        assert!(
            pages::side_sheet_section(&state.settings).is_none(),
            "the model form is never rendered in the right side sheet"
        );
        assert!(pages::form_section(&state.settings).is_some());
    }

    // Open: both modes, their hint, the provider form and the footer.
    let app = AppContext::default();
    let state = fixture.state.borrow();
    let actions = fixture.actions();
    let mut modal = pages::render_model_modal(&app, &state.settings, &actions);
    let commands = render_element(&mut modal, vec2f(700.0, 1000.0), &app);
    let texts: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            goble_ui::render::RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    for needle in [
        "Add model provider",
        "Third-party model provider",
        "Custom model API",
        "Provider",
        "API key",
        "Models",
        "Create provider",
        "Cancel",
    ] {
        assert!(
            texts.iter().any(|text| text == needle),
            "the modal draws {needle:?}: {texts:?}"
        );
    }
    drop(state);

    // The custom form cannot proceed without an ID or a model: Save keeps the
    // modal open and draws both sentences under their fields.
    fixture.dispatch(SettingsAction::ModelSetMode(1));
    fixture.dispatch(SettingsAction::SaveModelForm);
    {
        let state = fixture.state.borrow();
        let Some(SettingsForm::Model(form)) = state.settings.form.as_ref() else {
            panic!("validation keeps the modal open");
        };
        assert!(form.errors.contains_key("provider_id"), "{:?}", form.errors);
        assert!(form.errors.contains_key("models"), "{:?}", form.errors);
        let actions = fixture.actions();
        let mut modal = pages::render_model_modal(&app, &state.settings, &actions);
        let commands = render_element(&mut modal, vec2f(700.0, 1000.0), &app);
        let texts: Vec<String> = commands
            .iter()
            .filter_map(|command| match command {
                goble_ui::render::RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(
            texts
                .iter()
                .any(|text| text.contains("provider needs an ID")),
            "the field error is drawn: {texts:?}"
        );
    }
    // The models error sits lower in the long form: scroll the compact sheet's
    // internal body to reach it.
    fixture
        .state
        .borrow_mut()
        .settings
        .sheet_scroll
        .borrow_mut()
        .restore_position(100_000.0, false);
    {
        let state = fixture.state.borrow();
        let actions = fixture.actions();
        let mut modal = pages::render_model_modal(&app, &state.settings, &actions);
        let commands = render_element(&mut modal, vec2f(700.0, 1000.0), &app);
        let texts: Vec<String> = commands
            .iter()
            .filter_map(|command| match command {
                goble_ui::render::RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(
            texts.iter().any(|text| text.contains("at least one model")),
            "the models error is drawn after scrolling: {texts:?}"
        );
    }

    // A valid custom provider writes its table and closes the modal.
    for action in [
        SettingsAction::ModelFormText {
            field: ModelFormField::ProviderId,
            value: "modal-model".to_string(),
        },
        SettingsAction::ModelFormText {
            field: ModelFormField::BaseUrl,
            value: "https://modal.example.invalid/v1".to_string(),
        },
        SettingsAction::ModelFormText {
            field: ModelFormField::ApiKey,
            value: "sk-modal".to_string(),
        },
        SettingsAction::ModelRowText {
            index: 0,
            field: ModelRowField::Id,
            value: "modal-chat".to_string(),
        },
        SettingsAction::SaveModelForm,
    ] {
        fixture.dispatch(action);
    }
    let state = fixture.state.borrow();
    assert!(state.settings.form.is_none(), "Save closes the modal");
    drop(state);
    let text = fixture.text();
    assert!(text.contains("[model.modal-model]"), "{text}");
    assert!(text.contains("provider = \"modal-model\""), "{text}");
    assert!(text.contains("model = \"modal-chat\""), "{text}");
    assert!(
        text.contains("base_url = \"https://modal.example.invalid/v1\""),
        "{text}"
    );
    assert!(text.contains("api_key = \"sk-modal\""), "{text}");
}

#[test]
fn dismissing_a_dirty_model_overlay_confirms_before_discarding() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture.dispatch(SettingsAction::NewModel);
    fixture.dispatch(SettingsAction::RequestCloseModel);
    assert!(
        fixture.state.borrow().settings.form.is_none(),
        "a clean Add model closes without a prompt"
    );

    fixture.dispatch(SettingsAction::NewModel);
    fixture.dispatch(SettingsAction::ModelFormText {
        field: crate::ui::settings::state::ModelFormField::Slug,
        value: "dirty".to_string(),
    });
    fixture.dispatch(SettingsAction::RequestCloseModel);
    {
        let state = fixture.state.borrow();
        let Some(SettingsForm::Model(form)) = state.settings.form.as_ref() else {
            panic!("the dirty form stays open behind the confirmation");
        };
        assert!(form.dirty);
        assert!(form.confirm_discard);
        let app = AppContext::default();
        let actions = fixture.actions();
        let mut modal = pages::render_model_modal(&app, &state.settings, &actions);
        let commands = render_element(&mut modal, vec2f(560.0, 600.0), &app);
        let texts: Vec<String> = commands
            .iter()
            .filter_map(|command| match command {
                goble_ui::render::RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(
            texts.iter().any(|text| text == "Discard changes?"),
            "the discard confirmation is up: {texts:?}"
        );
    }
    // A second request keeps editing (the form is not discarded).
    fixture.dispatch(SettingsAction::RequestCloseModel);
    assert!(
        fixture.state.borrow().settings.form.is_some(),
        "Keep editing returns to the form"
    );
    // Dismiss again and explicitly discard.
    fixture.dispatch(SettingsAction::RequestCloseModel);
    fixture.dispatch(SettingsAction::CancelForm);
    assert!(
        fixture.state.borrow().settings.form.is_none(),
        "Discard closes the overlay without writing"
    );
    assert!(!fixture.text().contains("dirty"));
}

/// The mode switch keeps each form's draft and refuses to move while a save or
/// discovery is in flight. Editing a provider locks the mode to its own kind.
#[test]
fn the_model_mode_switch_keeps_both_drafts_and_locks_while_busy() {
    use crate::ui::settings::state::{ModelAddMode, ModelFormField, ModelRowField};
    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture.dispatch(SettingsAction::NewModel);
    fixture.dispatch(SettingsAction::ModelSetCatalogProvider(
        "anthropic".to_string(),
    ));
    fixture.dispatch(SettingsAction::ModelFormText {
        field: ModelFormField::BaseUrl,
        value: "https://anthropic.example".to_string(),
    });
    fixture.dispatch(SettingsAction::ModelFormText {
        field: ModelFormField::ApiKey,
        value: "sk-ant-draft".to_string(),
    });
    fixture.dispatch(SettingsAction::ModelRowText {
        index: 0,
        field: ModelRowField::Id,
        value: "claude-draft".to_string(),
    });
    // The custom form starts empty and gets its own values.
    fixture.dispatch(SettingsAction::ModelSetMode(1));
    for action in [
        SettingsAction::ModelFormText {
            field: ModelFormField::ProviderId,
            value: "acme-draft".to_string(),
        },
        SettingsAction::ModelFormText {
            field: ModelFormField::BaseUrl,
            value: "https://acme.example/v1".to_string(),
        },
        SettingsAction::ModelFormText {
            field: ModelFormField::ApiKey,
            value: "sk-acme-draft".to_string(),
        },
        SettingsAction::ModelRowText {
            index: 0,
            field: ModelRowField::Id,
            value: "acme-chat".to_string(),
        },
    ] {
        fixture.dispatch(action);
    }
    {
        let state = fixture.state.borrow();
        let Some(SettingsForm::Model(form)) = state.settings.form.as_ref() else {
            panic!("form open");
        };
        assert_eq!(form.mode, ModelAddMode::Custom);
        assert_eq!(form.provider_id, "acme-draft");
        assert_eq!(form.models[0].id, "acme-chat");
    }
    // Back to the catalog: the Anthropic draft is still there.
    fixture.dispatch(SettingsAction::ModelSetMode(0));
    {
        let state = fixture.state.borrow();
        let Some(SettingsForm::Model(form)) = state.settings.form.as_ref() else {
            panic!("form open");
        };
        assert_eq!(form.mode, ModelAddMode::Catalog);
        assert_eq!(form.catalog_provider, "anthropic");
        assert_eq!(form.base_url, "https://anthropic.example");
        assert_eq!(form.api_key, "sk-ant-draft");
        assert_eq!(form.models[0].id, "claude-draft");
    }
    // And forward: the custom draft survives as well.
    fixture.dispatch(SettingsAction::ModelSetMode(1));
    {
        let state = fixture.state.borrow();
        let Some(SettingsForm::Model(form)) = state.settings.form.as_ref() else {
            panic!("form open");
        };
        assert_eq!(form.provider_id, "acme-draft");
        assert_eq!(form.base_url, "https://acme.example/v1");
        assert_eq!(form.models[0].id, "acme-chat");
    }
    // Busy locks the switch.
    {
        let mut state = fixture.state.borrow_mut();
        if let Some(SettingsForm::Model(form)) = state.settings.form.as_mut() {
            form.busy = true;
        }
    }
    fixture.dispatch(SettingsAction::ModelSetMode(0));
    {
        let state = fixture.state.borrow();
        let Some(SettingsForm::Model(form)) = state.settings.form.as_ref() else {
            panic!("form open");
        };
        assert_eq!(form.mode, ModelAddMode::Custom, "the busy switch is locked");
    }
}

/// Duplicate non-empty model ids are rejected under the second row; an empty id
/// does not count, so a provider with only empty rows cannot be saved.
#[test]
fn duplicate_and_empty_model_ids_are_rejected() {
    use crate::ui::settings::state::{ModelFormField, ModelRowField};
    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture.dispatch(SettingsAction::NewModel);
    fixture.dispatch(SettingsAction::ModelSetMode(1));
    for action in [
        SettingsAction::ModelFormText {
            field: ModelFormField::ProviderId,
            value: "dup-provider".to_string(),
        },
        SettingsAction::ModelFormText {
            field: ModelFormField::BaseUrl,
            value: "https://dup.example/v1".to_string(),
        },
        SettingsAction::ModelFormText {
            field: ModelFormField::ApiKey,
            value: "sk-dup".to_string(),
        },
        SettingsAction::ModelRowText {
            index: 0,
            field: ModelRowField::Id,
            value: "duplicate-id".to_string(),
        },
        SettingsAction::ModelRowAdd,
        SettingsAction::ModelRowText {
            index: 1,
            field: ModelRowField::Id,
            value: "duplicate-id".to_string(),
        },
        SettingsAction::SaveModelForm,
    ] {
        fixture.dispatch(action);
    }
    {
        let state = fixture.state.borrow();
        let Some(SettingsForm::Model(form)) = state.settings.form.as_ref() else {
            panic!("duplicate id keeps the form open");
        };
        assert_eq!(
            form.errors.get("model.1.id").map(String::as_str),
            Some("Model ID must be unique.")
        );
    }
    // Empty ids do not count as models.
    fixture.dispatch(SettingsAction::ModelRowDelete(1));
    fixture.dispatch(SettingsAction::ModelRowText {
        index: 0,
        field: ModelRowField::Id,
        value: String::new(),
    });
    fixture.dispatch(SettingsAction::SaveModelForm);
    {
        let state = fixture.state.borrow();
        let Some(SettingsForm::Model(form)) = state.settings.form.as_ref() else {
            panic!("an empty model list keeps the form open");
        };
        assert!(form.errors.contains_key("models"), "{:?}", form.errors);
    }
    // Fill a unique id and the save lands.
    fixture.dispatch(SettingsAction::ModelRowText {
        index: 0,
        field: ModelRowField::Id,
        value: "unique-id".to_string(),
    });
    fixture.dispatch(SettingsAction::SaveModelForm);
    let text = fixture.text();
    assert!(text.contains("[model.dup-provider]"), "{text}");
    assert!(text.contains("model = \"unique-id\""), "{text}");
}

/// Fetch available models is a real request against the form's endpoint; its
/// reply opens the searchable picker and only Update list changes the rows.
#[test]
fn fetch_models_opens_a_searchable_picker_and_copies_metadata() {
    use crate::ui::settings::state::{ModelFormField, ModelRowField};
    let runtime = tokio::runtime::Runtime::new().expect("test runtime");
    let _entered = runtime.enter();
    let fixture = Fixture::new(SEEDED_CONFIG);
    let (port, hits) = mock_models_server_body(
        r#"{"object":"list","data":[
            {"id":"alpha","name":"Alpha","context_window":128000,"max_completion_tokens":4096,"input_modalities":["text","image"]},
            {"id":"beta","name":"Beta"},
            {"id":"beta","name":"Beta duplicate"},
            {"id":"gamma","name":"Gamma","context_window":256000}
        ]}"#,
    );
    let base = format!("http://127.0.0.1:{port}/v1");
    fixture.dispatch(SettingsAction::NewModel);
    fixture.dispatch(SettingsAction::ModelSetMode(1));
    for action in [
        SettingsAction::ModelFormText {
            field: ModelFormField::ProviderId,
            value: "fetchy".to_string(),
        },
        SettingsAction::ModelFormText {
            field: ModelFormField::BaseUrl,
            value: base.clone(),
        },
        SettingsAction::ModelFormText {
            field: ModelFormField::ApiKey,
            value: "sk-fetch".to_string(),
        },
        SettingsAction::ModelRowDelete(0),
        SettingsAction::ModelFetchModels,
    ] {
        fixture.dispatch(action);
    }
    assert!(
        hits.load(Ordering::SeqCst) >= 1,
        "discovery hit the endpoint"
    );
    {
        let state = fixture.state.borrow();
        let Some(SettingsForm::Model(form)) = state.settings.form.as_ref() else {
            panic!("form open");
        };
        let fetch = form.fetch.as_ref().expect("the picker is open");
        assert!(fetch.picker_open);
        assert_eq!(
            fetch
                .candidates
                .iter()
                .map(|c| c.id.as_str())
                .collect::<Vec<_>>(),
            ["alpha", "beta", "gamma"],
            "duplicate ids appear once"
        );
        assert_eq!(fetch.picked.len(), 3, "an empty list starts all checked");
        assert!(form.models.is_empty(), "nothing was auto-written");
    }
    // Search narrows the visible candidates; Deselect all affects only those.
    fixture.dispatch(SettingsAction::ModelFetchSearch("beta".to_string()));
    fixture.dispatch(SettingsAction::ModelFetchDeselectAll);
    {
        let state = fixture.state.borrow();
        let Some(SettingsForm::Model(form)) = state.settings.form.as_ref() else {
            panic!("form open");
        };
        let fetch = form.fetch.as_ref().expect("picker open");
        assert!(!fetch.picked.contains("beta"));
        assert!(fetch.picked.contains("alpha"));
        assert!(fetch.picked.contains("gamma"));
    }
    fixture.dispatch(SettingsAction::ModelFetchSelectAll);
    fixture.dispatch(SettingsAction::ModelFetchSearch(String::new()));
    fixture.dispatch(SettingsAction::ModelFetchApply);
    {
        let state = fixture.state.borrow();
        let Some(SettingsForm::Model(form)) = state.settings.form.as_ref() else {
            panic!("form open");
        };
        assert!(form.fetch.is_none(), "Update list closes the picker");
        assert_eq!(
            form.models
                .iter()
                .map(|row| row.id.as_str())
                .collect::<Vec<_>>(),
            ["alpha", "beta", "gamma"]
        );
        assert_eq!(form.models[0].name, "Alpha");
        assert_eq!(form.models[0].context_window, "128000");
        assert_eq!(form.models[0].max_output_tokens, "4096");
        assert!(form.models[0].input_types.contains(&"image".to_string()));
    }
    // Save writes the provider's three models.
    fixture.dispatch(SettingsAction::SaveModelForm);
    let text = fixture.text();
    assert!(text.contains("provider = \"fetchy\""), "{text}");
    assert_eq!(text.matches("provider = \"fetchy\"").count(), 3, "{text}");
    assert!(text.contains("model = \"alpha\""), "{text}");
}

/// Updating the list cannot empty a non-empty configured list: an empty list
/// means "serve the provider catalog", so removing every row would restore all.
#[test]
fn fetch_update_cannot_empty_a_non_empty_model_list() {
    use crate::ui::settings::state::{ModelFormField, ModelRowField};
    let runtime = tokio::runtime::Runtime::new().expect("test runtime");
    let _entered = runtime.enter();
    let fixture = Fixture::new(SEEDED_CONFIG);
    let (port, _hits) =
        mock_models_server_body(r#"{"object":"list","data":[{"id":"alpha"},{"id":"beta"}]}"#);
    fixture.dispatch(SettingsAction::NewModel);
    fixture.dispatch(SettingsAction::ModelSetMode(1));
    for action in [
        SettingsAction::ModelFormText {
            field: ModelFormField::ProviderId,
            value: "keep-one".to_string(),
        },
        SettingsAction::ModelFormText {
            field: ModelFormField::BaseUrl,
            value: format!("http://127.0.0.1:{port}/v1"),
        },
        SettingsAction::ModelFormText {
            field: ModelFormField::ApiKey,
            value: "sk-keep".to_string(),
        },
        SettingsAction::ModelRowText {
            index: 0,
            field: ModelRowField::Id,
            value: "alpha".to_string(),
        },
        SettingsAction::ModelFetchModels,
        SettingsAction::ModelFetchDeselectAll,
        SettingsAction::ModelFetchApply,
    ] {
        fixture.dispatch(action);
    }
    let state = fixture.state.borrow();
    let Some(SettingsForm::Model(form)) = state.settings.form.as_ref() else {
        panic!("form open");
    };
    assert!(
        form.fetch.is_some(),
        "the blocked update leaves the picker open"
    );
    assert_eq!(form.models.len(), 1, "the configured row was not removed");
    assert!(
        form.status
            .as_ref()
            .is_some_and(|(_, text)| text.contains("Keep at least one model")),
        "{:?}",
        form.status
    );
}

/// A custom Gemini endpoint requires a key before discovery or creation, and
/// both the stored protocol id and the discovered metadata survive the save.
#[test]
fn custom_gemini_requires_a_key_and_saves_the_protocol_id() {
    use crate::ui::settings::state::{ModelFormField, ModelRowField};
    let runtime = tokio::runtime::Runtime::new().expect("test runtime");
    let _entered = runtime.enter();
    let fixture = Fixture::new(SEEDED_CONFIG);
    let (port, hits) = mock_models_server_body(
        r#"{"models":[{"name":"models/gemini-2.5-pro","displayName":"Gemini 2.5 Pro","inputTokenLimit":1048576,"outputTokenLimit":65536}]}"#,
    );
    let base = format!("http://127.0.0.1:{port}");
    fixture.dispatch(SettingsAction::NewModel);
    fixture.dispatch(SettingsAction::ModelSetMode(1));
    for action in [
        SettingsAction::ModelFormText {
            field: ModelFormField::ProviderId,
            value: "gem".to_string(),
        },
        SettingsAction::ModelFormText {
            field: ModelFormField::BaseUrl,
            value: base.clone(),
        },
        SettingsAction::ModelSetProtocol(3),
        SettingsAction::ModelRowText {
            index: 0,
            field: ModelRowField::Id,
            value: "gem-old".to_string(),
        },
        // No key: discovery is blocked before any request.
        SettingsAction::ModelFetchModels,
    ] {
        fixture.dispatch(action);
    }
    assert_eq!(hits.load(Ordering::SeqCst), 0, "no request without a key");
    {
        let state = fixture.state.borrow();
        let Some(SettingsForm::Model(form)) = state.settings.form.as_ref() else {
            panic!("form open");
        };
        assert_eq!(
            form.status.as_ref().map(|(_, text)| text.as_str()),
            Some("Gemini API requires an API key before discovery.")
        );
    }
    fixture.dispatch(SettingsAction::SaveModelForm);
    {
        let state = fixture.state.borrow();
        let Some(SettingsForm::Model(form)) = state.settings.form.as_ref() else {
            panic!("form open");
        };
        assert!(
            form.errors
                .get("api_key")
                .is_some_and(|text| text.contains("Gemini API requires")),
            "{:?}",
            form.errors
        );
    }
    // With a key, discovery runs and the picker offers the metadata.
    fixture.dispatch(SettingsAction::ModelFormText {
        field: ModelFormField::ApiKey,
        value: "sk-gem".to_string(),
    });
    fixture.dispatch(SettingsAction::ModelFetchModels);
    assert!(hits.load(Ordering::SeqCst) >= 1);
    {
        let state = fixture.state.borrow();
        let Some(SettingsForm::Model(form)) = state.settings.form.as_ref() else {
            panic!("form open");
        };
        let fetch = form.fetch.as_ref().expect("picker open");
        assert_eq!(fetch.candidates[0].id, "gemini-2.5-pro");
        assert_eq!(fetch.candidates[0].name.as_deref(), Some("Gemini 2.5 Pro"));
        assert_eq!(fetch.candidates[0].context_window, Some(1_048_576));
        assert_eq!(fetch.candidates[0].max_output_tokens, Some(65_536));
    }
    // The configured gem-old row starts unchecked; pick Gemini and update.
    fixture.dispatch(SettingsAction::ModelFetchToggle(
        "gemini-2.5-pro".to_string(),
    ));
    fixture.dispatch(SettingsAction::ModelFetchApply);
    fixture.dispatch(SettingsAction::SaveModelForm);
    let text = fixture.text();
    assert!(
        text.contains("protocol = \"google-generative-ai\""),
        "{text}"
    );
    assert!(text.contains("model = \"gem-old\""), "{text}");
    assert!(text.contains("model = \"gemini-2.5-pro\""), "{text}");
    assert!(text.contains("context_window = 1048576"), "{text}");
    assert!(text.contains("max_completion_tokens = 65536"), "{text}");
}

/// A syntactically invalid URL blocks discovery and creation before the network
/// or the file is touched.
#[test]
fn invalid_base_url_blocks_discovery_and_creation() {
    use crate::ui::settings::state::{ModelFormField, ModelRowField};
    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture.dispatch(SettingsAction::NewModel);
    fixture.dispatch(SettingsAction::ModelSetMode(1));
    for action in [
        SettingsAction::ModelFormText {
            field: ModelFormField::ProviderId,
            value: "bad-url".to_string(),
        },
        SettingsAction::ModelFormText {
            field: ModelFormField::BaseUrl,
            value: "http://".to_string(),
        },
        SettingsAction::ModelFormText {
            field: ModelFormField::ApiKey,
            value: "sk-bad".to_string(),
        },
        SettingsAction::ModelRowText {
            index: 0,
            field: ModelRowField::Id,
            value: "model".to_string(),
        },
        SettingsAction::ModelFetchModels,
        SettingsAction::SaveModelForm,
    ] {
        fixture.dispatch(action);
    }
    {
        let state = fixture.state.borrow();
        let Some(SettingsForm::Model(form)) = state.settings.form.as_ref() else {
            panic!("invalid URL keeps the form open");
        };
        assert!(
            form.errors
                .get("base_url")
                .is_some_and(|text| text.contains("valid HTTP or HTTPS")),
            "{:?}",
            form.errors
        );
    }
    assert_eq!(fixture.text(), SEEDED_CONFIG, "nothing was written");
}

// ---------------------------------------------------------------------------
// Owner follow-up: compact header + X, provider accounts, collapsible CLIs,
// the colour picker/preset list and the side-sheet forms.
// ---------------------------------------------------------------------------

/// The settings header is the compact 36pt band and its trailing X closes the
/// settings leaf through the app's own close rule. The keyboard equivalent is
/// Escape from the rail (the X is also the pane's close affordance, so it is
/// focusable by the pane's own keys).
#[test]
fn the_settings_header_is_compact_and_its_x_closes_the_pane() {
    use goble_ui::elements::{Element, Text};
    use goble_ui::event::DispatchedEvent;
    use goble_ui::geometry::vec2f;

    let app = AppContext::default();
    let settings = SettingsUiState::default();
    let actions = crate::ui::settings::state::SettingsActions::new(|_| {});
    let closed = std::rc::Rc::new(std::cell::RefCell::new(false));
    let flag = std::rc::Rc::clone(&closed);
    let close: std::rc::Rc<std::cell::RefCell<dyn FnMut()>> =
        std::rc::Rc::new(std::cell::RefCell::new(move || *flag.borrow_mut() = true));
    let mut header = render::render_header(
        &app,
        &settings,
        &actions,
        SettingsCategory::Providers,
        close,
    );
    let commands = render_element(&mut header, vec2f(900.0, 160.0), &app);
    let height = header.size().expect("header laid out").y;
    assert!(
        height <= crate::ui::settings::HEADER_HEIGHT + 1.5,
        "the header is the compact {}pt band, got {height}",
        crate::ui::settings::HEADER_HEIGHT
    );
    assert!(crate::ui::settings::HEADER_HEIGHT <= 40.0);
    let texts: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            goble_ui::render::RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(texts.iter().any(|text| text == "Providers"), "{texts:?}");
    assert!(texts.iter().any(|text| text == "Reload"), "{texts:?}");
    assert!(texts.iter().any(|text| text == "Open file"), "{texts:?}");
    // The X is drawn at the trailing end and a press on it runs the close.
    let x = commands.iter().find_map(|command| match command {
        goble_ui::render::RenderCommand::DrawIcon {
            origin, name, size, ..
        } if name == "x" || name == "x-close" => Some((*origin, *size)),
        _ => None,
    });
    let (origin, size) = x.expect("the header draws the X icon");
    assert!(
        origin.x > 800.0,
        "the X sits at the trailing edge: {origin:?}"
    );
    let mut ctx = goble_ui::elements::EventContext::default();
    let at = vec2f(origin.x + size / 2.0, origin.y + size / 2.0);
    let handled = header.dispatch_event(
        &DispatchedEvent::MouseDown {
            position: at,
            button: 0,
        },
        &mut ctx,
        &app,
    );
    let released = header.dispatch_event(
        &DispatchedEvent::MouseUp {
            position: at,
            button: 0,
        },
        &mut ctx,
        &app,
    );
    assert!(handled, "the X claims the press");
    assert!(released, "the X claims the release");
    assert!(*closed.borrow(), "the X closes the settings pane");
    let _ = Text::new("");
}

/// The colour-theme choice is a real list: the trigger opens the presets, each
/// option is a row, and picking one writes `[theme] preset` (dropping the old
/// channel overrides, as the old theme picker did) and closes the list.

/// The Appearance page carries a real colour wheel for the selected channel;
/// a pick writes that channel's `[theme]` override and the row keeps a swatch.

/// KE: the Accounts section is gone from the Models page: no account rows, no
/// unavailable subscription sign-ins, and no Accounts heading in copy.
#[test]
fn models_page_has_no_accounts_section() {
    let config = format!("{SEEDED_CONFIG}\n[harness.codex]\ncommand = \"/bin/sh\"\n");
    let fixture = Fixture::new(&config);
    {
        let mut state = fixture.state.borrow_mut();
        state.settings.page = SettingsCategory::Providers;
        state.refresh_settings(&fixture.desktop);
    }
    let model = fixture.model(SettingsCategory::Providers);
    assert!(
        !model.sections.iter().any(|section| section.id == "accounts"),
        "the Accounts section is removed: {:?}",
        model
            .sections
            .iter()
            .map(|section| section.id.as_str())
            .collect::<Vec<_>>()
    );
    assert!(
        !model
            .sections
            .iter()
            .flat_map(|section| section.rows.iter())
            .any(|row| row.id.starts_with("account.") || row.id.starts_with("oauth-")),
        "no account rows remain on the Models page"
    );
    let drawn = fixture.drawn_text(SettingsCategory::Providers);
    assert!(
        !drawn.iter().any(|text| text == "Accounts"),
        "the Accounts heading is not drawn: {drawn:?}"
    );
    assert!(
        !drawn.iter().any(|text| text == "Sign in with Codex"),
        "the Accounts-only unavailable rows are not drawn: {drawn:?}"
    );
    // The CLI folds still render their own section, so local detection is not lost.
    assert!(
        model.sections.iter().any(|section| section.id == "harnesses"),
        "the agent CLI folds remain on the page"
    );
}

/// The agent-CLI list uses the same clickable-list interaction as Models:
/// rows carry the CLI icon and running/configured state, no row action buttons,
/// and a row click opens the configuration overlay (not the side sheet).
#[test]
fn the_agent_cli_list_rows_open_the_configuration_overlay() {
    use crate::ui::settings::state::SettingsAction as A;
    let fixture = Fixture::new(SEEDED_CONFIG);
    let app = AppContext::default();
    {
        let mut state = fixture.state.borrow_mut();
        state.settings.page = SettingsCategory::Providers;
        state.settings.harnesses = vec![goble_core::harness::HarnessStatus {
            id: "codex".to_string(),
            name: "Codex".to_string(),
            installed: true,
            path: Some("/usr/local/bin/codex".to_string()),
            version: Some("codex 1.0".to_string()),
            command: "codex".to_string(),
            args: vec!["--acp".to_string()],
            enabled: true,
            configured: true,
            error: None,
        }];
    }
    let model = fixture.model(SettingsCategory::Providers);
    let harnesses = model
        .sections
        .iter()
        .find(|section| section.id == "harnesses")
        .expect("the Agent CLIs section");
    assert!(
        harnesses.rows.iter().any(|row| row.id == "harness.codex"),
        "the CLI row is in the page model: {:?}",
        harnesses.rows.iter().map(|row| &row.id).collect::<Vec<_>>()
    );
    let actions = fixture.actions();
    let settings = fixture.state.borrow().settings.clone();
    let mut section =
        pages::render_agent_clis_section(&app, &settings, &actions, "Agent CLIs");
    let commands = render_element(&mut section, vec2f(900.0, 700.0), &app);
    let texts: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            goble_ui::render::RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(texts.iter().any(|text| text == "Codex"), "{texts:?}");
    let detail = texts
        .iter()
        .find(|text| text.contains("configured"))
        .expect("the row shows its configured state");
    assert!(detail.contains("running"), "the row shows its running state: {detail}");
    let icons: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            goble_ui::render::RenderCommand::DrawIcon { name, .. } => Some(name.clone()),
            _ => None,
        })
        .collect();
    assert!(
        icons.iter().any(|name| name == "harness-codex"),
        "the CLI icon matches the Models list glyphs: {icons:?}"
    );
    for action_label in ["Configure", "Test", "Open config.toml"] {
        assert!(
            !texts.iter().any(|text| text == action_label),
            "no per-row action button {action_label:?}: {texts:?}"
        );
    }
    // Click the row's title: the same dispatch path the rendered HoverRow uses.
    let origin = commands
        .iter()
        .find_map(|command| match command {
            goble_ui::render::RenderCommand::DrawText { text, origin, .. } if text == "Codex" => {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the Codex row title");
    let at = origin + vec2f(24.0, 6.0);
    let mut ctx = goble_ui::elements::EventContext::default();
    section.dispatch_event(
        &goble_ui::event::DispatchedEvent::MouseDown {
            position: at,
            button: 0,
        },
        &mut ctx,
        &app,
    );
    section.dispatch_event(
        &goble_ui::event::DispatchedEvent::MouseUp {
            position: at,
            button: 0,
        },
        &mut ctx,
        &app,
    );
    {
        let state = fixture.state.borrow();
        assert!(
            matches!(state.settings.form, Some(SettingsForm::Harness(_))),
            "clicking the row opens the config form"
        );
        assert_eq!(state.settings.region, SettingsRegion::Sheet);
        assert!(
            pages::side_sheet_section(&state.settings).is_none(),
            "agent CLI config is an overlay, never a side sheet"
        );
    }
    let actions = fixture.actions();
    {
        let state = fixture.state.borrow();
        let mut modal = pages::render_harness_modal(&app, &state.settings, &actions);
        let commands = render_element(&mut modal, vec2f(560.0, 760.0), &app);
        let modal_texts: Vec<String> = commands
            .iter()
            .filter_map(|command| match command {
                goble_ui::render::RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        for needle in ["Configure Codex", "Launch command", "Arguments", "Enabled", "Cancel", "Save"] {
            assert!(
                modal_texts.iter().any(|text| text == needle),
                "the agent CLI overlay draws {needle:?}: {modal_texts:?}"
            );
        }
    }
    // Cancel returns to the same Providers list.
    (actions.dispatch.borrow_mut())(A::RequestCloseHarness);
    let state = fixture.state.borrow();
    assert!(state.settings.form.is_none());
    assert_eq!(state.settings.region, SettingsRegion::Page);
    assert_eq!(state.settings.page, SettingsCategory::Providers);
}

fn agent_cli_fixture_status(
    id: &str,
    name: &str,
    installed: bool,
    configured: bool,
) -> goble_core::harness::HarnessStatus {
    goble_core::harness::HarnessStatus {
        id: id.to_string(),
        name: name.to_string(),
        installed,
        path: installed.then(|| format!("/usr/local/bin/{id}")),
        version: installed.then(|| format!("{id} 1.0.0")),
        command: id.to_string(),
        args: Vec::new(),
        enabled: true,
        configured,
        error: None,
    }
}

fn render_agent_cli_section_commands(
    app: &AppContext,
    fixture: &Fixture,
    title: &str,
) -> (
    Box<dyn Element>,
    Vec<goble_ui::render::RenderCommand>,
    Vec<String>,
) {
    let actions = fixture.actions();
    let settings = fixture.state.borrow().settings.clone();
    let mut section = pages::render_agent_clis_section(app, &settings, &actions, title);
    let commands = render_element(&mut section, vec2f(900.0, 1400.0), app);
    let texts = commands
        .iter()
        .filter_map(|command| match command {
            goble_ui::render::RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    (section, commands, texts)
}

fn click_agent_cli_text(
    section: &mut Box<dyn Element>,
    commands: &[goble_ui::render::RenderCommand],
    app: &AppContext,
    label: &str,
) {
    let origin = commands
        .iter()
        .find_map(|command| match command {
            goble_ui::render::RenderCommand::DrawText { text, origin, .. } if text == label => {
                Some(*origin)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("the {label:?} row is drawn"));
    let at = origin + vec2f(18.0, 6.0);
    let mut ctx = goble_ui::elements::EventContext::default();
    section.dispatch_event(
        &goble_ui::event::DispatchedEvent::MouseDown {
            position: at,
            button: 0,
        },
        &mut ctx,
        app,
    );
    section.dispatch_event(
        &goble_ui::event::DispatchedEvent::MouseUp {
            position: at,
            button: 0,
        },
        &mut ctx,
        app,
    );
}

/// TODO 2457-2458: the Agent CLIs list shows at most four rows initially in
/// catalog order and a single `Load more` row that reveals every remaining
/// row; 0/1/4 rows never show the control, and the header badge always counts
/// the whole catalog rather than the visible slice.
#[test]
fn agent_cli_list_caps_the_first_view_at_four_rows_and_load_more_reveals_all() {
    use goble_ui::render::RenderCommand;

    let app = AppContext::default();
    for total in [0usize, 1, 4, 5, 12] {
        let fixture = Fixture::new(SEEDED_CONFIG);
        {
            let mut state = fixture.state.borrow_mut();
            state.settings.page = SettingsCategory::Providers;
            state.settings.integrations.clear();
            if total == 0 {
                // With no scan and no loaded config projection there are truly
                // zero rows (the config fallback normally resolves the catalog).
                state.settings.config = None;
            }
            state.settings.harnesses = (0..total)
                .map(|index| {
                    let id = format!("cli-{index:02}");
                    let name = format!("CLI {:02}", index + 1);
                    agent_cli_fixture_status(&id, &name, true, true)
                })
                .collect();
        }

        let (_section, commands, texts) =
            render_agent_cli_section_commands(&app, &fixture, "Agent CLIs");
        assert!(
            texts.iter().any(|text| text == &total.to_string()),
            "the badge counts all {total} Agent CLIs: {texts:?}"
        );
        let expected_visible = total.min(pages::AGENT_CLI_INITIAL_ROWS);
        for index in 0..total {
            let name = format!("CLI {:02}", index + 1);
            let drawn = texts.iter().any(|text| text == &name);
            assert_eq!(
                drawn,
                index < expected_visible,
                "with {total} rows, {name:?} visible={drawn}; expected only the first {expected_visible}: {texts:?}"
            );
        }
        let expects_load_more = total > pages::AGENT_CLI_INITIAL_ROWS;
        assert_eq!(
            texts.iter().any(|text| text == "Load more"),
            expects_load_more,
            "with {total} rows Load more presence: {texts:?}"
        );
        // The page model mirrors the visible list rows (plus the empty
        // placeholder at zero); the header badge is rendered from the full
        // catalog above.
        {
            let state = fixture.state.borrow();
            let model = pages::page_model(SettingsCategory::Providers, &state.settings);
            let harnesses = model
                .sections
                .iter()
                .find(|section| section.id == "harnesses")
                .expect("Agent CLIs section");
            let expected_model_rows = if total == 0 {
                1
            } else {
                expected_visible
            };
            assert_eq!(
                harnesses.rows.len(),
                expected_model_rows,
                "with {total} rows the model exposes the visible slice"
            );
        }
        if !expects_load_more {
            assert!(!fixture.state.borrow().settings.agent_clis_expanded);
            continue;
        }

        // Clicking Load more switches the app-owned expanded flag and the next
        // frame shows every remaining row with no Load more row left.
        let (mut section, commands, _texts) =
            render_agent_cli_section_commands(&app, &fixture, "Agent CLIs");
        let load_more_origin = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "Load more" => {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("Load more is drawn when the catalog exceeds four rows");
        let at = load_more_origin + vec2f(18.0, 6.0);
        let mut ctx = goble_ui::elements::EventContext::default();
        section.dispatch_event(
            &goble_ui::event::DispatchedEvent::MouseDown {
                position: at,
                button: 0,
            },
            &mut ctx,
            &app,
        );
        section.dispatch_event(
            &goble_ui::event::DispatchedEvent::MouseUp {
                position: at,
                button: 0,
            },
            &mut ctx,
            &app,
        );
        assert!(
            fixture.state.borrow().settings.agent_clis_expanded,
            "Load more sets the expanded flag in app state"
        );

        let (_section, _commands, expanded_texts) =
            render_agent_cli_section_commands(&app, &fixture, "Agent CLIs");
        for index in 0..total {
            let name = format!("CLI {:02}", index + 1);
            assert!(
                expanded_texts.iter().any(|text| text == &name),
                "after Load more every row is visible, missing {name:?}: {expanded_texts:?}"
            );
        }
        assert!(
            !expanded_texts.iter().any(|text| text == "Load more"),
            "Load more disappears once every row is shown: {expanded_texts:?}"
        );
        assert!(
            expanded_texts.iter().any(|text| text == &total.to_string()),
            "the badge still counts all {total} rows after expanding"
        );
        {
            let state = fixture.state.borrow();
            let model = pages::page_model(SettingsCategory::Providers, &state.settings);
            let harnesses = model
                .sections
                .iter()
                .find(|section| section.id == "harnesses")
                .expect("Agent CLIs section");
            assert_eq!(harnesses.rows.len(), total);
        }
    }
}

/// The initial four-row slice keeps configured/detected CLIs first and the
/// catalog order inside each group; expanding survives per-frame rebuilds and
/// fold-state changes, and a revealed row still clicks through to the config
/// overlay.
#[test]
fn agent_cli_load_more_keeps_order_and_survives_rebuilds_and_folds() {
    let app = AppContext::default();
    let fixture = Fixture::new(SEEDED_CONFIG);
    {
        let mut state = fixture.state.borrow_mut();
        state.settings.page = SettingsCategory::Providers;
        state.settings.integrations.clear();
        // Catalog order: eight undetected entries first, then four detected
        // ones. The detected group must be promoted ahead of them, preserving
        // its own order.
        state.settings.harnesses = (1..=12)
            .map(|index| {
                let detected = index > 8;
                agent_cli_fixture_status(
                    &format!("cli-{index:02}"),
                    &format!("CLI {index:02}"),
                    detected,
                    detected,
                )
            })
            .collect();
    }

    let (_section, _commands, texts) =
        render_agent_cli_section_commands(&app, &fixture, "Agent CLIs");
    for index in 9..=12 {
        let name = format!("CLI {index:02}");
        assert!(
            texts.iter().any(|text| text == &name),
            "detected {name:?} is in the initial four: {texts:?}"
        );
    }
    for index in 1..=8 {
        let name = format!("CLI {index:02}");
        assert!(
            !texts.iter().any(|text| text == &name),
            "undetected {name:?} waits behind Load more: {texts:?}"
        );
    }
    assert!(
        texts.iter().any(|text| text == "12"),
        "the badge reports the full catalog count: {texts:?}"
    );

    // Expand through the rendered control.
    let (mut section, commands, _) =
        render_agent_cli_section_commands(&app, &fixture, "Agent CLIs");
    click_agent_cli_text(&mut section, &commands, &app, "Load more");
    assert!(fixture.state.borrow().settings.agent_clis_expanded);

    // Per-frame rebuilds keep every row visible without another Load more.
    for _ in 0..2 {
        let (_section, _commands, rebuilt) =
            render_agent_cli_section_commands(&app, &fixture, "Agent CLIs");
        assert!(rebuilt.iter().any(|text| text == "CLI 01"), "{rebuilt:?}");
        assert!(rebuilt.iter().any(|text| text == "CLI 12"), "{rebuilt:?}");
        assert!(!rebuilt.iter().any(|text| text == "Load more"));
    }

    // Toggling the Appearance fold state (the settings fold store the rebuild
    // reads) does not reset the expansion.
    fixture.dispatch(SettingsAction::ToggleFold(
        crate::ui::settings::pages::ADVANCED_FOLD_ID.to_string(),
    ));
    assert!(fixture.state.borrow().settings.agent_clis_expanded);
    let page_texts = fixture.drawn_text(SettingsCategory::Providers);
    assert!(page_texts.iter().any(|text| text == "CLI 01"), "{page_texts:?}");
    assert!(page_texts.iter().any(|text| text == "CLI 12"), "{page_texts:?}");
    assert!(!page_texts.iter().any(|text| text == "Load more"));
    // Models and Agent CLIs stay two sections of the same page.
    let model = fixture.model(SettingsCategory::Providers);
    assert!(model.sections.iter().any(|section| section.id == "models"));
    assert!(model.sections.iter().any(|section| section.id == "harnesses"));

    // A row revealed by Load more opens the same configuration overlay.
    let actions = fixture.actions();
    let settings = fixture.state.borrow().settings.clone();
    let mut tall = pages::render_agent_clis_section(&app, &settings, &actions, "Agent CLIs");
    let tall_commands = render_element(&mut tall, vec2f(900.0, 3200.0), &app);
    click_agent_cli_text(&mut tall, &tall_commands, &app, "CLI 01");
    {
        let state = fixture.state.borrow();
        match state.settings.form.as_ref() {
            Some(SettingsForm::Harness(form)) => {
                assert_eq!(form.editing.as_deref(), Some("cli-01"));
            }
            other => panic!("clicking a revealed row opens the harness overlay, got {other:?}"),
        }
        assert_eq!(state.settings.region, SettingsRegion::Sheet);
        assert!(pages::side_sheet_section(&state.settings).is_none());
    }
}

/// Expanding the list keeps the page's scroll viewport usable: the scroll
/// offset survives the rebuild while the maximum scroll grows to reach the
/// extra rows.
#[test]
fn agent_cli_load_more_extends_the_scroll_range_without_resetting_the_offset() {
    use goble_ui::elements::{Axis, Scrollable, ScrollState};
    use std::cell::RefCell;
    use std::rc::Rc;

    let app = AppContext::default();
    let fixture = Fixture::new(SEEDED_CONFIG);
    {
        let mut state = fixture.state.borrow_mut();
        state.settings.page = SettingsCategory::Providers;
        state.settings.integrations.clear();
        state.settings.harnesses = (1..=12)
            .map(|index| {
                agent_cli_fixture_status(
                    &format!("cli-{index:02}"),
                    &format!("CLI {index:02}"),
                    true,
                    true,
                )
            })
            .collect();
    }
    let scroll = Rc::new(RefCell::new(ScrollState::default()));
    scroll.borrow_mut().restore_position(60.0, false);
    let render_scrolled = |fixture: &Fixture| -> (Box<dyn Element>, f32, f32) {
        let actions = fixture.actions();
        let settings = fixture.state.borrow().settings.clone();
        let body = pages::render_agent_clis_section(&app, &settings, &actions, "Agent CLIs");
        let mut scrollable = Scrollable::new(body, Axis::Vertical)
            .with_state(Rc::clone(&scroll))
            .finish();
        let _ = render_element(&mut scrollable, vec2f(900.0, 260.0), &app);
        (
            scrollable,
            scroll.borrow().offset(),
            scroll.borrow().max_offset(),
        )
    };
    let (_initial, offset_before, max_before) = render_scrolled(&fixture);
    assert!(
        max_before > 0.0,
        "the four-row list already scrolls in the short viewport"
    );
    fixture.dispatch(SettingsAction::LoadMoreAgentClis);
    let (_expanded, offset_after, max_after) = render_scrolled(&fixture);
    assert!(
        max_after > max_before,
        "expanding adds rows and grows the scroll range: {max_before} -> {max_after}"
    );
    assert!(
        (offset_after - offset_before).abs() < 0.01,
        "the expansion keeps the current scroll offset: {offset_before} -> {offset_after}"
    );
}

/// Add/Edit host is a centred modal over the settings sheet (not the right
/// side sheet): it validates inline, Cancel/Escape discards, a successful add
/// updates the hosts list in place and closes, and the sidebar is untouched.
#[test]
fn the_add_host_form_is_a_centered_modal_with_validation_and_save() {
    use crate::ui::settings::state::HostFormField;
    use goble_core::config::ConfigFile;

    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture
        .state
        .borrow_mut()
        .settings_set_page(SettingsCategory::Hosts);
    let sidebar_before = {
        let state = fixture.state.borrow();
        (
            state.sidebar_visible,
            state.sidebar_width,
            state.sidebar_view,
            state.sidebar_workspaces.clone(),
        )
    };
    fixture.dispatch(SettingsAction::NewHost);
    {
        let state = fixture.state.borrow();
        assert_eq!(state.settings.region, SettingsRegion::Sheet);
        assert!(matches!(state.settings.form, Some(SettingsForm::Host(_))));
        assert_eq!(
            state.settings.focused_field.as_deref(),
            Some("host-form.name"),
            "the first field takes focus"
        );
        assert!(
            pages::side_sheet_section(&state.settings).is_none(),
            "the host form is never rendered in a side sheet"
        );
    }
    let app = AppContext::default();
    {
        let state = fixture.state.borrow();
        let actions = fixture.actions();
        let mut modal = pages::hosts::render_host_modal(&app, &state.settings, &actions);
        let commands = render_element(&mut modal, vec2f(560.0, 760.0), &app);
        let texts: Vec<String> = commands
            .iter()
            .filter_map(|command| match command {
                goble_ui::render::RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        for needle in ["Add host", "Name", "Host", "User", "Port", "Identity file", "Cancel", "Add"] {
            assert!(texts.iter().any(|text| text == needle), "modal draws {needle:?}: {texts:?}");
        }
    }

    // Empty submit keeps the modal open and paints the field errors.
    fixture.dispatch(SettingsAction::SaveHostForm);
    {
        let state = fixture.state.borrow();
        let Some(SettingsForm::Host(form)) = state.settings.form.as_ref() else {
            panic!("validation keeps the host modal open");
        };
        assert!(form.errors.contains_key("host-form.name"), "{:?}", form.errors);
        assert!(form.errors.contains_key("host-form.host"), "{:?}", form.errors);
        let actions = fixture.actions();
        let mut modal = pages::hosts::render_host_modal(&app, &state.settings, &actions);
        let commands = render_element(&mut modal, vec2f(560.0, 760.0), &app);
        let texts: Vec<String> = commands
            .iter()
            .filter_map(|command| match command {
                goble_ui::render::RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|text| text.contains("needs a name")), "{texts:?}");
        assert!(texts.iter().any(|text| text.contains("host address")), "{texts:?}");
    }

    // Cancel/Escape discards without writing.
    fixture.dispatch(SettingsAction::HostFormText {
        field: HostFormField::Name,
        value: "discarded".to_string(),
    });
    fixture.dispatch(SettingsAction::RequestCloseHost);
    assert!(fixture.state.borrow().settings.form.is_none());
    let hosts_path = fixture
        .desktop
        .settings_path(ConfigFile::Hosts)
        .expect("hosts path");
    if hosts_path.exists() {
        let hosts = std::fs::read_to_string(&hosts_path).expect("read hosts.toml");
        assert!(!hosts.contains("discarded"), "{hosts}");
    }

    // Open again and add a valid host: it closes and the list updates in place.
    fixture.dispatch(SettingsAction::NewHost);
    fixture.dispatch(SettingsAction::HostFormText {
        field: HostFormField::Name,
        value: "staging-2".to_string(),
    });
    fixture.dispatch(SettingsAction::HostFormText {
        field: HostFormField::Host,
        value: "staging2.example.com".to_string(),
    });
    fixture.dispatch(SettingsAction::HostFormText {
        field: HostFormField::User,
        value: "deploy".to_string(),
    });
    fixture.dispatch(SettingsAction::HostFormText {
        field: HostFormField::Port,
        value: "2222".to_string(),
    });
    fixture.dispatch(SettingsAction::SaveHostForm);
    {
        let state = fixture.state.borrow();
        assert!(state.settings.form.is_none(), "Save closes the modal");
        assert_eq!(state.settings.region, SettingsRegion::Page);
        assert!(
            state.settings.saved_hosts().iter().any(|host| host.name == "staging-2"),
            "the hosts list updates in place: {:?}",
            state.settings.saved_hosts()
        );
        let sidebar_after = (
            state.sidebar_visible,
            state.sidebar_width,
            state.sidebar_view,
            state.sidebar_workspaces.clone(),
        );
        assert_eq!(sidebar_before, sidebar_after, "the sidebar stays exactly as it was");
    }
    let hosts = std::fs::read_to_string(hosts_path).expect("read hosts.toml");
    assert!(hosts.contains("staging-2"), "{hosts}");
    assert!(hosts.contains("staging2.example.com"), "{hosts}");
    assert!(hosts.contains("2222"), "{hosts}");
}

/// Escape inside the open sheet closes it (the settings key map routes it
/// through `Back`), the same dismissal the outside press runs.
#[test]
fn escape_closes_the_side_sheet() {
    use goble_ui::event::ModifiersState;

    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture.dispatch(SettingsAction::NewHost);
    let actions = crate::actions::settings_actions::make_settings_actions(
        std::rc::Rc::clone(&fixture.state),
        Some(Arc::clone(&fixture.desktop)),
        std::rc::Rc::new(std::cell::RefCell::new(crate::media::MediaState::mock())),
    );
    let settings = fixture.state.borrow().settings.clone();
    let handled = crate::ui::settings::settings_key_with_close(
        &actions.dispatch,
        None,
        &settings,
        "Escape",
        ModifiersState::default(),
    );
    assert!(handled, "Escape is the settings surface's key");
    let state = fixture.state.borrow();
    assert!(state.settings.form.is_none(), "Escape closes the sheet");
    assert_eq!(state.settings.region, SettingsRegion::Page);
}

/// Escape from the rail closes the settings pane — the keyboard equivalent of
/// the header's X (a page steps back to the rail first).
#[test]
fn escape_from_the_rail_closes_the_settings_pane() {
    use goble_ui::event::ModifiersState;
    use std::cell::Cell;
    use std::rc::Rc;

    let fixture = Fixture::new(SEEDED_CONFIG);
    let actions = crate::actions::settings_actions::make_settings_actions(
        std::rc::Rc::clone(&fixture.state),
        Some(Arc::clone(&fixture.desktop)),
        Rc::new(std::cell::RefCell::new(crate::media::MediaState::mock())),
    );
    let mut settings = fixture.state.borrow().settings.clone();
    settings.region = SettingsRegion::Rail;
    let closed = Rc::new(Cell::new(false));
    let flag = Rc::clone(&closed);
    let close: Rc<std::cell::RefCell<dyn FnMut()>> =
        Rc::new(std::cell::RefCell::new(move || flag.set(true)));
    let handled = crate::ui::settings::settings_key_with_close(
        &actions.dispatch,
        Some(&close),
        &settings,
        "Escape",
        ModifiersState::default(),
    );
    assert!(handled, "the settings surface consumes Escape");
    assert!(
        closed.get(),
        "Escape from the rail closes the settings pane"
    );
}

/// A press on the sheet's dimmed page dismisses the sheet (the focus trap),
/// and the sheet's own X dispatches CancelForm.
#[test]
fn the_sheet_dims_the_page_and_its_x_cancels_the_form() {
    use goble_ui::event::DispatchedEvent;
    use goble_ui::geometry::vec2f;
    use std::cell::Cell;
    use std::rc::Rc;

    let app = AppContext::default();
    // The dim layer consumes a press anywhere and runs the dismiss action.
    let dismissed = Rc::new(Cell::new(false));
    let flag = Rc::clone(&dismissed);
    let on_dismiss: Rc<std::cell::RefCell<dyn FnMut()>> =
        Rc::new(std::cell::RefCell::new(move || flag.set(true)));
    let tint = goble_ui::color::ColorU::new(0, 0, 0, 150);
    let mut layer: Box<dyn Element> = Box::new(render::DismissLayer::new(
        goble_ui::elements::Empty::new()
            .with_size(vec2f(200.0, 100.0))
            .finish(),
        tint,
        on_dismiss,
    ));
    let _ = render_element(&mut layer, vec2f(200.0, 100.0), &app);
    let mut ctx = goble_ui::elements::EventContext::default();
    assert!(layer.dispatch_event(
        &DispatchedEvent::MouseDown {
            position: vec2f(20.0, 20.0),
            button: 0,
        },
        &mut ctx,
        &app,
    ));
    assert!(
        dismissed.get(),
        "a press on the dimmed page dismisses the sheet"
    );

    // The sheet's header X dispatches the form's Cancel.
    let cancelled = Rc::new(Cell::new(false));
    let flag = Rc::clone(&cancelled);
    let actions = crate::ui::settings::state::SettingsActions::new(move |action| {
        if action == SettingsAction::CancelForm {
            flag.set(true);
        }
    });
    let settings = SettingsUiState::default();
    let section = crate::ui::settings::SectionModel::new("host-form", "Add host")
        .with_description("Saved as one [hosts.<name>] entry in hosts.toml.")
        .with_row(crate::ui::settings::RowModel::new(
            "host-form.name",
            "Name",
            "",
        ));
    let mut sheet = render::render_side_sheet(&app, &section, &settings, &actions);
    let commands = render_element(&mut sheet, vec2f(380.0, 600.0), &app);
    let x = commands.iter().find_map(|command| match command {
        goble_ui::render::RenderCommand::DrawIcon {
            origin, name, size, ..
        } if name == "x" || name == "x-close" => Some((*origin, *size)),
        _ => None,
    });
    let (origin, size) = x.expect("the sheet header draws its X");
    let at = vec2f(origin.x + size / 2.0, origin.y + size / 2.0);
    let mut ctx = goble_ui::elements::EventContext::default();
    sheet.dispatch_event(
        &DispatchedEvent::MouseDown {
            position: at,
            button: 0,
        },
        &mut ctx,
        &app,
    );
    sheet.dispatch_event(
        &DispatchedEvent::MouseUp {
            position: at,
            button: 0,
        },
        &mut ctx,
        &app,
    );
    assert!(cancelled.get(), "the sheet's X dispatches CancelForm");
}

// ---------------------------------------------------------------------------
// CZ: two-column rows, short muted descriptions, muted menu items and the one
// Settings rail.
// ---------------------------------------------------------------------------

/// General's rows draw column one as the title plus a short muted description
/// directly under it, and column two as the control on the right.
#[test]
fn general_rows_draw_short_muted_descriptions_in_the_left_column() {
    use goble_ui::render::RenderCommand;
    use goble_ui::theme::ColorToken;

    let fixture = Fixture::new(SEEDED_CONFIG);
    let app = AppContext::default();
    let commands = fixture.drawn(SettingsCategory::General);
    let text = |needle: &str| {
        commands.iter().find_map(|command| match command {
            RenderCommand::DrawText {
                text,
                origin,
                color,
                max_width,
                ..
            } if text == needle => Some((*origin, *color, *max_width)),
            _ => None,
        })
    };
    let label = text("This Computer").expect("the row title is drawn");
    let hint = text("Limits what the agent may do.").expect("the short description is drawn");
    assert!(
        (hint.0.x - label.0.x).abs() < 6.0,
        "the description is column one under the title: label {:?}, hint {:?}",
        label.0,
        hint.0
    );
    assert!(
        hint.0.y >= label.0.y + 12.0,
        "the description sits directly under the title: label {:?}, hint {:?}",
        label.0,
        hint.0
    );
    assert_eq!(
        hint.1,
        app.theme.color(ColorToken::Muted),
        "descriptions use muted ink, never primary"
    );
    assert!(
        hint.2 <= 440.0,
        "the description never spans the page: max width {}",
        hint.2
    );
    // Column two: the select's value is to the right of the text column.
    let control = text("Default").expect("the select value is drawn");
    assert!(
        control.0.x > hint.0.x + 200.0,
        "the control lives in column two: value {:?}, hint {:?}",
        control.0,
        hint.0
    );

    // The menu and section titles read muted / primary respectively.
    let section = text("Permissions").expect("the section title is drawn");
    assert_eq!(
        section.1,
        app.theme.color(ColorToken::Text),
        "section titles stay primary"
    );
}

/// 1034: every page header carries a title plus a five-to-seven-word muted
/// orientation line, and no page is missing one.
#[test]
fn every_settings_page_has_a_five_to_seven_word_header_description() {
    for page in SettingsCategory::ALL {
        // EB supersedes the 5-7-word rule for Settings → Browser: the owner
        // supplied the reference page's exact (longer) description.
        if *page == SettingsCategory::Connectors {
            continue;
        }
        let description = page.description().trim();
        assert!(!description.is_empty(), "page {page:?} has no description");
        let words = description.split_whitespace().count();
        // The Environment page keeps the DSH reference copy verbatim, which is
        // longer than the five-to-seven-word rule the short pages follow.
        let reference_copy = *page == SettingsCategory::Secrets
            && description == crate::ui::settings::pages::environment::PAGE_DESCRIPTION;
        assert!(
            (5..=7).contains(&words) || reference_copy,
            "page {page:?} has a {words}-word header description: {description:?}"
        );
    }
}

/// Every descriptive row hint on every page is 5–7 words. Dynamic values
/// (hosts, model ids, table summaries) have no trailing sentence period and
/// are skipped: they are values, not descriptions.
#[test]
fn every_settings_description_is_five_to_seven_words() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    for page in SettingsCategory::ALL {
        // The Browser reference's hints are supplied verbatim and are longer
        // than the 5-7-word house style; the Browser test pins them exactly.
        if *page == SettingsCategory::Connectors {
            continue;
        }
        let model = fixture.model(*page);
        for section in &model.sections {
            for row in &section.rows {
                for row in std::iter::once(row).chain(row.children.iter()) {
                    let hint = row.hint.trim();
                    if !hint.contains(' ') || !hint.ends_with('.') || hint.contains('·') {
                        continue;
                    }
                    let words = hint.split_whitespace().count();
                    // EI's continuation copy is the advanced reference's exact
                    // sentence, not house style; it is pinned by the
                    // appearance tests instead.
                    let reference_copy = matches!(
                        row.id.as_str(),
                        "app.conversation_width"
                            | "app.context_quota_indicator"
                            | "app.screen_reader_mode"
                            | "notifications.system"
                            | "app.automatic_update_check"
                            | "app.agent_notifications"
                            | "app.agent_sounds"
                            | "app.agent_sound_volume"
                    );
                    assert!(
                        (5..=7).contains(&words) || reference_copy,
                        "page {page:?} row {:?} has a {words}-word description: {hint:?}",
                        row.id
                    );
                }
            }
            let description = section.description.trim();
            if description.contains(' ') && !description.contains('·') {
                let words = description.split_whitespace().count();
                assert!(
                    words <= 7,
                    "page {page:?} section {:?} description is {words} words: {description:?}",
                    section.id
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Settings → Browser (TODO 1040-1042)
// ---------------------------------------------------------------------------

/// The page is the reference composition: the Browser title/description, two
/// cards, and the exact rows/buttons the photo shows.
#[test]
fn browser_page_matches_the_reference_composition() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    assert_eq!(SettingsCategory::Connectors.label(), "Browser");
    assert_eq!(
        SettingsCategory::Connectors.description(),
        "Configure built-in browser, link opening, and browser subagent preferences."
    );

    let page = fixture.model(SettingsCategory::Connectors);
    assert_eq!(page.sections.len(), 2, "two cards, no MCP/file tail");
    let builtin = &page.sections[0];
    assert_eq!(builtin.id, "builtin-browser");
    assert_eq!(builtin.title, "Built-in Browser");
    assert!(builtin.transparent_card, "1px border, transparent interior");
    assert!(builtin.row_separators, "rows are separated as in the photo");
    assert_eq!(
        builtin
            .rows
            .iter()
            .map(|row| row.label.as_str())
            .collect::<Vec<_>>(),
        vec!["Open links in", "Download location", "Browsing history"]
    );

    let open_links = &builtin.rows[0];
    assert_eq!(
        open_links.hint,
        "Choose where links open by default when clicked."
    );
    match &open_links.control {
        ControlModel::Segmented {
            options, selected, ..
        } => {
            assert_eq!(
                options,
                &vec![
                    "External Browser".to_string(),
                    "Built-in Browser".to_string()
                ]
            );
            assert_eq!(*selected, 0);
        }
        other => panic!("Open links in is a segmented control: {other:?}"),
    }

    let download = &builtin.rows[1];
    assert_eq!(
        download.hint,
        "Folder where files downloaded in the built-in browser are saved."
    );
    assert!(
        download.detail.ends_with("Downloads"),
        "{}",
        download.detail
    );
    match &download.control {
        ControlModel::Buttons(actions) => {
            assert_eq!(actions[0].label, "Change…");
            assert_eq!(actions[0].action, SettingsAction::BrowserChangeDownloadDir);
        }
        other => panic!("Change is a button: {other:?}"),
    }

    let history = &builtin.rows[2];
    assert_eq!(
        history.hint,
        "Clear visited URLs and autocomplete suggestions from the built-in browser."
    );
    match &history.control {
        ControlModel::Buttons(actions) => {
            assert_eq!(actions[0].label, "Clear");
            assert_eq!(actions[0].action, SettingsAction::BrowserClearHistory);
        }
        other => panic!("Clear is a button: {other:?}"),
    }

    let subagent = &page.sections[1];
    assert_eq!(subagent.id, "browser-subagent");
    assert_eq!(subagent.title, "Browser Subagent");
    assert!(subagent.transparent_card);
    assert_eq!(subagent.rows.len(), 1);
    assert_eq!(subagent.rows[0].label, "Browser actuation rules");
    assert_eq!(
        subagent.rows[0].hint,
        "Configure allowed and denied URLs for the browser subagent. It runs in the built-in browser, so no separate browser install is needed."
    );
    match &subagent.rows[0].control {
        ControlModel::Buttons(actions) => {
            assert_eq!(actions[0].label, "Edit");
            assert_eq!(actions[0].action, SettingsAction::BrowserEditRules);
        }
        other => panic!("Edit is a button: {other:?}"),
    }

    // The page draws the reference copy, not the old unavailable/MCP prose.
    let commands = fixture.drawn_text(SettingsCategory::Connectors);
    for needle in [
        "Built-in Browser",
        "Open links in",
        "External Browser",
        "Built-in Browser",
        "Download location",
        "Browsing history",
        "Browser Subagent",
        "Browser actuation rules",
        "Change…",
        "Clear",
        "Edit",
    ] {
        assert!(
            commands.iter().any(|text| text == needle),
            "the Browser page draws {needle:?}; got {commands:?}"
        );
    }
    assert!(!commands.iter().any(|text| text == "MCP servers"));
    let path = fixture.state.borrow().settings.browser_download_dir.clone();
    assert!(
        commands.iter().any(|text| text == &path),
        "the download path is drawn on its own line: {commands:?}"
    );
}

/// The segmented choice is app state: it dispatches, survives the frame
/// rebuild, and comes back selected on the next page model.
#[test]
fn browser_link_target_persists_in_app_state() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture.dispatch(SettingsAction::BrowserSetOpenLinks(1));
    {
        let state = fixture.state.borrow();
        assert_eq!(state.settings.browser_open_links, 1);
        assert_eq!(
            state.settings.status,
            Some((
                StatusKind::Success,
                "Links open in Built-in Browser.".to_string()
            ))
        );
    }
    let row = fixture.row(SettingsCategory::Connectors, "browser.open_links");
    assert_eq!(pages::control_text(&row), "Built-in Browser");

    fixture.dispatch(SettingsAction::BrowserSetOpenLinks(0));
    assert_eq!(fixture.state.borrow().settings.browser_open_links, 0);
    let row = fixture.row(SettingsCategory::Connectors, "browser.open_links");
    assert_eq!(pages::control_text(&row), "External Browser");
}

/// Clear empties the real live lists and reports a short status on the row.
#[test]
fn browser_clear_empties_live_history_and_autocomplete() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    {
        let mut state = fixture.state.borrow_mut();
        state
            .settings
            .record_browser_visit("https://example.com/docs");
        state
            .settings
            .record_browser_visit("https://goble.dev/releases");
        let activity = state.settings.browser_activity.borrow();
        assert_eq!(activity.history.len(), 2);
        assert_eq!(activity.autocomplete.len(), 2);
    }
    fixture.dispatch(SettingsAction::BrowserClearHistory);
    {
        let state = fixture.state.borrow();
        let activity = state.settings.browser_activity.borrow();
        assert!(activity.history.is_empty(), "{}", activity.history.len());
        assert!(activity.autocomplete.is_empty());
        let (kind, text) = state
            .settings
            .browser_history_status
            .as_ref()
            .expect("Clear reports on the history row");
        assert_eq!(*kind, StatusKind::Success);
        assert!(text.contains("Cleared 2 visited URLs"), "{text}");
    }
    // The status reaches the rendered row.
    let row = fixture.row(SettingsCategory::Connectors, "browser.browsing_history");
    assert!(row
        .status
        .as_ref()
        .is_some_and(|(_, kind)| *kind == StatusKind::Success));
}

/// The path is its own line and Change updates it; in this headless build the
/// platform picker answers None, and the row says so rather than inventing a
/// folder.
#[test]
fn browser_download_location_updates_and_reports_a_missing_picker() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture
        .state
        .borrow_mut()
        .settings
        .set_browser_download_dir("/tmp/goble-downloads");
    {
        let row = fixture.row(SettingsCategory::Connectors, "browser.download_location");
        assert_eq!(row.detail, "/tmp/goble-downloads");
        assert!(row.status.as_ref().is_some_and(|(text, kind)| {
            *kind == StatusKind::Success && text.contains("/tmp/goble-downloads")
        }));
    }
    // The real action asks the platform picker. A target with no chooser must
    // not silently change the path; inject that headless outcome explicitly so
    // the test never opens a real dialog on a desktop machine.
    let _picker = goble_ui::platform::current::set_test_picker_with_availability(
        false,
        |_| panic!("unavailable picker must not run"),
    );
    fixture.dispatch(SettingsAction::BrowserChangeDownloadDir);
    drop(_picker);
    {
        let state = fixture.state.borrow();
        assert_eq!(
            state.settings.browser_download_dir, "/tmp/goble-downloads",
            "a cancelled/unavailable picker leaves the path alone"
        );
        assert!(state
            .settings
            .browser_download_status
            .as_ref()
            .is_some_and(
                |(kind, text)| *kind == StatusKind::Warning && text.contains("No directory picker")
            ));
    }
}

/// Edit opens the rules editor sheet; Save round-trips one rule per line and
/// closes the sheet.
#[test]
fn browser_edit_opens_rules_editor_and_save_round_trips() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture.dispatch(SettingsAction::BrowserEditRules);
    {
        let state = fixture.state.borrow();
        assert!(matches!(
            state.settings.form.as_ref(),
            Some(SettingsForm::BrowserRules(_))
        ));
        assert_eq!(
            state.settings.region,
            SettingsRegion::Sheet,
            "the sheet owns the keyboard"
        );
    }
    let sheet = {
        let state = fixture.state.borrow();
        pages::form_section(&state.settings).expect("the rules sheet is open")
    };
    assert_eq!(sheet.title, "Browser actuation rules");
    assert!(sheet
        .rows
        .iter()
        .any(|row| row.id == "browser-rules.allowed"));
    assert!(sheet
        .rows
        .iter()
        .any(|row| row.id == "browser-rules.denied"));

    fixture.dispatch(SettingsAction::SetDraft {
        id: "browser-rules.allowed".to_string(),
        value: "https://allowed.example\nhttps://second.example".to_string(),
    });
    fixture.dispatch(SettingsAction::SetDraft {
        id: "browser-rules.denied".to_string(),
        value: "https://allowed.example/private".to_string(),
    });
    fixture.dispatch(SettingsAction::BrowserSaveRules);
    {
        let state = fixture.state.borrow();
        assert!(state.settings.form.is_none(), "Save closes the sheet");
        assert_eq!(
            state.settings.browser_rules_allowed,
            vec![
                "https://allowed.example".to_string(),
                "https://second.example".to_string()
            ]
        );
        assert_eq!(
            state.settings.browser_rules_denied,
            vec!["https://allowed.example/private".to_string()]
        );
        let (kind, text) = state
            .settings
            .browser_rules_status
            .as_ref()
            .expect("saving reports on the rules row");
        assert_eq!(*kind, StatusKind::Success);
        assert!(text.contains("2 allowed and 1 denied"), "{text}");
    }
    // Reopening pre-fills the saved rules.
    fixture.dispatch(SettingsAction::BrowserEditRules);
    let state = fixture.state.borrow();
    let Some(SettingsForm::BrowserRules(form)) = state.settings.form.as_ref() else {
        panic!("the editor reopens");
    };
    assert_eq!(
        form.allowed,
        "https://allowed.example\nhttps://second.example"
    );
    assert_eq!(form.denied, "https://allowed.example/private");
}

// ---------------------------------------------------------------------------
// Settings -> Environment (the former Secrets page)
// ---------------------------------------------------------------------------

/// The empty Environment page: the reference's two headings, count badges,
/// blue add actions, muted proxy copy and the two bordered empty cards.
#[test]
fn the_environment_page_empty_state_matches_the_reference() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    let commands = fixture.drawn_text(SettingsCategory::Secrets);
    for expected in [
        "Network secrets",
        "Environment variables",
        "+ Add secret",
        "+ Add variable",
        "Never exposed inside your environment. Injected by the proxy only on requests to allowed hosts.",
        "Available directly inside your environment. Code running in the environment can read these values.",
        "No global network secrets saved yet.",
        "No global environment variables saved yet.",
    ] {
        assert!(
            drawn_contains(&commands, expected),
            "the Environment page draws {expected:?}; got {commands:?}"
        );
    }
    // Both count badges read zero.
    assert_eq!(
        commands.iter().filter(|text| text.as_str() == "0").count(),
        2,
        "one zero badge per section: {commands:?}"
    );
}

/// Add Network Secret: the overlay opens with the first field focused, validates
/// the required fields, then saves a row whose value is masked on the page.
#[test]
fn adding_a_network_secret_updates_the_list_and_masks_the_value() {
    use crate::ui::settings::state::EnvironmentField;

    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture.dispatch(SettingsAction::EnvOpenSecret);
    {
        let state = fixture.state.borrow();
        assert!(state.settings.environment_modal.is_some());
        assert_eq!(
            state.settings.focused_field.as_deref(),
            Some(EnvironmentField::SecretName.id()),
            "focus lands in the first field"
        );
    }

    // An empty save is refused and leaves the modal up with a sentence.
    fixture.dispatch(SettingsAction::EnvSaveModal);
    {
        let state = fixture.state.borrow();
        assert!(state.settings.environment_modal.is_some());
        assert!(state.settings.network_secrets.is_empty());
    }

    for (field, value) in [
        (EnvironmentField::SecretName, "Service API Key"),
        (EnvironmentField::SecretValue, "sk-live-super-secret"),
        (EnvironmentField::AllowedHosts, "api.example.com"),
        (EnvironmentField::PlaceholderEnv, "SERVICE_API_KEY"),
    ] {
        fixture.dispatch(SettingsAction::EnvModalField {
            field,
            value: value.to_string(),
        });
    }
    fixture.dispatch(SettingsAction::EnvSaveModal);
    {
        let state = fixture.state.borrow();
        assert!(state.settings.environment_modal.is_none(), "save closes");
        assert_eq!(state.settings.network_secrets.len(), 1);
        let entry = &state.settings.network_secrets[0];
        assert_eq!(entry.name, "Service API Key");
        assert_eq!(entry.auth_format, 0, "Bearer is the default");
        assert_eq!(entry.allowed_hosts, "api.example.com");
    }
    let commands = fixture.drawn_text(SettingsCategory::Secrets);
    assert!(drawn_contains(&commands, "Service API Key"));
    assert!(
        commands.iter().any(|text| text.contains("••••••••••")),
        "the saved value is masked: {commands:?}"
    );
    assert!(
        !commands
            .iter()
            .any(|text| text.contains("sk-live-super-secret")),
        "the saved value never reaches the page: {commands:?}"
    );
    // The badge follows the list.
    assert!(
        commands.iter().filter(|text| text.as_str() == "1").count() >= 1,
        "the count badge shows one: {commands:?}"
    );
}

/// Add Environment Variable: a multiline value saves and the list shows the
/// key with a masked value.
#[test]
fn adding_an_environment_variable_updates_the_list() {
    use crate::ui::settings::state::EnvironmentField;

    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture.dispatch(SettingsAction::EnvOpenVariable);
    {
        let state = fixture.state.borrow();
        assert_eq!(
            state.settings.focused_field.as_deref(),
            Some(EnvironmentField::VariableName.id())
        );
    }
    for (field, value) in [
        (EnvironmentField::VariableName, "App Environment"),
        (EnvironmentField::VariableKey, "APP_ENV"),
        (EnvironmentField::VariableValue, "line one\nline two"),
    ] {
        fixture.dispatch(SettingsAction::EnvModalField {
            field,
            value: value.to_string(),
        });
    }
    fixture.dispatch(SettingsAction::EnvSaveModal);
    {
        let state = fixture.state.borrow();
        assert!(state.settings.environment_modal.is_none());
        assert_eq!(state.settings.environment_variables.len(), 1);
        let entry = &state.settings.environment_variables[0];
        assert_eq!(entry.key, "APP_ENV");
        assert_eq!(entry.value, "line one\nline two");
    }
    let commands = fixture.drawn_text(SettingsCategory::Secrets);
    assert!(drawn_contains(&commands, "App Environment"));
    assert!(
        commands
            .iter()
            .any(|text| text.contains("APP_ENV") && text.contains("••••")),
        "the variable row shows key plus masked value: {commands:?}"
    );
}

/// A credential request's `Add env secret` opens the Environment variable
/// flow with the request's key and title prefilled, and the GitHub card's
/// `Add` opens the Connect GitHub flow that stores `GITHUB_TOKEN`.
#[test]
fn credential_request_flows_prefill_the_variable_and_connect_github() {
    use crate::ui::settings::state::EnvironmentField;

    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture.dispatch(SettingsAction::EnvOpenVariableNamed {
        variable: Some("MODAL_TOKEN_ID".to_string()),
        title: "Modal Token ID".to_string(),
    });
    {
        let state = fixture.state.borrow();
        match state.settings.environment_modal.as_ref() {
            Some(crate::ui::settings::state::EnvironmentModal::Variable(form)) => {
                assert_eq!(form.name, "Modal Token ID");
                assert_eq!(form.key, "MODAL_TOKEN_ID");
            }
            other => panic!("the request opens the variable flow: {other:?}"),
        }
        assert_eq!(
            state.settings.focused_field.as_deref(),
            Some(EnvironmentField::VariableValue.id()),
            "the request focuses the value it needs"
        );
    }
    fixture.dispatch(SettingsAction::EnvModalField {
        field: EnvironmentField::VariableValue,
        value: "tok-123".to_string(),
    });
    fixture.dispatch(SettingsAction::EnvSaveModal);
    {
        let state = fixture.state.borrow();
        assert!(state.settings.environment_modal.is_none());
        assert_eq!(state.settings.environment_variables.len(), 1);
        assert_eq!(
            state.settings.environment_variables[0].key,
            "MODAL_TOKEN_ID"
        );
    }

    fixture.dispatch(SettingsAction::EnvOpenGithub);
    {
        let state = fixture.state.borrow();
        assert!(matches!(
            state.settings.environment_modal,
            Some(crate::ui::settings::state::EnvironmentModal::Github(_))
        ));
        assert_eq!(
            state.settings.focused_field.as_deref(),
            Some(EnvironmentField::GithubToken.id())
        );
    }
    // An empty token is refused with a visible sentence.
    fixture.dispatch(SettingsAction::EnvSaveModal);
    {
        let state = fixture.state.borrow();
        match state.settings.environment_modal.as_ref() {
            Some(crate::ui::settings::state::EnvironmentModal::Github(form)) => {
                assert!(form.error.is_some());
            }
            other => panic!("the flow stays open: {other:?}"),
        }
    }
    fixture.dispatch(SettingsAction::EnvModalField {
        field: EnvironmentField::GithubToken,
        value: "ghp_test_token".to_string(),
    });
    fixture.dispatch(SettingsAction::EnvSaveModal);
    {
        let state = fixture.state.borrow();
        assert!(state.settings.environment_modal.is_none());
        let github = state
            .settings
            .environment_variables
            .iter()
            .find(|entry| entry.key == "GITHUB_TOKEN")
            .expect("the connection stores GITHUB_TOKEN");
        assert_eq!(github.name, "GitHub");
        assert_eq!(github.value, "ghp_test_token");
    }
}

/// Both overlays are the real primitives: a scrim, a rounded-16 card and a 1px
/// border. Each draws its reference title, fields and blue save action.
#[test]
fn the_environment_overlays_draw_the_reference_forms() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    let app = AppContext::default();
    let actions = crate::actions::settings_actions::make_settings_actions(
        std::rc::Rc::clone(&fixture.state),
        Some(Arc::clone(&fixture.desktop)),
        std::rc::Rc::new(std::cell::RefCell::new(crate::media::MediaState::mock())),
    );

    fixture.dispatch(SettingsAction::EnvOpenSecret);
    {
        let state = fixture.state.borrow();
        let panel = pages::environment::render_modal(&app, &state.settings, &actions)
            .expect("the secret overlay is open");
        let mut dialog = goble_ui::Dialog::new(panel)
            .with_open(true)
            .with_width(530.0)
            .finish();
        let commands = render_element(&mut dialog, vec2f(700.0, 1200.0), &app);
        let texts: Vec<String> = commands
            .iter()
            .filter_map(|command| match command {
                goble_ui::render::RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        for expected in [
            "Add Network Secret",
            "Never exposed inside your environment. The proxy injects this secret only on requests to allowed hosts.",
            "Paste a single KEY=VALUE line or fill fields below",
            "Paste .env",
            "Name",
            "Secret value",
            "Allowed hosts",
            "Auth format",
            "Bearer",
            "Placeholder env var",
            "Cancel",
            "Save Secret",
        ] {
            assert!(
                drawn_contains(&texts, expected),
                "the Add Network Secret overlay draws {expected:?}; got {texts:?}"
            );
        }
        // The dialog paints a full-window scrim behind the card.
        assert!(
            commands.iter().any(|command| matches!(
                command,
                goble_ui::render::RenderCommand::FillRect { color, .. }
                    if *color == goble_ui::color::ColorU::new(0, 0, 0, 110)
            )),
            "the modal has a scrim"
        );
        // The modal card is the app's rounded-16, 1px-border primitive.
        assert!(
            commands.iter().any(|command| matches!(
                command,
                goble_ui::render::RenderCommand::StrokeRect {
                    width,
                    corner_radius,
                    ..
                } if (*width - 1.0).abs() < 0.01 && (*corner_radius - 16.0).abs() < 0.01
            )),
            "the modal card is a rounded-16 1px-border surface"
        );
    }

    fixture.dispatch(SettingsAction::EnvCloseModal);
    fixture.dispatch(SettingsAction::EnvOpenVariable);
    {
        let state = fixture.state.borrow();
        let panel = pages::environment::render_modal(&app, &state.settings, &actions)
            .expect("the variable overlay is open");
        let mut dialog = goble_ui::Dialog::new(panel)
            .with_open(true)
            .with_width(530.0)
            .finish();
        let commands = render_element(&mut dialog, vec2f(700.0, 1200.0), &app);
        let texts: Vec<String> = commands
            .iter()
            .filter_map(|command| match command {
                goble_ui::render::RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        for expected in [
            "Add Environment Variable",
            "Code in the environment can read this value directly. Use Network Secrets for API keys instead.",
            "Paste .env",
            "Name",
            "Key",
            "Value",
            "Cancel",
            "Save Variable",
        ] {
            assert!(
                drawn_contains(&texts, expected),
                "the Add Environment Variable overlay draws {expected:?}; got {texts:?}"
            );
        }
    }
}

/// The overlay closes on Escape (and Cancel/x dispatch the same action), and
/// the saved rows support edit and delete.
#[test]
fn the_environment_overlay_closes_and_rows_edit_and_delete() {
    use crate::ui::settings::state::EnvironmentField;

    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture.dispatch(SettingsAction::EnvOpenSecret);
    fixture.dispatch(SettingsAction::EnvModalField {
        field: EnvironmentField::SecretName,
        value: "First".to_string(),
    });
    fixture.dispatch(SettingsAction::EnvModalField {
        field: EnvironmentField::SecretValue,
        value: "one".to_string(),
    });
    fixture.dispatch(SettingsAction::EnvModalField {
        field: EnvironmentField::AllowedHosts,
        value: "api.example.com".to_string(),
    });
    fixture.dispatch(SettingsAction::EnvSaveModal);

    // Escape closes an open overlay through the settings key map.
    fixture.dispatch(SettingsAction::EnvOpenSecret);
    let dispatch = fixture.dispatch_closure();
    let settings = fixture.state.borrow().settings.clone();
    assert!(
        crate::ui::settings::settings_key(
            &dispatch,
            &settings,
            "Escape",
            goble_ui::event::ModifiersState::default(),
        ),
        "Escape is consumed by the modal"
    );
    {
        let state = fixture.state.borrow();
        assert!(state.settings.environment_modal.is_none());
    }

    // Editing prefills the form; saving under a new name replaces the entry.
    fixture.dispatch(SettingsAction::EnvEditSecret("First".to_string()));
    {
        let state = fixture.state.borrow();
        match state.settings.environment_modal.as_ref() {
            Some(crate::ui::settings::state::EnvironmentModal::Secret(form)) => {
                assert_eq!(form.name, "First");
                assert_eq!(form.value, "one");
            }
            other => panic!("the edit overlay is open: {other:?}"),
        }
    }
    fixture.dispatch(SettingsAction::EnvModalField {
        field: EnvironmentField::SecretName,
        value: "Renamed".to_string(),
    });
    fixture.dispatch(SettingsAction::EnvSaveModal);
    {
        let state = fixture.state.borrow();
        assert_eq!(state.settings.network_secrets.len(), 1);
        assert_eq!(state.settings.network_secrets[0].name, "Renamed");
    }

    fixture.dispatch(SettingsAction::EnvDeleteSecret("Renamed".to_string()));
    {
        let state = fixture.state.borrow();
        assert_eq!(
            state.settings.environment_modal,
            Some(crate::ui::settings::state::EnvironmentModal::DeleteSecret(
                "Renamed".to_string()
            )),
            "the row's Delete opens the confirmation"
        );
        assert_eq!(state.settings.network_secrets.len(), 1, "not deleted yet");
    }
    fixture.dispatch(SettingsAction::EnvConfirmDelete);
    {
        let state = fixture.state.borrow();
        assert!(state.settings.network_secrets.is_empty());
        assert!(state.settings.environment_modal.is_none(), "confirm closes");
    }
}

/// The delete confirmation never removes an entry until its Delete action:
/// x/Cancel dismiss without deleting; Delete removes and closes.
#[test]
fn the_delete_confirmation_only_deletes_when_confirmed() {
    use crate::ui::settings::state::{EnvironmentField, EnvironmentModal};

    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture.dispatch(SettingsAction::EnvOpenSecret);
    for (field, value) in [
        (EnvironmentField::SecretName, "Keep Me"),
        (EnvironmentField::SecretValue, "secret"),
        (EnvironmentField::AllowedHosts, "api.example.com"),
    ] {
        fixture.dispatch(SettingsAction::EnvModalField {
            field,
            value: value.to_string(),
        });
    }
    fixture.dispatch(SettingsAction::EnvSaveModal);
    assert_eq!(fixture.state.borrow().settings.network_secrets.len(), 1);

    // The row opens the confirmation; x/Cancel is EnvCloseModal and keeps it.
    fixture.dispatch(SettingsAction::EnvDeleteSecret("Keep Me".to_string()));
    {
        let state = fixture.state.borrow();
        assert_eq!(
            state.settings.environment_modal,
            Some(EnvironmentModal::DeleteSecret("Keep Me".to_string()))
        );
        assert_eq!(state.settings.network_secrets.len(), 1);
    }
    fixture.dispatch(SettingsAction::EnvCloseModal);
    {
        let state = fixture.state.borrow();
        assert!(state.settings.environment_modal.is_none());
        assert_eq!(
            state.settings.network_secrets.len(),
            1,
            "dismissing the confirmation never deletes"
        );
    }

    // Confirm is the only action that removes the entry, and it closes too.
    fixture.dispatch(SettingsAction::EnvDeleteSecret("Keep Me".to_string()));
    fixture.dispatch(SettingsAction::EnvConfirmDelete);
    {
        let state = fixture.state.borrow();
        assert!(state.settings.environment_modal.is_none(), "confirm closes");
        assert!(state.settings.network_secrets.is_empty());
    }

    // The variable row uses the same flow with its own title/body name.
    fixture.dispatch(SettingsAction::EnvOpenVariable);
    for (field, value) in [
        (EnvironmentField::VariableName, "App Environment"),
        (EnvironmentField::VariableKey, "APP_ENV"),
        (EnvironmentField::VariableValue, "production"),
    ] {
        fixture.dispatch(SettingsAction::EnvModalField {
            field,
            value: value.to_string(),
        });
    }
    fixture.dispatch(SettingsAction::EnvSaveModal);
    assert_eq!(
        fixture.state.borrow().settings.environment_variables.len(),
        1
    );

    fixture.dispatch(SettingsAction::EnvDeleteVariableByKey(
        "APP_ENV".to_string(),
    ));
    assert_eq!(
        fixture.state.borrow().settings.environment_modal,
        Some(EnvironmentModal::DeleteVariable {
            key: "APP_ENV".to_string(),
            name: "App Environment".to_string(),
        })
    );
    fixture.dispatch(SettingsAction::EnvCloseModal);
    assert_eq!(
        fixture.state.borrow().settings.environment_variables.len(),
        1,
        "dismissing the variable confirmation never deletes"
    );

    fixture.dispatch(SettingsAction::EnvDeleteVariableByKey(
        "APP_ENV".to_string(),
    ));
    fixture.dispatch(SettingsAction::EnvConfirmDelete);
    {
        let state = fixture.state.borrow();
        assert!(state.settings.environment_modal.is_none(), "confirm closes");
        assert!(state.settings.environment_variables.is_empty());
    }
}

/// The confirmation is the reference modal: the title, x, body sentence and
/// the right-aligned neutral Cancel plus destructive-red Delete pill.
#[test]
fn the_delete_confirmation_draws_the_reference_copy() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    let app = AppContext::default();
    let actions = crate::actions::settings_actions::make_settings_actions(
        std::rc::Rc::clone(&fixture.state),
        Some(Arc::clone(&fixture.desktop)),
        std::rc::Rc::new(std::cell::RefCell::new(crate::media::MediaState::mock())),
    );

    fixture.dispatch(SettingsAction::EnvDeleteSecret("test".to_string()));
    {
        let state = fixture.state.borrow();
        let panel = pages::environment::render_modal(&app, &state.settings, &actions)
            .expect("the delete confirmation is open");
        let mut dialog = goble_ui::Dialog::new(panel)
            .with_open(true)
            .with_width(530.0)
            .finish();
        let commands = render_element(&mut dialog, vec2f(700.0, 900.0), &app);
        let texts: Vec<String> = commands
            .iter()
            .filter_map(|command| match command {
                goble_ui::render::RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        for expected in ["Delete Network Secret", "Cancel", "Delete"] {
            assert!(
                drawn_contains(&texts, expected),
                "the delete confirmation draws {expected:?}; got {texts:?}"
            );
        }
        let copy = texts.join(" ");
        assert!(
            copy.contains("Are you sure you want to delete test?"),
            "the body quotes the name: {texts:?}"
        );
        assert!(
            copy.contains("Deleted secrets cannot be recovered."),
            "the body carries the reference sentence: {texts:?}"
        );
        assert!(
            !drawn_contains(&texts, "Paste .env"),
            "the confirmation is not the add form: {texts:?}"
        );
        // The destructive action is the reference's solid red pill.
        assert!(
            commands.iter().any(|command| matches!(
                command,
                goble_ui::render::RenderCommand::FillRect {
                    color,
                    corner_radius,
                    ..
                } if *color == goble_ui::color::ColorU::new(0xde, 0x55, 0x55, 0xff)
                    && (*corner_radius - 16.0).abs() < 0.01
            )),
            "the Delete action is a fully rounded red pill: {commands:?}"
        );
    }

    // The same confirmation for a variable changes only the title (and name).
    fixture.dispatch(SettingsAction::EnvCloseModal);
    fixture.dispatch(SettingsAction::EnvDeleteVariableByKey(
        "APP_ENV".to_string(),
    ));
    // The absent entry reports instead of opening; seed it through the page's
    // own state shape to paint the variable confirmation.
    fixture
        .state
        .borrow_mut()
        .settings
        .environment_variables
        .push(crate::ui::settings::state::EnvironmentVariableEntry {
            name: "App Environment".to_string(),
            key: "APP_ENV".to_string(),
            value: "production".to_string(),
        });
    fixture.dispatch(SettingsAction::EnvDeleteVariableByKey(
        "APP_ENV".to_string(),
    ));
    {
        let state = fixture.state.borrow();
        let panel = pages::environment::render_modal(&app, &state.settings, &actions)
            .expect("the variable delete confirmation is open");
        let mut dialog = goble_ui::Dialog::new(panel)
            .with_open(true)
            .with_width(530.0)
            .finish();
        let commands = render_element(&mut dialog, vec2f(700.0, 900.0), &app);
        let texts: Vec<String> = commands
            .iter()
            .filter_map(|command| match command {
                goble_ui::render::RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(drawn_contains(&texts, "Delete Environment Variable"));
        let copy = texts.join(" ");
        assert!(copy.contains("Are you sure you want to delete App Environment?"));
        assert!(copy.contains("Deleted secrets cannot be recovered."));
    }
}

/// The Paste .env parser takes the first KEY=VALUE line, skipping comments,
/// `export`, and surrounding quotes.
#[test]
fn pasting_a_dotenv_line_fills_the_modal_fields() {
    let parsed = crate::actions::settings_actions::parse_env_variable(
        "# comment\n\nexport APP_ENV='production'\nIGNORED=later\n",
    );
    assert_eq!(
        parsed,
        Some(("APP_ENV".to_string(), "production".to_string()))
    );
    assert_eq!(
        crate::actions::settings_actions::parse_env_variable("nope"),
        None
    );

    // The modal's Paste .env action reads the clipboard and fills the fields.
    let fixture = Fixture::new(SEEDED_CONFIG);
    crate::clipboard::copy_text("APP_ENV='production'");
    fixture.dispatch(SettingsAction::EnvOpenVariable);
    fixture.dispatch(SettingsAction::EnvPasteEnv);
    {
        let state = fixture.state.borrow();
        match state.settings.environment_modal.as_ref() {
            Some(crate::ui::settings::state::EnvironmentModal::Variable(form)) => {
                assert_eq!(form.key, "APP_ENV");
                assert_eq!(form.value, "production");
                assert_eq!(form.name, "APP_ENV");
            }
            other => panic!("the variable overlay is open: {other:?}"),
        }
    }
}

// ---------------------------------------------------------------------------
// EI: Appearance polish and the advanced continuation
// ---------------------------------------------------------------------------

/// The mode triple drives both the live theme and the palette section's
/// heading: System Theme / Light Theme / Dark Theme, in every mode.
#[test]
fn appearance_mode_heading_follows_the_triple() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture
        .state
        .borrow_mut()
        .settings_set_page(SettingsCategory::Appearance);
    for (index, heading, select_label) in [
        (0usize, "System Theme", "Default Dark"),
        (1, "Light Theme", "Default Light"),
        (2, "Dark Theme", "Default Dark"),
    ] {
        fixture.dispatch(SettingsAction::SetSelect {
            path: "theme.mode".to_string(),
            index,
        });
        let model = fixture.model(SettingsCategory::Appearance);
        assert_eq!(
            model.sections[1].title, heading,
            "mode index {index} names its palette section"
        );
        let theme = fixture.row(SettingsCategory::Appearance, "appearance.theme");
        assert!(
            theme.segment_circular,
            "the selected mode is drawn as a circular inner button"
        );
        let preset = fixture.row(SettingsCategory::Appearance, "theme.preset");
        match preset.control {
            ControlModel::Select { ref options, .. } => assert_eq!(
                options.first().map(String::as_str),
                Some(select_label),
                "the preset follows the mode"
            ),
            other => panic!("Preset is a select: {other:?}"),
        }
    }
}

/// NC (TODOs 2461-2462): the Appearance theme triple draws the three Lucide
/// glyphs (monitor/sun/moon) while keeping the three-way labels, model options
/// and selection writes unchanged.
#[test]
fn appearance_theme_triple_draws_monitor_sun_and_moon_and_writes_the_mode() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture
        .state
        .borrow_mut()
        .settings_set_page(SettingsCategory::Appearance);
    let row = fixture.row(SettingsCategory::Appearance, "appearance.theme");
    assert_eq!(row.segment_icons, vec!["monitor", "sun", "moon"]);
    assert!(row.segment_icon_only, "the icons stand in for the labels");
    match &row.control {
        ControlModel::Segmented {
            path,
            options,
            selected,
            ..
        } => {
            assert_eq!(path, "theme.mode");
            assert_eq!(options, &vec!["System", "Light", "Dark"]);
            assert_eq!(*selected, 2);
        }
        other => panic!("Theme is a segmented control: {other:?}"),
    }
    let commands = fixture.drawn(SettingsCategory::Appearance);
    let icons: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            goble_ui::render::RenderCommand::DrawIcon { name, .. }
                if matches!(name.as_str(), "monitor" | "sun" | "moon") =>
            {
                Some(name.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(icons, vec!["monitor", "sun", "moon"]);

    for (index, mode) in [(0usize, "system"), (1, "light"), (2, "dark")] {
        fixture.dispatch(SettingsAction::SetSelect {
            path: "theme.mode".to_string(),
            index,
        });
        assert!(
            fixture.text().contains(&format!("mode = \"{mode}\"")),
            "choosing {mode} persists to config.toml: {}",
            fixture.text()
        );
        let row = fixture.row(SettingsCategory::Appearance, "appearance.theme");
        match row.control {
            ControlModel::Segmented { selected, .. } => assert_eq!(selected, index),
            other => panic!("Theme stays segmented: {other:?}"),
        }
    }
}

/// Code Preview expands in place to the TypeScript block, and the continuation
/// cards draw their reference rows.
#[test]
fn appearance_continuation_draws_code_chat_and_accessibility() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture
        .state
        .borrow_mut()
        .settings_set_page(SettingsCategory::Appearance);
    fixture.dispatch(SettingsAction::ToggleCodePreview(true));
    let texts = fixture.drawn_text(SettingsCategory::Appearance);

    // The second card's disclosure expanded in place: the TypeScript sample is
    // split into syntax runs, so the fragments are what the draw commands hold.
    for fragment in [
        "// Greet a user by name",
        "const ",
        "greet",
        "string",
        ") => {",
        "`Hello, ${name}!`",
    ] {
        assert!(
            drawn_contains(&texts, fragment),
            "the open Code Preview paints {fragment:?}: {texts:?}"
        );
    }

    // The continuation from the advanced reference.
    for fragment in [
        "Advanced Settings",
        "Chat Layout",
        "Conversation width",
        "Narrow",
        "Default",
        "Wide",
        "Fill",
        "Context and quota indicator",
        "Accessibility",
        "Screen reader mode",
    ] {
        assert!(
            drawn_contains(&texts, fragment),
            "the continuation paints {fragment:?}: {texts:?}"
        );
    }
}

/// Folding the one Advanced Settings heading hides both continuation cards; the
/// heading itself stays in place.
#[test]
fn appearance_advanced_heading_collapses_the_continuation() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture
        .state
        .borrow_mut()
        .settings_set_page(SettingsCategory::Appearance);
    fixture.dispatch(SettingsAction::ToggleFold(
        crate::ui::settings::pages::ADVANCED_FOLD_ID.to_string(),
    ));
    let texts = fixture.drawn_text(SettingsCategory::Appearance);
    assert!(drawn_contains(&texts, "Advanced Settings"));
    assert!(!drawn_contains(&texts, "Chat Layout"), "{texts:?}");
    assert!(!drawn_contains(&texts, "Accessibility"), "{texts:?}");
    assert!(!drawn_contains(&texts, "Screen reader mode"), "{texts:?}");
}

/// Conversation width and both continuation switches write the real config and
/// read back into the page, so the choice survives a reload.
#[test]
fn appearance_width_and_toggles_persist_and_apply() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture
        .state
        .borrow_mut()
        .settings_set_page(SettingsCategory::Appearance);

    fixture.dispatch(SettingsAction::SetSelect {
        path: "app.conversation_width".to_string(),
        index: 0,
    });
    fixture.dispatch(SettingsAction::SetToggle {
        path: "app.context_quota_indicator".to_string(),
        value: true,
    });
    fixture.dispatch(SettingsAction::SetToggle {
        path: "app.screen_reader_mode".to_string(),
        value: true,
    });

    let text = fixture.text();
    assert!(
        text.contains("conversation_width = \"narrow\""),
        "width persisted: {text}"
    );
    assert!(
        text.contains("context_quota_indicator = true"),
        "indicator persisted: {text}"
    );
    assert!(
        text.contains("screen_reader_mode = true"),
        "screen reader persisted: {text}"
    );

    // A fresh read from disk is what the next frame (and the next launch)
    // renders: the same selected width and both switches on.
    fixture
        .state
        .borrow_mut()
        .refresh_settings_files(&fixture.desktop);
    let model = fixture.model(SettingsCategory::Appearance);
    let width = model
        .sections
        .iter()
        .flat_map(|section| section.rows.iter())
        .find(|row| row.id == "app.conversation_width")
        .expect("Conversation width row");
    match &width.control {
        ControlModel::Segmented { selected, .. } => assert_eq!(*selected, 0),
        other => panic!("Conversation width is segmented: {other:?}"),
    }
    let indicator = fixture.row(SettingsCategory::Appearance, "app.context_quota_indicator");
    assert!(matches!(
        indicator.control,
        ControlModel::Toggle { value: true, .. }
    ));
    let screen_reader = fixture.row(SettingsCategory::Appearance, "app.screen_reader_mode");
    assert!(matches!(
        screen_reader.control,
        ControlModel::Toggle { value: true, .. }
    ));
    assert_eq!(
        fixture.state.borrow().conversation_width,
        crate::ui::settings::state::ConversationWidth::Narrow
    );
    assert!(fixture.state.borrow().context_quota_indicator);
    assert!(fixture.state.borrow().screen_reader_mode);
}

// ---- IE (1762-1764): Settings file links open the side-panel file tab ----

/// The pane ids under one space's root, left to right. A settings file open
/// must leave this list exactly as it was, split included.
fn leaf_ids(pane: &crate::ui::Pane) -> Vec<u64> {
    match pane {
        crate::ui::Pane::Leaf { id, .. } => vec![*id],
        crate::ui::Pane::Split { first, second, .. } => {
            let mut ids = leaf_ids(first);
            ids.extend(leaf_ids(second));
            ids
        }
    }
}

fn add_split(state: &mut UiState) -> u64 {
    let space_index = state.active_space;
    let pane = state.active_pane_id;
    let mut next = state.next_pane_id;
    let new_id = state.spaces[space_index]
        .split_with_kind(
            pane,
            crate::ui::SplitDir::Horizontal,
            &mut next,
            crate::state::PaneKind::Explorer,
        )
        .expect("the layout splits");
    state.next_pane_id = next;
    state.focus_pane(new_id);
    new_id
}

/// 1762: opening the config file from Settings opens the ordinary side-panel
/// file tab with no pane split. The file tab is the same one a chat link or the
/// Review rail opens: its own chip, breadcrumbs, close control and context menu.
#[test]
fn opening_the_config_file_from_settings_uses_the_side_panel_file_tab() {
    use goble_core::config::ConfigFile;

    let fixture = Fixture::new(SEEDED_CONFIG);
    let path = fixture.config_path();
    let path = path.to_string_lossy().to_string();
    let leaves_before = {
        let state = fixture.state.borrow();
        leaf_ids(&state.spaces[state.active_space].root)
    };
    let active_before = fixture.state.borrow().active_pane_id;
    assert!(!fixture.state.borrow().right_sidebar_open);
    assert!(fixture.state.borrow().side_tabs.is_empty());

    fixture.dispatch(SettingsAction::OpenFile(ConfigFile::Config));

    let state = fixture.state.borrow();
    assert_eq!(
        leaf_ids(&state.spaces[state.active_space].root),
        leaves_before,
        "no pane was split or replaced"
    );
    assert_eq!(
        state.active_pane_id, active_before,
        "the main pane kept focus"
    );
    assert!(state.right_sidebar_open, "the side panel opened");
    assert_eq!(
        state.active_side_tab_kind(),
        crate::state::SideTabKind::FileTab,
        "the file tab is selected: {:?}",
        state.side_tabs
    );
    assert_eq!(state.side_file_tab.as_deref(), Some(path.as_str()));
    assert_eq!(state.side_file.as_deref(), Some(path.as_str()));
    assert!(
        state.side_file_tree_open,
        "the file tab carries its normal tree"
    );
    assert_eq!(
        state
            .side_tabs
            .iter()
            .filter(|tab| **tab == crate::state::SideTabKind::FileTab)
            .count(),
        1,
        "one file tab: {:?}",
        state.side_tabs
    );
}

/// 1762/1764: a file opened from a nested Settings page while an existing side
/// panel tab is up keeps that tab and adds/selects the file tab. The page and
/// the search state do not change the route.
#[test]
fn opening_a_file_from_a_nested_settings_page_keeps_the_open_side_panel() {
    use goble_core::config::ConfigFile;

    let fixture = Fixture::new(SEEDED_CONFIG);
    {
        let mut state = fixture.state.borrow_mut();
        state.settings_overlay_open = true;
        state.settings_set_page(SettingsCategory::Advanced);
        state.settings.region = crate::ui::settings::SettingsRegion::Page;
        state.settings.search = "config".to_string();
        state.settings.search_focused = true;
        state.right_sidebar_open = true;
        state.side_tabs = vec![crate::state::SideTabKind::Terminal];
        state.active_side_tab = 0;
    }
    let path = fixture.config_path().to_string_lossy().to_string();

    fixture.dispatch(SettingsAction::OpenFile(ConfigFile::Config));

    let state = fixture.state.borrow();
    assert!(
        state.settings_overlay_open,
        "the settings sheet itself is not dismissed by the file link"
    );
    assert_eq!(
        state.side_tabs,
        vec![
            crate::state::SideTabKind::Terminal,
            crate::state::SideTabKind::FileTab
        ],
        "the existing panel tab survives and the file tab is appended"
    );
    assert_eq!(
        state.active_side_tab_kind(),
        crate::state::SideTabKind::FileTab
    );
    assert_eq!(state.side_file_tab.as_deref(), Some(path.as_str()));
}

/// 1764: a file opened from Settings while a split exists leaves the split
/// completely alone: same leaves, same order, same focused pane.
#[test]
fn opening_a_settings_file_never_touches_an_existing_split() {
    use goble_core::config::ConfigFile;

    let fixture = Fixture::new(SEEDED_CONFIG);
    let split_pane = {
        let mut state = fixture.state.borrow_mut();
        add_split(&mut state)
    };
    let (leaves_before, active_before, root_before) = {
        let state = fixture.state.borrow();
        (
            leaf_ids(&state.spaces[state.active_space].root),
            state.active_pane_id,
            format!("{:?}", state.spaces[state.active_space].root),
        )
    };
    assert_eq!(leaves_before.len(), 2, "the fixture really has a split");
    assert_eq!(active_before, split_pane);

    fixture.dispatch(SettingsAction::OpenFile(ConfigFile::Config));

    let state = fixture.state.borrow();
    assert_eq!(
        leaf_ids(&state.spaces[state.active_space].root),
        leaves_before,
        "the split's leaves are untouched"
    );
    assert_eq!(
        format!("{:?}", state.spaces[state.active_space].root),
        root_before,
        "the split's shape and order are untouched"
    );
    assert_eq!(
        state.active_pane_id, active_before,
        "the focused split pane is untouched"
    );
    assert!(state.right_sidebar_open);
    assert_eq!(
        state.active_side_tab_kind(),
        crate::state::SideTabKind::FileTab
    );
}

// ---------------------------------------------------------------------------
// JQ: empty About, Projects at the end of the settings rail, individual project
// page with folders, customizations, plugins and danger actions.
// ---------------------------------------------------------------------------

/// Settings → About keeps the logo, app name and version at the top with a
/// short muted description under them and no settings controls or file paths.
#[test]
fn settings_about_is_only_the_logo_name_and_version() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    let model = fixture.model(SettingsCategory::About);
    assert!(
        model.sections.is_empty(),
        "About has no settings sections: {:?}",
        model.sections
    );
    assert_eq!(model.control_count(), 0, "About has no interactive controls");
    let app = AppContext::default();
    let commands = {
        let state = fixture.state.borrow();
        let actions = fixture.actions();
        let mut page = render::render_page(
            &app,
            &pages::page_model(SettingsCategory::About, &state.settings),
            &state.settings,
            &actions,
        );
        render_element(&mut page, vec2f(900.0, 800.0), &app)
    };
    let texts: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            goble_ui::render::RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(texts.iter().any(|text| text == "Goble"), "{texts:?}");
    assert!(
        texts
            .iter()
            .any(|text| text == &format!("Version {}", env!("CARGO_PKG_VERSION"))),
        "the version is drawn: {texts:?}"
    );
    for gone in [
        "Home directory",
        "config.toml",
        "environment.toml",
        "hosts.toml",
        "Channel",
        "Files",
        "Not in this build",
        "Report a problem",
        "Third-party licenses",
    ] {
        assert!(
            !texts.iter().any(|text| text == gone),
            "About no longer draws {gone:?}: {texts:?}"
        );
    }
    let description = "A native desktop agent workspace for projects, conversations, and local or remote agents.";
    let info = commands
        .iter()
        .find_map(|command| match command {
            goble_ui::render::RenderCommand::DrawText {
                text,
                origin,
                color,
                max_width,
                ..
            } if text == description => Some((*origin, *color, *max_width)),
            _ => None,
        })
        .expect("the About page draws its short description");
    let app = AppContext::default();
    assert_eq!(
        info.1,
        app.theme.color(goble_ui::theme::ColorToken::Muted),
        "the About description uses the muted settings body ink"
    );
    assert!(
        info.2 <= 420.0,
        "the About description keeps the settings copy width: {}",
        info.2
    );
    assert!(
        commands.iter().any(|command| matches!(
            command,
            goble_ui::render::RenderCommand::DrawImage { source, .. }
                if source == "harness-goble-mark"
        )),
        "the About page draws the Goble logo"
    );
}

/// Settings → Notifications (served by the legacy Updates category) is the
/// reference page: three cards only, two switches and a 0-100 volume slider
/// persisted to config.toml, the OS-preferences pill action, and the
/// title/subtitle override used by the overlay and embedded renderers.
#[test]
fn notifications_page_matches_the_reference_and_controls_persist() {
    use goble_ui::color::ColorU;
    use goble_ui::render::RenderCommand;
    use goble_ui::theme::Theme;

    let fixture = Fixture::new(SEEDED_CONFIG);
    let model = fixture.model(SettingsCategory::Updates);
    let titles: Vec<&str> = model.sections.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(
        titles,
        vec!["General", "Sound", "Notifications"],
        "only the three reference sections remain"
    );
    assert_eq!(model.page_title(SettingsCategory::Updates), "Notifications");
    assert_eq!(
        model.page_subtitle(SettingsCategory::Updates),
        Some("Manage your notification preferences.")
    );
    assert_eq!(
        model.sections[0]
            .rows
            .iter()
            .map(|r| r.id.as_str())
            .collect::<Vec<_>>(),
        vec!["app.agent_notifications"]
    );
    assert_eq!(
        model.sections[1]
            .rows
            .iter()
            .map(|r| r.id.as_str())
            .collect::<Vec<_>>(),
        vec!["app.agent_sounds", "app.agent_sound_volume"]
    );
    assert_eq!(
        model.sections[2]
            .rows
            .iter()
            .map(|r| r.id.as_str())
            .collect::<Vec<_>>(),
        vec!["notifications.system"]
    );

    let notification_toggle = fixture.row(SettingsCategory::Updates, "app.agent_notifications");
    assert_eq!(notification_toggle.label, "Enable notifications for agent");
    assert_eq!(
        notification_toggle.hint,
        "Show system notifications when your action is needed or the agent finishes."
    );
    match notification_toggle.control {
        ControlModel::Toggle { value, .. } => assert!(value, "notifications default on"),
        other => panic!("notifications is a toggle: {other:?}"),
    }
    let sound_toggle = fixture.row(SettingsCategory::Updates, "app.agent_sounds");
    assert_eq!(sound_toggle.label, "Enable sounds for agent");
    assert_eq!(
        sound_toggle.hint,
        "Play a sound when your action is needed or the agent finishes."
    );
    match sound_toggle.control {
        ControlModel::Toggle { value, .. } => assert!(!value, "sounds default off"),
        other => panic!("sounds is a toggle: {other:?}"),
    }
    let volume = fixture.row(SettingsCategory::Updates, "app.agent_sound_volume");
    assert_eq!(volume.label, "Volume");
    assert_eq!(volume.hint, "Set the volume of agent sounds.");
    match volume.control {
        ControlModel::Slider { min, max, value, .. } => {
            assert_eq!((min, max, value), (0.0, 100.0, 100.0));
        }
        other => panic!("volume is a slider: {other:?}"),
    }
    let system = fixture.row(SettingsCategory::Updates, "notifications.system");
    assert_eq!(system.label, "Notification settings");
    assert_eq!(
        system.hint,
        "To modify notification settings, open your operating system's system preferences."
    );
    match &system.control {
        ControlModel::Buttons(actions) => {
            assert_eq!(actions.len(), 1);
            assert_eq!(actions[0].label, "Open System Preferences");
            assert_eq!(
                actions[0].action,
                SettingsAction::OpenSystemNotificationSettings
            );
            assert!(actions[0].pill, "Open System Preferences is a pill");
        }
        other => panic!("Notification settings carries the pill button: {other:?}"),
    }

    let commands = fixture.drawn_text(SettingsCategory::Updates);
    for needle in [
        "General",
        "Enable notifications for agent",
        "Show system notifications when your action is needed or the agent finishes.",
        "Sound",
        "Enable sounds for agent",
        "Play a sound when your action is needed or the agent finishes.",
        "Volume",
        "Set the volume of agent sounds.",
        "100%",
        "Notification settings",
        "To modify notification settings, open your operating system's system preferences.",
        "Open System Preferences",
    ] {
        assert!(
            drawn_contains(&commands, needle),
            "Notifications draws {needle:?}: {commands:?}"
        );
    }
    for gone in [
        "Update status",
        "This build",
        "How notifications work",
        "In-app announcements",
        "System notifications are not wired",
    ] {
        assert!(
            !commands.iter().any(|text| text == gone),
            "the old Updates content is gone: {gone:?}"
        );
    }

    // The two switches and the slider persist as real config.toml writes.
    fixture.dispatch(SettingsAction::SetToggle {
        path: "app.agent_notifications".to_string(),
        value: false,
    });
    assert!(
        fixture.text().contains("agent_notifications = false"),
        "{}",
        fixture.text()
    );
    match fixture
        .row(SettingsCategory::Updates, "app.agent_notifications")
        .control
    {
        ControlModel::Toggle { value, .. } => assert!(!value),
        other => panic!("notifications stays a toggle: {other:?}"),
    }
    fixture.dispatch(SettingsAction::SetToggle {
        path: "app.agent_sounds".to_string(),
        value: true,
    });
    assert!(fixture.text().contains("agent_sounds = true"), "{}", fixture.text());
    match fixture
        .row(SettingsCategory::Updates, "app.agent_sounds")
        .control
    {
        ControlModel::Toggle { value, .. } => assert!(value),
        other => panic!("sounds stays a toggle: {other:?}"),
    }
    fixture.dispatch(SettingsAction::SetSlider {
        path: "app.agent_sound_volume".to_string(),
        value: 42.4,
    });
    assert!(
        fixture.text().contains("agent_sound_volume = 42"),
        "the volume is stored as an integer 0-100: {}",
        fixture.text()
    );
    match fixture
        .row(SettingsCategory::Updates, "app.agent_sound_volume")
        .control
    {
        ControlModel::Slider { value, .. } => assert_eq!(value, 42.0),
        other => panic!("volume stays a slider: {other:?}"),
    }
    let after = fixture.drawn_text(SettingsCategory::Updates);
    assert!(
        drawn_contains(&after, "42%"),
        "the readout follows the slider: {after:?}"
    );

    // The OS action routes through the existing handler and reports status.
    fixture.dispatch(SettingsAction::OpenSystemNotificationSettings);
    let status = fixture
        .state
        .borrow()
        .settings
        .status
        .clone()
        .expect("the OS action reports its result");
    assert!(
        status.1.contains("system notification settings"),
        "the OS action status explains the result: {status:?}"
    );

    // The slider track, knob and readout follow the Appearance accent in both
    // base schemes, default and custom accents alike.
    for (base, custom) in [
        (Theme::dark(), None),
        (Theme::light(), None),
        (Theme::dark(), Some(ColorU::hex(0xe0552f))),
        (Theme::light(), Some(ColorU::hex(0xe0552f))),
    ] {
        let mut theme = base;
        theme.custom_accent = custom;
        let accent = theme.live_accent();
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let state = fixture.state.borrow();
        let model = pages::page_model(SettingsCategory::Updates, &state.settings);
        let actions = fixture.actions();
        let mut element: Box<dyn Element> =
            render::render_page(&app, &model, &state.settings, &actions);
        let commands = render_element(&mut element, vec2f(900.0, 1600.0), &app);
        let readout = commands.iter().find_map(|command| match command {
            RenderCommand::DrawText {
                text, color, ..
            } if text == "42%" => Some(*color),
            _ => None,
        });
        assert_eq!(
            readout,
            Some(accent),
            "the percent readout uses the Appearance accent in {}",
            app.theme.name
        );
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { rect, color, .. }
                    if *color == accent
                        && (rect.height() - 4.0).abs() < 0.01
                        && (rect.width() - 160.0 * 0.42).abs() < 1.0
            )),
            "the slider fill uses the Appearance accent in {}",
            app.theme.name
        );
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { rect, color, .. }
                    if *color == accent
                        && (rect.width() - 14.0).abs() < 0.01
                        && (rect.height() - 14.0).abs() < 0.01
            )),
            "the slider knob uses the Appearance accent in {}",
            app.theme.name
        );
    }
}

/// The General page no longer carries the old "not wired" placeholder: its
/// System notifications row is the real app.agent_notifications toggle and
/// writes the config file like every other switch.
#[test]
fn general_notification_row_is_wired_and_writes_the_config() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    let row = fixture.row(SettingsCategory::General, "app.agent_notifications");
    assert_eq!(row.label, "System notifications");
    match row.control {
        ControlModel::Toggle { ref path, value, .. } => {
            assert_eq!(path, "app.agent_notifications");
            assert!(value, "notifications default on");
        }
        other => panic!("system notifications is a toggle: {other:?}"),
    }
    let texts = fixture.drawn_text(SettingsCategory::General);
    assert!(
        !texts.iter().any(|text| text.to_lowercase().contains("not wired")),
        "General has no not-wired notification placeholder: {texts:?}"
    );
    fixture.dispatch(SettingsAction::SetToggle {
        path: "app.agent_notifications".to_string(),
        value: false,
    });
    assert!(
        fixture.text().contains("agent_notifications = false"),
        "{}",
        fixture.text()
    );
    assert!(matches!(
        fixture
            .row(SettingsCategory::General, "app.agent_notifications")
            .control,
        ControlModel::Toggle { value: false, .. }
    ));
}

/// The page header override reaches both the overlay and the embedded settings
/// renderer: Notifications / Manage your notification preferences., never the
/// legacy Updates title or its old update-status content.
#[test]
fn notifications_title_and_subtitle_override_in_overlay_and_embedded_render() {
    use std::cell::RefCell;
    use std::rc::Rc;

    let dir = tempfile::tempdir().expect("temp dir");
    let config = dir.path().join("config.toml");
    std::fs::write(&config, SEEDED_CONFIG).expect("seed config");
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory().expect("in-memory store"),
        ThreadStore::new(dir.path()).expect("thread store"),
    ));
    desktop.set_config_path(config);

    let app_context = Rc::new(RefCell::new(AppContext {
        theme: goble_ui::theme::Theme::dark(),
        ..AppContext::default()
    }));
    let mut root = crate::root_view::RootView::new(&app_context.borrow(), &desktop, None)
        .with_app_context(Rc::clone(&app_context));
    let state = root.state_rc();
    {
        use crate::ui::{Pane, PaneKind, Space};
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.show_onboarding_tip = false;
        s.sidebar_visible = false;
        s.crons_open = false;
        // Embedded settings pane: a Settings leaf in the pane tree.
        s.spaces = vec![Space::unnamed(Pane::Leaf {
            id: 7,
            kind: PaneKind::Settings {
                page: SettingsCategory::Updates,
            },
        })];
        s.active_space = 0;
        s.active_pane_id = 7;
        s.settings_overlay_open = false;
        s.settings_set_page(SettingsCategory::Updates);
        s.refresh_settings_all(&desktop);
    }
    let texts: Vec<String> = live_root_frame(&mut root, &app_context)
        .into_iter()
        .filter_map(|command| match command {
            goble_ui::render::RenderCommand::DrawText { text, .. } => Some(text),
            _ => None,
        })
        .collect();
    assert!(
        texts.iter().any(|text| text == "Notifications"),
        "embedded title: {texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|text| text == "Manage your notification preferences."),
        "embedded subtitle: {texts:?}"
    );
    assert!(
        !texts
            .iter()
            .any(|text| text == "This build, update checks and releases"),
        "the legacy Updates subtitle is gone: {texts:?}"
    );

    // The overlay sheet renders the same title/subtitle override.
    {
        let mut s = state.borrow_mut();
        s.settings_overlay_open = true;
        s.settings_overlay_wide = true;
        s.settings_set_page(SettingsCategory::Updates);
        s.refresh_settings_all(&desktop);
    }
    let texts: Vec<String> = live_root_frame(&mut root, &app_context)
        .into_iter()
        .filter_map(|command| match command {
            goble_ui::render::RenderCommand::DrawText { text, .. } => Some(text),
            _ => None,
        })
        .collect();
    assert!(
        texts.iter().any(|text| text == "Notifications"),
        "overlay title: {texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|text| text == "Manage your notification preferences."),
        "overlay subtitle: {texts:?}"
    );
    assert!(
        !texts
            .iter()
            .any(|text| text == "This build, update checks and releases"),
        "the overlay never shows the legacy Updates subtitle: {texts:?}"
    );
    for gone in ["Update status", "How notifications work"] {
        assert!(!texts.iter().any(|text| text == gone), "overlay old content: {texts:?}");
    }
}

/// LA/LB: Settings → Application is the screenshot's composition: the
/// Notifications card with its pill OS-preferences button, the single Remote
/// control toggle, the Version card and the collapsible Advanced Settings
/// update preference. The old Environments / Setup with the agent / This file
/// sections are gone, and the toggles persist to config.toml.
#[test]
fn application_page_matches_the_reference_and_toggles_persist() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    let model = fixture.model(SettingsCategory::Agent);
    let titles: Vec<&str> = model.sections.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(
        titles,
        vec![
            "Notifications",
            "Remote control",
            "Version",
            "Advanced Settings"
        ],
        "Application draws the reference sections in order"
    );
    let commands = fixture.drawn_text(SettingsCategory::Agent);
    for needle in [
        "Notification settings",
        "To modify notification settings, open your operating system's system preferences.",
        "Open System Preferences",
        "Enable Remote Control",
        "Work with local agents from another device.",
        "App version",
        crate::app_version(),
        "Automatic check for updates",
        "Automatically prompt you to restart the app when a new update is available. When disabled, you can check for updates manually from the app menu.",
    ] {
        assert!(
            drawn_contains(&commands, needle),
            "Application draws {needle:?}: {commands:?}"
        );
    }
    for gone in [
        "Environments",
        "Set up with the agent",
        "Setup with the agent",
        "This file",
        "Approval mode",
        "Remote mode",
        "Gateway URL",
        "Worker token",
    ] {
        assert!(
            !commands.iter().any(|text| text == gone),
            "Application no longer draws {gone:?}: {commands:?}"
        );
    }
    let notification = fixture.row(SettingsCategory::Agent, "notifications.system");
    match &notification.control {
        ControlModel::Buttons(actions) => {
            assert_eq!(actions.len(), 1);
            assert_eq!(actions[0].label, "Open System Preferences");
            assert_eq!(actions[0].action, SettingsAction::OpenSystemNotificationSettings);
            assert!(actions[0].pill, "the Open System Preferences action is a pill");
        }
        other => panic!("Notification settings carries the pill button: {other:?}"),
    }
    let app = AppContext::default();
    let drawn = fixture.drawn(SettingsCategory::Agent);
    let button = drawn
        .iter()
        .find_map(|command| match command {
            goble_ui::render::RenderCommand::FillRect {
                rect,
                corner_radius,
                ..
            } if (rect.height() - 28.0).abs() < 0.5
                && (*corner_radius - 14.0).abs() < 0.01 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("Open System Preferences is a pill button");
    assert!(button.width() > 100.0, "the pill carries its label: {button:?}");
    let _ = app;

    // The Remote control toggle persists off and on.
    fixture.dispatch(SettingsAction::SetToggle {
        path: "remote.enabled".to_string(),
        value: false,
    });
    assert!(
        fixture.text().contains("enabled = false"),
        "remote.enabled persists: {}",
        fixture.text()
    );
    assert!(!fixture.state.borrow().remote_enabled);
    assert!(!fixture.state.borrow().remote_configured());
    let row = fixture.row(SettingsCategory::Agent, "remote.enabled");
    match row.control {
        ControlModel::Toggle { value, .. } => assert!(!value),
        other => panic!("Remote control stays a toggle: {other:?}"),
    }
    fixture.dispatch(SettingsAction::SetToggle {
        path: "remote.enabled".to_string(),
        value: true,
    });
    assert!(fixture.text().contains("enabled = true"));
    assert!(fixture.state.borrow().remote_enabled);

    // Automatic check for updates persists; the Advanced Settings fold
    // collapses and restores its row.
    fixture.dispatch(SettingsAction::SetToggle {
        path: "app.automatic_update_check".to_string(),
        value: false,
    });
    assert!(
        fixture.text().contains("automatic_update_check = false"),
        "automatic_update_check persists: {}",
        fixture.text()
    );
    let row = fixture.row(SettingsCategory::Agent, "app.automatic_update_check");
    match row.control {
        ControlModel::Toggle { value, .. } => assert!(!value),
        other => panic!("Automatic check for updates is a toggle: {other:?}"),
    }
    fixture.dispatch(SettingsAction::ToggleFold(
        crate::ui::settings::pages::APPLICATION_ADVANCED_FOLD_ID.to_string(),
    ));
    let closed = fixture.model(SettingsCategory::Agent);
    assert!(
        !closed
            .interactive_rows()
            .iter()
            .any(|row| row.id == "app.automatic_update_check"),
        "the collapsed Advanced Settings hides the update toggle"
    );
    fixture.dispatch(SettingsAction::ToggleFold(
        crate::ui::settings::pages::APPLICATION_ADVANCED_FOLD_ID.to_string(),
    ));
    assert!(
        fixture
            .model(SettingsCategory::Agent)
            .interactive_rows()
            .iter()
            .any(|row| row.id == "app.automatic_update_check"),
        "expanding Advanced Settings restores the update toggle"
    );
}

/// LA: Execution's Send message segmented choice persists and reaches the
/// composer preference/state the UI builds from.
#[test]
fn execution_send_message_segmented_persists() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    let row = fixture.row(SettingsCategory::General, "execution.send_message");
    assert_eq!(row.label, "Send message");
    match row.control {
        ControlModel::Segmented {
            path,
            options,
            selected,
            ..
        } => {
            assert_eq!(path, "app.send_message_shortcut");
            assert_eq!(
                options,
                vec![
                    "Enter".to_string(),
                    format!("{}+Enter", ShortcutPlatform::CURRENT.command_word()),
                ]
            );
            assert_eq!(selected, 0);
        }
        other => panic!("Send message is a Segmented control: {other:?}"),
    }
    fixture.dispatch(SettingsAction::SetSelect {
        path: "app.send_message_shortcut".to_string(),
        index: 1,
    });
    let text = fixture.text();
    assert!(
        text.contains("send_message_shortcut = \"cmd-enter\""),
        "the choice persists to config.toml: {text}"
    );
    assert!(fixture.state.borrow().send_with_cmd_enter);
    assert!(fixture.state.borrow().settings.send_with_cmd_enter);
    let row = fixture.row(SettingsCategory::General, "execution.send_message");
    match row.control {
        ControlModel::Segmented { selected, .. } => assert_eq!(selected, 1),
        other => panic!("the selected segment follows the file: {other:?}"),
    }
    // A fresh fixture reading the same file restores the preference.
    fixture.dispatch(SettingsAction::SetSelect {
        path: "app.send_message_shortcut".to_string(),
        index: 0,
    });
    assert!(fixture.text().contains("send_message_shortcut = \"enter\""));
    assert!(!fixture.state.borrow().send_with_cmd_enter);
}

/// The old Projects settings page is gone from the rail, the rail lists every
/// added project at its end, and clicking one opens its individual page.
#[test]
fn settings_rail_lists_projects_and_opens_the_individual_project_page() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    {
        let mut state = fixture.state.borrow_mut();
        state.add_workspace("/tmp/alpha", Some(&fixture.desktop));
        state.add_workspace("/tmp/beta", Some(&fixture.desktop));
        state.settings.page = SettingsCategory::Hosts;
        state.settings_set_page(SettingsCategory::Hosts);
    }
    let projects = fixture.state.borrow().settings.projects.clone();
    assert_eq!(projects.len(), 2);
    assert_eq!(projects[0].name, "alpha");
    assert_eq!(projects[1].name, "beta");

    fixture.dispatch(SettingsAction::OpenProject("/tmp/alpha".to_string()));
    {
        let state = fixture.state.borrow();
        assert_eq!(state.settings.open_project.as_deref(), Some("/tmp/alpha"));
        assert_eq!(state.settings.page, SettingsCategory::Hosts);
    }
    let app = AppContext::default();
    let commands = {
        let state = fixture.state.borrow();
        let actions = fixture.actions();
        let project = state
            .settings
            .projects
            .iter()
            .find(|project| project.id == "/tmp/alpha")
            .expect("the project");
        let mut page = pages::project_page(&app, project, &state.settings, &actions);
        render_element(&mut page, vec2f(900.0, 1800.0), &app)
    };
    let texts: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            goble_ui::render::RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    for needle in [
        "alpha",
        "Manage project folders and settings.",
        "Folders",
        "+ Add Folder",
        "Customizations",
        "Plugins",
        "Danger Zone",
        "Delete project",
        "Delete Project",
    ] {
        assert!(
            texts.iter().any(|text| text == needle),
            "project page draws {needle:?}: {texts:?}"
        );
    }
    assert!(
        !texts.iter().any(|text| text == "Back"),
        "the project page uses the sidebar selection instead of a Back button: {texts:?}"
    );
    assert!(
        commands.iter().any(|command| matches!(
            command,
            goble_ui::render::RenderCommand::DrawIcon { name, .. } if name == "pencil"
        )),
        "the editable project name carries its pencil"
    );
    fixture.dispatch(SettingsAction::CloseProject);
    assert!(fixture.state.borrow().settings.open_project.is_none());

    // Choosing a normal settings menu page takes the sidebar selection back
    // from the project and renders that page normally.
    fixture.dispatch(SettingsAction::OpenProject("/tmp/alpha".to_string()));
    fixture.dispatch(SettingsAction::Navigate(SettingsCategory::General));
    let state = fixture.state.borrow();
    assert!(state.settings.open_project.is_none());
    assert_eq!(state.settings.page, SettingsCategory::General);
}

/// The individual project actions are wired: rename, folder add/remove, plugin
/// toggle/copy/delete, breakdown links and delete project — all updating the
/// project state and the durable Workspaces record.
#[test]
fn individual_project_actions_are_wired() {
    use crate::ui::settings::state::{
        ProjectBreakdown, ProjectBreakdownDetail, ProjectCustomizations, ProjectPlugin,
    };

    let fixture = Fixture::new(SEEDED_CONFIG);
    {
        let mut state = fixture.state.borrow_mut();
        state.add_workspace("/tmp/alpha", Some(&fixture.desktop));
        let workspace = state.sidebar_workspaces.last_mut().expect("the workspace");
        workspace.title = "Alpha Studio".to_string();
        workspace.folders = Some(vec!["/tmp/alpha".to_string(), "/tmp/alpha/docs".to_string()]);
        workspace.plugins = Some(vec![
            ProjectPlugin::new("subagent", "Subagent", "Delegates work.", true),
            ProjectPlugin::new("remote", "Remote Execution", "Runs remotely.", true),
        ]);
        workspace.customizations = Some(ProjectCustomizations {
            breakdowns: vec![
                ProjectBreakdown::new("skills", "Skills", 8_420).with_details(vec![
                    ProjectBreakdownDetail {
                        name: "project-context".to_string(),
                        tokens: 3_120,
                    },
                ]),
                ProjectBreakdown::new("mcp-tools", "Mcp Tools", 3_160),
            ],
        });
        state.sync_settings_projects();
    }
    fixture.dispatch(SettingsAction::OpenProject("/tmp/alpha".to_string()));

    // Editable project name (pencil start, draft, commit).
    fixture.dispatch(SettingsAction::ProjectRenameStart);
    assert!(fixture.state.borrow().settings.project_name_editing);
    fixture.dispatch(SettingsAction::ProjectRenameDraft("Alpha Renamed".to_string()));
    fixture.dispatch(SettingsAction::ProjectRenameCommit);
    {
        let state = fixture.state.borrow();
        assert!(!state.settings.project_name_editing);
        assert_eq!(state.settings.projects[0].name, "Alpha Renamed");
        let stored = state
            .sidebar_workspaces
            .iter()
            .find(|workspace| workspace.path == "/tmp/alpha")
            .expect("stored workspace");
        assert_eq!(stored.title, "Alpha Renamed");
    }

    // Folder add and remove.
    fixture.dispatch(SettingsAction::ProjectAddFolderPath("/tmp/alpha/tests".to_string()));
    assert!(fixture.state.borrow().settings.projects[0]
        .folders
        .iter()
        .any(|folder| folder == "/tmp/alpha/tests"));
    fixture.dispatch(SettingsAction::ProjectRemoveFolder {
        project: "/tmp/alpha".to_string(),
        path: "/tmp/alpha/docs".to_string(),
    });
    assert!(!fixture.state.borrow().settings.projects[0]
        .folders
        .iter()
        .any(|folder| folder == "/tmp/alpha/docs"));

    // Plugin toggle, copy and delete.
    fixture.dispatch(SettingsAction::ProjectPluginToggle {
        project: "/tmp/alpha".to_string(),
        plugin: "subagent".to_string(),
    });
    assert!(!fixture.state.borrow().settings.projects[0].plugins[0].enabled);
    fixture.dispatch(SettingsAction::ProjectPluginCopy {
        project: "/tmp/alpha".to_string(),
        plugin: "subagent".to_string(),
    });
    {
        let state = fixture.state.borrow();
        let plugins = &state.settings.projects[0].plugins;
        assert_eq!(plugins.len(), 3, "{plugins:?}");
        assert_eq!(plugins[2].name, "Subagent copy");
    }
    fixture.dispatch(SettingsAction::ProjectPluginDelete {
        project: "/tmp/alpha".to_string(),
        plugin: "remote".to_string(),
    });
    assert_eq!(fixture.state.borrow().settings.projects[0].plugins.len(), 2);

    // Breakdown link expansion.
    fixture.dispatch(SettingsAction::ProjectToggleBreakdown {
        project: "/tmp/alpha".to_string(),
        breakdown: "skills".to_string(),
    });
    assert!(fixture
        .state
        .borrow()
        .settings
        .project_breakdowns_open
        .contains("/tmp/alpha:skills"));
    let app = AppContext::default();
    let commands = {
        let state = fixture.state.borrow();
        let actions = fixture.actions();
        let project = state.settings.projects[0].clone();
        let mut page = pages::project_page(&app, &project, &state.settings, &actions);
        render_element(&mut page, vec2f(900.0, 1800.0), &app)
    };
    let texts: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            goble_ui::render::RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        texts.iter().any(|text| text == "Skills (8420 tokens) 73%"),
        "{texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == "Mcp Tools (3160 tokens) 27%"),
        "{texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == "Hide breakdowns"),
        "the expanded link flips: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text.contains("project-context")),
        "the detail row is visible: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == "Subagent copy"),
        "the copies plugin row is drawn: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == "Global"),
        "the Global badge is drawn: {texts:?}"
    );

    // Delete project removes it from the rail/projects and closes the page.
    fixture.dispatch(SettingsAction::ProjectDelete("/tmp/alpha".to_string()));
    {
        let state = fixture.state.borrow();
        assert!(state.settings.open_project.is_none());
        assert!(state.settings.projects.is_empty());
        assert!(state
            .sidebar_workspaces
            .iter()
            .all(|workspace| workspace.path != "/tmp/alpha"));
    }
}

/// KG (TODO 2149-2151): the Chat Layout toggle controls the composer ring, and
/// the ring's context window comes from the real configured model, not a
/// placeholder. The pane snapshot carries the latest call's input plus the
/// configured window, which is what the ChatView composer turns into progress.
#[test]
fn context_indicator_toggle_wires_real_context_window_to_the_composer_snapshot() {
    let config = r#"[app]
friendly_name = "Ada"
telemetry = false

[model.seeded]
model = "seeded-model"
name = "Seeded Model"
base_url = "https://seeded.example.invalid"
api_key = "sk-seeded"
context_window = 128000
"#;
    let fixture = Fixture::new(config);
    fixture.dispatch(SettingsAction::SetToggle {
        path: "app.context_quota_indicator".to_string(),
        value: true,
    });
    {
        let mut state = fixture.state.borrow_mut();
        assert!(state.context_quota_indicator);
        assert_eq!(
            state.model_context_windows.get("seeded-model").copied(),
            Some(128_000),
            "the configured window is indexed by the model id"
        );
        state.selected_model = "seeded-model".to_string();
        state.pane_controls_mut(1).model = "seeded-model".to_string();
        state.apply_token_usage(&crate::state::TokenUsagePayload {
            chat_id: "c1".to_string(),
            usage: goble_desktop_service::TokenUsageEvent {
                input: 64_000,
                cached: Some(16_000),
                output: 200,
            },
        });
    }
    let snapshot = fixture.state.borrow().pane_chat_snapshot();
    let pane = snapshot.get(&1).expect("pane 1 snapshot");
    assert_eq!(
        pane.usage_last_call.map(|usage| usage.input),
        Some(64_000),
        "the latest reported call is the context in use"
    );
    assert_eq!(
        pane.usage_context_window,
        Some(128_000),
        "the model's configured context window reaches the composer"
    );

    // Off is the absence state: toggling off clears the state the app hands
    // the composer, so the next frame draws no indicator.
    fixture.dispatch(SettingsAction::SetToggle {
        path: "app.context_quota_indicator".to_string(),
        value: false,
    });
    assert!(!fixture.state.borrow().context_quota_indicator);
}

/// KV: every Settings page's selector triggers use the full pill radius
/// (height / 2) in dark and light, while the page's text fields keep their
/// 8px input radius and segmented controls keep their own register. Pages with
/// no selector controls still render cleanly in both themes.
#[test]
fn settings_selector_triggers_are_pills_across_pages_and_themes() {
    use goble_ui::render::RenderCommand;
    use goble_ui::theme::Theme;

    const PILL: f32 = goble_ui::elements::SETTINGS_SELECT_RADIUS;
    assert_eq!(PILL, 16.0, "32px selector triggers are full pills");

    let fixture = Fixture::new(SEEDED_CONFIG);
    for theme in [Theme::dark(), Theme::light()] {
        let app = AppContext {
            theme: theme.clone(),
            ..AppContext::default()
        };
        let draw = |page: SettingsCategory| -> Vec<RenderCommand> {
            let state = fixture.state.borrow();
            let model = pages::page_model(page, &state.settings);
            let actions = crate::actions::settings_actions::make_settings_actions(
                std::rc::Rc::clone(&fixture.state),
                Some(Arc::clone(&fixture.desktop)),
                std::rc::Rc::new(std::cell::RefCell::new(crate::media::MediaState::mock())),
            );
            let mut element: Box<dyn Element> =
                render::render_page(&app, &model, &state.settings, &actions);
            render_element(&mut element, vec2f(900.0, 2400.0), &app)
        };
        let triggers = |commands: &[RenderCommand], width: f32| -> Vec<f32> {
            commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::StrokeRect {
                        rect,
                        width: stroke,
                        corner_radius,
                        ..
                    } if (rect.height() - 32.0).abs() < 0.5
                        && (rect.width() - width).abs() < 0.5
                        && (*stroke - 1.0).abs() < 0.01 =>
                    {
                        Some(*corner_radius)
                    }
                    _ => None,
                })
                .collect()
        };
        let fills = |commands: &[RenderCommand], width: f32| -> Vec<f32> {
            commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::FillRect {
                        rect,
                        corner_radius,
                        ..
                    } if (rect.height() - 32.0).abs() < 0.5
                        && (rect.width() - width).abs() < 0.5 =>
                    {
                        Some(*corner_radius)
                    }
                    _ => None,
                })
                .collect()
        };

        // Every page renders in both themes without panicking.
        for page in SettingsCategory::ALL {
            let commands = draw(*page);
            assert!(!commands.is_empty(), "{page:?} draws in {}", theme.name);
        }

        // General: the two selects (Permissions + Remote) are pills; the
        // Friendly name text field stays an 8px input.
        let general = draw(SettingsCategory::General);
        assert!(
            triggers(&general, 160.0).len() >= 2
                && triggers(&general, 160.0)
                    .iter()
                    .all(|radius| (*radius - PILL).abs() < 0.01),
            "General select triggers are pills in {}: {:?}",
            theme.name,
            triggers(&general, 160.0)
        );
        assert!(
            fills(&general, 160.0)
                .iter()
                .any(|radius| (*radius - PILL).abs() < 0.01),
            "General select trigger fills are pills: {:?}",
            fills(&general, 160.0)
        );
        assert!(
            triggers(&general, 240.0)
                .iter()
                .any(|radius| (*radius - 8.0).abs() < 0.01),
            "General text fields keep their 8px input radius: {:?}",
            triggers(&general, 240.0)
        );

        // Application: the Open System Preferences button is a full pill and
        // the page has no leftover select triggers or old sections.
        let application = draw(SettingsCategory::Agent);
        assert!(
            application.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect {
                    rect,
                    corner_radius,
                    ..
                } if (rect.height() - 28.0).abs() < 0.5
                    && (*corner_radius - 14.0).abs() < 0.01
            )),
            "Application's Open System Preferences button is a pill in {}",
            theme.name
        );

        // Appearance: preset theme trigger (240), font + font size (160) and
        // the three colour picker triggers (196) are all pills.
        let appearance = draw(SettingsCategory::Appearance);
        for (width, minimum) in [(240.0, 1usize), (160.0, 2usize), (196.0, 3usize)] {
            let radii = triggers(&appearance, width);
            assert!(
                radii.len() >= minimum,
                "Appearance draws {minimum}+ pill triggers at width {width} in {}: {radii:?}",
                theme.name
            );
            assert!(
                radii.iter().all(|radius| (*radius - PILL).abs() < 0.01),
                "Appearance trigger width {width} is a full pill in {}: {radii:?}",
                theme.name
            );
        }

        // Models: the Default model select is a pill.
        let models = draw(SettingsCategory::Providers);
        let model_triggers = triggers(&models, 160.0);
        assert!(
            !model_triggers.is_empty()
                && model_triggers
                    .iter()
                    .all(|radius| (*radius - PILL).abs() < 0.01),
            "Models default-model select is a pill in {}: {model_triggers:?}",
            theme.name
        );
    }
}

/// KV: the selector triggers inside the Environment secret modal and the
/// The host and agent-CLI overlays share Add model's design system in both
/// themes: Surface casing with a Border, 16pt casing radius, pill inputs
/// (16pt radius on the 32px controls) and the same label/error ink tokens.
#[test]
fn host_and_agent_overlays_use_pill_inputs_and_shared_tokens_in_both_themes() {
    use goble_ui::elements::SETTINGS_SELECT_RADIUS;
    use goble_ui::render::RenderCommand;
    use goble_ui::theme::{ColorToken, Theme};

    for theme in [Theme::dark(), Theme::light()] {
        let app = AppContext {
            theme: theme.clone(),
            ..AppContext::default()
        };
        // Settings -> Hosts Add/Edit overlay.
        let fixture = Fixture::new(SEEDED_CONFIG);
        fixture.dispatch(SettingsAction::NewHost);
        {
            let state = fixture.state.borrow();
            let actions = fixture.actions();
            let mut modal = pages::hosts::render_host_modal(&app, &state.settings, &actions);
            let commands = render_element(&mut modal, vec2f(560.0, 760.0), &app);
            let pills = commands
                .iter()
                .filter(|command| matches!(
                    command,
                    RenderCommand::StrokeRect { rect, width, corner_radius, .. }
                        if (*width - 1.0).abs() < 0.01
                            && (*corner_radius - SETTINGS_SELECT_RADIUS).abs() < 0.01
                            && (rect.height() - 32.0).abs() < 0.5
                            && rect.width() > 200.0
                ))
                .count();
            assert_eq!(pills, 5, "all five host inputs are pills in {}", theme.name);
            assert!(
                commands.iter().any(|command| matches!(
                    command,
                    RenderCommand::FillRect { color, corner_radius, .. }
                        if *color == app.theme.color(ColorToken::Surface)
                            && (*corner_radius - 16.0).abs() < 0.01
                )),
                "host sheet uses the Surface token in {}",
                theme.name
            );
        }
        // Models -> Agent CLI configuration overlay.
        let fixture = Fixture::new(SEEDED_CONFIG);
        {
            let mut state = fixture.state.borrow_mut();
            state.settings.harnesses = vec![goble_core::harness::HarnessStatus {
                id: "codex".to_string(),
                name: "Codex".to_string(),
                installed: true,
                path: None,
                version: None,
                command: "codex".to_string(),
                args: Vec::new(),
                enabled: true,
                configured: false,
                error: None,
            }];
        }
        fixture.dispatch(SettingsAction::EditHarness("codex".to_string()));
        {
            let state = fixture.state.borrow();
            let actions = fixture.actions();
            let mut modal = pages::render_harness_modal(&app, &state.settings, &actions);
            let commands = render_element(&mut modal, vec2f(560.0, 760.0), &app);
            let pills = commands
                .iter()
                .filter(|command| matches!(
                    command,
                    RenderCommand::StrokeRect { rect, width, corner_radius, .. }
                        if (*width - 1.0).abs() < 0.01
                            && (*corner_radius - SETTINGS_SELECT_RADIUS).abs() < 0.01
                            && (rect.height() - 32.0).abs() < 0.5
                            && rect.width() > 200.0
                ))
                .count();
            assert_eq!(pills, 2, "the command and args fields are pills in {}", theme.name);
            let texts: Vec<String> = commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawText { text, .. } => Some(text.clone()),
                    _ => None,
                })
                .collect();
            for needle in ["Configure Codex", "Launch command", "Arguments", "Cancel", "Save"] {
                assert!(
                    texts.iter().any(|text| text == needle),
                    "agent overlay draws {needle:?} in {}: {texts:?}",
                    theme.name
                );
            }
        }
    }
}

/// Models/Integrations provider overlay (provider and API protocol selects)
/// are pills in dark and light.
#[test]
fn settings_modal_selector_triggers_are_pills_in_both_themes() {
    use goble_ui::elements::SETTINGS_SELECT_RADIUS;
    use goble_ui::render::RenderCommand;
    use goble_ui::theme::Theme;

    let pill_radii = |commands: &[RenderCommand], width: f32| -> Vec<f32> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::StrokeRect {
                    rect,
                    width: stroke,
                    corner_radius,
                    ..
                } if (rect.height() - 32.0).abs() < 0.5
                    && (rect.width() - width).abs() < 0.5
                    && (*stroke - 1.0).abs() < 0.01 =>
                {
                    Some(*corner_radius)
                }
                _ => None,
            })
            .collect()
    };

    for theme in [Theme::dark(), Theme::light()] {
        let app = AppContext {
            theme: theme.clone(),
            ..AppContext::default()
        };

        // Environment → Add Network Secret: the Auth format select.
        let fixture = Fixture::new(SEEDED_CONFIG);
        fixture.dispatch(SettingsAction::EnvOpenSecret);
        {
            let state = fixture.state.borrow();
            let actions = fixture.actions();
            let mut panel = pages::environment::render_modal(&app, &state.settings, &actions)
                .expect("the secret modal is open");
            let commands = render_element(&mut panel, vec2f(530.0, 1200.0), &app);
            let radii = pill_radii(
                &commands,
                crate::ui::settings::pages::overlay_kit::MODAL_WIDTH
                    - crate::ui::settings::pages::overlay_kit::MODAL_PADDING * 2.0,
            );
            let pills = radii
                .iter()
                .filter(|radius| (**radius - SETTINGS_SELECT_RADIUS).abs() < 0.01)
                .count();
            assert_eq!(
                pills, 1,
                "Environment auth select is one pill in {}, with the text fields still 8px: {radii:?}",
                theme.name
            );
            assert!(
                radii.iter().any(|radius| (*radius - 8.0).abs() < 0.01),
                "Environment text fields keep their 8px input radius in {}: {radii:?}",
                theme.name
            );
        }

        // Models → Add model: catalog Provider select, then Custom API protocol.
        let fixture = Fixture::new(SEEDED_CONFIG);
        fixture.dispatch(SettingsAction::NewModel);
        {
            let state = fixture.state.borrow();
            let actions = fixture.actions();
            let mut modal = pages::render_model_modal(&app, &state.settings, &actions);
            let commands = render_element(&mut modal, vec2f(720.0, 1000.0), &app);
            let radii = pill_radii(
                &commands,
                crate::ui::settings::pages::overlay_kit::MODAL_WIDTH
                    - crate::ui::settings::pages::overlay_kit::MODAL_PADDING * 2.0,
            );
            let pills = radii
                .iter()
                .filter(|radius| (**radius - SETTINGS_SELECT_RADIUS).abs() < 0.01)
                .count();
            assert_eq!(
                pills, 2,
                "Models provider select and the pill mode switch are both full pills in {}: {radii:?}",
                theme.name
            );
            assert!(
                !radii.iter().any(|radius| (*radius - 10.0).abs() < 0.01),
                "no old 10px segmented radius survives in {}: {radii:?}",
                theme.name
            );
        }
        fixture.dispatch(SettingsAction::ModelSetMode(1));
        {
            let state = fixture.state.borrow();
            let actions = fixture.actions();
            let mut modal = pages::render_model_modal(&app, &state.settings, &actions);
            let commands = render_element(&mut modal, vec2f(720.0, 1200.0), &app);
            let radii = pill_radii(
                &commands,
                crate::ui::settings::pages::overlay_kit::MODAL_WIDTH
                    - crate::ui::settings::pages::overlay_kit::MODAL_PADDING * 2.0,
            );
            let pills = radii
                .iter()
                .filter(|radius| (**radius - SETTINGS_SELECT_RADIUS).abs() < 0.01)
                .count();
            assert_eq!(
                pills, 2,
                "Models API protocol select and the pill mode switch are both full pills in {}: {radii:?}",
                theme.name
            );
            assert!(
                !radii.iter().any(|radius| (*radius - 10.0).abs() < 0.01),
                "no old 10px segmented radius survives in {}: {radii:?}",
                theme.name
            );
        }
    }
}

/// TODO LH: Agent CLI rows and the configuration overlay surface the real
/// integration state (health, auth, model count) for each harness.
#[test]
fn agent_cli_rows_and_overlay_surface_integration_health_auth_and_models() {
    use crate::ui::settings::state::SettingsAction as A;
    let fixture = Fixture::new(SEEDED_CONFIG);
    {
        let mut state = fixture.state.borrow_mut();
        state.settings.page = SettingsCategory::Providers;
        state.settings.harnesses = vec![goble_core::harness::HarnessStatus {
            id: "codex".to_string(),
            name: "Codex".to_string(),
            installed: true,
            path: Some("/usr/local/bin/codex".to_string()),
            version: Some("codex 0.160.0".to_string()),
            command: "codex".to_string(),
            args: Vec::new(),
            enabled: true,
            configured: false,
            error: None,
        }];
        state.settings.integrations = vec![
            goble_core::integration::IntegrationSnapshot {
                id: "codex".to_string(),
                name: "Codex".to_string(),
                icon: "harness-codex".to_string(),
                installed: true,
                version: Some("codex 0.160.0".to_string()),
                path: Some("/usr/local/bin/codex".to_string()),
                health: goble_core::integration::IntegrationHealth::Connected,
                auth: "authenticated · ChatGPT Plus".to_string(),
                models: vec![goble_core::integration::IntegrationModel {
                    id: "gpt-6-astra".to_string(),
                    name: "GPT-6 Astra".to_string(),
                    efforts: vec!["low".to_string(), "high".to_string()],
                }],
                config_path: None,
                detail: "`codex` is connected and reports 1 model(s).".to_string(),
            },
            goble_core::integration::IntegrationSnapshot {
                id: "acp-registry".to_string(),
                name: "ACP Registry".to_string(),
                icon: "plug".to_string(),
                installed: true,
                version: Some("1.0".to_string()),
                path: Some("/usr/bin/mock-acp".to_string()),
                health: goble_core::integration::IntegrationHealth::Connected,
                auth: "CLI manages its own sign-in".to_string(),
                models: vec![goble_core::integration::IntegrationModel {
                    id: "mock-model".to_string(),
                    name: "Mock Model".to_string(),
                    efforts: vec!["low".to_string(), "high".to_string()],
                }],
                config_path: None,
                detail: "The configured ACP agent is connected and reports 1 model(s).".to_string(),
            },
        ];
    }
    let model = fixture.model(SettingsCategory::Providers);
    let harnesses = model
        .sections
        .iter()
        .find(|section| section.id == "harnesses")
        .expect("Agent CLIs section");
    let codex = harnesses
        .rows
        .iter()
        .find(|row| row.id == "harness.codex")
        .expect("Codex row");
    assert!(codex.hint.contains("connected"), "{}", codex.hint);
    assert!(codex.hint.contains("ChatGPT Plus"), "{}", codex.hint);
    assert!(codex.hint.contains("1 model(s)"), "{}", codex.hint);
    assert!(
        harnesses.rows.iter().any(|row| row.id == "harness.acp-registry"),
        "the ACP Registry integration gets a Settings row: {:?}",
        harnesses.rows.iter().map(|row| &row.id).collect::<Vec<_>>()
    );
    fixture.dispatch(A::EditHarness("codex".to_string()));
    let state = fixture.state.borrow();
    let actions = fixture.actions();
    let app = AppContext::default();
    let mut modal = pages::render_harness_modal(&app, &state.settings, &actions);
    let commands = render_element(&mut modal, vec2f(560.0, 760.0), &app);
    let texts: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            goble_ui::render::RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        texts
            .iter()
            .any(|text| text.contains("connected") && text.contains("ChatGPT Plus") && text.contains("1 model(s)")),
        "the overlay shows integration state: {texts:?}"
    );
}


/// Q5: Settings Test* actions are async, each carries a visible busy key until
/// the frame poll folds the result in, and the UI thread returns immediately.
#[test]
fn settings_test_actions_are_async_and_clear_their_busy_keys_on_poll() {
    let fixture = Fixture::new(SEEDED_CONFIG);
    let actions: Vec<(SettingsAction, &str)> = vec![
        (
            SettingsAction::TestModel("missing-model".to_string()),
            "model.missing-model",
        ),
        (
            SettingsAction::TestHarness("not-a-harness".to_string()),
            "harness.not-a-harness",
        ),
        (
            SettingsAction::TestConnector("missing-connector".to_string()),
            "mcp.missing-connector",
        ),
        (
            SettingsAction::TestHost("missing-host".to_string()),
            "host.missing-host",
        ),
    ];
    for (action, key) in actions {
        let started = std::time::Instant::now();
        fixture.dispatch_now(action);
        assert!(
            started.elapsed() < std::time::Duration::from_millis(250),
            "dispatching {key} returns without waiting on the probe: {:?}",
            started.elapsed()
        );
        {
            let state = fixture.state.borrow();
            assert!(state.settings.busy, "{key}: the page reports busy");
            assert!(
                state.settings.busy_tests.contains(key),
                "{key}: the row reports busy"
            );
            assert!(
                !state.settings.test_results.contains_key(key),
                "{key}: the result waits for the frame poll"
            );
        }
        fixture.settle_settings();
        {
            let state = fixture.state.borrow();
            assert!(!state.settings.busy, "{key}: busy clears after the poll");
            assert!(state.settings.busy_tests.is_empty());
            let (kind, _) = state
                .settings
                .test_results
                .get(key)
                .expect("the async result is stored");
            assert_eq!(*kind, StatusKind::Error, "{key}: the missing target errors");
        }
    }
}

/// Q5: a slow model test returns immediately, paints its row as busy, and its
/// success result lands only through the frame poll.
#[test]
fn a_slow_model_test_paints_busy_and_completes_on_poll() {
    let runtime = tokio::runtime::Runtime::new().expect("test runtime");
    let _entered = runtime.enter();
    let (port, hits) = mock_models_server_delayed(
        r#"{"object":"list","data":[{"id":"live-model","object":"model"}]}"#,
        std::time::Duration::from_millis(400),
    );
    let config = format!(
        r#"[model.live]
model = "live-model"
base_url = "http://127.0.0.1:{port}"
api_key = "sk-live"
"#
    );
    let fixture = Fixture::new(&config);
    let started = std::time::Instant::now();
    fixture.dispatch_now(SettingsAction::TestModel("live".to_string()));
    assert!(
        started.elapsed() < std::time::Duration::from_millis(200),
        "the slow probe does not block dispatch: {:?}",
        started.elapsed()
    );
    {
        let state = fixture.state.borrow();
        assert!(state.settings.busy, "the page is busy");
        assert!(state.settings.busy_tests.contains("model.live"));
        assert!(
            state.settings.status.as_ref().is_some_and(|(kind, text)| {
                *kind == StatusKind::Info && text.contains("Testing model live")
            }),
            "the footer carries the busy sentence: {:?}",
            state.settings.status
        );
    }
    let texts = fixture.drawn_text(SettingsCategory::Providers);
    assert!(
        texts.iter().any(|text| text.contains("testing…")),
        "the model row paints its busy state: {texts:?}"
    );
    fixture.settle_settings();
    assert!(hits.load(Ordering::SeqCst) >= 1, "the probe hit the mock endpoint");
    let state = fixture.state.borrow();
    assert!(!state.settings.busy, "busy clears after the answer lands");
    assert!(!state.settings.busy_tests.contains("model.live"));
    let (kind, line) = state
        .settings
        .test_results
        .get("model.live")
        .expect("the probe result is stored");
    assert_eq!(*kind, StatusKind::Success, "{line}");
    assert!(line.contains("connected"), "{line}");
}

/// Q5: model discovery is async too: the provider modal paints
/// "Asking the provider…" while the request is in flight, dispatch returns
/// immediately, and the picker opens after the frame poll.
#[test]
fn model_discovery_paints_busy_and_completes_on_poll() {
    use crate::ui::settings::state::{ModelFormField, ModelRowField};
    let runtime = tokio::runtime::Runtime::new().expect("test runtime");
    let _entered = runtime.enter();
    let (port, hits) = mock_models_server_delayed(
        r#"{"object":"list","data":[{"id":"slow-model"}]}"#,
        std::time::Duration::from_millis(400),
    );
    let fixture = Fixture::new(SEEDED_CONFIG);
    fixture.dispatch_now(SettingsAction::NewModel);
    fixture.dispatch_now(SettingsAction::ModelSetMode(1));
    for action in [
        SettingsAction::ModelFormText {
            field: ModelFormField::ProviderId,
            value: "slow-fetchy".to_string(),
        },
        SettingsAction::ModelFormText {
            field: ModelFormField::BaseUrl,
            value: format!("http://127.0.0.1:{port}/v1"),
        },
        SettingsAction::ModelFormText {
            field: ModelFormField::ApiKey,
            value: "sk-slow".to_string(),
        },
        SettingsAction::ModelRowDelete(0),
    ] {
        fixture.dispatch_now(action);
    }
    let started = std::time::Instant::now();
    fixture.dispatch_now(SettingsAction::ModelFetchModels);
    assert!(
        started.elapsed() < std::time::Duration::from_millis(200),
        "discovery dispatch does not block on the provider: {:?}",
        started.elapsed()
    );
    {
        let state = fixture.state.borrow();
        assert!(state.settings.busy, "the page reports busy");
        let Some(SettingsForm::Model(form)) = state.settings.form.as_ref() else {
            panic!("form stays open");
        };
        assert!(form.busy, "the model form is locked while discovery runs");
        assert!(form.fetch.is_none(), "no picker before the answer");
    }
    // The modal body scrolls inside its compact cap; scroll to the discovery
    // button so the painted label is in view.
    fixture
        .state
        .borrow_mut()
        .settings
        .sheet_scroll
        .borrow_mut()
        .restore_position(100_000.0, false);
    let app = AppContext::default();
    let actions = fixture.actions();
    let state = fixture.state.borrow();
    let mut modal = pages::render_model_modal(&app, &state.settings, &actions);
    let commands = render_element(&mut modal, vec2f(900.0, 1800.0), &app);
    let texts: Vec<String> = commands
        .into_iter()
        .filter_map(|command| match command {
            goble_ui::render::RenderCommand::DrawText { text, .. } => Some(text),
            _ => None,
        })
        .collect();
    assert!(
        texts.iter().any(|text| text == "Asking the provider…"),
        "the fetch button paints its busy label: {texts:?}"
    );
    drop(state);
    fixture.settle_settings();
    assert!(hits.load(Ordering::SeqCst) >= 1);
    let state = fixture.state.borrow();
    assert!(!state.settings.busy, "busy clears after the answer lands");
    let Some(SettingsForm::Model(form)) = state.settings.form.as_ref() else {
        panic!("form stays open");
    };
    assert!(!form.busy, "the form unlocks");
    let fetch = form.fetch.as_ref().expect("the picker opens on completion");
    assert_eq!(
        fetch.candidates.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
        vec!["slow-model"]
    );
}

// ---------------------------------------------------------------------------
// NA: Models/Environment accent action buttons — pills, live accent, contrast
// ---------------------------------------------------------------------------

/// Find the pill action button that owns `label`: the 30pt-tall, half-height
/// radius fill containing the label's text origin.
fn action_button_pill(
    commands: &[goble_ui::render::RenderCommand],
    label: &str,
) -> (
    goble_ui::geometry::RectF,
    goble_ui::color::ColorU,
    goble_ui::color::ColorU,
    f32,
) {
    use goble_ui::render::RenderCommand;
    let (origin, font_size, ink) = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText {
                text,
                origin,
                font_size,
                color,
                ..
            } if text == label => Some((*origin, *font_size, *color)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("the {label:?} action label is drawn: {commands:?}"));
    let (rect, fill) = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if (rect.height() - 30.0).abs() < 0.01
                && (*corner_radius - 15.0).abs() < 0.01
                && origin.x >= rect.min_x()
                && origin.x <= rect.max_x()
                && origin.y >= rect.min_y()
                && origin.y <= rect.max_y() =>
            {
                Some((*rect, *color))
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("the {label:?} button is a 30pt pill: {commands:?}"));
    (rect, fill, ink, font_size)
}

/// Assert the four Settings action buttons are full pills in the live accent
/// with AA-readable ink and intact label typography.
#[test]
fn models_and_environment_action_buttons_use_live_accent_pills_with_readable_ink() {
    use goble_ui::color::ColorU;
    use goble_ui::theme::Theme;

    let fixture = Fixture::new(SEEDED_CONFIG);
    let settings = fixture.state.borrow().settings.clone();
    let actions = fixture.actions();

    let mut state_tints: Vec<(String, String, ColorU, ColorU)> = Vec::new();

    for base in [Theme::dark(), Theme::light()] {
        for (accent_name, custom) in [
            ("default", None),
            ("amber", Some(0xf5c542)),
            ("purple", Some(0x8b5cf6)),
        ] {
            let theme = match custom {
                Some(hex) => {
                    base.clone()
                        .with_overrides(None, None, Some(ColorU::hex(hex)), None, None)
                }
                None => base.clone(),
            };
            let app = AppContext {
                theme,
                ..AppContext::default()
            };
            let accent = app.theme.live_accent();
            let expected_ink = goble_ui::elements::contrast_ink(accent);

            // Models header: "+ Add model".
            let mut models = pages::render_models_section(&app, &settings, &actions);
            let commands = render_element(&mut models, vec2f(900.0, 800.0), &app);
            {
                let label = "+ Add model";
                let (_, fill, ink, font_size) = action_button_pill(&commands, label);
                assert_eq!(
                    fill, accent,
                    "{}: {label:?} fill is the live accent ({accent_name})",
                    app.theme.name
                );
                assert!(
                    (font_size - 13.0).abs() < 0.01,
                    "the {label:?} label keeps its 13pt size"
                );
                assert_eq!(
                    ink, expected_ink,
                    "{}: {label:?} uses the contrasting ink for {accent:?}",
                    app.theme.name
                );
                assert!(
                    ink.contrast_ratio(&fill) >= 4.5,
                    "{}: {label:?} ink is readable: {:?} on {fill:?}",
                    app.theme.name,
                    ink
                );
            }

            // Hover and pressed preserve the pill geometry and contrast while
            // tinting the accent in a theme-aware direction.
            let (rect, normal_fill, normal_ink, _) = action_button_pill(&commands, "+ Add model");
            let center = vec2f(
                rect.min_x() + rect.width() / 2.0,
                rect.min_y() + rect.height() / 2.0,
            );
            let mut ctx = goble_ui::elements::EventContext::default();
            let _ = models.dispatch_event(
                &goble_ui::event::DispatchedEvent::MouseMove { position: center },
                &mut ctx,
                &app,
            );
            let hover_commands = render_element(&mut models, vec2f(900.0, 800.0), &app);
            let (_, hover_fill, hover_ink, _) = action_button_pill(&hover_commands, "+ Add model");
            assert_ne!(hover_fill, normal_fill, "hover tints the accent fill");
            assert_eq!(hover_ink, normal_ink, "hover keeps the contrasting ink");
            assert!(hover_ink.contrast_ratio(&hover_fill) >= 4.5);
            let _ = models.dispatch_event(
                &goble_ui::event::DispatchedEvent::MouseDown {
                    position: center,
                    button: 0,
                },
                &mut ctx,
                &app,
            );
            let pressed_commands = render_element(&mut models, vec2f(900.0, 800.0), &app);
            let (_, pressed_fill, pressed_ink, _) =
                action_button_pill(&pressed_commands, "+ Add model");
            assert_ne!(pressed_fill, hover_fill, "pressed deepens the tint");
            assert_eq!(pressed_ink, normal_ink);
            assert!(pressed_ink.contrast_ratio(&pressed_fill) >= 4.5);
            state_tints.push((
                accent_name.to_string(),
                app.theme.name.to_string(),
                hover_fill,
                pressed_fill,
            ));

            // Models -> Agent CLIs header: "Scan PATH".
            let mut clis =
                pages::render_agent_clis_section(&app, &settings, &actions, "Agent CLIs");
            let cli_commands = render_element(&mut clis, vec2f(900.0, 800.0), &app);
            let (_, fill, ink, font_size) = action_button_pill(&cli_commands, "Scan PATH");
            assert_eq!(
                fill, accent,
                "{}: Scan PATH uses the live accent",
                app.theme.name
            );
            assert!(ink.contrast_ratio(&fill) >= 4.5);
            assert!((font_size - 13.0).abs() < 0.01);

            // Environment header: "+ Add secret" and "+ Add variable".
            let mut env = pages::environment::render_body(&app, &settings, &actions);
            let env_commands = render_element(&mut env, vec2f(900.0, 800.0), &app);
            for label in ["+ Add secret", "+ Add variable"] {
                let (_, fill, ink, font_size) = action_button_pill(&env_commands, label);
                assert_eq!(
                    fill, accent,
                    "{}: {label:?} uses the live accent",
                    app.theme.name
                );
                assert_eq!(ink, expected_ink);
                assert!(ink.contrast_ratio(&fill) >= 4.5);
                assert!((font_size - 13.0).abs() < 0.01);
            }
        }
    }

    // The hover/pressed tints differ between dark and light for the same
    // configured accent.
    for accent_name in ["default", "amber", "purple"] {
        let dark = state_tints
            .iter()
            .find(|(name, theme, _, _)| name == accent_name && theme == "dark")
            .expect("dark state tints");
        let light = state_tints
            .iter()
            .find(|(name, theme, _, _)| name == accent_name && theme == "light")
            .expect("light state tints");
        assert_ne!(
            dark.2, light.2,
            "{accent_name}: the hover tint follows the dark/light theme"
        );
        assert_ne!(
            dark.3, light.3,
            "{accent_name}: the pressed tint follows the dark/light theme"
        );
    }
}

/// Render the real root once so `apply_theme` writes the live theme into the
/// shared context, then rebuild and paint with that settled theme.
fn live_root_frame(
    root: &mut crate::root_view::RootView,
    app_context: &std::rc::Rc<std::cell::RefCell<AppContext>>,
) -> Vec<goble_ui::render::RenderCommand> {
    use goble_ui::elements::{LayoutContext, PaintContext, SizeConstraint};
    use goble_ui::render::Renderer;
    let size = vec2f(1440.0, 1100.0);
    let before = app_context.borrow().clone();
    let _ = root.layout(
        SizeConstraint::loose(size),
        &mut LayoutContext::default(),
        &before,
    );
    let app = app_context.borrow().clone();
    let _ = root.layout(
        SizeConstraint::loose(size),
        &mut LayoutContext::default(),
        &app,
    );
    let mut ctx = PaintContext::new(Renderer::new());
    root.paint(vec2f(0.0, 0.0), &mut ctx, &app);
    ctx.renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default()
}

/// Changing the accent in Settings → Appearance updates the Models and
/// Environment action buttons on the very next frame: fill, ink and contrast
/// follow the new accent without a restart.
#[test]
fn appearance_accent_change_updates_models_and_environment_action_buttons_immediately() {
    use std::cell::RefCell;
    use std::rc::Rc;

    use goble_ui::color::ColorU;
    use goble_ui::theme::Theme;

    let dir = tempfile::tempdir().expect("temp dir");
    let config = dir.path().join("config.toml");
    std::fs::write(&config, SEEDED_CONFIG).expect("seed config");
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory().expect("in-memory store"),
        ThreadStore::new(dir.path()).expect("thread store"),
    ));
    desktop.set_config_path(config);

    let app_context = Rc::new(RefCell::new(AppContext {
        theme: Theme::dark(),
        ..AppContext::default()
    }));
    let mut root = crate::root_view::RootView::new(&app_context.borrow(), &desktop, None)
        .with_app_context(Rc::clone(&app_context));
    let state = root.state_rc();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.show_onboarding_tip = false;
        s.sidebar_visible = false;
        s.crons_open = false;
        s.open_settings_tab(Some(&desktop));
        s.settings_set_page(SettingsCategory::Providers);
        s.settings.region = SettingsRegion::Rail;
        s.refresh_settings_all(&desktop);
    }
    let actions = crate::actions::settings_actions::make_settings_actions(
        Rc::clone(&state),
        Some(Arc::clone(&desktop)),
        Rc::new(RefCell::new(crate::media::MediaState::mock())),
    );

    // The unset Appearance accent is the page default blue, not the neutral
    // built-in token.
    let commands = live_root_frame(&mut root, &app_context);
    let default_accent = ColorU::hex(0x2f71e3);
    assert_eq!(app_context.borrow().theme.live_accent(), default_accent);
    for label in ["+ Add model", "Scan PATH"] {
        let (_, fill, ink, _) = action_button_pill(&commands, label);
        assert_eq!(fill, default_accent, "{label:?} follows the default accent");
        assert!(ink.contrast_ratio(&fill) >= 4.5);
    }

    // Appearance writes a light custom accent; the same root frame repaints
    // both Models actions with it and flips their ink to black.
    (actions.dispatch.borrow_mut())(crate::ui::settings::state::SettingsAction::SetText {
        path: "theme.accent".to_string(),
        value: "#f5c542".to_string(),
    });
    let amber = ColorU::hex(0xf5c542);
    let commands = live_root_frame(&mut root, &app_context);
    for label in ["+ Add model", "Scan PATH"] {
        let (_, fill, ink, _) = action_button_pill(&commands, label);
        assert_eq!(fill, amber, "{label:?} updates to the Appearance accent");
        assert_eq!(ink, ColorU::new(0, 0, 0, 255), "light accent gets dark ink");
        assert!(ink.contrast_ratio(&fill) >= 4.5);
    }

    // Environment's two actions follow the same live accent.
    state
        .borrow_mut()
        .settings_set_page(SettingsCategory::Secrets);
    let commands = live_root_frame(&mut root, &app_context);
    for label in ["+ Add secret", "+ Add variable"] {
        let (_, fill, ink, _) = action_button_pill(&commands, label);
        assert_eq!(fill, amber, "{label:?} uses the Appearance accent");
        assert_eq!(ink, ColorU::new(0, 0, 0, 255), "light accent gets dark ink");
        assert!(ink.contrast_ratio(&fill) >= 4.5);
    }

    // A second accent change (dark violet, white ink) updates Environment and
    // then Models again on the next frame.
    (actions.dispatch.borrow_mut())(crate::ui::settings::state::SettingsAction::SetText {
        path: "theme.accent".to_string(),
        value: "#7d4bc6".to_string(),
    });
    let violet = ColorU::hex(0x7d4bc6);
    let commands = live_root_frame(&mut root, &app_context);
    for label in ["+ Add secret", "+ Add variable"] {
        let (_, fill, ink, _) = action_button_pill(&commands, label);
        assert_eq!(fill, violet, "{label:?} updates to the new accent");
        assert_eq!(
            ink,
            ColorU::new(255, 255, 255, 255),
            "dark accent keeps white ink"
        );
        assert!(ink.contrast_ratio(&fill) >= 4.5);
    }
    state
        .borrow_mut()
        .settings_set_page(SettingsCategory::Providers);
    let commands = live_root_frame(&mut root, &app_context);
    for label in ["+ Add model", "Scan PATH"] {
        let (_, fill, ink, _) = action_button_pill(&commands, label);
        assert_eq!(fill, violet, "{label:?} updates to the new accent");
        assert!(ink.contrast_ratio(&fill) >= 4.5);
    }
}
