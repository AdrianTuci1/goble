---
name: octomus-customizations
description: "Guide to the Octomus customization system: what skills, rules, plugins, hooks and MCP servers are for, where Octomus discovers them, how precedence and user overrides work, and how to create each one."
metadata:
  icon: sliders-two
  summary: "How skills, rules, plugins, hooks and MCP servers customize Octomus."
---

# Octomus Customization System

Customizations let a project teach Octomus how to work: its conventions, the
procedures it should follow, the tools it may call, and the lifecycle scripts
that run around a turn. Start from the outcome you want, then choose the
smallest customization that delivers it.

## Choose the right customization

| Type | Where it lives | Applied | Best for |
| --- | --- | --- | --- |
| **Rules** | `AGENTS.md` in the workspace or an ancestor, `~/.goble/AGENTS.md` for the user | Every turn, in order | Conventions, allowed APIs, review requirements, repository facts |
| **Skills** | `.agents/skills/<name>/SKILL.md` in the workspace, `~/.goble/skills/<name>/SKILL.md` for the user | On demand, when named or when the model chooses it | Multi-step procedures, runbooks, checklists, reusable scripts |
| **Plugins** | `~/.goble/plugins/<name>/` | As one enabled bundle | Shipping related skills, rules and MCP declarations together |
| **Hooks** | `hooks.json` in the workspace or plugin | Around lifecycle events | Formatting, validation, audit logging, blocking a dangerous command |
| **MCP servers** | `~/.goble/mcp.json` or the workspace MCP config | When the server is connected | External tools and data sources |

Rules are always present. Skills use progressive disclosure: only the name and
description enter the catalog until the skill is loaded. A skill can bundle
reference files and scripts next to `SKILL.md`; load those only when the
procedure needs them.

## Discovery and precedence

Octomus reads customizations from the nearest scope outward:

1. **Workspace**: `.agents/` at the project root, plus `AGENTS.md` and
   `.agents/rules/*.md` in the workspace and its ancestors up to the repository
   root.
2. **Workspace declarations**: explicit entries in `.agents/skills.json` or a
   plugin's manifest.
3. **User home**: `~/.goble/` (`skills/`, `plugins/`, `AGENTS.md`,
   `mcp.json`).
4. **Built-in skills**: the sixteen skills Octomus ships in
   `~/.goble/bundled/skills/`. They are mounted by name, not discovered from
   the workspace.

The nearest scope wins a name conflict. A user skill named `deploy` overrides
the built-in `deploy`; a workspace skill overrides the user skill. Octomus
records the winner once, so a skill is never listed or loaded twice.

## Create a skill

A skill is a directory with a `SKILL.md`. Keep the front matter exact:

```markdown
---
name: release-check
description: Verify a release candidate, then produce the release notes.
---

# Release check

1. Run the full test suite.
2. Compare the changelog with the commits since the last tag.
3. Produce `RELEASE_NOTES.md`.
```

Write the description as one sentence that says when the skill applies. The
body should be an executable procedure: ordered steps, exact commands, the
expected result, and failure handling. Put large reference material and helper
scripts in the same directory and link to them from the body instead of
inlining everything.

## Create a rule

Put a rule in `AGENTS.md` when it must apply to every turn. Keep it short,
imperative and verifiable: "Run `cargo fmt --check` before committing", not
"write clean code". A rule that only applies to one procedure belongs in a
skill instead.

## Create a plugin

A plugin is a directory with a `plugin.json` and any of `skills/`, `rules/`,
`agents/` and `mcp_config.json`. The Plugins page under Customizations installs,
enables and disables the whole bundle. Keep unrelated capabilities in separate
plugins so a user can turn one off without losing the others.

## Create a hook

Hooks run at defined lifecycle points (for example before a tool runs or after
a turn ends). A hook is a command plus a matcher. Hooks must be fast,
deterministic and safe to run twice; a failing validation hook should exit
non-zero with one actionable line on stderr.

## Connect an MCP server

Declare the server's command or URL and its environment in `mcp.json`. Prefer a
pinned version, pass secrets through environment references rather than
literals, and verify the server's tools with a read-only call before giving it a
place in a workflow.

## Checklist before shipping a customization

- The name is unique across workspace, user and built-in scopes.
- The description says when to use it and when not to.
- Every path and command in the body was run once on this machine.
- No secret value is written into a skill, rule, plugin or hook.
- The change is committed where the team can review it, or kept in the user
  home when it is personal.
