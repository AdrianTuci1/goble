use crate::llm::LlmToolCall;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolSchema {
    pub name: String,
    pub description: String,
    pub parameters: serde_json::Value,
}

/// The lifecycle state of a [`ChatToolCall`], persisted alongside it so a
/// re-read from the store can render a terminal state without the live wire.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolCallStatus {
    /// Planned by the model; execution has not started.
    #[default]
    Pending,
    Running,
    Finished,
    Error,
}

/// One tool call recorded on a chat message's `tool_calls` column. `status` and
/// `result` are written on start and updated on finish/error. Rows persisted by
/// older builds carry only `id`/`name`/`arguments`, so the new fields default.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatToolCall {
    pub id: String,
    pub name: String,
    pub arguments: serde_json::Value,
    #[serde(default)]
    pub status: ToolCallStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    /// A file mutation's unified diff, captured while the tool ran (see
    /// [`super::unified_diff`]). The transcript draws the change from it, so a
    /// write shows what it added and a restart still has the line numbers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<String>,
    /// The command was classified sensitive and auto approval let it run
    /// without asking. Persisted so a re-read keeps the shield after the live
    /// event has passed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto_approved_sensitive: bool,
}

impl ChatToolCall {
    /// A planned call, before it has started running.
    pub fn planned(call: &LlmToolCall) -> Self {
        Self {
            id: call.id.clone(),
            name: call.name.clone(),
            arguments: call.arguments.clone(),
            status: ToolCallStatus::Pending,
            result: None,
            diff: None,
            auto_approved_sensitive: false,
        }
    }
}

/// What a tool call produced: the text the model reads back, plus what the
/// transcript can show beyond it. The output is the call's whole result; a
/// diff is the file change the tool made, kept out of the output so the model
/// is not handed the file twice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutcome {
    pub output: String,
    pub diff: Option<String>,
}

/// The largest diff a call records. A diff is stored in the conversation row it
/// belongs to, and a change past this size costs more to keep than it is worth
/// to read: the row falls back to the tool's own confirmation.
pub const MAX_RECORDED_DIFF: usize = 256 * 1024;

/// The largest output a tool hands back, head and tail kept with a note between
/// them. One call can print a whole tree (`ls` of a repository root) or a
/// generated file, and that row is replayed in every request that follows: a
/// body past the provider's own limit is refused with 413 whatever the token
/// window allows, so the output is cut here, once, rather than in the request.
/// Two of these still sit well under the request cap the compaction watches.
pub const MAX_TOOL_OUTPUT_BYTES: usize = 256 * 1024;

impl ToolOutcome {
    /// An outcome with nothing to show beyond its text.
    pub fn text(output: impl Into<String>) -> Self {
        Self {
            output: output.into(),
            diff: None,
        }
    }

    /// An outcome carrying the change it made. An empty diff is no diff — a
    /// write that changed nothing has no band to draw — and neither is one past
    /// [`MAX_RECORDED_DIFF`].
    pub fn with_diff(output: impl Into<String>, diff: Option<String>) -> Self {
        Self {
            output: output.into(),
            diff: diff.filter(|diff| !diff.is_empty() && diff.len() <= MAX_RECORDED_DIFF),
        }
    }

    /// The outcome with its output cut to [`MAX_TOOL_OUTPUT_BYTES`]: the head and
    /// the tail, the bytes between them named. A cut lands on a character
    /// boundary, so the text stays valid UTF-8.
    pub fn capped(mut self) -> Self {
        if self.output.len() > MAX_TOOL_OUTPUT_BYTES {
            let head = MAX_TOOL_OUTPUT_BYTES * 3 / 4;
            let tail = MAX_TOOL_OUTPUT_BYTES - head;
            let cut = self.output.len() - head - tail;
            let head_end = floor_boundary(&self.output, head);
            let tail_start = ceil_boundary(&self.output, self.output.len() - tail);
            let mut output = String::with_capacity(MAX_TOOL_OUTPUT_BYTES + 96);
            output.push_str(&self.output[..head_end]);
            output.push_str(&format!("\n… {cut} bytes cut …\n"));
            output.push_str(&self.output[tail_start..]);
            self.output = output;
        }
        self
    }
}

/// The largest character boundary at or below `index`.
fn floor_boundary(text: &str, index: usize) -> usize {
    (0..=index)
        .rev()
        .find(|index| text.is_char_boundary(*index))
        .unwrap_or(0)
}

/// The smallest character boundary at or above `index`.
fn ceil_boundary(text: &str, index: usize) -> usize {
    (index..=text.len())
        .find(|index| text.is_char_boundary(*index))
        .unwrap_or(text.len())
}

/// An event emitted by the harness while processing a user turn.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload")]
pub enum HarnessEvent {
    AssistantDelta(String),
    ToolCallStarted {
        id: String,
        name: String,
        arguments: serde_json::Value,
        /// The command was classified sensitive and auto approval let the
        /// model run it without asking the user. The row carries the one
        /// allowed adornment for that case; every other call is plain.
        #[serde(default)]
        auto_approved_sensitive: bool,
    },
    ToolCallFinished {
        id: String,
        result: String,
    },
    ToolCallError {
        id: String,
        message: String,
    },
    ThinkingModeChanged(String),
    ReasoningStarted {
        step: usize,
        mode: String,
    },
    ReasoningDelta(String),
    ReasoningDone {
        step: usize,
        mode: String,
        content: String,
        decision: String,
    },
    AskUser {
        question: String,
        quick_replies: Vec<String>,
    },
    /// A command tool is waiting on the user's approval before it runs. The
    /// candidates are the proposed command lines and `cwd` is where they would
    /// run; resume with a [`CommandDecision`] to run one or refuse it.
    CommandProposed {
        id: String,
        candidates: Vec<String>,
        cwd: String,
    },
    /// A sub-agent child was registered (S4, emitted by S3's registry on
    /// spawn). `chat_id` is the parent conversation the row lives in; the rest
    /// is the child's [`crate::subagent::SubAgentSpec`] identity.
    SubAgentSpawned {
        chat_id: String,
        subagent_id: String,
        subagent_type: String,
        description: String,
        parent_call_id: String,
        run_in_background: bool,
    },
    /// A live child's record moved forward: its status kind, activity line,
    /// budget counters and the elapsed time from its own clock.
    SubAgentProgress {
        chat_id: String,
        subagent_id: String,
        status: String,
        activity: String,
        turns: u32,
        tool_calls: u32,
        tokens: u64,
        duration_ms: u64,
    },
    /// A child reached a terminal status: `output` for `completed`, `error`
    /// for `failed`/`cancelled`, with the record's final counters.
    SubAgentFinished {
        chat_id: String,
        subagent_id: String,
        status: String,
        output: Option<String>,
        error: Option<String>,
        duration_ms: u64,
        turns: u32,
        tool_calls: u32,
        tokens: u64,
    },
    MissionUpdated {
        mission_id: String,
        status: String,
    },
    /// One model call's token accounting, straight from the provider's own
    /// response (see [`crate::llm::TokenUsage`]). A conversation's totals are
    /// the app's sum over these; there is no price on it.
    TokenUsage {
        chat_id: String,
        input: u64,
        cached: Option<u64>,
        output: u64,
    },
    /// Auto-compaction of the conversation's history, emitted when the next
    /// model call would overflow the window. `phase` is `started` or
    /// `completed`; `percentage` is how full the window was when it began, and
    /// the token counts bracket the compaction. The transcript's own notice row
    /// carries the words; this event tells a live host to re-read it.
    ContextCompaction {
        chat_id: String,
        phase: String,
        percentage: u8,
        before: u64,
        after: u64,
    },
    Done,
    Error(String),
}

/// The user's decision on a command the harness proposed (A6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
pub enum CommandDecision {
    /// Run the chosen candidate text verbatim.
    Approve(String),
    /// Run the user's edited text instead.
    Edit(String),
    /// Refuse to run the command; the tool call becomes a `ToolCallError`.
    Reject(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThinkingMode {
    Direct,
    Contemplating,
    Ruminating,
    Baking,
    Reflecting,
    Verifying,
    Debugging,
    Synthesizing,
    Planning,
}

impl ThinkingMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            ThinkingMode::Direct => "direct",
            ThinkingMode::Contemplating => "contemplating",
            ThinkingMode::Ruminating => "ruminating",
            ThinkingMode::Baking => "baking",
            ThinkingMode::Reflecting => "reflecting",
            ThinkingMode::Verifying => "verifying",
            ThinkingMode::Debugging => "debugging",
            ThinkingMode::Synthesizing => "synthesizing",
            ThinkingMode::Planning => "planning",
        }
    }

    pub fn prompt(&self) -> &'static str {
        match self {
            ThinkingMode::Direct => "Think briefly and then act or reply.",
            ThinkingMode::Contemplating => "Explore multiple angles and viewpoints before deciding. Do not commit yet.",
            ThinkingMode::Ruminating => "Let the problem sit. Revisit assumptions, constraints, and edge cases.",
            ThinkingMode::Baking => "Allow the idea to mature. Synthesize partial thoughts without rushing to a conclusion.",
            ThinkingMode::Reflecting => "Check what you already know, what is missing, and whether the goal is clear.",
            ThinkingMode::Verifying => "Validate facts, plan consistency, and tool availability before acting.",
            ThinkingMode::Debugging => "Diagnose why the previous approach might fail or what could go wrong.",
            ThinkingMode::Synthesizing => "Combine gathered information into a coherent plan or answer.",
            ThinkingMode::Planning => "Break the goal into concrete steps, tools, and dependencies.",
        }
    }
}

impl Default for ThinkingMode {
    fn default() -> Self {
        ThinkingMode::Direct
    }
}

impl std::str::FromStr for ThinkingMode {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "direct" => Ok(ThinkingMode::Direct),
            "contemplating" => Ok(ThinkingMode::Contemplating),
            "ruminating" => Ok(ThinkingMode::Ruminating),
            "baking" => Ok(ThinkingMode::Baking),
            "reflecting" => Ok(ThinkingMode::Reflecting),
            "verifying" => Ok(ThinkingMode::Verifying),
            "debugging" => Ok(ThinkingMode::Debugging),
            "synthesizing" => Ok(ThinkingMode::Synthesizing),
            "planning" => Ok(ThinkingMode::Planning),
            _ => Err(format!("unknown thinking mode: {s}")),
        }
    }
}

/// Which web-search route the harness uses. Persisted as
/// `[app] web_search_mode` by the Plugins → Search surface.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebSearchMode {
    /// Use the Search API when one is configured, otherwise fall back to the
    /// direct DuckDuckGo fetch.
    #[default]
    Automatic,
    /// Always use the configured Search API.
    Api,
    /// Run the search server-side with the configured search model.
    Model,
}

impl WebSearchMode {
    /// The stable value written to `config.toml`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Automatic => "automatic",
            Self::Api => "api",
            Self::Model => "model",
        }
    }

    /// The label the Plugins → Search select shows.
    pub fn label(self) -> &'static str {
        match self {
            Self::Automatic => "Automatic",
            Self::Api => "API",
            Self::Model => "Model server-side search",
        }
    }

    /// The sentence under the select that explains what the active mode does.
    pub fn description(self) -> &'static str {
        match self {
            Self::Automatic => {
                "Uses the configured Search API when one is set; otherwise fetches results directly."
            }
            Self::Api => "Sends every web search to the configured Search API endpoint.",
            Self::Model => {
                "Lets the configured search model run the search server-side on the API."
            }
        }
    }
}

impl std::str::FromStr for WebSearchMode {
    type Err = String;

    fn from_str(value: &str) -> std::result::Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "" | "automatic" | "auto" => Ok(Self::Automatic),
            "api" => Ok(Self::Api),
            "model" | "server-side" | "model-server-side" => Ok(Self::Model),
            other => Err(format!("unknown web search mode: {other}")),
        }
    }
}

/// Web-search backend configuration, resolved by the caller (e.g. from the
/// model/LLM settings) and passed into the harness. When `api_key` and
/// `base_url` are both set, `web_search` uses the hosted backend; otherwise it
/// falls back to scraping DuckDuckGo. An empty config means DuckDuckGo always.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebSearchConfig {
    pub api_key: String,
    pub base_url: String,
    pub model: String,
    /// The route the Plugins → Search surface selected.
    #[serde(default)]
    pub mode: WebSearchMode,
}

/// The shell executor bounds the Plugins → Shell surface writes. The runner
/// applies both to every command it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellLimits {
    /// How long one command may run before it is terminated.
    pub command_timeout_ms: u64,
    /// How many bytes of each output stream stay in the tool result.
    pub output_cap_bytes: usize,
}

/// The product default for one command's timeout, in milliseconds.
pub const DEFAULT_SHELL_TIMEOUT_MS: u64 = 60_000;
/// The product default for each output stream's retained byte count.
pub const DEFAULT_SHELL_OUTPUT_CAP_BYTES: usize = 64_000;
/// The configurable timeout range: one millisecond through one hour.
pub const MIN_SHELL_TIMEOUT_MS: u64 = 1;
pub const MAX_SHELL_TIMEOUT_MS: u64 = 3_600_000;
/// The configurable output-cap range: one byte through 16 MiB.
pub const MIN_SHELL_OUTPUT_CAP_BYTES: usize = 1;
pub const MAX_SHELL_OUTPUT_CAP_BYTES: usize = 16 * 1024 * 1024;

impl Default for ShellLimits {
    fn default() -> Self {
        Self {
            command_timeout_ms: DEFAULT_SHELL_TIMEOUT_MS,
            output_cap_bytes: DEFAULT_SHELL_OUTPUT_CAP_BYTES,
        }
    }
}

impl ShellLimits {
    /// Clamp a decoded pair to the configurable ranges.
    pub fn clamped(command_timeout_ms: u64, output_cap_bytes: usize) -> Self {
        Self {
            command_timeout_ms: command_timeout_ms
                .clamp(MIN_SHELL_TIMEOUT_MS, MAX_SHELL_TIMEOUT_MS),
            output_cap_bytes: output_cap_bytes
                .clamp(MIN_SHELL_OUTPUT_CAP_BYTES, MAX_SHELL_OUTPUT_CAP_BYTES),
        }
    }
}

/// The product default for how many parallel tool calls one model step may run.
pub const DEFAULT_PARALLEL_TOOL_CALLS: u32 = 10;
/// The configurable range for the parallel tool-call cap.
pub const MIN_PARALLEL_TOOL_CALLS: u32 = 1;
pub const MAX_PARALLEL_TOOL_CALLS: u32 = 64;
