//! The sixteen skills Octomus ships with, embedded into the binary.
//!
//! `app_home::GobleHome::ensure_workspace()` materializes every skill under
//! `~/.goble/bundled/skills/<name>/SKILL.md` on launch. The harness catalog
//! reads that directory together with the user's `~/.goble/skills`, so a user
//! skill of the same name overrides the bundled one without deleting it.
//!
//! The bodies are complete `SKILL.md` documents (front matter + instructions),
//! adapted for Octomus. They are compiled in, so the skill catalog does not
//! depend on the source tree or a network request.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// One bundled skill: the bytes written to disk and the metadata the Plugins
/// page draws. The name/description in the front matter stay authoritative for
/// the harness; `summary` is the one-line Plugins row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BundledSkill {
    pub name: &'static str,
    pub summary: &'static str,
    pub icon: &'static str,
    pub body: &'static str,
}

macro_rules! bundled {
    ($name:literal, $summary:literal, $icon:literal) => {
        BundledSkill {
            name: $name,
            summary: $summary,
            icon: $icon,
            body: include_str!(concat!("../assets/bundled/skills/", $name, "/SKILL.md")),
        }
    };
}

/// The bundled catalog, in the order the Plugins page lists it.
pub const BUNDLED_SKILLS: &[BundledSkill] = &[
    bundled!(
        "octomus-customizations",
        "How skills, rules, plugins, hooks and MCP servers customize Octomus.",
        "sliders-two"
    ),
    bundled!(
        "octomus-guide",
        "Guide to Octomus CLI, desktop, slash commands, keys and customizations.",
        "info"
    ),
    bundled!(
        "automation",
        "Create and manage scheduled background automations.",
        "clock"
    ),
    bundled!(
        "conversations",
        "Create, list, organize and delete conversations over the local API.",
        "message-chat-square"
    ),
    bundled!(
        "document-deliverables",
        "Create and verify xlsx, docx, pptx and PDF deliverables.",
        "file-markdown"
    ),
    bundled!(
        "generative-ui",
        "Build rich HTML artifacts and inline widgets for chat.",
        "sparkle"
    ),
    bundled!(
        "mcp-app-development",
        "Build MCP servers that render interactive UI in Octomus.",
        "plug"
    ),
    bundled!(
        "migrate-agent-settings",
        "Import MCP servers, skills, commands, agents and rules from other tools.",
        "download"
    ),
    bundled!(
        "migrate-workflows",
        "Migrate legacy workflow files to Octomus skills.",
        "workflow"
    ),
    bundled!(
        "permissioned-github",
        "Work with GitHub and request the permissions a task needs.",
        "github"
    ),
    bundled!(
        "plugin",
        "Manage, enable and author Octomus plugins.",
        "apps-add"
    ),
    bundled!(
        "run-workflow",
        "Run multi-agent Rhai workflows with phases, fan-out and budgets.",
        "layers-three-01"
    ),
    bundled!(
        "swarm",
        "Coordinate a swarm of agents over a shared message board.",
        "users-02"
    ),
    bundled!(
        "swarm-monitor",
        "Watch a swarm for stalls and wake the member who can unstick it.",
        "activity"
    ),
    bundled!(
        "swarm-pane",
        "Write the coordinator plan the Swarm Overview reads.",
        "overview"
    ),
    bundled!(
        "swarm-narrator",
        "Maintain the narrator's view.json for the Swarm Overview.",
        "eye"
    ),
];

/// The bundled catalog.
pub fn all() -> &'static [BundledSkill] {
    BUNDLED_SKILLS
}

/// The bundled skill named `name`, if the catalog has one.
pub fn get(name: &str) -> Option<&'static BundledSkill> {
    let name = name.trim();
    BUNDLED_SKILLS.iter().find(|skill| skill.name == name)
}

/// The front-matter value for `key`, with surrounding quotes removed. This is
/// deliberately the same minimal parser the skill catalog uses: the first
/// `key: value` line inside the opening front matter block wins.
pub fn front_matter_value(body: &str, key: &str) -> Option<String> {
    let mut lines = body.lines();
    if lines.next().map(str::trim) != Some("---") {
        return None;
    }
    for line in lines {
        let line = line.trim();
        if line == "---" {
            break;
        }
        let Some((field, value)) = line.split_once(':') else {
            continue;
        };
        if field.trim() == key {
            let value = value.trim().trim_matches('"').trim_matches('\'').trim();
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

/// Materialize every bundled skill under `root`. The directory is managed by
/// the application, so the files are rewritten when their contents change; a
/// user override belongs in `~/.goble/skills`, not here.
pub fn materialize(root: &Path) -> Result<()> {
    fs::create_dir_all(root)
        .with_context(|| format!("create bundled skills dir {}", root.display()))?;
    for skill in BUNDLED_SKILLS {
        let dir = root.join(skill.name);
        fs::create_dir_all(&dir)
            .with_context(|| format!("create bundled skill dir {}", dir.display()))?;
        let path = dir.join("SKILL.md");
        let unchanged = fs::read_to_string(&path)
            .map(|existing| existing == skill.body)
            .unwrap_or(false);
        if !unchanged {
            fs::write(&path, skill.body)
                .with_context(|| format!("write bundled skill {}", path.display()))?;
        }
    }
    Ok(())
}

/// Read one skill by name from the first root that holds it. The caller passes
/// user roots before bundled roots, so the nearest skill wins.
pub fn read_skill(name: &str, roots: &[PathBuf]) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.contains(['/', '\\']) || name == "." || name == ".." {
        anyhow::bail!("invalid skill name {name:?}");
    }
    for root in roots {
        let path = root.join(name).join("SKILL.md");
        if path.is_file() {
            return fs::read_to_string(&path)
                .with_context(|| format!("read skill {}", path.display()));
        }
    }
    anyhow::bail!("unknown skill {name:?}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ships_sixteen_distinct_substantive_skills() {
        assert_eq!(BUNDLED_SKILLS.len(), 16);
        let mut names: Vec<&str> = BUNDLED_SKILLS.iter().map(|skill| skill.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 16, "skill names are unique");
        for skill in BUNDLED_SKILLS {
            assert!(
                skill.body.lines().count() > 20,
                "{} is a real procedure, not a stub",
                skill.name
            );
            assert_eq!(
                front_matter_value(skill.body, "name").as_deref(),
                Some(skill.name),
                "{} front matter names the skill",
                skill.name
            );
            assert!(
                front_matter_value(skill.body, "description").is_some(),
                "{} front matter has a description",
                skill.name
            );
            assert!(
                !skill.summary.trim().is_empty() && !skill.icon.trim().is_empty(),
                "{} has UI metadata",
                skill.name
            );
            let lower = skill.body.to_ascii_lowercase();
            assert!(
                !lower.contains("antigravity"),
                "{} is Octomus-branded",
                skill.name
            );
            assert!(
                !lower
                    .split(|ch: char| !ch.is_ascii_alphanumeric())
                    .any(|word| word == "agy"),
                "{} has no agy reference",
                skill.name
            );
        }
    }

    #[test]
    fn materializes_once_and_reads_the_bundled_copy() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().join("bundled");
        materialize(&root).unwrap();
        materialize(&root).unwrap();
        assert_eq!(
            fs::read_dir(&root).unwrap().filter_map(Result::ok).count(),
            16
        );
        for skill in BUNDLED_SKILLS {
            assert!(root.join(skill.name).join("SKILL.md").is_file());
            let loaded = read_skill(skill.name, std::slice::from_ref(&root)).unwrap();
            assert_eq!(loaded, skill.body);
        }
        assert!(read_skill("../etc", std::slice::from_ref(&root)).is_err());
        assert!(read_skill("no-such-skill", std::slice::from_ref(&root)).is_err());
    }

    #[test]
    fn the_agent_can_load_every_bundled_skill() {
        let tmp = tempfile::TempDir::new().unwrap();
        materialize(tmp.path()).unwrap();
        let harness = crate::harness::Harness::new(crate::store::Store::open_in_memory().unwrap())
            .with_skills_dirs(vec![tmp.path().to_path_buf()]);
        for skill in BUNDLED_SKILLS {
            let loaded = harness
                .load_skill(skill.name)
                .unwrap_or_else(|error| panic!("{} cannot be loaded: {error}", skill.name));
            assert_eq!(loaded, skill.body);
        }
        assert!(harness.load_skill("not-a-skill").is_err());
    }

    #[test]
    fn user_root_wins_over_the_bundled_copy() {
        let tmp = tempfile::TempDir::new().unwrap();
        let bundled = tmp.path().join("bundled");
        let user = tmp.path().join("user");
        materialize(&bundled).unwrap();
        fs::create_dir_all(user.join("octomus-guide")).unwrap();
        fs::write(
            user.join("octomus-guide").join("SKILL.md"),
            "---\nname: octomus-guide\ndescription: mine\n---\nuser body\n",
        )
        .unwrap();
        let roots = vec![user, bundled];
        let loaded = read_skill("octomus-guide", &roots).unwrap();
        assert!(loaded.contains("user body"));
    }
}
