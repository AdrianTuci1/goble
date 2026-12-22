//! Background settings probes and model discovery.
//!
//! Testing a provider, harness, connector or saved host and fetching a model
//! list all make network or subprocess calls that can take seconds (10 s for a
//! provider probe, 8 s for ssh, 10 s for MCP). They run on a worker thread so
//! the Settings frame never waits on them; the busy key is visible while the
//! worker runs and the answer is folded in by [`UiState::poll_settings_tasks`]
//! on a later frame. Each worker captures the UI thread's tokio handle so the
//! service's `block_on` probe helpers keep their runtime context.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use goble_core::harness::HarnessStatus;
use goble_core::llm::ProbeReport;
use goble_desktop_service::state::ModelProbeDraft;
use goble_desktop_service::DesktopState;

use super::*;
use crate::ui::settings::state::{ModelCandidate, ModelFetchState, SettingsForm, StatusKind};

/// One finished settings task waiting for the frame loop to apply it.
enum SettingsTaskResult {
    TestModel {
        key: String,
        result: Result<ProbeReport, String>,
    },
    TestHarness {
        key: String,
        result: Result<HarnessStatus, String>,
    },
    TestConnector {
        key: String,
        result: Result<Vec<String>, String>,
    },
    TestHost {
        key: String,
        result: Result<String, String>,
    },
    DiscoverModels {
        request: u64,
        result: Result<ProbeReport, String>,
    },
}

/// Shared state between the UI thread and the settings probe workers.
pub(crate) struct SettingsTasks {
    results: Arc<Mutex<Vec<SettingsTaskResult>>>,
    next_request: u64,
    active_discovery: Option<u64>,
    pending: usize,
}

impl Default for SettingsTasks {
    fn default() -> Self {
        Self {
            results: Arc::new(Mutex::new(Vec::new())),
            next_request: 0,
            active_discovery: None,
            pending: 0,
        }
    }
}

fn spawn_settings_task<F>(results: Arc<Mutex<Vec<SettingsTaskResult>>>, run: F)
where
    F: FnOnce() -> SettingsTaskResult + Send + 'static,
{
    let runtime = tokio::runtime::Handle::try_current().ok();
    let spawned = std::thread::Builder::new()
        .name("goble-settings-probe".to_string())
        .spawn(move || {
            let outcome = {
                let _guard = runtime.as_ref().map(|handle| handle.enter());
                run()
            };
            if let Ok(mut slot) = results.lock() {
                slot.push(outcome);
            }
        });
    if let Err(error) = spawned {
        log::warn!("could not start the settings probe worker: {error}");
    }
}

impl UiState {
    fn begin_settings_task<F>(&mut self, key: Option<String>, run: F)
    where
        F: FnOnce() -> SettingsTaskResult + Send + 'static,
    {
        if let Some(key) = key.as_ref() {
            if self.settings.busy_tests.contains(key) {
                return;
            }
            self.settings.busy_tests.insert(key.clone());
        }
        self.settings_tasks.pending += 1;
        self.settings.busy = true;
        let results = Arc::clone(&self.settings_tasks.results);
        spawn_settings_task(results, run);
    }

    pub(crate) fn begin_test_model(&mut self, desktop: Arc<DesktopState>, slug: String) {
        let key = format!("model.{slug}");
        if self.settings.busy_tests.contains(&key) {
            return;
        }
        self.settings
            .set_status(StatusKind::Info, format!("Testing model {slug}…"));
        let task_slug = slug.clone();
        self.begin_settings_task(Some(key.clone()), move || {
            let result = desktop.test_model_connection(&task_slug);
            SettingsTaskResult::TestModel { key, result }
        });
    }

    pub(crate) fn begin_test_harness(&mut self, desktop: Arc<DesktopState>, id: String) {
        let key = format!("harness.{id}");
        if self.settings.busy_tests.contains(&key) {
            return;
        }
        self.settings
            .set_status(StatusKind::Info, format!("Testing harness {id}…"));
        let task_id = id.clone();
        self.begin_settings_task(Some(key.clone()), move || {
            let result = desktop.test_harness(&task_id);
            SettingsTaskResult::TestHarness { key, result }
        });
    }

    pub(crate) fn begin_test_connector(&mut self, desktop: Arc<DesktopState>, name: String) {
        let key = format!("mcp.{name}");
        if self.settings.busy_tests.contains(&key) {
            return;
        }
        self.settings
            .set_status(StatusKind::Info, format!("Testing connector {name}…"));
        let task_name = name.clone();
        self.begin_settings_task(Some(key.clone()), move || {
            let result = desktop.test_mcp_config(&task_name);
            SettingsTaskResult::TestConnector { key, result }
        });
    }

    pub(crate) fn begin_test_host(&mut self, desktop: Arc<DesktopState>, name: String) {
        let key = format!("host.{name}");
        if self.settings.busy_tests.contains(&key) {
            return;
        }
        self.settings
            .set_status(StatusKind::Info, format!("Testing host {name}…"));
        let task_name = name.clone();
        self.begin_settings_task(Some(key.clone()), move || {
            let result = desktop.test_host(&task_name);
            SettingsTaskResult::TestHost { key, result }
        });
    }

    pub(crate) fn begin_model_discovery(
        &mut self,
        desktop: Arc<DesktopState>,
        draft: ModelProbeDraft,
    ) {
        self.settings_tasks.next_request = self.settings_tasks.next_request.wrapping_add(1);
        let request = self.settings_tasks.next_request;
        self.settings_tasks.active_discovery = Some(request);
        self.settings
            .set_status(StatusKind::Info, "Asking the provider for models…");
        self.begin_settings_task(None, move || {
            let result = desktop.probe_model_draft(&draft);
            SettingsTaskResult::DiscoverModels { request, result }
        });
    }

    /// Whether a settings probe or discovery is still running on its worker.
    pub(crate) fn settings_tasks_pending(&self) -> bool {
        self.settings_tasks.pending > 0
    }

    /// Fold every finished settings test/discovery into the page state. Called
    /// before each frame's snapshot.
    pub fn poll_settings_tasks(&mut self) {
        let results = {
            let mut slot = match self.settings_tasks.results.lock() {
                Ok(slot) => slot,
                Err(poisoned) => poisoned.into_inner(),
            };
            std::mem::take(&mut *slot)
        };
        for result in results {
            self.settings_tasks.pending = self.settings_tasks.pending.saturating_sub(1);
            match result {
                SettingsTaskResult::TestModel { key, result } => {
                    self.settings.busy_tests.remove(&key);
                    let (kind, text) = match result {
                        Ok(report) => (
                            if report.ok {
                                StatusKind::Success
                            } else {
                                StatusKind::Error
                            },
                            report.line(),
                        ),
                        Err(error) => (StatusKind::Error, error),
                    };
                    self.settings.test_results.insert(key, (kind, text.clone()));
                    self.settings.set_status(kind, text);
                }
                SettingsTaskResult::TestHarness { key, result } => {
                    self.settings.busy_tests.remove(&key);
                    let (kind, text) = match result {
                        Ok(status) => (
                            StatusKind::Success,
                            format!(
                                "{} · {}{}",
                                status.name,
                                status
                                    .version
                                    .clone()
                                    .unwrap_or_else(|| "no version reported".to_string()),
                                match status.path.clone() {
                                    Some(path) if !path.is_empty() => format!(" · {path}"),
                                    _ => String::new(),
                                }
                            ),
                        ),
                        Err(error) => (StatusKind::Error, error),
                    };
                    self.settings.test_results.insert(key, (kind, text.clone()));
                    self.settings.set_status(kind, text);
                }
                SettingsTaskResult::TestConnector { key, result } => {
                    self.settings.busy_tests.remove(&key);
                    let (kind, text) = match result {
                        Ok(tools) => (
                            StatusKind::Success,
                            format!("connected · {} tool(s)", tools.len()),
                        ),
                        Err(error) => (StatusKind::Error, error),
                    };
                    self.settings.test_results.insert(key, (kind, text.clone()));
                    self.settings.set_status(kind, text);
                }
                SettingsTaskResult::TestHost { key, result } => {
                    self.settings.busy_tests.remove(&key);
                    let (kind, text) = match result {
                        Ok(line) => (StatusKind::Success, line),
                        Err(error) => (StatusKind::Error, error),
                    };
                    self.settings.test_results.insert(key, (kind, text.clone()));
                    self.settings.set_status(kind, text);
                }
                SettingsTaskResult::DiscoverModels { request, result } => {
                    if self.settings_tasks.active_discovery != Some(request) {
                        continue;
                    }
                    self.settings_tasks.active_discovery = None;
                    if let Some(SettingsForm::Model(form)) = self.settings.form.as_mut() {
                        form.busy = false;
                    }
                    self.apply_model_discovery(result);
                }
            }
            self.settings.busy = self.settings_tasks.pending > 0;
        }
        self.settings.busy = self.settings_tasks.pending > 0;
    }

    fn apply_model_discovery(&mut self, result: Result<ProbeReport, String>) {
        let Some(SettingsForm::Model(form)) = self.settings.form.as_ref() else {
            return;
        };
        let models = form.models.clone();
        match result {
            Ok(report) if report.ok => {
                let mut seen = BTreeSet::new();
                let candidates: Vec<ModelCandidate> = if report.details.is_empty() {
                    report
                        .models
                        .into_iter()
                        .filter(|id| seen.insert(id.clone()))
                        .map(|id| ModelCandidate {
                            id,
                            input_types: vec!["text".to_string()],
                            ..ModelCandidate::default()
                        })
                        .collect()
                } else {
                    report
                        .details
                        .into_iter()
                        .filter(|model| seen.insert(model.id.clone()))
                        .map(ModelCandidate::from)
                        .collect()
                };
                if candidates.is_empty() {
                    if let Some(SettingsForm::Model(form)) = self.settings.form.as_mut() {
                        form.status = Some((
                            StatusKind::Warning,
                            "The provider listed no models. Add them by hand.".to_string(),
                        ));
                    }
                    self.settings
                        .set_status(StatusKind::Warning, "The provider listed no models.");
                    return;
                }
                let configured: BTreeSet<String> = models
                    .iter()
                    .map(|row| row.id.trim().to_string())
                    .filter(|id| !id.is_empty())
                    .collect();
                let picked = if configured.is_empty() {
                    candidates.iter().map(|model| model.id.clone()).collect()
                } else {
                    candidates
                        .iter()
                        .filter(|model| configured.contains(&model.id))
                        .map(|model| model.id.clone())
                        .collect()
                };
                if let Some(SettingsForm::Model(form)) = self.settings.form.as_mut() {
                    form.fetch = Some(ModelFetchState {
                        candidates,
                        picked,
                        search: String::new(),
                        picker_open: true,
                    });
                    form.status = None;
                }
                self.settings
                    .set_status(StatusKind::Success, "Models fetched.");
            }
            Ok(report) => {
                if let Some(SettingsForm::Model(form)) = self.settings.form.as_mut() {
                    form.status = Some((StatusKind::Error, report.note.clone()));
                }
                self.settings.set_status(StatusKind::Error, report.note);
            }
            Err(error) => {
                if let Some(SettingsForm::Model(form)) = self.settings.form.as_mut() {
                    form.status = Some((StatusKind::Error, error.clone()));
                }
                self.settings.set_status(StatusKind::Error, error);
            }
        }
    }
}
