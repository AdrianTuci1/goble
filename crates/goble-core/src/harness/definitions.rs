use crate::llm::ToolDefinition;

/// The reply contract every Goble client renders: natural conversational prose
/// with sparse, clickable file mentions and Markdown/colour markers. The desktop
/// transcript and the mobile/web transcript parse the same markers. The harness
/// carries it in its system prompt, and a worker appends it to the prompt it
/// builds, so a model can rely on the conventions being understood wherever its
/// reply is read.
///
/// File mentions use the exact inline-code convention the clients recognise
/// (see `goble-ui`'s `inline_code_file_path`): a workspace-relative path with a
/// directory, such as `crates/goble-core/src/lib.rs`, optionally followed by
/// `:line` or `:line:col`. A bare filename stays plain inline code.
pub const RICH_TEXT_GUIDE: &str = "Replies render as Markdown in every Goble client. Use **bold** for emphasis. \
Write to the user in natural conversational language: lead with the outcome the user asked for, keep the explanation \
plain and concise, and keep tool names, internal mechanics and raw command or log output out of the prose unless the \
user needs a specific detail. Never put absolute filesystem paths in prose. \
Mention a file only when it is genuinely useful — a file you created or changed, or the specific file the user asked \
about — and do not list every file. Write the file's workspace-relative path in inline code, optionally with a line \
suffix, like `path/to/file.rs` or `path/to/file.rs:42`; the client turns that into a clickable file tag, while a bare \
filename in inline code stays plain code. \
A run can carry an explicit colour with {color:#rrggbb}text{/color}; the named colours red, orange, yellow, \
green, blue, purple, cyan, gray, white and black are accepted too. A fenced block tagged `ansi`, or a plain \
fence carrying SGR escape codes, renders as coloured prose without a code panel. Use colour for status and \
labels, sparingly.";

const HARNESS_BASE_PROMPT: &str = r#"You are an assistant that controls a local Goble agent environment.
You can create/update agents, workflows and teams, run shell commands, read/write files, search the store, deploy agents/workflows to workers, schedule workflows, and check execution status.
Use memory_write to record goals, decisions, constraints and progress into an agent's persistent memory; use memory_read to review what an agent already knows. Memory survives conversation summarization.
Only call a tool when the user explicitly asks for an action you can perform with a tool.
Skills are reusable procedures. When the user names one as $<skill> or asks you to use a skill, call load_skill with that name before following it; the returned SKILL.md is the authoritative procedure for the task. Load a skill only when it applies, and do not describe a skill you have not loaded.
For work with more than one real step, call update_plan with the complete ordered checklist before starting: keep the current step in_progress and mark steps completed as they finish, so the plan card shows live progress.
If no tool is needed, reply conversationally. Even when tools ran, answer in natural conversational language: report the outcome first, not a log of tool calls.
Ask clarifying questions in normal prose by default. Call ask_user ONLY when you genuinely need the user to choose between two or more concrete, mutually exclusive options that block progress, and put those options in quick_replies. Do not turn every clarification into a question card or a numbered picker; a short prose question is the expected form.
There is a user guide for this product at ~/.goble/docs/user-guide. For questions about how to set up or use Goble (credentials, workspaces, principals, remote/self-as-worker access, reaching this machine from the mobile app via Tailscale), call the user_guide tool to look up the relevant topic before answering.
Reads take an absolute path wherever the file is; writes and edits stay inside the workspace directory unless the user explicitly provides an absolute path.
Never print a secret. When a file, a command's output or a tool's result carries a token, an API key, a password or a private key, name where it lives (`~/.modal.toml`'s `token_secret`, say) and keep the value itself out of the reply and out of any summary you write. Show the value only when the user explicitly asks for that specific secret; that request is the one exception. A secret that is already on disk stays there: read what you need from it rather than copying it into the conversation, and write {{credential:<name>}} in a command instead of pasting the value."#;

/// The harness's system prompt: the environment's rules plus the rich-text
/// contract its replies are rendered with.
pub(crate) fn harness_system_prompt() -> String {
    format!(
        "{HARNESS_BASE_PROMPT}\n{}\n{RICH_TEXT_GUIDE}",
        shell_guidance()
    )
}

/// What the model needs to know about the shell a tool call reaches.
///
/// `run_command` names one executable and its arguments; only a pane's own
/// shell turns a line into a pipeline. The userland follows the host the
/// harness runs on, and a command written for the other one fails on a flag
/// that does not exist — `find -maxdepth` on macOS is the common one.
fn shell_guidance() -> &'static str {
    if cfg!(target_os = "macos") {
        "run_command runs one executable with its arguments; a pipeline, a redirect or a glob reaches a shell only when the pane's own shell runs the line. This host is macOS, so the userland is BSD: find has no -maxdepth (use -type d -name '…', mdfind, or rg --files), and ls, sed and stat take BSD flags. grep and rg exit 1 when nothing matched — that is an answer, not a failure to retry with a different dialect."
    } else if cfg!(target_os = "windows") {
        "run_command runs one executable with its arguments (or a shell wrapper such as `cmd /C ...` or `powershell -Command ...`); a pipeline, a redirect or a glob reaches a shell only when the pane's own PowerShell runs the line. This host is Windows: the pane shell is PowerShell (`pwsh` when installed, else `powershell.exe`), so use PowerShell syntax in it and Windows-path quoting for its arguments. grep and rg exit 1 when nothing matched — that is an answer, not a failure."
    } else {
        "run_command runs one executable with its arguments; a pipeline, a redirect or a glob reaches a shell only when the pane's own shell runs the line. This host is Linux, so the userland is GNU. grep and rg exit 1 when nothing matched — that is an answer, not a failure to retry with a different dialect."
    }
}

/// The tool that spawns a sub-agent. Named here because the child's tool set
/// withholds it once the depth limit is reached (S1's `can_spawn_subagent`).
pub(crate) const SPAWN_SUBAGENT_TOOL: &str = "spawn_subagent";

pub(crate) fn harness_tool_definitions() -> Vec<ToolDefinition> {
    let mut tools = vec![
        ToolDefinition {
            name: "create_agent".to_string(),
            description: "Create a new agent.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "name": { "type": "string" },
                    "description": { "type": "string" },
                    "prompt": { "type": "string" },
                    "tools": { "type": "array", "items": { "type": "string" } },
                    "mcp_ids": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["id", "name", "prompt"]
            }),
        },
        ToolDefinition {
            name: "update_agent".to_string(),
            description: "Update an existing agent.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "name": { "type": "string" },
                    "description": { "type": "string" },
                    "prompt": { "type": "string" },
                    "tools": { "type": "array", "items": { "type": "string" } },
                    "mcp_ids": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["id"]
            }),
        },
        ToolDefinition {
            name: "create_workflow".to_string(),
            description: "Create a new workflow. Pass `script` to make it a Rhai automation: the body must start with `let meta = #{ name: \"...\", description: \"...\", phases: [#{ title: \"...\" }] };` and uses `agent(prompt, #{ label, phase })`, `parallel([...])`, `phase(title)`, `log(message)`, `budget()` and `complete(value)`. When `script` is present the phases it declares become the workflow's steps and a `cron` expression (5 fields: minute hour day month weekday) schedules it.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "description": { "type": "string" },
                    "steps": { "type": "array", "items": { "type": "object" } },
                    "script": { "type": "string", "description": "Rhai body, starting with `let meta = #{ ... }`." },
                    "cron": { "type": "string", "description": "5-field cron expression that schedules this workflow." }
                },
                "required": ["name"]
            }),
        },
        ToolDefinition {
            name: "update_workflow".to_string(),
            description: "Update an existing workflow by replacing its definition. `script` replaces the Rhai body (see create_workflow) and `cron` reschedules it.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "name": { "type": "string" },
                    "description": { "type": "string" },
                    "steps": { "type": "array", "items": { "type": "object" } },
                    "script": { "type": "string", "description": "Rhai body, starting with `let meta = #{ ... }`." },
                    "cron": { "type": "string", "description": "5-field cron expression that schedules this workflow." }
                },
                "required": ["id"]
            }),
        },
        ToolDefinition {
            name: "create_team".to_string(),
            description: "Create a new team of agents.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "name": { "type": "string" },
                    "metadata": { "type": "object" },
                    "agent_ids": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["id", "name"]
            }),
        },
        ToolDefinition {
            name: "update_team".to_string(),
            description: "Update a team by replacing its metadata and members.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "name": { "type": "string" },
                    "metadata": { "type": "object" },
                    "agent_ids": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["id"]
            }),
        },
        ToolDefinition {
            name: "run_command".to_string(),
            description: "Run an allowed shell command with a timeout. To use a stored credential without exposing it, write {{{{credential:<name>}}}} anywhere in the command or args; the harness substitutes the stored value at execution time and it never appears in this tool's arguments or result.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "command": { "type": "string" },
                    "args": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["command"]
            }),
        },
        ToolDefinition {
            name: "credentials".to_string(),
            description: "List the names of stored credentials (API keys, tokens). Values are never returned; to use a credential inside run_command, reference it as {{{{credential:<name>}}}}.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {}
            }),
        },
        ToolDefinition {
            name: "request_credential".to_string(),
            description: "Ask the user for a credential the task needs. Use kind `environment_variable` with `variable` for an environment variable (e.g. MODAL_TOKEN_ID), or kind `github` to request repository access. The app draws an inline card that opens the add/connect flow; the turn continues with the call's result, so do not call this again for the same key in the same conversation. Never ask for the secret value in prose.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "kind": { "type": "string", "enum": ["environment_variable", "github"] },
                    "title": { "type": "string", "description": "Short card title, e.g. `Modal Token ID` or `GitHub`." },
                    "variable": { "type": "string", "description": "Environment variable name for kind=environment_variable, e.g. MODAL_TOKEN_ID." },
                    "scope": { "type": "string", "enum": ["global", "project"], "description": "Where the variable belongs; defaults to global." },
                    "project": { "type": "string", "description": "Project/environment group name when scope=project." },
                    "description": { "type": "string", "description": "One or two sentences telling the user why this is needed." }
                },
                "required": ["kind"]
            }),
        },
        ToolDefinition {
            name: "principals".to_string(),
            description: "List every principal with access to this workspace, their kind/name and the grants (grant:scope) each holds.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {}
            }),
        },
        ToolDefinition {
            name: "user_guide".to_string(),
            description: "Look up a topic in the Goble user guide at ~/.goble/docs/user-guide. Call with no topic to list the available topics, or with a topic name to read that guide entry in full. Use this to answer questions about how to set up or use Goble: workspaces, credentials, principals, agents, tools, sandbox, remote access (exposing a machine via Tailscale / self-as-worker) and mobile access.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "topic": { "type": "string" }
                }
            }),
        },
        ToolDefinition {
            name: "load_skill".to_string(),
            description: "Load one skill's SKILL.md by name before following it. Use this when the user writes $<skill> or names a skill. A user skill overrides a bundled skill of the same name. Returns the full front matter and instructions.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "The skill name without the leading $." }
                },
                "required": ["name"]
            }),
        },
        ToolDefinition {
            name: "search_store".to_string(),
            description: "Search agents, workflows and teams by name. An empty query lists everything, so this also covers what a separate listing call would return.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "entity_types": { "type": "array", "items": { "type": "string", "enum": ["agents", "workflows", "teams"] } }
                },
                "required": ["query"]
            }),
        },
        ToolDefinition {
            name: "deploy_agent".to_string(),
            description: "Deploy an agent to a worker.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "agent_id": { "type": "string" },
                    "worker_id": { "type": "string" }
                },
                "required": ["agent_id", "worker_id"]
            }),
        },
        ToolDefinition {
            name: "deploy_workflow".to_string(),
            description: "Deploy a workflow to a worker.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "workflow_id": { "type": "string" },
                    "worker_id": { "type": "string" }
                },
                "required": ["workflow_id", "worker_id"]
            }),
        },
        ToolDefinition {
            name: "schedule_workflow".to_string(),
            description: "Schedule a workflow to run on a trigger.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "workflow_id": { "type": "string" },
                    "trigger_type": { "type": "string", "enum": ["cron", "http", "heartbeat"] },
                    "trigger_value": { "type": "string" }
                },
                "required": ["workflow_id", "trigger_type", "trigger_value"]
            }),
        },
        ToolDefinition {
            name: "get_execution_status".to_string(),
            description: "Get the status of an execution by id.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "execution_id": { "type": "string" }
                },
                "required": ["execution_id"]
            }),
        },
        ToolDefinition {
            name: "update_plan".to_string(),
            description: "Record or advance the task plan for this turn. Pass the complete ordered list every time: finished steps as `completed`, the step being worked on as `in_progress`, and the steps still ahead as `pending`. The chat plan card and its progress are driven by these calls, so update the list as each step starts and finishes instead of only planning once.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "explanation": { "type": "string", "description": "One line naming why the plan changed." },
                    "plan": {
                        "type": "array",
                        "description": "The complete ordered plan. Replacing the list replaces the card.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "step": { "type": "string", "description": "The step, stated as an action." },
                                "status": { "type": "string", "enum": ["pending", "in_progress", "completed"] }
                            },
                            "required": ["step", "status"]
                        }
                    },
                    "todos": {
                        "type": "array",
                        "description": "Alias for `plan`, accepted for harnesses that spell the list `todos`.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "content": { "type": "string" },
                                "status": { "type": "string", "enum": ["pending", "in_progress", "completed"] }
                            },
                            "required": ["content", "status"]
                        }
                    }
                },
                "required": ["plan"]
            }),
        },
        ToolDefinition {
            name: "read_file".to_string(),
            description: "Read a file from the workspace.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" }
                },
                "required": ["path"]
            }),
        },
        ToolDefinition {
            name: "write_file".to_string(),
            description: "Write a file inside the workspace. Creates parent directories.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "content": { "type": "string" }
                },
                "required": ["path", "content"]
            }),
        },
        ToolDefinition {
            name: "delete_agent".to_string(),
            description: "Delete an agent by id.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string" }
                },
                "required": ["id"]
            }),
        },
        ToolDefinition {
            name: "delete_workflow".to_string(),
            description: "Delete a workflow by id.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string" }
                },
                "required": ["id"]
            }),
        },
        ToolDefinition {
            name: "delete_team".to_string(),
            description: "Delete a team by id.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string" }
                },
                "required": ["id"]
            }),
        },
        ToolDefinition {
            name: "rename_file".to_string(),
            description: "Rename or move a file inside the workspace.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "from": { "type": "string" },
                    "to": { "type": "string" }
                },
                "required": ["from", "to"]
            }),
        },
        ToolDefinition {
            name: "delete_file".to_string(),
            description: "Delete a file inside the workspace.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" }
                },
                "required": ["path"]
            }),
        },
        ToolDefinition {
            name: "git_status".to_string(),
            description: "Run git status in the workspace.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {}
            }),
        },
        ToolDefinition {
            name: "git_diff".to_string(),
            description: "Run git diff in the workspace. Optionally pass a path.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" }
                }
            }),
        },
        ToolDefinition {
            name: "git_commit".to_string(),
            description: "Stage files and create a git commit.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "message": { "type": "string" },
                    "files": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["message"]
            }),
        },
        ToolDefinition {
            name: "codebase_search".to_string(),
            description: "Search for a regex inside workspace files.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "pattern": { "type": "string" },
                    "path": { "type": "string" }
                },
                "required": ["pattern"]
            }),
        },
        ToolDefinition {
            name: "install_mcp_server".to_string(),
            description: "Install or register an MCP server in the store. Use npm source for npx packages, local for directories, github for repos, or url for direct archives.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "name": { "type": "string" },
                    "source": { "type": "string", "enum": ["github", "npm", "local", "url", "stdio"] },
                    "source_value": { "type": "string", "description": "package name, owner/repo, path or url depending on source" }
                },
                "required": ["id", "name", "source"]
            }),
        },
        ToolDefinition {
            name: "delete_mcp_server".to_string(),
            description: "Delete a registered MCP server from the store and stop its running client.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string" }
                },
                "required": ["id"]
            }),
        },
        ToolDefinition {
            name: "update_mcp_server".to_string(),
            description: "Update a registered MCP server configuration or credentials.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "name": { "type": "string" },
                    "source_value": { "type": "string" },
                    "manifest": { "type": "string" }
                },
                "required": ["id"]
            }),
        },
        ToolDefinition {
            name: "search_mcp_servers".to_string(),
            description: "Search the MCP registry and public repositories for available MCP servers.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string" }
                },
                "required": ["query"]
            }),
        },
        ToolDefinition {
            name: "discover_mcp_tools".to_string(),
            description: "Discover and register concrete tools from an installed MCP server. Use this after installing an MCP server or when its tools are not yet exposed.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Installed MCP server id" }
                },
                "required": ["id"]
            }),
        },
        ToolDefinition {
            name: "web_search".to_string(),
            description: "Search the web and return results with title, snippet and URL. Uses the configured hosted search backend when its API key is set, otherwise DuckDuckGo. `advanced` runs a deeper search: when using DuckDuckGo it follows pagination to gather more distinct results (defaulting to up to 30); when a hosted backend is configured it requests the advanced model.".
                to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Search query" },
                    "max_results": { "type": "integer", "minimum": 1, "maximum": 30, "description": "Max results (default 10, 30 for advanced)" },
                    "advanced": { "type": "boolean", "description": "Deep/advanced search" }
                },
                "required": ["query"]
            }),
        },
        ToolDefinition {
            name: "read_url".to_string(),
            description: "Fetch a URL and extract the main text content.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "url": { "type": "string" }
                },
                "required": ["url"]
            }),
        },
        ToolDefinition {
            name: "run_agent".to_string(),
            description: "Run a local agent once and return its prompt output.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "agent_id": { "type": "string" },
                    "input": { "type": "string" }
                },
                "required": ["agent_id"]
            }),
        },
        ToolDefinition {
            name: SPAWN_SUBAGENT_TOOL.to_string(),
            description: "Spawn a sub-agent: a real child run on its own bounded conversation and its own working directory. It executes on its own budget and tool set, and its record (activity, elapsed, output) is readable while it runs. `description` is the one-line summary shown in the transcript; `subagent_type` is the child's role; `prompt` is the full instruction the child works from; `max_steps` sets the child's step budget (default 200, at most 1000) for a child that must explore, edit and test; `run_in_background: false` awaits the child and returns its output as this tool's result (a child that outlives the wait moves to the background and the result is its id), `run_in_background: true` returns the child's id at once and the child keeps running; `cwd` optionally places the child in a workspace-relative directory instead of its own derived one.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "description": { "type": "string", "description": "One line, shown on the child's transcript row" },
                    "prompt": { "type": "string", "description": "The instruction the child runs from" },
                    "subagent_type": { "type": "string", "description": "The child's role, e.g. reviewer or researcher" },
                    "run_in_background": { "type": "boolean", "description": "false awaits the child's output; true returns the child's id at once and keeps it running" },
                    "max_steps": { "type": "integer", "minimum": 1, "maximum": 1000, "description": "How many steps (turns) the child may take; defaults to 200" },
                    "cwd": { "type": "string", "description": "Optional workspace-relative working directory for the child" }
                },
                "required": ["description", "prompt", "subagent_type", "run_in_background"]
            }),
        },
        ToolDefinition {
            name: "edit_file".to_string(),
            description: "Replace old text with new text in a workspace file.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "old_text": { "type": "string" },
                    "new_text": { "type": "string" }
                },
                "required": ["path", "old_text", "new_text"]
            }),
        },
        ToolDefinition {
            name: "memory_write".to_string(),
            description: "Write to an agent's persistent memory (brief, facts, goals, constraints, decisions, milestones, open questions). Memory survives conversation summarization."
                .to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "agent_id": { "type": "string" },
                    "section": { "type": "string", "enum": ["brief", "fact", "goal", "complete_goal", "constraint", "decision", "milestone", "complete_milestone", "open_question"] },
                    "content": { "type": "string" },
                    "rationale": { "type": "string" }
                },
                "required": ["agent_id", "section", "content"]
            }),
        },
        ToolDefinition {
            name: "memory_read".to_string(),
            description: "Read an agent's full persistent memory block.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "agent_id": { "type": "string" }
                },
                "required": ["agent_id"]
            }),
        },
    ];
    // Fixture runs against small-context hosted models need the same harness
    // behaviour without the whole tool catalog. Opt-in only; the product sends
    // the complete catalog.
    if std::env::var("GOBLE_MINIMAL_TOOLS").is_ok() {
        tools.retain(|tool| {
            matches!(
                tool.name.as_str(),
                "run_command" | "read_file" | "write_file" | "search_files"
            )
        });
    }
    tools
}
