//! What a harness advertises to a composer, and how the host groups it.
//!
//! The reference client reads its command list, provider models and the
//! thinking levels those models accept from the agent session itself, so the
//! composer lists data instead of a table written into the UI. Goble composes
//! the same answer for the native harness here, from the configuration and the
//! model catalogue the turns already run on, and hands it to the app in the
//! [`HarnessCatalog`] shape every harness reports through
//! [`goble_harness_runtime::HarnessRuntime::catalog`].
//!
//! The app also draws a model tray with one column per harness; [`ModelGroup`]
//! is that column's data, grouped by the provider each declared model resolves
//! to and recognised through the same [`goble_core::harness::harness_for`] map
//! the sidebar and the pane bar use.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use goble_harness_types::{HarnessCatalog, HarnessCommand, HarnessModel};

use super::DesktopState;

/// The thinking levels a configured/direct model declares: an explicit
/// `[model.<slug>] thinking` list wins, otherwise the provider catalog answers
/// from the model family. An empty list means the model is not a reasoning
/// model, so the composer offers no Thinking effort submenu for it.
fn thinking_levels_for(
    config: &goble_core::config::GobleConfig,
    provider: &str,
    model: &str,
) -> Vec<String> {
    if let Some((slug, entry)) = config.model_for(model) {
        if let Some(levels) = entry.thinking_levels() {
            return levels;
        }
        let owner = entry
            .base_url
            .as_deref()
            .and_then(provider_for_base_url)
            .unwrap_or(provider);
        let actual = entry.model_id(slug);
        return goble_core::llm::reasoning_levels(owner, &actual);
    }
    goble_core::llm::reasoning_levels(provider, model)
}

/// The commands the native harness answers, in the order a composer lists them.
///
/// Each carries the id the app runs it by; the names are the harness's, not the
/// UI's, so a second harness that reports its own list shows its own commands
/// without the app learning anything about it.
pub fn harness_commands() -> Vec<HarnessCommand> {
    vec![
        HarnessCommand::slash("new", "Start a fresh conversation", "new"),
        HarnessCommand::slash("clear", "Clear this conversation's transcript", "clear"),
        HarnessCommand::slash("fork", "Branch this conversation into a new one", "fork"),
        HarnessCommand::slash("stop", "Stop the running turn", "stop"),
        HarnessCommand::slash("shortcuts", "Show every keyboard shortcut", "shortcuts"),
        HarnessCommand::slash("settings", "Open settings", "settings"),
        HarnessCommand::slash("space", "Open a new space", "space"),
        HarnessCommand::slash("split", "Split this pane to the right", "split"),
        HarnessCommand::slash("close", "Close this pane", "close"),
        HarnessCommand::slash("sidebar", "Toggle the right sidebar", "sidebar"),
        HarnessCommand::slash("fullscreen", "Toggle full screen", "fullscreen"),
        HarnessCommand::slash(
            "maximize",
            "Expand this pane over the panes space",
            "maximize",
        ),
        HarnessCommand::slash("projects", "Open the project list", "projects"),
        HarnessCommand::slash("scheduled", "Open the scheduled tasks", "scheduled"),
        HarnessCommand::slash("tasks", "Open the workflow runs in this pane", "tasks"),
        HarnessCommand::slash("workflows", "Open the workflow catalog", "workflows"),
        HarnessCommand::slash("mcps", "Open the MCP servers", "mcps"),
        HarnessCommand::slash("theme", "Switch between the dark and light theme", "theme"),
        HarnessCommand::slash("vim-mode", "Toggle vim-style editing", "vim-mode"),
        HarnessCommand::slash(
            "always-approve",
            "Stop asking before running commands",
            "always-approve",
        ),
    ]
}

/// The skills the harness can load from `roots`, nearest first.
///
/// `roots` is the user catalog followed by the bundled catalog in the app, so
/// a user skill of the same name wins outright: the bundled copy is skipped
/// rather than listed twice. Comparison is case-insensitive because a skill is
/// typed as a composer token.
pub fn discover_skills_in(roots: &[PathBuf]) -> Vec<HarnessCommand> {
    let mut by_name: BTreeMap<String, HarnessCommand> = BTreeMap::new();
    for root in roots {
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some((name, description)) = read_skill(&path) else {
                continue;
            };
            let key = name.trim().to_ascii_lowercase();
            if key.is_empty() {
                continue;
            }
            // First root wins: a user skill overrides the bundled copy.
            by_name
                .entry(key)
                .or_insert_with(|| HarnessCommand::skill(name, description));
        }
    }
    by_name.into_values().collect()
}

/// A skill's name and description, from its `SKILL.md` front matter. `None`
/// when the directory holds no readable file.
fn read_skill(dir: &Path) -> Option<(String, String)> {
    let text = std::fs::read_to_string(dir.join("SKILL.md")).ok()?;
    let fallback_name = dir.file_name()?.to_string_lossy().to_string();
    let document = goble_core::front_matter::parse_document(&text);
    let mut name = document.metadata.name.unwrap_or_default();
    let mut description = document.metadata.description.unwrap_or_default();
    if name.trim().is_empty() {
        name = fallback_name;
    }
    if description.trim().is_empty() {
        // The first prose line under the front matter is the description the
        // file never labelled.
        description = document
            .body
            .lines()
            .map(str::trim)
            .find(|line| {
                !line.is_empty()
                    && !line.starts_with('#')
                    && !line.starts_with("---")
                    && !line.contains(": ")
            })
            .unwrap_or_default()
            .chars()
            .take(120)
            .collect();
    }
    Some((name, description))
}

/// A provider's name as the picker shows it.
pub fn provider_label(provider: &str) -> String {
    match provider.to_ascii_lowercase().as_str() {
        "openai" => "OpenAI".to_string(),
        "anthropic" => "Anthropic".to_string(),
        "xai" | "x-ai" => "xAI".to_string(),
        "google" | "gemini" => "Google".to_string(),
        "deepseek" => "DeepSeek".to_string(),
        "kimi" | "moonshot" => "Kimi".to_string(),
        "mistral" => "Mistral".to_string(),
        "groq" => "Groq".to_string(),
        "ollama" => "Ollama".to_string(),
        "openrouter" => "OpenRouter".to_string(),
        "mock" => "Mock".to_string(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => "Custom".to_string(),
            }
        }
    }
}

/// The provider a `[model.<slug>]` entry talks to, read from its `base_url`: the
/// endpoint is what names the family, so two entries pointing at the same host
/// land in the same tray column. `None` when the URL is unset or unknown — the
/// caller falls back to the provider in force.
fn provider_for_base_url(url: &str) -> Option<&'static str> {
    let url = url.to_ascii_lowercase();
    if url.is_empty() {
        return None;
    }
    if url.contains("anthropic") {
        Some("anthropic")
    } else if url.contains("deepseek") {
        Some("deepseek")
    } else if url.contains("x.ai") {
        Some("xai")
    } else if url.contains("googleapis") || url.contains("generativelanguage") {
        Some("google")
    } else if url.contains("openrouter") {
        Some("openrouter")
    } else if url.contains("11434") || url.contains("ollama") {
        Some("ollama")
    } else if url.contains("openai") {
        Some("openai")
    } else {
        None
    }
}

/// The skill catalog's discovered commands, remembered with the roots they
/// came from. The root list is the key: a state whose home moved rescans, while
/// repeated composer-catalog reads for the same home reuse the parsed entries.
pub(crate) struct CachedSkillCatalog {
    roots: Vec<PathBuf>,
    commands: Vec<HarnessCommand>,
}

/// One column-one row of the composer's model tray: a harness mark, the label
/// beside it, and the models that harness runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelGroup {
    /// The harness id the row draws its mark from (`goble`, `claude`, `grok`);
    /// the provider's own name when no catalog entry recognises it.
    pub harness: String,
    /// The name the row shows.
    pub label: String,
    pub models: Vec<HarnessModel>,
}

/// The skill entries a composer can list from `roots`.
///
/// Every procedure is offered both ways: `$name` inserts the skill token and
/// `/name` is its slash-command entry. The palette turns the `skill:<name>`
/// action into the same `$name` insertion, so the two lists never drift.
pub fn skill_catalog_commands(roots: &[PathBuf]) -> Vec<HarnessCommand> {
    let mut commands = Vec::new();
    for skill in discover_skills_in(roots) {
        commands.push(HarnessCommand::slash(
            skill.name.clone(),
            skill.description.clone(),
            format!("skill:{}", skill.name),
        ));
        commands.push(skill);
    }
    commands
}

impl DesktopState {
    /// What the native harness advertises to a composer: its commands, the
    /// skills the home holds, and the models `provider` offers with the
    /// thinking levels each runs at.
    pub fn composer_catalog(&self, provider: &str) -> HarnessCatalog {
        let mut commands = harness_commands();
        // The `/model <name>` entries are one per model, so they are written
        // here where the models are known rather than in the fixed table.
        for model in self.available_models(provider) {
            commands.push(HarnessCommand::slash(
                format!("model {model}"),
                "Run this pane on another model",
                format!("model:{model}"),
            ));
        }
        if let Ok(home) = goble_core::app_home::GobleHome::locate() {
            commands.extend(self.cached_skill_commands(&home.skill_roots()));
        }
        HarnessCatalog::empty()
            .with_commands(commands)
            .with_models(self.model_models(provider))
    }

    /// The skill commands for `roots`, cached per root list. The first call
    /// scans the user and bundled skill directories once; later composer
    /// catalog refreshes reuse the parsed entries instead of reading every
    /// `SKILL.md` on the UI refresh path.
    fn cached_skill_commands(&self, roots: &[PathBuf]) -> Vec<HarnessCommand> {
        let mut cache = self.skill_catalog.lock();
        if let Some(entry) = cache.as_ref() {
            if entry.roots.as_slice() == roots {
                return entry.commands.clone();
            }
        }
        let commands = skill_catalog_commands(roots);
        *cache = Some(CachedSkillCatalog {
            roots: roots.to_vec(),
            commands: commands.clone(),
        });
        commands
    }

    /// The models `provider` offers, each with the thinking levels the native
    /// harness runs it at.
    fn model_models(&self, provider: &str) -> Vec<HarnessModel> {
        let config = self.config();
        self.available_models(provider)
            .into_iter()
            .map(|model| {
                let name = config
                    .model_for(&model)
                    .and_then(|(slug, entry)| entry.name.clone().or_else(|| Some(slug.to_string())))
                    .unwrap_or_else(|| model.clone());
                let levels = thinking_levels_for(&config, provider, &model);
                HarnessModel::new(model, name).with_thinking(levels)
            })
            .collect()
    }

    /// The model tray's first column: every provider the configuration declares
    /// models for, each group holding the models that endpoint runs. A config
    /// that declares nothing falls back to the provider in force, so the tray
    /// always has the models the composer can actually apply.
    pub fn model_groups(&self, provider: &str) -> Vec<ModelGroup> {
        let config = self.config();
        let mut groups: Vec<ModelGroup> = Vec::new();
        let mut push = |provider: &str, model: HarnessModel| {
            // Direct API provider groups keep the provider id (`anthropic`,
            // `openai`, `xai`) so they never collide with the same vendor's
            // external harness group (`claude`, `codex`, `grok`).
            let harness = provider.to_string();
            let label = provider_label(provider);
            match groups
                .iter_mut()
                .find(|group| group.harness == harness && group.label == label)
            {
                Some(group) => group.models.push(model),
                None => groups.push(ModelGroup {
                    harness,
                    label,
                    models: vec![model],
                }),
            }
        };
        let declared = config.model_ids();
        if declared.is_empty() {
            for model in self.model_models(provider) {
                push(provider, model);
            }
            return groups;
        }
        for model in declared {
            let owner = config
                .model_for(&model)
                .and_then(|(_, entry)| entry.base_url.as_deref())
                .and_then(provider_for_base_url)
                .unwrap_or(provider)
                .to_string();
            let name = config
                .model_for(&model)
                .and_then(|(slug, entry)| entry.name.clone().or_else(|| Some(slug.to_string())))
                .unwrap_or_else(|| model.clone());
            let levels = thinking_levels_for(&config, &owner, &model);
            push(
                &owner,
                HarnessModel::new(model, name).with_thinking(levels),
            );
        }
        groups
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use goble_core::bundled_skills;

    fn skill_dir(root: &Path, name: &str, description: &str) -> PathBuf {
        let dir = root.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: {description}\n---\n\n# {name}\n"),
        )
        .unwrap();
        dir
    }

    #[test]
    fn bundled_catalog_discovers_sixteen_once() {
        let tmp = tempfile::TempDir::new().unwrap();
        let bundled = tmp.path().join("bundled");
        bundled_skills::materialize(&bundled).unwrap();

        let skills = discover_skills_in(std::slice::from_ref(&bundled));
        assert_eq!(skills.len(), 16);
        let mut names: Vec<&str> = skills.iter().map(|skill| skill.name.as_str()).collect();
        names.sort_unstable();
        let mut expected: Vec<&str> = bundled_skills::BUNDLED_SKILLS
            .iter()
            .map(|skill| skill.name)
            .collect();
        expected.sort_unstable();
        assert_eq!(names, expected);
        assert!(skills
            .iter()
            .all(|skill| !skill.description.trim().is_empty()));
        // The catalog offers each procedure as both a `$` skill and a `/`
        // command; the command's action inserts the skill token.
        let listed = skill_catalog_commands(std::slice::from_ref(&bundled));
        assert_eq!(listed.len(), 32, "sixteen skills, two entries each");
        let slash: Vec<&HarnessCommand> = listed
            .iter()
            .filter(|command| command.trigger == goble_harness_types::ComposerTrigger::Slash)
            .collect();
        assert_eq!(slash.len(), 16);
        for command in slash {
            assert!(command.action.starts_with("skill:"));
            assert_eq!(
                command.action,
                format!("skill:{}", command.name),
                "the slash action names the same skill"
            );
        }
    }

    #[test]
    fn a_user_skill_overrides_the_bundled_one_and_is_listed_once() {
        let tmp = tempfile::TempDir::new().unwrap();
        let user = tmp.path().join("user");
        let bundled = tmp.path().join("bundled");
        bundled_skills::materialize(&bundled).unwrap();
        skill_dir(&user, "octomus-guide", "my guide");
        skill_dir(&user, "my-own-skill", "a local procedure");

        let roots = vec![user, bundled];
        let skills = discover_skills_in(&roots);
        assert_eq!(
            skills.len(),
            17,
            "sixteen bundled skills plus one extra user skill"
        );
        let guide = skills
            .iter()
            .find(|skill| skill.name == "octomus-guide")
            .expect("the user's guide");
        assert_eq!(guide.description, "my guide");
        assert_eq!(
            skills
                .iter()
                .filter(|skill| skill.name.eq_ignore_ascii_case("octomus-guide"))
                .count(),
            1
        );
        assert!(skills.iter().any(|skill| skill.name == "my-own-skill"));
    }

    #[test]
    fn discovery_is_tolerant_of_half_written_skill_directories() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().join("skills");
        std::fs::create_dir_all(root.join("empty")).unwrap();
        skill_dir(&root, "real", "a real skill");
        let skills = discover_skills_in(std::slice::from_ref(&root));
        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].name, "real");
    }
    fn config_state(config: &str) -> (tempfile::TempDir, std::sync::Arc<DesktopState>) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, config).unwrap();
        let state = DesktopState::new(
            goble_core::store::Store::open_in_memory().unwrap(),
            crate::thread_store::ThreadStore::new(dir.path()).unwrap(),
        );
        state.set_config_path(path.clone());
        state.reload_config(&path).expect("load test config");
        (dir, state)
    }

    #[test]
    fn model_groups_declare_real_reasoning_levels_per_model() {
        let (_dir, state) = config_state(
            r#"
[model.deepseek-chat]
model = "deepseek-chat"
base_url = "https://api.deepseek.com"
api_key = "sk-test"

[model.deepseek-reasoner]
model = "deepseek-reasoner"
base_url = "https://api.deepseek.com"
api_key = "sk-test"

[model.gpt4o]
model = "gpt-4o"
base_url = "https://api.openai.com/v1"
api_key = "sk-test"

[model.claude]
model = "claude-sonnet-4-20250514"
base_url = "https://api.anthropic.com"
api_key = "sk-test"

[model.custom]
model = "acme-1"
base_url = "https://api.acme.test/v1"
api_key = "sk-test"
thinking = ["low", "high", "max"]

[model.disabled-reasoning]
model = "deepseek-v4-disabled"
base_url = "https://api.deepseek.com"
api_key = "sk-test"
thinking = []

[models]
default = "deepseek-chat"
"#,
        );
        let groups = state.model_groups("deepseek");
        let levels = |name: &str| -> Vec<String> {
            groups
                .iter()
                .flat_map(|group| group.models.iter())
                .find(|model| model.id == name)
                .unwrap_or_else(|| panic!("model {name} in {groups:?}"))
                .thinking
                .clone()
        };
        assert!(levels("deepseek-chat").is_empty(), "a non-reasoning model declares no levels");
        assert_eq!(levels("deepseek-reasoner"), vec!["low", "high"]);
        assert!(levels("gpt-4o").is_empty());
        assert_eq!(levels("claude-sonnet-4-20250514"), vec!["low", "medium", "high"]);
        assert_eq!(
            levels("acme-1"),
            vec!["low", "high", "max"],
            "the model config's declared thinking list is the source"
        );
        // The explicit empty list on disabled-reasoning wins over the model
        // family fallback (this id contains v4) and suppresses Thinking effort.
        assert!(
            levels("deepseek-v4-disabled").is_empty(),
            "an explicit empty thinking list disables the submenu"
        );

        let catalog = state.composer_catalog("deepseek");
        let chat = catalog
            .models
            .iter()
            .find(|model| model.id == "deepseek-chat")
            .expect("chat model in catalog");
        assert!(chat.thinking.is_empty());
        let reasoner = catalog
            .models
            .iter()
            .find(|model| model.id == "deepseek-reasoner")
            .expect("reasoner in catalog");
        assert_eq!(reasoner.thinking, vec!["low", "high"]);
    }

    #[test]
    fn the_provider_catalog_falls_back_to_real_model_capabilities() {
        let (_dir, state) = config_state("");
        let models = state.model_groups("openai");
        let flatten: Vec<_> = models.iter().flat_map(|group| group.models.iter()).collect();
        assert!(flatten.iter().any(|model| model.id == "gpt-4o" && model.thinking.is_empty()));
        assert!(flatten
            .iter()
            .any(|model| model.id == "o3-mini" && !model.thinking.is_empty()));
    }

    #[test]
    fn the_skill_catalog_is_cached_per_root_list() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().join("skills");
        skill_dir(&root, "cached-skill", "before");
        let (_dir, state) = config_state("");
        let roots = vec![root.clone()];

        let first = state.cached_skill_commands(&roots);
        let slash: Vec<_> = first
            .iter()
            .filter(|command| command.trigger == goble_harness_types::ComposerTrigger::Slash)
            .collect();
        assert_eq!(slash.len(), 1);
        assert_eq!(slash[0].name, "cached-skill");
        assert_eq!(slash[0].description, "before");

        // Editing the skill file after the first scan proves the next read
        // serves the cached catalog instead of re-reading the directory.
        skill_dir(&root, "cached-skill", "after");
        let second = state.cached_skill_commands(&roots);
        let slash: Vec<_> = second
            .iter()
            .filter(|command| command.trigger == goble_harness_types::ComposerTrigger::Slash)
            .collect();
        assert_eq!(slash[0].description, "before", "the cached catalog is reused");

        // A different root list is a different cache key, so it rescans.
        let other = tmp.path().join("other");
        skill_dir(&other, "other-skill", "other");
        let third = state.cached_skill_commands(&[other]);
        assert!(third
            .iter()
            .any(|command| command.name == "other-skill"));
    }

}
