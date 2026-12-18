---
name: octomus-guide
description: "Comprehensive guide to Octomus: the desktop app, the CLI, slash commands, keyboard shortcuts, customizations, MCP servers and troubleshooting. Use whenever the user asks how to use, configure or extend Octomus."
metadata:
  icon: info
  summary: "Guide to Octomus CLI, desktop, slash commands, keys and customizations."
---

# Octomus Guide

Octomus is an agentic development environment with two primary surfaces: the
**Octomus desktop app** and the **Octomus CLI**. Both read the same workspace
configuration, skills, rules and credentials, so a setup made in one surface is
available in the other.

## Desktop app

The desktop window is built around a workspace:

- The **sidebar** lists projects, conversations and, at the bottom,
  Customizations, Automations and Settings.
- The **main panel** holds the active conversation or file. `Cmd/Ctrl+Enter`
  sends a prompt; the composer's `/` menu lists commands and its `$` menu lists
  skills.
- The **side panel** opens Review, Files, Terminal, Side Question, Browser or a
  plugin surface. Tabs in its topbar keep several of these open at once.
- The **topbar** has the panel title, the Overview menu, the More menu and the
  controls for maximizing or toggling the side panel.

Useful desktop shortcuts (macOS uses `Cmd`, Windows and Linux use `Ctrl`):

| Action | Keys |
| --- | --- |
| New conversation | `Cmd/Ctrl+N` |
| New terminal pane | `Cmd/Ctrl+Shift+T` |
| Split right / down | `Cmd/Ctrl+D` / `Cmd/Ctrl+Shift+D` |
| Open Settings | `Cmd/Ctrl+,` |
| Command palette | `Cmd/Ctrl+K` |
| Toggle side panel | `Cmd/Ctrl+B` |
| Focus composer | `Cmd/Ctrl+L` |
| Show all shortcuts | `Cmd/Ctrl+/` |

The in-app Shortcuts page is authoritative for the current build; open it from
Settings or the `/shortcuts` command.

## CLI

The Octomus CLI controls the running desktop window and its workspace over a
local control socket. It is the right tool for scripts and for an agent that
needs to drive panes without the UI.

```bash
octomus ctl list-panes
octomus ctl list-spaces
octomus ctl switch-space 1
octomus ctl new-pane --kind chat
octomus ctl new-pane --kind terminal --cwd .
octomus ctl split-pane 3 --axis horizontal
octomus ctl focus-pane 3
octomus ctl prompt-agent 3 "Run the test suite and summarize failures"
octomus ctl send-input 2 "cargo test" --enter
octomus ctl agent-state
```

`--json` prints the typed result, which is safer than parsing human output.
`--socket` selects a control socket other than `$GOBLE_CONTROL_SOCKET` or
`~/.goble/control.sock`.

Other CLI groups cover worker profiles, remote deployment, schedules, secrets,
snapshots, devices, identity and cluster setup. Run `octomus --help` or
`octomus <group> --help` for the exact flags of the installed build.

## Slash commands and skills

A slash command is a host action such as `/new`, `/split`, `/terminal`,
`/settings`, `/model` or `/tasks`. A skill is a procedure the agent loads on
demand; type `$` to list the skills in the catalog or name one in prose. The
sixteen built-in skills are listed under Customizations → Skills & Rules.

Skills load only when needed. If a task matches a skill, tell the agent which
one to use, or let it choose from the catalog. A user skill with the same name
as a built-in wins, so a team can replace a bundled procedure without editing
the application.

## Customizations

- **Rules**: `AGENTS.md` files, applied every turn from the workspace outward.
- **Skills**: `SKILL.md` directories under `.agents/skills/` or
  `~/.goble/skills/`.
- **Plugins**: bundles under `~/.goble/plugins/`, managed on the Plugins page.
- **MCP servers**: declared in `~/.goble/mcp.json` or the workspace MCP config.
- **Hooks**: lifecycle commands in `hooks.json`.

See the `octomus-customizations` skill for the full precedence and authoring
rules.

## Configuration

The user configuration is `~/.goble/config.toml`. The environment file is
`~/.goble/environment.toml`; credentials live in the encrypted vault and are
never written into `config.toml`. The workspace payload (bundled skills,
worktrees, threads) lives under `~/.goble/` after the first local launch.

## Troubleshooting

1. Run `octomus ctl agent-state` to see whether the pane is idle, running or
   waiting for an answer.
2. Check `~/.goble/logs/goble.log` for the last error.
3. Re-open Settings → About to confirm the build version and update channel.
4. If the control socket is missing, the desktop app is not running or is using
   a different `GOBLE_CONTROL_SOCKET`.
5. If a skill is missing, confirm its `SKILL.md` is inside a scope directory and
   that its front matter has a non-empty `name` and `description`.

For configuration topics beyond this guide, read the bundled user guide at
`~/.goble/docs/user-guide/`.
