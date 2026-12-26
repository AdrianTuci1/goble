//! The settings tab's own state: the file projection it renders, the keyboard's
//! position, the drafts of every field it is editing, and the dialogs it has
//! open.
//!
//! This is **one** field on [`UiState`](crate::state::UiState) (`settings`), one
//! on the snapshot and one on the actions — the smallest shared footprint the
//! Lane A plan allows. Everything the settings surface owns lives here, so the
//! shared `UiState` does not grow a field per row.
//!
//! The state is a *view*: the settings files are the source of truth (see
//! `crash course`: `~/.goble/config.toml`, `environment.toml`, `hosts.toml` via
//! `goble-core::config`). [`SettingsUiState::load`] reads them through the
//! desktop service (Lane B2) and a write replaces `config`/`environment`/`hosts`
//! with the fresh `ConfigView` the service returns, so the revision the next
//! write fences against is always the one on disk.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::Rc;

use goble_core::config::{ConfigFile, ConfigRevision, ConfigView, HostView, ModelView};
use goble_ui::elements::{MenuId, ScrollState, DEFAULT_MENU_ID};
use goble_ui::geometry::RectF;

use crate::ui::SettingsCategory;

/// Which of the settings surface's regions holds the keyboard: the rail, the
/// page, or the add/edit side sheet opened over the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsRegion {
    #[default]
    Rail,
    Page,
    /// A side sheet (Add/Edit model, connector, host, harness) owns the keys.
    Sheet,
}

/// The colours a status sentence can take (the row-level counterpart lives in
/// `goble_ui::elements::settings`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusKind {
    Muted,
    Info,
    Success,
    Warning,
    Error,
}

/// Settings → General's interface layout. The two cards write the same
/// preference the `[app] interface_layout` key stores; absent config means
/// [`InterfaceLayout::SoftwareEngineering`], the product default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InterfaceLayout {
    /// The simplified interface for research, writing and everyday tasks.
    KnowledgeWork,
    /// The full interface for coding, developer tools and managing agents.
    #[default]
    SoftwareEngineering,
}

impl InterfaceLayout {
    /// The cards in draw order (left to right).
    pub const ALL: [Self; 2] = [Self::KnowledgeWork, Self::SoftwareEngineering];

    /// The stored `app.interface_layout` value.
    pub fn value(self) -> &'static str {
        match self {
            Self::KnowledgeWork => "knowledge-work",
            Self::SoftwareEngineering => "software-engineering",
        }
    }

    /// Read the stored value; an absent or unknown value is the default.
    pub fn from_value(value: &str) -> Self {
        match value.trim() {
            "knowledge-work" => Self::KnowledgeWork,
            _ => Self::SoftwareEngineering,
        }
    }
}

/// Settings → Appearance's Chat Layout width. It writes the same preference
/// `[app] conversation_width` stores, and the chat builder maps each choice to
/// the column width the conversation lane uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ConversationWidth {
    Narrow,
    #[default]
    Default,
    Wide,
    Fill,
}

impl ConversationWidth {
    /// The segments in draw order (left to right).
    pub const ALL: [Self; 4] = [Self::Narrow, Self::Default, Self::Wide, Self::Fill];

    /// The stored `app.conversation_width` value.
    pub fn value(self) -> &'static str {
        match self {
            Self::Narrow => "narrow",
            Self::Default => "default",
            Self::Wide => "wide",
            Self::Fill => "fill",
        }
    }

    /// Read the stored value; an absent or unknown value is the default.
    pub fn from_value(value: &str) -> Self {
        match value.trim() {
            "narrow" => Self::Narrow,
            "wide" => Self::Wide,
            "fill" => Self::Fill,
            _ => Self::Default,
        }
    }

    /// The fixed content-column width the lane uses for this choice. `Default`
    /// keeps the lane's responsive 64% ratio (`None`), and `Fill` is handled by
    /// [`Self::fills_pane`] rather than by a width.
    pub fn content_lane_width(self) -> Option<f32> {
        match self {
            Self::Narrow => Some(680.0),
            Self::Default => None,
            Self::Wide => Some(1120.0),
            Self::Fill => None,
        }
    }

    /// Whether the conversation takes the whole pane with no centred lane.
    pub fn fills_pane(self) -> bool {
        matches!(self, Self::Fill)
    }
}

/// A one-line notice above the page: the file changed on disk, the write
/// conflicted, the probe returned something. Cleared by the next successful
/// action; never carries a secret.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsNotice {
    pub kind: StatusKind,
    pub text: String,
    /// The action a trailing button offers (a conflict notice offers Reload).
    pub action: Option<SettingsActionButton>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettingsActionButton {
    pub label: String,
    pub action: SettingsAction,
}

/// The two ways the Models add card can declare a provider.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModelAddMode {
    /// A provider from the installed catalog (OpenAI, Anthropic, Kimi, ...).
    #[default]
    Catalog,
    /// A hand-declared OpenAI-, Anthropic- or Gemini-compatible endpoint.
    Custom,
}

impl ModelAddMode {
    pub fn index(self) -> usize {
        match self {
            Self::Catalog => 0,
            Self::Custom => 1,
        }
    }

    pub fn from_index(index: usize) -> Self {
        if index == 1 {
            Self::Custom
        } else {
            Self::Catalog
        }
    }
}

/// The wire protocols the custom form can store. The ids are the stable values
/// written to `config.toml`; the labels are the product names shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelProtocol {
    OpenAiCompletions,
    OpenAiResponses,
    AnthropicMessages,
    Gemini,
}

impl ModelProtocol {
    /// The picker order: the most common wire first, then the newer OpenAI
    /// response API, Anthropic and Gemini.
    pub const ALL: [Self; 4] = [
        Self::OpenAiCompletions,
        Self::OpenAiResponses,
        Self::AnthropicMessages,
        Self::Gemini,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::OpenAiCompletions => "openai-completions",
            Self::OpenAiResponses => "openai-responses",
            Self::AnthropicMessages => "anthropic-messages",
            Self::Gemini => "google-generative-ai",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::OpenAiCompletions => "OpenAI Chat Completions",
            Self::OpenAiResponses => "OpenAI Responses",
            Self::AnthropicMessages => "Anthropic Messages",
            Self::Gemini => "Gemini API",
        }
    }

    pub fn placeholder(self) -> &'static str {
        match self {
            Self::OpenAiCompletions | Self::OpenAiResponses => "https://gateway.example/v1",
            Self::AnthropicMessages => "https://gateway.example",
            Self::Gemini => "https://gateway.example/v1beta",
        }
    }

    /// The endpoint a protocol's SDK normally appends its version path to.
    pub fn default_base(self) -> &'static str {
        match self {
            Self::OpenAiCompletions | Self::OpenAiResponses => "https://api.openai.com/v1",
            Self::AnthropicMessages => "https://api.anthropic.com",
            Self::Gemini => "https://generativelanguage.googleapis.com/v1beta",
        }
    }

    /// Gemini's discovery and chat calls require a key. The others can run
    /// against a local or gateway endpoint that authenticates another way.
    pub fn needs_key(self) -> bool {
        matches!(self, Self::Gemini)
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|protocol| protocol.id() == id.trim())
    }

    pub fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|protocol| *protocol == self)
            .unwrap_or(0)
    }
}

/// One entry in the installed third-party provider catalog.
#[derive(Clone, Copy, Debug)]
pub struct CatalogProvider {
    pub id: &'static str,
    pub label: &'static str,
    pub base_url: &'static str,
    /// The environment variable the provider's key is conventionally read
    /// from. Empty when the provider needs no key.
    pub env_var: &'static str,
    pub protocol: ModelProtocol,
    pub models: &'static [&'static str],
}

impl CatalogProvider {
    pub fn from_id(id: &str) -> Option<&'static Self> {
        INSTALLED_PROVIDERS.iter().find(|entry| entry.id == id)
    }
}

/// The providers this build ships a catalog for. The selector reads this list;
/// a provider already configured still appears (editing it replaces its
/// tables), so "installed" never changes under the user.
pub const INSTALLED_PROVIDERS: &[CatalogProvider] = &[
    CatalogProvider {
        id: "openai",
        label: "OpenAI",
        base_url: "https://api.openai.com/v1",
        env_var: "OPENAI_API_KEY",
        protocol: ModelProtocol::OpenAiCompletions,
        models: &["gpt-4o", "gpt-4.1", "o3-mini"],
    },
    CatalogProvider {
        id: "anthropic",
        label: "Anthropic",
        base_url: "https://api.anthropic.com",
        env_var: "ANTHROPIC_API_KEY",
        protocol: ModelProtocol::AnthropicMessages,
        models: &[
            "claude-sonnet-4-20250514",
            "claude-3-7-sonnet-latest",
            "claude-3-5-haiku-latest",
        ],
    },
    CatalogProvider {
        id: "kimi",
        label: "Kimi",
        base_url: "https://api.moonshot.ai/v1",
        env_var: "MOONSHOT_API_KEY",
        protocol: ModelProtocol::OpenAiCompletions,
        models: &[
            "kimi-k2-0711-preview",
            "kimi-k2-turbo-preview",
            "moonshot-v1-8k",
        ],
    },
    CatalogProvider {
        id: "deepseek",
        label: "DeepSeek",
        base_url: "https://api.deepseek.com/v1",
        env_var: "DEEPSEEK_API_KEY",
        protocol: ModelProtocol::OpenAiCompletions,
        models: &["deepseek-chat", "deepseek-reasoner"],
    },
    CatalogProvider {
        id: "gemini",
        label: "Google Gemini",
        base_url: "https://generativelanguage.googleapis.com/v1beta",
        env_var: "GOOGLE_API_KEY",
        protocol: ModelProtocol::Gemini,
        models: &["gemini-2.5-pro", "gemini-2.5-flash"],
    },
    CatalogProvider {
        id: "xai",
        label: "xAI",
        base_url: "https://api.x.ai/v1",
        env_var: "XAI_API_KEY",
        protocol: ModelProtocol::OpenAiCompletions,
        models: &["grok-4", "grok-3"],
    },
    CatalogProvider {
        id: "mistral",
        label: "Mistral",
        base_url: "https://api.mistral.ai/v1",
        env_var: "MISTRAL_API_KEY",
        protocol: ModelProtocol::OpenAiCompletions,
        models: &["mistral-large-latest", "codestral-latest"],
    },
    CatalogProvider {
        id: "groq",
        label: "Groq",
        base_url: "https://api.groq.com/openai/v1",
        env_var: "GROQ_API_KEY",
        protocol: ModelProtocol::OpenAiCompletions,
        models: &["llama-3.3-70b-versatile"],
    },
    CatalogProvider {
        id: "openrouter",
        label: "OpenRouter",
        base_url: "https://openrouter.ai/api/v1",
        env_var: "OPENROUTER_API_KEY",
        protocol: ModelProtocol::OpenAiCompletions,
        models: &[
            "anthropic/claude-3.5-sonnet",
            "openai/gpt-4o",
            "meta-llama/llama-3.1-70b-instruct",
        ],
    },
    CatalogProvider {
        id: "ollama",
        label: "Ollama",
        base_url: "http://localhost:11434/v1",
        env_var: "",
        protocol: ModelProtocol::OpenAiCompletions,
        models: &["llama3.1", "qwen2.5", "mistral"],
    },
];

/// One editable model row of the add form.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelRowDraft {
    pub id: String,
    pub name: String,
    pub context_window: String,
    pub max_output_tokens: String,
    /// The input modalities this model accepts, as stable ids.
    pub input_types: Vec<String>,
}

impl ModelRowDraft {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            input_types: vec!["text".to_string()],
            ..Self::default()
        }
    }

    pub fn from_view(model: &ModelView) -> Self {
        Self {
            id: model.model_id.clone(),
            name: model.name.clone().unwrap_or_default(),
            context_window: model
                .context_window
                .map(|value| value.to_string())
                .unwrap_or_default(),
            max_output_tokens: model
                .max_completion_tokens
                .map(|value| value.to_string())
                .unwrap_or_default(),
            input_types: if model.input_types.is_empty() {
                vec!["text".to_string()]
            } else {
                model.input_types.clone()
            },
        }
    }

    pub fn from_candidate(candidate: &ModelCandidate) -> Self {
        Self {
            id: candidate.id.clone(),
            name: candidate.name.clone().unwrap_or_default(),
            context_window: candidate
                .context_window
                .map(|value| value.to_string())
                .unwrap_or_default(),
            max_output_tokens: candidate
                .max_output_tokens
                .map(|value| value.to_string())
                .unwrap_or_default(),
            input_types: if candidate.input_types.is_empty() {
                vec!["text".to_string()]
            } else {
                candidate.input_types.clone()
            },
        }
    }

    pub fn has_input(&self, input: &str) -> bool {
        self.input_types.iter().any(|value| value == input)
    }

    pub fn set_input(&mut self, input: &str, on: bool) {
        self.input_types.retain(|value| value != input);
        if on {
            self.input_types.push(input.to_string());
        }
        if self.input_types.is_empty() {
            self.input_types.push("text".to_string());
        }
    }

    /// A stable, human-readable identity for the row's error lines.
    pub fn label(&self, index: usize) -> String {
        if self.id.trim().is_empty() {
            format!("Model {}", index + 1)
        } else {
            self.id.clone()
        }
    }
}

/// One model a discovery request offered, with its disclosed metadata.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelCandidate {
    pub id: String,
    pub name: Option<String>,
    pub context_window: Option<u64>,
    pub max_output_tokens: Option<u32>,
    pub input_types: Vec<String>,
}

impl From<goble_core::llm::DiscoveredModel> for ModelCandidate {
    fn from(model: goble_core::llm::DiscoveredModel) -> Self {
        Self {
            id: model.id,
            name: model.name,
            context_window: model.context_window,
            max_output_tokens: model.max_output_tokens,
            input_types: model.input_types,
        }
    }
}

/// The reply of "Fetch available models": the candidates, the picker's query
/// and the selection. It is a draft only; nothing is written until Update list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelFetchState {
    pub candidates: Vec<ModelCandidate>,
    /// The candidate ids checked in the picker.
    pub picked: BTreeSet<String>,
    pub search: String,
    /// Whether the candidate picker is the modal's body.
    pub picker_open: bool,
}

impl ModelFetchState {
    pub fn visible(&self) -> Vec<&ModelCandidate> {
        let query = self.search.trim().to_ascii_lowercase();
        self.candidates
            .iter()
            .filter(|candidate| {
                query.is_empty()
                    || candidate.id.to_ascii_lowercase().contains(&query)
                    || candidate
                        .name
                        .as_deref()
                        .unwrap_or_default()
                        .to_ascii_lowercase()
                        .contains(&query)
            })
            .collect()
    }
}

/// The third-party mode's own draft. Keeping it apart from the custom draft is
/// what lets the mode switch preserve both forms.
#[derive(Clone, Debug, PartialEq)]
pub struct CatalogDraft {
    pub catalog_provider: String,
    pub display_name: String,
    pub base_url: String,
    pub protocol: String,
    pub api_key: String,
    pub api_key_env: String,
    pub models: Vec<ModelRowDraft>,
}

/// The custom mode's own draft.
#[derive(Clone, Debug, PartialEq)]
pub struct CustomDraft {
    pub provider_id: String,
    pub display_name: String,
    pub base_url: String,
    pub protocol: String,
    pub api_key: String,
    pub models: Vec<ModelRowDraft>,
}

/// The Add/Edit model provider form. It is its own data because one provider
/// owns one endpoint/key and several model rows, and the API key is write-only.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelForm {
    /// The provider route being edited; `None` adds a new provider.
    pub editing: Option<String>,
    pub mode: ModelAddMode,
    /// The catalog provider the third-party mode currently shows.
    pub catalog_provider: String,
    /// The hand-declared provider's unique route id.
    pub provider_id: String,
    /// The display name shown on the provider card.
    pub display_name: String,
    pub base_url: String,
    /// A [`ModelProtocol::id`] value.
    pub protocol: String,
    /// The replacement key being typed. Never filled from the file (the
    /// projection does not carry it).
    pub api_key: String,
    pub api_key_env: String,
    /// An explicit request to clear the saved key; blank input alone keeps it.
    pub remove_key: bool,
    /// The provider's models, in the user's order.
    pub models: Vec<ModelRowDraft>,
    /// The latest discovery reply, while its picker is up.
    pub fetch: Option<ModelFetchState>,
    /// A save or a discovery request is in flight: the mode switch and every
    /// write control hold still until it answers.
    pub busy: bool,
    /// Field-keyed validation messages, drawn under the field they name.
    pub errors: BTreeMap<String, String>,
    /// The form-level sentence (a save/discovery failure).
    pub status: Option<(StatusKind, String)>,
    /// Whether the user has changed an editable value since the overlay
    /// opened. Dismissing a dirty overlay asks before discarding.
    pub dirty: bool,
    /// The discard confirmation is up over the model form.
    pub confirm_discard: bool,
    /// Also write `[models] default =` the first saved model's slug.
    pub set_default: bool,
    /// Hide the saved tables from the picker.
    pub hidden: bool,
    /// The third-party draft kept while the custom form is shown.
    pub catalog_cache: Option<Box<CatalogDraft>>,
    /// The custom draft kept while the third-party form is shown.
    pub custom_cache: Option<Box<CustomDraft>>,
}

impl Default for ModelForm {
    fn default() -> Self {
        let provider = &INSTALLED_PROVIDERS[0];
        Self {
            editing: None,
            mode: ModelAddMode::Catalog,
            catalog_provider: provider.id.to_string(),
            provider_id: String::new(),
            display_name: String::new(),
            base_url: provider.base_url.to_string(),
            protocol: provider.protocol.id().to_string(),
            api_key: String::new(),
            api_key_env: provider.env_var.to_string(),
            remove_key: false,
            models: vec![ModelRowDraft::new(provider.models[0])],
            fetch: None,
            busy: false,
            errors: BTreeMap::new(),
            status: None,
            dirty: false,
            confirm_discard: false,
            set_default: false,
            hidden: false,
            catalog_cache: None,
            custom_cache: None,
        }
    }
}

impl ModelForm {
    /// A new third-party provider: the first catalog entry not already
    /// configured, else the first entry (editing it adds another model table).
    pub fn add() -> Self {
        Self::default()
    }

    pub fn add_for(existing: &[ModelView]) -> Self {
        let configured: BTreeSet<String> = existing
            .iter()
            .filter_map(|model| model.provider.clone())
            .collect();
        let mut form = Self::default();
        if let Some(provider) = INSTALLED_PROVIDERS
            .iter()
            .find(|provider| !configured.contains(provider.id))
        {
            form.select_catalog_provider(provider.id, false);
        }
        form
    }

    /// The overlay's focus order, in the order the fields are drawn: the
    /// mode's first editable text field, then the endpoint/key and every model
    /// row. Disabled fields (the custom provider id while editing) are left
    /// out so Tab never lands on a control that cannot take the caret.
    pub fn focus_fields(&self) -> Vec<String> {
        let mut fields = Vec::new();
        if self.mode == ModelAddMode::Custom {
            if self.editing.is_none() {
                fields.push(ModelFormField::ProviderId.id().to_string());
            }
            fields.push(ModelFormField::DisplayName.id().to_string());
        }
        fields.push(ModelFormField::BaseUrl.id().to_string());
        fields.push(ModelFormField::ApiKey.id().to_string());
        for index in 0..self.models.len() {
            fields.push(ModelRowField::Id.key(index));
            fields.push(ModelRowField::Name.key(index));
            fields.push(ModelRowField::ContextWindow.key(index));
            fields.push(ModelRowField::MaxOutputTokens.key(index));
        }
        fields
    }

    /// The field the overlay focuses when it opens.
    pub fn first_focus_field(&self) -> Option<String> {
        self.focus_fields().into_iter().next()
    }

    /// The next field in the overlay's focus cycle, wrapping at both ends. An
    /// unknown current id starts from the first field.
    pub fn cycle_focus(&self, current: Option<&str>, backwards: bool) -> Option<String> {
        let fields = self.focus_fields();
        if fields.is_empty() {
            return None;
        }
        let current = current.and_then(|id| fields.iter().position(|field| field == id));
        let next = match current {
            Some(index) if backwards => (index + fields.len() - 1) % fields.len(),
            Some(index) => (index + 1) % fields.len(),
            None if backwards => fields.len() - 1,
            None => 0,
        };
        fields.get(next).cloned()
    }

    /// The form editing a provider: every table that shares the provider route
    /// (a legacy table with no route is its own provider, keyed by slug).
    pub fn edit(provider: &str, models: &[ModelView]) -> Self {
        let first = models.first().cloned();
        let protocol = first
            .as_ref()
            .and_then(|model| model.protocol.clone())
            .unwrap_or_else(|| ModelProtocol::OpenAiCompletions.id().to_string());
        let catalog = CatalogProvider::from_id(provider);
        let custom = catalog.is_none();
        let base_url = first
            .as_ref()
            .and_then(|model| model.base_url.clone())
            .or_else(|| catalog.map(|entry| entry.base_url.to_string()))
            .unwrap_or_default();
        let api_key_env = first
            .as_ref()
            .and_then(|model| model.api_key_env.clone())
            .or_else(|| catalog.map(|entry| entry.env_var.to_string()))
            .unwrap_or_default();
        let display_name = first
            .as_ref()
            .and_then(|model| model.name.clone())
            .unwrap_or_else(|| {
                catalog
                    .map(|entry| entry.label.to_string())
                    .unwrap_or_else(|| provider.to_string())
            });
        let mut form = Self {
            editing: Some(provider.to_string()),
            mode: if custom {
                ModelAddMode::Custom
            } else {
                ModelAddMode::Catalog
            },
            catalog_provider: if custom {
                INSTALLED_PROVIDERS[0].id.to_string()
            } else {
                provider.to_string()
            },
            provider_id: if custom {
                provider.to_string()
            } else {
                String::new()
            },
            display_name,
            base_url,
            protocol,
            api_key: String::new(),
            api_key_env,
            remove_key: false,
            models: if models.is_empty() {
                vec![ModelRowDraft::default()]
            } else {
                models.iter().map(ModelRowDraft::from_view).collect()
            },
            fetch: None,
            busy: false,
            errors: BTreeMap::new(),
            status: None,
            dirty: false,
            confirm_discard: false,
            set_default: first.as_ref().is_some_and(|model| model.is_default),
            hidden: first.as_ref().is_some_and(|model| model.hidden),
            catalog_cache: None,
            custom_cache: None,
        };
        if form.mode == ModelAddMode::Custom && form.display_name == provider {
            form.display_name = String::new();
        }
        form
    }

    /// Point the catalog mode at one provider and reset its endpoint, env and
    /// default model. `keep_models` keeps the user's rows (switching between
    /// two catalog entries should replace the defaults).
    pub fn select_catalog_provider(&mut self, id: &str, keep_models: bool) {
        let Some(provider) = CatalogProvider::from_id(id) else {
            return;
        };
        self.catalog_provider = provider.id.to_string();
        self.base_url = provider.base_url.to_string();
        self.protocol = provider.protocol.id().to_string();
        self.api_key_env = provider.env_var.to_string();
        self.display_name = provider.label.to_string();
        if !keep_models {
            self.models = vec![ModelRowDraft::new(provider.models[0])];
        }
    }

    /// Whether a mode can be entered from the current state. Editing locks the
    /// mode to the provider's own kind; adding offers both.
    pub fn mode_disabled_reason(&self, mode: ModelAddMode) -> Option<String> {
        if let Some(editing) = self.editing.as_deref() {
            let installed = CatalogProvider::from_id(editing).is_some();
            if mode == ModelAddMode::Custom && installed {
                return Some(
                    "This provider comes from the installed catalog; its protocol is fixed."
                        .to_string(),
                );
            }
            if mode == ModelAddMode::Catalog && !installed {
                return Some(
                    "This is a custom provider; its custom endpoint stays custom.".to_string(),
                );
            }
        }
        if mode == ModelAddMode::Catalog && INSTALLED_PROVIDERS.is_empty() {
            return Some("No provider is installed in this build.".to_string());
        }
        if mode == ModelAddMode::Custom && ModelProtocol::ALL.is_empty() {
            return Some("No API protocol is available to declare.".to_string());
        }
        None
    }

    fn current_catalog_draft(&self) -> CatalogDraft {
        CatalogDraft {
            catalog_provider: self.catalog_provider.clone(),
            display_name: self.display_name.clone(),
            base_url: self.base_url.clone(),
            protocol: self.protocol.clone(),
            api_key: self.api_key.clone(),
            api_key_env: self.api_key_env.clone(),
            models: self.models.clone(),
        }
    }

    fn current_custom_draft(&self) -> CustomDraft {
        CustomDraft {
            provider_id: self.provider_id.clone(),
            display_name: self.display_name.clone(),
            base_url: self.base_url.clone(),
            protocol: self.protocol.clone(),
            api_key: self.api_key.clone(),
            models: self.models.clone(),
        }
    }

    fn load_catalog_draft(&mut self, draft: CatalogDraft) {
        self.catalog_provider = draft.catalog_provider;
        self.display_name = draft.display_name;
        self.base_url = draft.base_url;
        self.protocol = draft.protocol;
        self.api_key = draft.api_key;
        self.api_key_env = draft.api_key_env;
        self.models = draft.models;
    }

    fn load_custom_draft(&mut self, draft: CustomDraft) {
        self.provider_id = draft.provider_id;
        self.display_name = draft.display_name;
        self.base_url = draft.base_url;
        self.protocol = draft.protocol;
        self.api_key = draft.api_key;
        self.api_key_env.clear();
        self.models = draft.models;
    }

    fn fresh_custom_draft() -> CustomDraft {
        let protocol = ModelProtocol::OpenAiCompletions;
        CustomDraft {
            provider_id: String::new(),
            display_name: String::new(),
            base_url: protocol.default_base().to_string(),
            protocol: protocol.id().to_string(),
            api_key: String::new(),
            models: vec![ModelRowDraft::default()],
        }
    }

    /// Switch modes, keeping each mode's own draft. A locked switch is a
    /// no-op, and the caller draws the reason under the control.
    pub fn switch_mode(&mut self, mode: ModelAddMode) -> bool {
        if self.busy || mode == self.mode || self.mode_disabled_reason(mode).is_some() {
            return false;
        }
        match self.mode {
            ModelAddMode::Catalog => {
                self.catalog_cache = Some(Box::new(self.current_catalog_draft()))
            }
            ModelAddMode::Custom => self.custom_cache = Some(Box::new(self.current_custom_draft())),
        }
        self.mode = mode;
        self.fetch = None;
        self.errors.clear();
        self.status = None;
        match mode {
            ModelAddMode::Catalog => {
                let draft = self
                    .catalog_cache
                    .take()
                    .map(|draft| *draft)
                    .unwrap_or_else(|| {
                        let provider = CatalogProvider::from_id(&self.catalog_provider)
                            .unwrap_or(&INSTALLED_PROVIDERS[0]);
                        CatalogDraft {
                            catalog_provider: provider.id.to_string(),
                            display_name: provider.label.to_string(),
                            base_url: provider.base_url.to_string(),
                            protocol: provider.protocol.id().to_string(),
                            api_key: String::new(),
                            api_key_env: provider.env_var.to_string(),
                            models: vec![ModelRowDraft::new(provider.models[0])],
                        }
                    });
                self.load_catalog_draft(draft);
            }
            ModelAddMode::Custom => {
                let draft = self
                    .custom_cache
                    .take()
                    .map(|draft| *draft)
                    .unwrap_or_else(Self::fresh_custom_draft);
                self.load_custom_draft(draft);
            }
        }
        self.dirty = true;
        true
    }

    pub fn protocol(&self) -> ModelProtocol {
        ModelProtocol::from_id(&self.protocol).unwrap_or(ModelProtocol::OpenAiCompletions)
    }

    /// The provider route this form would save.
    pub fn provider_route(&self) -> String {
        match self.mode {
            ModelAddMode::Catalog => self.catalog_provider.clone(),
            ModelAddMode::Custom => self.provider_id.trim().to_string(),
        }
    }

    /// The endpoint the discovery request and Save will use, as typed.
    pub fn endpoint(&self) -> String {
        self.base_url.trim().to_string()
    }

    /// The provider id a custom form currently shows, validated against the
    /// existing routes. A catalog provider can never collide: its id is fixed.
    pub fn provider_id_error(&self, existing: &[String]) -> Option<String> {
        if self.mode == ModelAddMode::Catalog {
            return None;
        }
        let id = self.provider_id.trim();
        if id.is_empty() {
            return Some("A provider needs an ID.".to_string());
        }
        if !is_provider_id(id) {
            return Some(
                "Start with a lowercase letter; then lowercase letters, digits and dashes."
                    .to_string(),
            );
        }
        if existing.iter().any(|route| route == id) && self.editing.as_deref() != Some(id) {
            return Some("Another provider already uses this ID.".to_string());
        }
        None
    }

    /// The first unmet gate that stops discovery, with the sentence shown under
    /// the Fetch button. `None` means the request can run.
    pub fn discovery_blocker(&self) -> Option<String> {
        match self.mode {
            ModelAddMode::Catalog => {
                if self.endpoint().is_empty() {
                    Some("Enter the base URL first, then fetch.".to_string())
                } else if !goble_core::llm::is_http_url(&self.endpoint()) {
                    Some("Enter a valid HTTP or HTTPS URL.".to_string())
                } else if self.api_key.trim().is_empty()
                    && !self.remove_key
                    && self.api_key_env.trim().is_empty()
                    && CatalogProvider::from_id(&self.catalog_provider)
                        .is_some_and(|provider| !provider.env_var.is_empty())
                {
                    Some(format!(
                        "Enter an API key, or configure {} in your env.",
                        self.api_key_env
                    ))
                } else {
                    None
                }
            }
            ModelAddMode::Custom => {
                if self.endpoint().is_empty() {
                    Some("Enter the base URL first, then fetch.".to_string())
                } else if !goble_core::llm::is_http_url(&self.endpoint()) {
                    Some("Enter a valid HTTP or HTTPS URL.".to_string())
                } else if self.protocol().needs_key()
                    && self.api_key.trim().is_empty()
                    && !self.has_saved_key()
                {
                    Some("Gemini API requires an API key before discovery.".to_string())
                } else {
                    None
                }
            }
        }
    }

    /// Whether a saved key can serve this provider when the field is blank.
    pub fn has_saved_key(&self) -> bool {
        self.editing.is_some() && !self.remove_key
    }

    /// Whether the env fallback is present for the catalog provider.
    pub fn env_fallback_present(&self) -> bool {
        let name = self.api_key_env.trim();
        !name.is_empty() && std::env::var_os(name).is_some()
    }

    /// The sentence under the API-key field while the field is blank.
    pub fn key_hint(&self) -> Option<String> {
        if self.api_key.trim().is_empty() && !self.remove_key && self.has_saved_key() {
            return Some("A saved API key is configured. Leave blank to keep it.".to_string());
        }
        if self.mode == ModelAddMode::Custom && self.protocol().needs_key() {
            return Some("Gemini API requires an API key.".to_string());
        }
        if !self.api_key_env.trim().is_empty() {
            let name = self.api_key_env.trim();
            return Some(if self.env_fallback_present() {
                format!("Env var detected. ({name})")
            } else {
                format!("Leave blank to use env authentication ({name}).")
            });
        }
        None
    }

    /// Validate the whole form; the map is keyed by field so the renderer can
    /// draw each sentence under the field it names. An empty map means ready.
    pub fn validate(&self, existing_provider_ids: &[String]) -> BTreeMap<String, String> {
        let mut errors = BTreeMap::new();
        if self.mode == ModelAddMode::Custom {
            if let Some(error) = self.provider_id_error(existing_provider_ids) {
                errors.insert("provider_id".to_string(), error);
            }
        }
        let base = self.endpoint();
        if base.is_empty() {
            errors.insert(
                "base_url".to_string(),
                "A provider needs a base URL.".to_string(),
            );
        } else if !goble_core::llm::is_http_url(&base) {
            errors.insert(
                "base_url".to_string(),
                "Enter a valid HTTP or HTTPS URL.".to_string(),
            );
        }
        let key_required = self.mode == ModelAddMode::Custom && self.protocol().needs_key();
        let has_key = !self.api_key.trim().is_empty()
            || (self.has_saved_key() && self.editing.is_some())
            || self.env_fallback_present()
            || (self.api_key_env.trim().is_empty()
                && CatalogProvider::from_id(&self.catalog_provider)
                    .is_some_and(|provider| provider.env_var.is_empty()));
        if key_required && !has_key {
            errors.insert(
                "api_key".to_string(),
                "Gemini API requires an API key.".to_string(),
            );
        }
        if self.mode == ModelAddMode::Catalog
            && CatalogProvider::from_id(&self.catalog_provider)
                .is_some_and(|provider| !provider.env_var.is_empty())
            && !has_key
        {
            errors.insert(
                "api_key".to_string(),
                self.key_hint()
                    .unwrap_or_else(|| "Enter an API key.".to_string()),
            );
        }
        // Model rows: an empty id does not count, a repeated non-empty id is a
        // duplicate. Rows keep their order so the first row stays first.
        let mut seen = BTreeSet::new();
        let mut identified = 0;
        for (index, row) in self.models.iter().enumerate() {
            let id = row.id.trim();
            if id.is_empty() {
                continue;
            }
            identified += 1;
            if !seen.insert(id.to_string()) {
                errors.insert(
                    format!("model.{index}.id"),
                    "Model ID must be unique.".to_string(),
                );
            }
            if !valid_capacity(&row.context_window) {
                errors.insert(
                    format!("model.{index}.context_window"),
                    "Context window must be a positive count.".to_string(),
                );
            }
            if !valid_capacity(&row.max_output_tokens) {
                errors.insert(
                    format!("model.{index}.max_output_tokens"),
                    "Max output tokens must be a positive count.".to_string(),
                );
            }
        }
        if identified == 0 {
            errors.insert(
                "models".to_string(),
                "A provider needs at least one model ID.".to_string(),
            );
        }
        errors
    }
}

/// A provider route id: starts with a lowercase letter, then lowercase
/// letters, digits and single dashes.
pub fn is_provider_id(value: &str) -> bool {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_lowercase() {
        return false;
    }
    let bytes: Vec<char> = chars.collect();
    if bytes.last().is_some_and(|ch| *ch == '-') {
        return false;
    }
    let mut previous_dash = false;
    for ch in bytes {
        if ch == '-' {
            if previous_dash {
                return false;
            }
            previous_dash = true;
        } else if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            previous_dash = false;
        } else {
            return false;
        }
    }
    true
}

/// A capacity field is empty (provider default) or a positive integer.
pub fn valid_capacity(value: &str) -> bool {
    let value = value.trim();
    value.is_empty() || value.parse::<u64>().ok().is_some_and(|value| value > 0)
}

/// The Add/Edit connector form.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ConnectorForm {
    pub editing: Option<String>,
    pub name: String,
    /// 0 = HTTP URL, 1 = stdio command.
    pub transport: usize,
    pub url: String,
    pub command: String,
    /// One argument per line; the form is a text area this build draws as a
    /// field with space-separated arguments.
    pub args: String,
    pub enabled: bool,
}

/// The Add/Edit saved-host form (`hosts.toml`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HostForm {
    pub editing: Option<String>,
    pub name: String,
    pub host: String,
    pub user: String,
    pub port: String,
    pub identity: String,
    /// Field-keyed validation messages, drawn under the field they name.
    pub errors: BTreeMap<String, String>,
    /// The form-level sentence (a save failure).
    pub status: Option<(StatusKind, String)>,
    /// Whether an editable value changed since the overlay opened.
    pub dirty: bool,
}

impl HostForm {
    /// The overlay's focus order, in the order the fields are drawn.
    pub fn focus_fields(&self) -> Vec<String> {
        [
            HostFormField::Name,
            HostFormField::Host,
            HostFormField::User,
            HostFormField::Port,
            HostFormField::Identity,
        ]
        .into_iter()
        .map(|field| field.id().to_string())
        .collect()
    }

    pub fn first_focus_field(&self) -> Option<String> {
        self.focus_fields().into_iter().next()
    }

    /// The next field in the overlay's focus cycle, wrapping at both ends.
    pub fn cycle_focus(&self, current: Option<&str>, backwards: bool) -> Option<String> {
        let fields = self.focus_fields();
        if fields.is_empty() {
            return None;
        }
        let current = current.and_then(|id| fields.iter().position(|field| field == id));
        let next = match current {
            Some(index) if backwards => (index + fields.len() - 1) % fields.len(),
            Some(index) => (index + 1) % fields.len(),
            None if backwards => fields.len() - 1,
            None => 0,
        };
        fields.get(next).cloned()
    }

    /// Validate the whole form; an empty map means ready to save.
    pub fn validate(&self, existing_names: &[String]) -> BTreeMap<String, String> {
        let mut errors = BTreeMap::new();
        let name = self.name.trim();
        if name.is_empty() {
            errors.insert(
                "host-form.name".to_string(),
                "A host needs a name.".to_string(),
            );
        } else if existing_names.iter().any(|existing| existing == name)
            && self.editing.as_deref() != Some(name)
        {
            errors.insert(
                "host-form.name".to_string(),
                "Another saved host already uses this name.".to_string(),
            );
        }
        if self.host.trim().is_empty() {
            errors.insert(
                "host-form.host".to_string(),
                "Enter the host address or hostname.".to_string(),
            );
        }
        let port = self.port.trim();
        if !port.is_empty() {
            match port.parse::<u16>() {
                Ok(0) | Err(_) => {
                    errors.insert(
                        "host-form.port".to_string(),
                        "The port must be between 1 and 65535.".to_string(),
                    );
                }
                Ok(_) => {}
            }
        }
        errors
    }
}

/// One plugin row on a project's individual settings page.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProjectPlugin {
    pub id: String,
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub global: bool,
    #[serde(default = "project_plugin_enabled_default")]
    pub enabled: bool,
}

fn project_plugin_enabled_default() -> bool {
    true
}

impl ProjectPlugin {
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        description: impl Into<String>,
        global: bool,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            description: description.into(),
            global,
            enabled: true,
        }
    }
}

/// The plugins a fresh project carries; the Customizations inventory's
/// built-in entries are added as global project plugins.
pub fn default_project_plugins() -> Vec<ProjectPlugin> {
    vec![
        ProjectPlugin::new(
            "subagent",
            "Subagent",
            "Delegate focused work to child agents that run with their own context and tool set.",
            true,
        ),
        ProjectPlugin::new(
            "remote-execution",
            "Remote Execution",
            "Run agent work on a connected remote host or sandbox.",
            true,
        ),
    ]
}

/// One detailed breakdown under a project customization category (`Skills`,
/// `Mcp Tools`, ...).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProjectBreakdownDetail {
    pub name: String,
    pub tokens: u64,
}

/// One customization token-usage category row.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProjectBreakdown {
    pub id: String,
    pub label: String,
    pub tokens: u64,
    #[serde(default)]
    pub details: Vec<ProjectBreakdownDetail>,
}

impl ProjectBreakdown {
    pub fn new(id: impl Into<String>, label: impl Into<String>, tokens: u64) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            tokens,
            details: Vec::new(),
        }
    }

    pub fn with_details(mut self, details: Vec<ProjectBreakdownDetail>) -> Self {
        self.details = details;
        self
    }

    pub fn percent(&self, total: u64) -> u32 {
        percent_of(self.tokens, total)
    }
}

/// The token-usage customizations for one project.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProjectCustomizations {
    #[serde(default)]
    pub breakdowns: Vec<ProjectBreakdown>,
}

impl ProjectCustomizations {
    /// The empty honest shape: both standard rows, zero tokens.
    pub fn empty() -> Self {
        Self {
            breakdowns: vec![
                ProjectBreakdown::new("skills", "Skills", 0),
                ProjectBreakdown::new("mcp-tools", "Mcp Tools", 0),
            ],
        }
    }

    pub fn total_tokens(&self) -> u64 {
        self.breakdowns.iter().map(|row| row.tokens).sum()
    }
}

/// A project as Settings → Projects lists it: one workspace record and its
/// individual settings page (folders, customizations, plugins).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SettingsProject {
    /// The stable identity, the workspace's path.
    pub id: String,
    pub name: String,
    pub folders: Vec<String>,
    pub plugins: Vec<ProjectPlugin>,
    pub customizations: ProjectCustomizations,
    /// Whether the workspace runs on a remote target.
    pub remote_target: Option<String>,
}

impl SettingsProject {
    pub fn breakdown(&self, id: &str) -> Option<&ProjectBreakdown> {
        self.customizations
            .breakdowns
            .iter()
            .find(|row| row.id == id)
    }
}

/// The share of `total` one category holds, rounded to a whole percent.
pub fn percent_of(tokens: u64, total: u64) -> u32 {
    if total == 0 {
        return 0;
    }
    ((tokens as f64 * 100.0) / total as f64).round() as u32
}

/// The Add/Edit agent-CLI override form (`[harness.<id>]`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HarnessForm {
    /// The catalog id being edited; always `Some` (a harness exists in the
    /// catalog before its override does).
    pub editing: Option<String>,
    pub name: String,
    pub command: String,
    pub args: String,
    pub enabled: bool,
    /// Field-keyed validation messages, drawn under the field they name.
    pub errors: BTreeMap<String, String>,
    /// The form-level sentence (a save failure).
    pub status: Option<(StatusKind, String)>,
    /// Whether an editable value changed since the overlay opened.
    pub dirty: bool,
}

impl HarnessForm {
    /// The overlay's focus order, in the order the fields are drawn.
    pub fn focus_fields(&self) -> Vec<String> {
        [HarnessFormField::Command, HarnessFormField::Args]
            .into_iter()
            .map(|field| field.id().to_string())
            .collect()
    }

    pub fn first_focus_field(&self) -> Option<String> {
        self.focus_fields().into_iter().next()
    }

    /// The next field in the overlay's focus cycle, wrapping at both ends.
    pub fn cycle_focus(&self, current: Option<&str>, backwards: bool) -> Option<String> {
        let fields = self.focus_fields();
        if fields.is_empty() {
            return None;
        }
        let current = current.and_then(|id| fields.iter().position(|field| field == id));
        let next = match current {
            Some(index) if backwards => (index + fields.len() - 1) % fields.len(),
            Some(index) => (index + 1) % fields.len(),
            None if backwards => fields.len() - 1,
            None => 0,
        };
        fields.get(next).cloned()
    }
}

/// The built-in browser's live history and autocomplete suggestions. The app
/// records a page when the native view commits it; the Settings → Browser page
/// clears it. The handle is shared by the app state and the frame snapshot, so
/// a clear takes effect on the next frame without a rebuild of the state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BrowserActivity {
    /// Visited http(s) URLs, newest first.
    pub history: Vec<String>,
    /// Hostnames offered as autocomplete suggestions, newest first.
    pub autocomplete: Vec<String>,
    /// The last recorded URL. It is kept across a clear so the page that is
    /// still open does not immediately reappear in a history the user just
    /// emptied.
    pub last_url: String,
}

impl BrowserActivity {
    /// The most visits kept; a history is a convenience, not a log.
    pub const MAX_HISTORY: usize = 50;
    /// The most autocomplete hosts kept.
    pub const MAX_AUTOCOMPLETE: usize = 20;

    /// Record a committed page. Only an http(s) URL with a host is recorded,
    /// duplicate visits move to the front, and the lists are bounded.
    pub fn record(&mut self, url: &str) {
        let url = url.trim();
        if !is_browsable_url(url) || self.last_url == url {
            return;
        }
        self.last_url = url.to_string();
        self.history.retain(|seen| seen != url);
        self.history.insert(0, url.to_string());
        self.history.truncate(Self::MAX_HISTORY);
        if let Some(host) = host_of(url) {
            self.autocomplete.retain(|seen| seen != &host);
            self.autocomplete.insert(0, host);
            self.autocomplete.truncate(Self::MAX_AUTOCOMPLETE);
        }
    }

    /// Empty both lists. `last_url` deliberately survives.
    pub fn clear(&mut self) {
        self.history.clear();
        self.autocomplete.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.history.is_empty() && self.autocomplete.is_empty()
    }
}

fn is_browsable_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"));
    let Some(rest) = rest else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    !host.is_empty() && !host.contains(' ')
}

fn host_of(url: &str) -> Option<String> {
    let rest = url.split_once("://").map(|(_, rest)| rest)?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("").trim();
    (!host.is_empty()).then(|| host.to_string())
}

/// The actuation-rules editor's draft: one URL rule per line. The page and the
/// side sheet share the type so the sheet's fields and the saved state cannot
/// drift.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BrowserRulesForm {
    pub allowed: String,
    pub denied: String,
}

impl BrowserRulesForm {
    pub fn from_state(state: &SettingsUiState) -> Self {
        Self {
            allowed: state.browser_rules_allowed.join("\n"),
            denied: state.browser_rules_denied.join("\n"),
        }
    }
}

/// Which form is open, if any.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingsForm {
    Model(Box<ModelForm>),
    Connector(Box<ConnectorForm>),
    Host(Box<HostForm>),
    Harness(Box<HarnessForm>),
    /// Settings → Browser: the browser subagent's allowed/denied URL rules.
    BrowserRules(Box<BrowserRulesForm>),
}

/// What the Secret page's vault section shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VaultState {
    pub unlocked: bool,
    pub secrets: Vec<(String, String)>,
    /// The passphrase being typed, in the unlock form.
    pub passphrase: String,
    pub new_key: String,
    pub new_value: String,
}

/// One saved global network secret: the name and routing metadata are visible
/// on the page, the value is write-only and only ever shown masked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NetworkSecretEntry {
    pub name: String,
    /// The secret itself. It is kept only in the settings state (the desktop
    /// service has no global-network-secret store in this build); the list
    /// paints it masked and never hands it back to a field.
    pub value: String,
    /// Comma- or space-separated hosts the proxy may inject the secret into.
    pub allowed_hosts: String,
    /// `0` = Bearer, `1` = Basic, `2` = API key header.
    pub auth_format: usize,
    /// The fake environment value the proxy swaps for the real secret.
    pub placeholder_env: String,
}

/// One saved global environment variable. Its value is available to code in
/// every environment, so the card paints it masked just like a secret.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EnvironmentVariableEntry {
    pub name: String,
    pub key: String,
    pub value: String,
}

/// The Add Network Secret overlay's typed fields.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NetworkSecretForm {
    /// The name of the entry being edited; `None` adds a new one.
    pub editing: Option<String>,
    pub name: String,
    pub value: String,
    pub allowed_hosts: String,
    pub auth_format: usize,
    pub placeholder_env: String,
    /// A validation sentence shown above the footer.
    pub error: Option<String>,
}

/// The Add Environment Variable overlay's typed fields.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EnvironmentVariableForm {
    pub editing: Option<String>,
    pub name: String,
    pub key: String,
    pub value: String,
    pub error: Option<String>,
}

/// Which environment overlay is open, if any. The overlay is a modal dialog,
/// not the settings side sheet: it owns the window with a scrim.
#[derive(Clone, Debug, PartialEq)]
pub enum EnvironmentModal {
    Secret(NetworkSecretForm),
    Variable(EnvironmentVariableForm),
    /// Connect GitHub with a personal access token. The token is stored as
    /// `GITHUB_TOKEN` in the same environment-variable list the rest of the
    /// Environment page shows, so it reaches a remote session.
    Github(GithubConnectForm),
    /// The confirmation for deleting a saved network secret by name. The
    /// entry is untouched until `EnvConfirmDelete`.
    DeleteSecret(String),
    /// The confirmation for deleting a saved environment variable. `key` is
    /// the stable identity; `name` is the display name the body quotes.
    DeleteVariable {
        key: String,
        name: String,
    },
}

/// The Connect GitHub flow's typed field.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GithubConnectForm {
    pub token: String,
    pub error: Option<String>,
}

/// The auth formats the Add Network Secret select offers, in order.
pub const NETWORK_SECRET_AUTH_FORMATS: [&str; 3] = ["Bearer", "Basic", "API key header"];

/// The field an environment overlay's typed value belongs to. The focus and
/// draft ids are derived here, so the form and the modal cannot disagree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnvironmentField {
    SecretName,
    SecretValue,
    AllowedHosts,
    PlaceholderEnv,
    VariableName,
    VariableKey,
    VariableValue,
    GithubToken,
}

impl EnvironmentField {
    pub fn id(self) -> &'static str {
        match self {
            EnvironmentField::SecretName => "environment-secret.name",
            EnvironmentField::SecretValue => "environment-secret.value",
            EnvironmentField::AllowedHosts => "environment-secret.hosts",
            EnvironmentField::PlaceholderEnv => "environment-secret.placeholder",
            EnvironmentField::VariableName => "environment-variable.name",
            EnvironmentField::VariableKey => "environment-variable.key",
            EnvironmentField::VariableValue => "environment-variable.value",
            EnvironmentField::GithubToken => "environment-github.token",
        }
    }

    /// The fields in the order Tab/Enter walks them (and the order of the
    /// reference forms).
    pub fn in_modal(modal: &EnvironmentModal) -> &'static [EnvironmentField] {
        match modal {
            EnvironmentModal::Secret(_) => &[
                EnvironmentField::SecretName,
                EnvironmentField::SecretValue,
                EnvironmentField::AllowedHosts,
                EnvironmentField::PlaceholderEnv,
            ],
            EnvironmentModal::Variable(_) => &[
                EnvironmentField::VariableName,
                EnvironmentField::VariableKey,
                EnvironmentField::VariableValue,
            ],
            EnvironmentModal::Github(_) => &[EnvironmentField::GithubToken],
            // The confirmation has no editable field: x/Cancel dismiss and
            // Delete confirms, so Tab must not move a caret behind the modal.
            EnvironmentModal::DeleteSecret(_) | EnvironmentModal::DeleteVariable { .. } => &[],
        }
    }
}

/// The page-space rectangles of the Appearance page's two menu triggers.
///
/// The menus themselves are drawn by the page-level overlay layer
/// (`settings::render::color_palette`), not by the row: a panel painted inside a
/// row is painted over by the rows below it. The trigger records where it
/// painted here, and the overlay anchors the panel to that rectangle on the
/// next frame. The cell is app-owned (an `Rc`) because the element tree is
/// rebuilt every frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppearanceMenuAnchors {
    pub theme: Option<RectF>,
    /// The in-field swatch of each channel, keyed by channel index. The opened
    /// palette anchors to its own channel's swatch, not whichever channel
    /// happened to paint last.
    pub palette: BTreeMap<usize, RectF>,
}

/// One page's worth of settings data plus the interaction state of the whole
/// tab.
#[derive(Clone)]
pub struct SettingsUiState {
    /// The page the settings leaf shows.
    pub page: SettingsCategory,
    /// Execution preference: queue while busy (default) or send immediately.
    pub send_immediately: bool,
    /// Execution preference: whether Cmd+Enter (rather than Enter) sends a
    /// message from the composer. Loaded from `app.send_message_shortcut`.
    pub send_with_cmd_enter: bool,
    /// Settings → General: Knowledge Work or Software Engineering (the
    /// default). Loaded from `app.interface_layout`; the cards write it back.
    pub interface_layout: InterfaceLayout,
    /// Settings → Browser: 0 = External Browser, 1 = Built-in Browser. App
    /// state, like the reference's "at least the chosen mode" contract.
    pub browser_open_links: usize,
    /// The folder the built-in browser saves downloads in, shown on its own
    /// line on the page. Defaults to the user's Downloads folder.
    pub browser_download_dir: String,
    /// The built-in browser's live visits and autocomplete suggestions. Shared
    /// with the frame snapshot so `Clear` empties the real lists.
    pub browser_activity: Rc<RefCell<BrowserActivity>>,
    /// The browser subagent's allowed URL rules.
    pub browser_rules_allowed: Vec<String>,
    /// The browser subagent's denied URL rules.
    pub browser_rules_denied: Vec<String>,
    /// Feedback under the Browsing history row after a Clear.
    pub browser_history_status: Option<(StatusKind, String)>,
    /// Feedback under the Download location row after a Change.
    pub browser_download_status: Option<(StatusKind, String)>,
    /// Feedback under the Browser actuation rules row after a save.
    pub browser_rules_status: Option<(StatusKind, String)>,
    /// `config.toml` as the service projects it (redacted).
    pub config: Option<ConfigView>,
    /// The live telemetry consent in force, mirrored from the telemetry handle
    /// so the General row shows the truth (`telemetry.json` / env) rather than
    /// a stale `[app] telemetry` key in `config.toml`.
    pub telemetry_consent: Option<goble_telemetry::Consent>,
    /// `environment.toml`.
    pub environment: Option<ConfigView>,
    /// `hosts.toml`.
    pub hosts: Option<ConfigView>,
    /// The keyboard's region.
    pub region: SettingsRegion,
    /// The focused rail row (flattened page index).
    pub nav_index: usize,
    /// The focused page row (interactive rows only, in draw order).
    pub row_index: usize,
    /// The focused row of the open side sheet (interactive rows only).
    pub sheet_row: usize,
    /// The field that holds the caret, by field id (`app.friendly_name`), when
    /// one does.
    pub focused_field: Option<String>,
    /// Uncommitted text, by field id.
    pub drafts: BTreeMap<String, String>,
    /// The rail search query.
    pub search: String,
    /// Whether the rail search field holds the keyboard.
    pub search_focused: bool,
    /// The Shortcuts page's own search query. It is app-owned so the filtered
    /// rows survive the per-frame element rebuild, exactly like the rail's.
    pub shortcuts_search: String,
    /// Whether the Shortcuts page's search field has the caret.
    pub shortcuts_search_focused: bool,
    /// Custom chords added on the Shortcuts page, keyed by the binding label.
    pub shortcuts: BTreeMap<String, Vec<String>>,
    /// The binding label whose inline recorder is open.
    pub shortcuts_recording: Option<String>,
    /// The chord chips recorded so far.
    pub shortcuts_recorded: Vec<String>,
    /// The notice above the page.
    pub notice: Option<SettingsNotice>,
    /// The last outcome line under the page header.
    pub status: Option<(StatusKind, String)>,
    /// A service call is in flight (a probe, a test, an unlock).
    pub busy: bool,
    /// Open folds, by fold id.
    pub folds: BTreeSet<String>,
    /// The open form, if any. A form is drawn as a side sheet docked to the
    /// pane's trailing edge, never as an inline page section.
    pub form: Option<SettingsForm>,
    /// Local agent-CLI detection, refreshed from the service's catalog scan
    /// (`PATH` resolution, no `--version` probe). The Providers page's Accounts
    /// and Agent CLIs sections render this.
    pub harnesses: Vec<goble_core::harness::HarnessStatus>,
    /// Whether the Agent CLIs list has been expanded past its initial four-row
    /// view by `Load more`. App-owned so the expansion survives the per-frame
    /// element rebuild and any fold/scroll rebuild.
    pub agent_clis_expanded: bool,
    /// T3-style integration snapshots: installed/auth/models/config.
    pub integrations: Vec<goble_core::integration::IntegrationSnapshot>,
    /// Whether the Appearance page's theme-preset list is open.
    pub theme_select_open: bool,
    /// Whether the Appearance page's Code Preview disclosure is open.
    pub code_preview_open: bool,
    /// The theme menu's open flag, shared with the element that owns it. The
    /// element tree is rebuilt every frame, so the flag has to outlive one
    /// build; the plain `theme_select_open` above remains the state action's
    /// record (the older page and its tests read it).
    pub theme_select_menu: Rc<RefCell<bool>>,
    /// The HSV control's drag, app-owned so it survives the per-frame rebuild.
    pub color_picker_drag: Rc<RefCell<Option<crate::ui::color_picker::ColorPickerDrag>>>,
    /// 521: the in-memory colour preview while a palette drag is live. It is
    /// never written to disk; the commit happens on release.
    pub color_preview: Rc<RefCell<Option<(usize, goble_ui::color::ColorU)>>>,
    /// The theme colour channel whose palette popover is open (`None` while no
    /// channel's popover is up).
    pub color_palette_menu: Rc<RefCell<Option<usize>>>,
    /// Every plain `SettingsSelect`'s open flag, keyed by the control's settings
    /// path. The element tree is rebuilt every frame, so the flag has to be
    /// app-owned for the menu to survive the rebuild (General's Permissions
    /// select is the visible case).
    pub select_open: Rc<RefCell<BTreeMap<String, Rc<RefCell<bool>>>>>,
    /// Where the Appearance page's menu triggers painted last frame.
    pub appearance_anchors: Rc<RefCell<AppearanceMenuAnchors>>,
    /// The environment page's drafts: the new-group name and the open group.
    pub env_new_group: String,
    pub env_open_group: Option<String>,
    pub env_var_name: String,
    pub env_var_value: String,
    /// The Secrets page's vault.
    pub vault: VaultState,
    /// The projects listed at the end of the settings rail and their
    /// individual project settings pages.
    pub projects: Vec<SettingsProject>,
    /// The open individual project page, by project id, if any.
    pub open_project: Option<String>,
    /// Whether the project header's name is being edited, its draft and focus.
    pub project_name_editing: bool,
    pub project_name_draft: String,
    pub project_name_focused: bool,
    /// Expanded per-category breakdown rows, keyed by `project:breakdown`.
    pub project_breakdowns_open: BTreeSet<String>,
    /// Projects whose Plugins section is collapsed (open by default).
    pub project_plugins_collapsed: BTreeSet<String>,
    /// Settings -> Environment: the saved global network secrets and
    /// environment variables, plus the open Add/Edit overlay.
    pub network_secrets: Vec<NetworkSecretEntry>,
    pub environment_variables: Vec<EnvironmentVariableEntry>,
    pub environment_modal: Option<EnvironmentModal>,
    /// `~/.ssh` as read for the Hosts page's read-only section.
    pub ssh_hosts: Option<goble_core::ssh_hosts::SshHosts>,
    /// The home directory the `~/.ssh` read uses; tests point it at a fixture,
    /// the app leaves it `None` so the real home is read.
    pub ssh_home_override: Option<PathBuf>,
    /// The last probe/test line, by row id (a model slug, a connector name, a
    /// host name).
    pub test_results: BTreeMap<String, (StatusKind, String)>,
    /// The test rows whose async probe is still in flight, by the same row id
    /// as `test_results`. The row draws its busy line and disables its Test
    /// action while the key is present.
    pub busy_tests: BTreeSet<String>,
    /// The update checker's view (the Updates page).
    pub update_view: crate::update::UpdateView,
    /// The file diagnostics the Advanced page shows.
    pub paths: SettingsPaths,
    /// The page's scroll offset.
    pub scroll: Rc<RefCell<ScrollState>>,
    /// The open side sheet's scroll offset (its form can outgrow the pane).
    pub sheet_scroll: Rc<RefCell<ScrollState>>,
    /// Whether the last load failed; the page then draws the error rather than
    /// stale data.
    pub load_error: Option<String>,
    /// The revision the page was rendered from, per file (the fence for a
    /// write).
    pub revisions: BTreeMap<ConfigFile, ConfigRevision>,
}

impl std::fmt::Debug for SettingsUiState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettingsUiState")
            .field("page", &self.page)
            .field("region", &self.region)
            .field("nav_index", &self.nav_index)
            .field("row_index", &self.row_index)
            .field("focused_field", &self.focused_field)
            .field("notice", &self.notice)
            .field("status", &self.status)
            .field("busy", &self.busy)
            .field("load_error", &self.load_error)
            .finish_non_exhaustive()
    }
}

/// Copy-on-write handle around a [`SettingsUiState`]: app state owns one, and
/// every per-frame snapshot shares the same allocation through `Rc` instead of
/// deep-cloning the whole settings projection each frame. A mutation only
/// clones the state if an older frame still holds it.
#[derive(Clone)]
pub struct SharedSettings(Rc<SettingsUiState>);

#[cfg(test)]
thread_local! {
    static SETTINGS_DEEP_CLONES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

impl SharedSettings {
    pub fn new(state: SettingsUiState) -> Self {
        Self(Rc::new(state))
    }

    /// The shared handle a frame snapshot carries.
    pub fn shared(&self) -> Rc<SettingsUiState> {
        Rc::clone(&self.0)
    }

    /// The pointer behind the shared handle; tests compare it across frames to
    /// prove no per-frame rebuild clones the settings state.
    pub fn ptr_addr(&self) -> usize {
        Rc::as_ptr(&self.0) as usize
    }

    /// How many copy-on-write deep clones a thread has paid for. Tests reset
    /// this and check a frame leaves it untouched.
    #[cfg(test)]
    pub fn deep_clone_count() -> u64 {
        SETTINGS_DEEP_CLONES.with(|count| count.get())
    }

    /// Reset the thread-local deep clone counter.
    #[cfg(test)]
    pub fn reset_deep_clone_count() {
        SETTINGS_DEEP_CLONES.with(|count| count.set(0));
    }
}

impl Default for SharedSettings {
    fn default() -> Self {
        Self::new(SettingsUiState::default())
    }
}

impl From<SettingsUiState> for SharedSettings {
    fn from(state: SettingsUiState) -> Self {
        Self::new(state)
    }
}

impl std::ops::Deref for SharedSettings {
    type Target = SettingsUiState;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for SharedSettings {
    fn deref_mut(&mut self) -> &mut Self::Target {
        if Rc::strong_count(&self.0) > 1 {
            #[cfg(test)]
            SETTINGS_DEEP_CLONES.with(|count| count.set(count.get() + 1));
            self.0 = Rc::new((*self.0).clone());
        }
        Rc::get_mut(&mut self.0).expect("the clone above is uniquely owned")
    }
}

impl std::fmt::Debug for SharedSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// The settings files' paths, read from the service. The Advanced page and the
/// header name them, so a user can find the file the page writes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SettingsPaths {
    pub config: Option<PathBuf>,
    pub environment: Option<PathBuf>,
    pub hosts: Option<PathBuf>,
    pub home: Option<PathBuf>,
}

impl Default for SettingsUiState {
    fn default() -> Self {
        Self {
            page: SettingsCategory::General,
            send_immediately: false,
            send_with_cmd_enter: false,
            interface_layout: InterfaceLayout::default(),
            browser_open_links: 0,
            browser_download_dir: default_download_dir(),
            browser_activity: Rc::new(RefCell::new(BrowserActivity::default())),
            browser_rules_allowed: Vec::new(),
            browser_rules_denied: Vec::new(),
            browser_history_status: None,
            browser_download_status: None,
            browser_rules_status: None,
            config: None,
            telemetry_consent: None,
            environment: None,
            hosts: None,
            region: SettingsRegion::Rail,
            nav_index: 0,
            row_index: 0,
            sheet_row: 0,
            focused_field: None,
            drafts: BTreeMap::new(),
            search: String::new(),
            search_focused: false,
            shortcuts_search: String::new(),
            shortcuts_search_focused: false,
            shortcuts: BTreeMap::new(),
            shortcuts_recording: None,
            shortcuts_recorded: Vec::new(),
            notice: None,
            status: None,
            busy: false,
            folds: BTreeSet::new(),
            form: None,
            harnesses: Vec::new(),
            agent_clis_expanded: false,
            integrations: Vec::new(),
            theme_select_open: false,
            code_preview_open: false,
            theme_select_menu: Rc::new(RefCell::new(false)),
            color_picker_drag: Rc::new(RefCell::new(None)),
            color_preview: Rc::new(RefCell::new(None)),
            color_palette_menu: Rc::new(RefCell::new(None)),
            select_open: Rc::new(RefCell::new(BTreeMap::new())),
            appearance_anchors: Rc::new(RefCell::new(AppearanceMenuAnchors::default())),
            env_new_group: String::new(),
            env_open_group: None,
            env_var_name: String::new(),
            env_var_value: String::new(),
            vault: VaultState::default(),
            projects: Vec::new(),
            open_project: None,
            project_name_editing: false,
            project_name_draft: String::new(),
            project_name_focused: false,
            project_breakdowns_open: BTreeSet::new(),
            project_plugins_collapsed: BTreeSet::new(),
            network_secrets: Vec::new(),
            environment_variables: Vec::new(),
            environment_modal: None,
            ssh_hosts: None,
            ssh_home_override: None,
            test_results: BTreeMap::new(),
            busy_tests: BTreeSet::new(),
            update_view: crate::update::UpdateView::default(),
            paths: SettingsPaths::default(),
            scroll: Rc::new(RefCell::new(ScrollState::default())),
            sheet_scroll: Rc::new(RefCell::new(ScrollState::default())),
            load_error: None,
            revisions: BTreeMap::new(),
        }
    }
}

impl SettingsUiState {
    /// Mirror the live telemetry consent the General row draws.
    pub fn set_telemetry_consent(&mut self, consent: Option<goble_telemetry::Consent>) {
        self.telemetry_consent = consent;
    }

    /// The `config.toml` projection, if it loaded.
    pub fn view(&self) -> Option<&ConfigView> {
        self.config.as_ref()
    }

    /// The revision the next `config.toml` write fences against.
    pub fn config_revision(&self) -> Option<ConfigRevision> {
        self.config.as_ref().map(|view| view.revision.clone())
    }

    pub fn revision(&self, file: ConfigFile) -> Option<ConfigRevision> {
        self.revisions.get(&file).cloned().or_else(|| match file {
            ConfigFile::Config => self.config_revision(),
            ConfigFile::Environment => self.environment.as_ref().map(|v| v.revision.clone()),
            ConfigFile::Hosts => self.hosts.as_ref().map(|v| v.revision.clone()),
        })
    }

    /// Adopt a freshly loaded projection. The page's focus slots are clamped to
    /// what the new data has, so a deleted row does not leave the ring past the
    /// end.
    pub fn adopt(&mut self, view: ConfigView) {
        self.revisions.insert(view.file, view.revision.clone());
        match view.file {
            ConfigFile::Config => self.config = Some(view),
            ConfigFile::Environment => self.environment = Some(view),
            ConfigFile::Hosts => self.hosts = Some(view),
        }
        self.load_error = None;
    }

    /// Adopt a view and keep the file's problems on the page as an honest
    /// notice ("config.toml could not be parsed at line 4").
    pub fn adopt_with_problems(&mut self, view: ConfigView) {
        let problems = view
            .problems
            .iter()
            .map(|problem| problem.line())
            .collect::<Vec<_>>();
        let file = view.file;
        self.adopt(view);
        if !problems.is_empty() {
            self.notice = Some(SettingsNotice {
                kind: StatusKind::Warning,
                text: format!(
                    "{} has problems this build will not overwrite: {}",
                    file.file_name(),
                    problems.join("; ")
                ),
                action: None,
            });
        }
    }

    pub fn models(&self) -> &[ModelView] {
        self.config
            .as_ref()
            .map(|view| view.sections.models.as_slice())
            .unwrap_or(&[])
    }

    pub fn saved_hosts(&self) -> &[HostView] {
        self.hosts
            .as_ref()
            .map(|view| view.sections.hosts.as_slice())
            .unwrap_or(&[])
    }

    /// The display line under a page's header: where the page's data lives.
    pub fn file_line(&self) -> String {
        match self.page {
            SettingsCategory::Environments => self
                .environment
                .as_ref()
                .map(|view| view.path.clone())
                .or_else(|| {
                    self.paths
                        .environment
                        .as_ref()
                        .map(|path| path.display().to_string())
                })
                .unwrap_or_else(|| "~/.goble/environment.toml".to_string()),
            SettingsCategory::Hosts => self
                .hosts
                .as_ref()
                .map(|view| view.path.clone())
                .or_else(|| {
                    self.paths
                        .hosts
                        .as_ref()
                        .map(|path| path.display().to_string())
                })
                .unwrap_or_else(|| "~/.goble/hosts.toml".to_string()),
            _ => self
                .config
                .as_ref()
                .map(|view| view.path.clone())
                .or_else(|| {
                    self.paths
                        .config
                        .as_ref()
                        .map(|path| path.display().to_string())
                })
                .unwrap_or_else(|| "~/.goble/config.toml".to_string()),
        }
    }

    /// What the Remote section says under its heading: the configuration's own
    /// answer, with the token's absence named rather than implied.
    pub fn remote_summary(&self) -> String {
        let remote = self
            .config
            .as_ref()
            .map(|view| view.sections.remote.clone())
            .unwrap_or_default();
        if remote.mode == "gateway" {
            return match (&remote.gateway_url, remote.worker_token.set) {
                (None, _) => "Gateway · no URL configured".to_string(),
                (Some(url), false) => format!("Gateway · {url} · missing worker token"),
                (Some(url), true) => format!("Gateway · {url}"),
            };
        }
        let agents = self
            .config
            .as_ref()
            .map(|view| view.sections.remote_agents.len())
            .unwrap_or(0);
        if agents == 0 {
            "Turns run on this machine.".to_string()
        } else {
            format!("Platform · {agents} remote agent table(s)")
        }
    }

    /// Whether the page is showing the file it can write: a parse problem means
    /// the editor refuses to write, and the page says so by disabling the rows.
    pub fn file_read_only(&self) -> bool {
        self.config
            .as_ref()
            .is_some_and(|view| !view.problems.is_empty())
    }

    pub fn draft<'a>(&'a self, id: &str, fallback: &'a str) -> &'a str {
        self.drafts.get(id).map(String::as_str).unwrap_or(fallback)
    }

    pub fn set_draft(&mut self, id: &str, value: String) {
        self.drafts.insert(id.to_string(), value);
    }

    pub fn clear_draft(&mut self, id: &str) {
        self.drafts.remove(id);
    }

    pub fn set_status(&mut self, kind: StatusKind, text: impl Into<String>) {
        self.status = Some((kind, text.into()));
    }

    /// Record a page the built-in browser committed. Called from the frame
    /// snapshot (the WebView's shared page record) and from opening the tab.
    pub fn record_browser_visit(&self, url: &str) {
        self.browser_activity.borrow_mut().record(url);
    }

    /// Clear the live visits and autocomplete suggestions, returning
    /// `(history, autocomplete)` counts for the status line.
    pub fn clear_browser_activity(&mut self) -> (usize, usize) {
        let mut activity = self.browser_activity.borrow_mut();
        let counts = (activity.history.len(), activity.autocomplete.len());
        activity.clear();
        counts
    }

    /// Set the download folder and report it on the row.
    pub fn set_browser_download_dir(&mut self, path: impl Into<String>) {
        self.browser_download_dir = path.into();
        self.browser_download_status = Some((
            StatusKind::Success,
            format!("Downloads save to {}.", self.browser_download_dir),
        ));
    }

    pub fn notice(&mut self, kind: StatusKind, text: impl Into<String>) {
        self.notice = Some(SettingsNotice {
            kind,
            text: text.into(),
            action: None,
        });
    }

    /// The notice a stale-revision write leaves behind: the file is the truth,
    /// so the page reloads it and asks the user to repeat the edit instead of
    /// overwriting someone else's change.
    pub fn conflict_notice(&mut self, file: ConfigFile) {
        self.notice = Some(SettingsNotice {
            kind: StatusKind::Warning,
            text: format!(
                "{} changed on disk while this page was open. The file was reloaded; repeat the edit to apply it.",
                file.file_name()
            ),
            action: Some(SettingsActionButton {
                label: "Reload".to_string(),
                action: SettingsAction::Reload,
            }),
        });
    }

    pub fn clear_notice(&mut self) {
        self.notice = None;
    }

    /// The rail's page index for `page`, so a page opened from elsewhere starts
    /// with the rail on its row.
    pub fn nav_index_of(page: SettingsCategory) -> usize {
        SettingsCategory::ALL
            .iter()
            .position(|candidate| *candidate == page)
            .unwrap_or(0)
    }

    /// Focus the next (`+1`) or previous (`-1`) field of the open environment
    /// overlay. The overlay is modal, so Tab walks its fields only.
    pub fn step_environment_field(&mut self, delta: i32) {
        let Some(modal) = self.environment_modal.as_ref() else {
            return;
        };
        let fields = EnvironmentField::in_modal(modal);
        if fields.is_empty() {
            return;
        }
        let current = self
            .focused_field
            .as_deref()
            .and_then(|id| fields.iter().position(|field| field.id() == id))
            .unwrap_or(0);
        let next = (current as i32 + delta.signum()).rem_euclid(fields.len() as i32);
        self.focused_field = Some(fields[next as usize].id().to_string());
    }

    /// The app-owned open flag and menu id for a plain select, keyed by its
    /// control path. The cell is created on first use and kept for the life of
    /// the settings state, so a per-frame element rebuild reads the same flag.
    pub fn select_menu(&self, path: &str) -> (Rc<RefCell<bool>>, MenuId) {
        let mut menus = self.select_open.borrow_mut();
        let open = menus
            .entry(path.to_string())
            .or_insert_with(|| Rc::new(RefCell::new(false)));
        (Rc::clone(open), select_menu_id(path))
    }

    /// Close every plain select menu. Called when the page changes so a menu
    /// that belonged to the old page cannot reopen when the page comes back.
    pub fn close_select_menus(&self) {
        for open in self.select_open.borrow().values() {
            *open.borrow_mut() = false;
        }
    }
}

/// A stable window-menu id for a settings select, so the one-menu-at-a-time
/// registry and the outside-press dismiss can recognise it.
fn select_menu_id(path: &str) -> MenuId {
    match path {
        "app.approval_mode" => "settings.select.app.approval_mode",
        "remote.mode" => "settings.select.remote.mode",
        "models.default" => "settings.select.models.default",
        "connector-form.transport" => "settings.select.connector-form.transport",
        "environment-form.auth" => "settings.select.environment-form.auth",
        _ => DEFAULT_MENU_ID,
    }
}

/// The actions the settings surface dispatches. Every button, toggle, field
/// commit and key goes through one closure, built in
/// `apps/desktop/src/actions/settings_actions.rs`: the app's single call site
/// for the file-backed settings service.
#[derive(Clone)]
pub struct SettingsActions {
    pub dispatch: Rc<RefCell<dyn FnMut(SettingsAction)>>,
}

impl SettingsActions {
    pub fn new(dispatch: impl FnMut(SettingsAction) + 'static) -> Self {
        Self {
            dispatch: Rc::new(RefCell::new(dispatch)),
        }
    }

    pub fn dispatch(&self, action: SettingsAction) {
        (self.dispatch.borrow_mut())(action);
    }
}

impl std::fmt::Debug for SettingsActions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SettingsActions")
    }
}

/// One user gesture on the settings surface.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingsAction {
    // ---- navigation and focus ------------------------------------------
    Navigate(SettingsCategory),
    SetSendImmediately(bool),
    /// Settings → General: select one of the two Interface Layout cards.
    SetInterfaceLayout(InterfaceLayout),
    /// Settings → Browser: the default place links open (0 external, 1 built-in).
    BrowserSetOpenLinks(usize),
    /// Settings → Browser: open the platform directory picker for downloads.
    BrowserChangeDownloadDir,
    /// Settings → Browser: empty the live visits and autocomplete suggestions.
    BrowserClearHistory,
    /// Settings → Browser: open the browser subagent's URL-rules editor.
    BrowserEditRules,
    /// Settings → Browser: save the URL-rules editor and close it.
    BrowserSaveRules,
    FocusRail,
    FocusPage,
    FocusSearch(bool),
    Search(String),
    /// A character typed into the rail search: the handler appends it (or
    /// removes the last character for `"\u{8}"`), so the key handler does not
    /// need to read the query it already has a copy of.
    SearchChar(String),
    ClearSearch,
    Step(i32),
    Adjust(i32),
    Activate,
    Back,
    ToggleFold(String),
    /// Refresh the local agent-CLI detection from the service catalog.
    RefreshHarnesses,
    /// Reveal all remaining Agent CLIs after the initial four-row view (one
    /// click loads every remaining row; the control then disappears).
    LoadMoreAgentClis,

    // ---- shortcuts ------------------------------------------------------
    /// The Shortcuts page's search query (label, hint or key).
    ShortcutsSearch(String),
    ShortcutsSearchFocus(bool),
    ShortcutsClearSearch,
    /// The row's trailing trash affordance. Remapping is not in this build, so
    /// the handler reports that instead of deleting anything; the binding id
    /// names the row the user pressed.
    ShortcutRemap(String),
    /// Open the inline recorder under one shortcut row.
    ShortcutAdd(String),
    /// Close the recorder without changing the binding.
    ShortcutCancel,
    /// One captured key event while the recorder is open.
    ShortcutCapture {
        key: String,
        modifiers: Vec<String>,
    },
    /// Remove a custom chord, restoring the built-in binding.
    ShortcutDelete(String),
    /// Settings → Application → Notifications: open the OS notification
    /// settings.
    OpenSystemNotificationSettings,
    /// 521: update the live palette preview without touching disk.
    PreviewColor {
        channel: usize,
        color: goble_ui::color::ColorU,
    },
    ClearColorPreview,
    /// Re-run integration detection (Antigravity/CLI adapters).
    RefreshIntegrations,
    /// Start an integration's own login command (`agy login`), then refresh.
    IntegrationConnect(String),

    // ---- scalar rows (paths are `[section, key]`; see `fields.rs`) ------
    SetToggle {
        path: String,
        value: bool,
    },
    SetSelect {
        path: String,
        index: usize,
    },
    SetSlider {
        path: String,
        value: f32,
    },
    SetText {
        path: String,
        value: String,
    },
    Reset {
        path: String,
    },
    /// Plugins → Subagent limits: write both `[app]` keys in one atomic batch.
    SaveSubagentLimits {
        max_depth: u32,
        parallelism: u32,
    },
    /// Plugins → Subagent limits: unset both keys, restoring the 1/8 defaults.
    ResetSubagentLimits,
    /// Plugins → Search: write the selected mode. Choosing a mode in the
    /// surface dispatches this immediately.
    SaveWebSearchMode {
        mode: String,
    },
    /// Plugins → Search: unset the key, restoring Automatic.
    ResetWebSearchMode,
    /// Plugins → Agent Loop: write the parallel tool-call cap.
    SaveParallelToolCalls {
        max_parallel: u32,
    },
    /// Plugins → Agent Loop: unset the key, restoring 10.
    ResetParallelToolCalls,
    /// Plugins → Shell: write the command timeout and per-stream output cap.
    SaveShellLimits {
        timeout_ms: u32,
        output_cap_bytes: u32,
    },
    /// Plugins → Shell: unset both keys, restoring 60000/64000.
    ResetShellLimits,
    /// Plugins → Computer use: write enabled, allow system input and consent.
    SaveCuaConfig {
        enabled: bool,
        allow_system_input: bool,
        consent: String,
    },
    /// Plugins → Computer use: unset the [cua] policy keys, restoring defaults.
    ResetCuaConfig,
    /// Restore every theme channel override and the preset to the built-in
    /// base: five unsets in one write.
    ResetThemeColours,
    SetDraft {
        id: String,
        value: String,
    },
    CommitField {
        id: String,
    },
    ClearField {
        id: String,
    },

    // ---- files ----------------------------------------------------------
    Reload,
    OpenFile(ConfigFile),
    OpenSettingsFolder,

    // ---- appearance -----------------------------------------------------
    /// Open or close the theme-preset list.
    ToggleThemeSelect(bool),
    /// Open or close the Code Preview disclosure.
    ToggleCodePreview(bool),

    // ---- models ---------------------------------------------------------
    NewModel,
    EditModel(String),
    DeleteModel(String),
    TestModel(String),
    TestHarness(String),
    SetDefaultModel(String),
    /// Switch the add card's mode. Refused while a save/discovery is in flight.
    ModelSetMode(usize),
    /// Pick a third-party provider from the installed catalog.
    ModelSetCatalogProvider(String),
    /// Pick the custom provider's wire protocol by its picker index.
    ModelSetProtocol(usize),
    ModelFormText {
        field: ModelFormField,
        value: String,
    },
    ModelFormToggle {
        field: ModelFormToggle,
        value: bool,
    },
    /// The model overlay's caret focus, so the focused field draws its ring.
    ModelFormFocus(Option<ModelFormField>),
    /// Tab/Shift+Tab inside the model overlay: Step the caret to the next
    /// editable field in the form's own order. The handler reads the live focus
    /// so repeated presses work without a frame between them.
    ModelFocusStep {
        backwards: bool,
    },
    /// A caret in a dynamically named field (an editable model row).
    FocusField(Option<String>),
    /// Add an empty editable model row at the end of the provider's list.
    ModelRowAdd,
    /// Delete one model row; the rest keep their order.
    ModelRowDelete(usize),
    /// Edit one field of one model row.
    ModelRowText {
        index: usize,
        field: ModelRowField,
        value: String,
    },
    /// Disclose or remove one input modality of a model row.
    ModelRowInput {
        index: usize,
        input: String,
        value: bool,
    },
    /// Really ask the endpoint the form currently shows for its model list.
    ModelFetchModels,
    ModelFetchSearch(String),
    ModelFetchToggle(String),
    ModelFetchSelectAll,
    ModelFetchDeselectAll,
    /// Apply the picker's checked candidates to the editable rows.
    ModelFetchApply,
    /// Close the picker without changing the rows.
    ModelFetchClose,
    SaveModelForm,
    /// Dismiss the model overlay: close when clean, ask first when dirty.
    RequestCloseModel,
    CancelForm,

    // ---- connectors -----------------------------------------------------
    NewConnector,
    EditConnector(String),
    DeleteConnector(String),
    TestConnector(String),
    ConnectorFormText {
        field: ConnectorFormField,
        value: String,
    },
    ConnectorFormTransport(usize),
    ConnectorFormEnabled(bool),
    SaveConnectorForm,

    // ---- hosts ----------------------------------------------------------
    NewHost,
    EditHost(String),
    DeleteHost(String),
    TestHost(String),
    HostFormText {
        field: HostFormField,
        value: String,
    },
    HostFormFocus(Option<HostFormField>),
    HostFocusStep {
        backwards: bool,
    },
    SaveHostForm,
    RequestCloseHost,

    // ---- project pages --------------------------------------------------
    /// Open the individual project page for the workspace with this id.
    OpenProject(String),
    /// Leave the individual project page, back to the settings page behind it.
    CloseProject,
    ProjectRenameStart,
    ProjectRenameDraft(String),
    ProjectRenameFocus(bool),
    ProjectRenameCommit,
    ProjectRenameCancel,
    /// Open the platform directory picker and add the picked folder.
    ProjectAddFolder,
    /// Add a folder to the open project by path (the picker/test path).
    ProjectAddFolderPath(String),
    ProjectRemoveFolder {
        project: String,
        path: String,
    },
    ProjectPluginToggle {
        project: String,
        plugin: String,
    },
    ProjectPluginCopy {
        project: String,
        plugin: String,
    },
    ProjectPluginDelete {
        project: String,
        plugin: String,
    },
    ProjectTogglePlugins(String),
    ProjectToggleBreakdown {
        project: String,
        breakdown: String,
    },
    ProjectDelete(String),

    // ---- agent CLIs (centred overlay) ----------------------------------
    EditHarness(String),
    HarnessFormText {
        field: HarnessFormField,
        value: String,
    },
    HarnessFormFocus(Option<HarnessFormField>),
    HarnessFocusStep {
        backwards: bool,
    },
    HarnessFormEnabled(bool),
    SaveHarnessForm,
    RequestCloseHarness,

    // ---- environments ---------------------------------------------------
    EnvNewGroup(String),
    EnvCreateGroup,
    EnvOpenGroup(String),
    EnvDeleteGroup(String),
    EnvVarName {
        group: String,
        value: String,
    },
    EnvVarValue {
        group: String,
        value: String,
    },
    EnvAddVariable {
        group: String,
    },
    EnvDeleteVariable {
        group: String,
        name: String,
    },

    // ---- vault ----------------------------------------------------------
    VaultPassphrase(String),
    VaultUnlock,
    VaultNewKey(String),
    VaultNewValue(String),
    VaultAdd,
    VaultDelete(String),
    VaultLock,

    // ---- Environment (global network secrets + variables) ---------------
    /// Open the Add Network Secret overlay with empty fields.
    EnvOpenSecret,
    /// Open the Add Network Secret overlay prefilled for editing `name`.
    EnvEditSecret(String),
    /// Ask to delete one saved network secret: opens the confirmation modal.
    EnvDeleteSecret(String),
    /// Open the Add Environment Variable overlay with empty fields.
    EnvOpenVariable,
    /// Open the Add Environment Variable overlay prefilled from a credential
    /// request: the variable key and the display title the card showed.
    EnvOpenVariableNamed {
        variable: Option<String>,
        title: String,
    },
    /// Open the GitHub connection flow: a token field stored as `GITHUB_TOKEN`.
    EnvOpenGithub,
    /// Open the Add Environment Variable overlay prefilled for editing `key`.
    EnvEditVariable(String),
    /// Ask to delete one saved environment variable: opens the confirmation
    /// modal.
    EnvDeleteVariableByKey(String),
    /// Type into one field of the open environment overlay.
    EnvModalField {
        field: EnvironmentField,
        value: String,
    },
    /// A field of the open environment overlay gained (`Some`) or lost
    /// (`None`) the caret.
    EnvModalFocus(Option<EnvironmentField>),
    /// Pick the auth format in the Add Network Secret overlay.
    EnvModalAuthFormat(usize),
    /// Fill the open overlay from the clipboard's `KEY=VALUE` line(s).
    EnvPasteEnv,
    /// Validate and save the open overlay.
    EnvSaveModal,
    /// Close the open overlay without saving.
    EnvCloseModal,
    /// Delete the entry named by the open confirmation, then close it.
    EnvConfirmDelete,

    // ---- agent setup ----------------------------------------------------
    /// Open the agent-led Remote setup conversation (asks for what is missing
    /// and writes it through `goble-cli setup`).
    SetupRemoteWithAgent,
    /// The same conversation for the hub.
    SetupHubWithAgent,

    // ---- updates --------------------------------------------------------
    CheckUpdates,
    InstallUpdate,
}

/// The model form's text fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelFormField {
    /// The custom provider's unique route id.
    ProviderId,
    DisplayName,
    BaseUrl,
    ApiKey,
    ApiKeyEnv,
    // The compatibility names the legacy single-model tests and drafts use;
    // they address the first editable row.
    Slug,
    ModelId,
    Name,
    MaxCompletionTokens,
    ContextWindow,
}

impl ModelFormField {
    /// The draft/focus id the model overlay's fields use.
    pub fn id(self) -> &'static str {
        match self {
            Self::ProviderId | Self::Slug => "model-form.slug",
            Self::DisplayName | Self::Name => "model-form.name",
            Self::BaseUrl => "model-form.base_url",
            Self::ApiKey => "model-form.api_key",
            Self::ApiKeyEnv => "model-form.api_key_env",
            Self::ModelId => "model-form.model_id",
            Self::MaxCompletionTokens => "model-form.max_tokens",
            Self::ContextWindow => "model-form.context_window",
        }
    }
}

/// One editable model row's fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelRowField {
    Id,
    Name,
    ContextWindow,
    MaxOutputTokens,
}

impl ModelRowField {
    pub fn key(self, index: usize) -> String {
        match self {
            Self::Id => format!("model.{index}.id"),
            Self::Name => format!("model.{index}.name"),
            Self::ContextWindow => format!("model.{index}.context_window"),
            Self::MaxOutputTokens => format!("model.{index}.max_output_tokens"),
        }
    }
}

/// The model form's toggles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelFormToggle {
    Hidden,
    SetDefault,
    RemoveKey,
}

/// The harness override form's text fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HarnessFormField {
    Command,
    Args,
}

impl HarnessFormField {
    /// The draft/focus id the agent-CLI overlay fields use.
    pub fn id(self) -> &'static str {
        match self {
            Self::Command => "harness-form.command",
            Self::Args => "harness-form.args",
        }
    }
}

/// The connector form's text fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectorFormField {
    Name,
    Url,
    Command,
    Args,
}

/// The host form's text fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostFormField {
    Name,
    Host,
    User,
    Port,
    Identity,
}

impl HostFormField {
    /// The draft/focus id the host overlay fields use.
    pub fn id(self) -> &'static str {
        match self {
            Self::Name => "host-form.name",
            Self::Host => "host-form.host",
            Self::User => "host-form.user",
            Self::Port => "host-form.port",
            Self::Identity => "host-form.identity",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_select_open_cell_is_shared_by_path_across_state_clones() {
        let state = SettingsUiState::default();
        let (open, menu_id) = state.select_menu("app.approval_mode");
        assert!(!*open.borrow());
        assert_ne!(menu_id, DEFAULT_MENU_ID, "the permissions select is named");

        *open.borrow_mut() = true;
        let snapshot = state.clone();
        let (same, same_id) = snapshot.select_menu("app.approval_mode");
        assert!(Rc::ptr_eq(&open, &same), "the clone shares the same cell");
        assert_eq!(menu_id, same_id);
        assert!(*same.borrow(), "the menu is still open on the next frame");

        snapshot.close_select_menus();
        assert!(!*open.borrow(), "leaving the page closes it");

        let (other, _) = state.select_menu("remote.mode");
        assert!(
            !Rc::ptr_eq(&open, &other),
            "the map has one cell per control path"
        );
    }

    #[test]
    fn browser_activity_records_bounded_unique_visits_and_clear_keeps_last_page() {
        let mut state = SettingsUiState::default();
        state.record_browser_visit("https://example.com/a");
        state.record_browser_visit("https://goble.dev/releases");
        state.record_browser_visit("https://example.com/a");
        {
            let activity = state.browser_activity.borrow();
            assert_eq!(
                activity.history,
                vec![
                    "https://example.com/a".to_string(),
                    "https://goble.dev/releases".to_string()
                ],
                "a repeat moves to the front, once"
            );
            assert_eq!(activity.autocomplete[0], "example.com");
        }
        // A non-web scheme/string is never recorded.
        state.record_browser_visit("javascript:alert(1)");
        state.record_browser_visit("not a url");
        assert_eq!(state.browser_activity.borrow().history.len(), 2);
        let (history, autocomplete) = state.clear_browser_activity();
        assert_eq!((history, autocomplete), (2, 2));
        assert!(state.browser_activity.borrow().is_empty());
        // The page still open does not pop back into the just-cleared list.
        state.record_browser_visit("https://example.com/a");
        assert!(state.browser_activity.borrow().is_empty());
        state.record_browser_visit("https://example.com/b");
        assert_eq!(state.browser_activity.borrow().history.len(), 1);
    }
}

/// The honest default download folder: the user's home Downloads directory.
/// Windows spells the home variable differently; a home-less process falls back
/// to the conventional `~/Downloads`.
fn default_download_dir() -> String {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    match home {
        Some(home) => home.join("Downloads").display().to_string(),
        None => "~/Downloads".to_string(),
    }
}
