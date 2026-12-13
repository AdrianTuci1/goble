---
name: plugin
description: "How to manage and create Octomus plugins: namespaced bundles of skills, agents, rules, MCP servers and hooks that install, enable and disable as one unit. Use when the user wants to enable, disable, install or uninstall a plugin, or package customizations into a plugin."
metadata:
  icon: apps-add
  summary: "Manage, enable and author Octomus plugins."
---

# Octomus Plugins

A plugin is a namespaced bundle of customizations: skills, agents, rules, MCP
servers and hooks. When a plugin is enabled, everything inside it is active.
Disabling it removes the whole bundle at once, which makes a plugin the right
unit for an optional capability and the wrong unit for a single personal
preference.

Plugins live in `~/.goble/plugins/<name>/` and appear under
**Customizations → Plugins** in the desktop app.

## Inventory before changing anything

Read the installed plugins and the loose customizations they might duplicate:

- `~/.goble/plugins/*/plugin.json`
- `~/.goble/skills/*/SKILL.md`
- `~/.goble/AGENTS.md`
- `~/.goble/mcp.json`
- the workspace's `.agents/` directory

Report name, enabled state, contained skills/agents/rules/MCP servers, and any
name collision. Do not modify a plugin before the user confirms the plan.

## Enable or disable

Use the Plugins page: select the plugin and use its toggle. Changes take effect
live. If the user is working from the CLI, `octomus ctl` can inspect panes but
plugin lifecycle remains a desktop action; tell the user where to click rather
than editing config by hand.

## Install a plugin

1. Prefer the marketplace entry when one exists; show the user the card and let
   them install it.
2. For a local plugin, copy the complete directory into
   `~/.goble/plugins/<name>/`; never copy only `plugin.json`.
3. Verify the manifest's skills and agents resolve, then enable the plugin.
4. If installation fails, leave the existing plugin set untouched and report
   the missing file or invalid manifest field.

## Author a plugin

```
~/.goble/plugins/<name>/
  plugin.json
  skills/<skill>/SKILL.md
  agents/<agent>.md
  rules/AGENTS.md
  mcp_config.json
  hooks.json
  assets/logo.svg
```

`plugin.json` carries the plugin name, version, description and the entry
points it exposes. Keep the directory self-contained: a plugin must not depend
on a file in the user's home that is not declared in the manifest.

Rules for a good bundle:

- **One capability per plugin.** A "frontend" plugin can carry the React skill,
  the component agent and the design MCP server; it should not also carry a
  database migration skill.
- **Namespace every entry** with the plugin name when it could collide with a
  user customization.
- **Declare MCP servers with environment references**, never literal tokens.
- **Keep hooks fast and non-destructive.** A plugin's hook must not modify files
  outside the workspace.
- **Include a short README** with what the plugin adds and how to turn it off.

## Consolidate loose customizations

When moving a skill or rule into a plugin, copy it, verify the plugin loads, and
only then remove the loose copy. Keep the git history in the source repository
when the customization is shared by a team.

## Acceptance checklist

- The plugin appears once in the Plugins list, with the expected contents.
- Enabling adds its skills to the `$` catalog; disabling removes them.
- A name collision with a user skill resolves predictably (user wins).
- A failed load leaves the previous enabled set working.
- The manifest and every referenced path exist in the copied directory.
