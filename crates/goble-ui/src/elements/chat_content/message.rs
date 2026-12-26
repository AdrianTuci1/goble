use super::artifact::ChatArtifact;
use super::fragment::ChatFragment;
use super::plan::ChatPlan;
use super::tool_call::ToolCall;

/// The role of a chat message participant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChatRole {
    User,
    Assistant,
    Tool,
}

/// An action that can be triggered from a chat fragment.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ChatAction {
    OpenUrl(String),
    RunCommand(String),
    /// Open a sub-agent's own conversation. The payload is the child's
    /// conversation id. S5 drew the row's hit target; S6 delivers the view it
    /// enters — the child's own conversation, shown in the pane, Esc back.
    OpenSubAgent(String),
    /// Stop a running sub-agent child. The payload is the child's conversation
    /// id, which the app cancels the child's turn by; the parent's own turn is
    /// left running.
    StopSubAgent(String),
    /// Stop the turn that owns a running tool call. The payload is the call's
    /// id: the harness has no per-tool cancellation, so the app stops the turn
    /// that owns the call, exactly as the running-work popover's Stop does.
    StopTool(String),
    /// Copy text a block carries its own control for. The payload is the exact
    /// text the control stands for — a table's rows as CSV, say.
    CopyText(String),
    /// Put a transcript code block into the composer, as the fence's own `@`
    /// control does. The language and body travel verbatim so the composer
    /// receives the same block the transcript drew.
    InsertCodeBlock {
        language: Option<String>,
        code: String,
    },
    /// Open a workspace file named by an inline code mention. The payload is
    /// the path the mention drew, with any line suffix removed.
    OpenFile(String),
    /// Reveal the turn a side question started from in its main conversation.
    /// The payload is the origin message's store id.
    ShowOrigin(String),
    Custom(String),
}

/// A chat message composed of one or more fragments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatMessage {
    pub role: ChatRole,
    pub fragments: Vec<ChatFragment>,
    pub author_name: Option<String>,
    pub timestamp: Option<String>,
    /// Tool invocations attached to an assistant message (the calls the agent
    /// made during this turn). Empty for user and tool-result rows.
    pub tool_calls: Vec<ToolCall>,
    /// The plan this turn's plan tool produced, when it produced one. It is
    /// parsed from the turn's own calls (the newest `update_plan`/`todo_write`
    /// /`exit_plan_mode` call) and drawn as its own card, separate from the
    /// tool chain and the changed-files card.
    pub plan: Option<ChatPlan>,
    /// The `.goble` documents this turn created, newest first. Empty on a turn
    /// that wrote none, and on every message before the turn that did: the
    /// closing artifact card is per turn, never a conversation-wide list.
    pub artifacts: Vec<ChatArtifact>,
    /// The store row this message was parsed from, when it has one. The
    /// transcript's row cache keys by it; a live/synthetic block leaves it
    /// `None` and is keyed by its position and revision instead.
    pub id: Option<String>,
    /// A cheap revision stamped by the parser when the row was parsed. The row
    /// cache compares it instead of hashing the whole transcript: a streaming
    /// delta changes exactly one row's revision, so only that row rebuilds.
    pub revision: u64,
    /// The short natural-language summary of this turn's tool run. It is
    /// computed and stored by the app in **both** interface layouts, so
    /// Knowledge Work can draw it and Software Engineering can ignore it
    /// without rebuilding or recomputing history.
    pub work_summary: Option<String>,
    /// The run's first tool row's RFC3339 timestamp, when the store carried
    /// one. The "Worked for …"/"Working for …" parent reads its clock from it.
    pub work_started_at: Option<String>,
    /// The run's last observed row's RFC3339 timestamp. `None` while the run is
    /// still going, which is what the parent's live "Working for …" label
    /// reads.
    pub work_finished_at: Option<String>,
    /// Whether this is the first user message a sub-agent received from its
    /// parent. The child transcript draws it as the `Message from Parent Agent`
    /// disclosure card instead of a plain user bubble. `false` on every other
    /// row, including the child's own replies.
    pub parent_message: bool,
    /// Photo files the user attached to this message, in submission order.
    /// Parsed from the stored `Attached files:` block (and also settable by a
    /// live host); the transcript draws them as rounded frames ABOVE the user
    /// bubble.
    pub photo_attachments: Vec<String>,
    /// Non-image files the user attached to this message, in submission order.
    /// Drawn as icon+basename tags above the user bubble so the raw filesystem
    /// path is never shown in chat.
    pub file_attachments: Vec<String>,
}

impl ChatMessage {
    pub fn new(role: ChatRole, fragments: Vec<ChatFragment>) -> Self {
        Self {
            role,
            fragments,
            author_name: None,
            timestamp: None,
            tool_calls: Vec::new(),
            plan: None,
            artifacts: Vec::new(),
            id: None,
            revision: 0,
            work_summary: None,
            work_started_at: None,
            work_finished_at: None,
            parent_message: false,
            photo_attachments: Vec::new(),
            file_attachments: Vec::new(),
        }
    }

    /// Name the store row this message came from and the revision of its
    /// parsed content. The app's parse cache stamps these once per change.
    pub fn with_identity(mut self, id: impl Into<String>, revision: u64) -> Self {
        self.id = Some(id.into());
        self.revision = revision;
        self
    }

    /// Stamp a revision without a store id: a synthetic block that still wants
    /// its row cache invalidated when its text changes.
    pub fn with_revision(mut self, revision: u64) -> Self {
        self.revision = revision;
        self
    }

    pub fn with_tool_calls(mut self, tool_calls: Vec<ToolCall>) -> Self {
        // A plan is a projection of the calls, so attaching calls is also the
        // one place every constructor (a stored row, a live overlay, a test)
        // derives it. The last plan call is the standing list.
        self.plan = ChatPlan::from_tool_calls(&tool_calls);
        self.tool_calls = tool_calls;
        self
    }

    /// Re-derive the plan after the tool calls were changed in place (a live
    /// overlay updates a call's status/arguments). Returns whether the plan
    /// changed, which also restamps the row's revision.
    pub fn refresh_plan(&mut self) -> bool {
        let plan = ChatPlan::from_tool_calls(&self.tool_calls);
        if plan == self.plan {
            return false;
        }
        self.plan = plan;
        true
    }

    /// The `.goble` documents this turn created, newest first.
    pub fn with_artifacts(mut self, artifacts: Vec<ChatArtifact>) -> Self {
        self.artifacts = artifacts;
        self
    }

    /// The turn's stored work-run record: its natural-language summary and the
    /// span the parent row states. Set by the app when the transcript is
    /// parsed, in both interface layouts.
    pub fn with_work_run(
        mut self,
        summary: impl Into<String>,
        started_at: Option<String>,
        finished_at: Option<String>,
    ) -> Self {
        self.work_summary = Some(summary.into());
        self.work_started_at = started_at;
        self.work_finished_at = finished_at;
        self
    }

    pub fn with_author_name(mut self, name: impl Into<String>) -> Self {
        self.author_name = Some(name.into());
        self
    }

    pub fn with_timestamp(mut self, timestamp: impl Into<String>) -> Self {
        self.timestamp = Some(timestamp.into());
        self
    }

    /// Mark this row as the first message a sub-agent received from its parent.
    /// The child transcript draws it as the `Message from Parent Agent` card.
    pub fn with_parent_message(mut self, parent_message: bool) -> Self {
        self.parent_message = parent_message;
        self
    }

    /// Photo files attached to this user message, in submission order.
    pub fn with_photo_attachments(mut self, photos: Vec<String>) -> Self {
        self.photo_attachments = photos;
        self
    }

    /// Non-image files attached to this user message, in submission order.
    pub fn with_file_attachments(mut self, files: Vec<String>) -> Self {
        self.file_attachments = files;
        self
    }

    /// Build a chat message by parsing a Markdown string into fragments.
    pub fn from_markdown(role: ChatRole, text: impl Into<String>) -> Self {
        Self::new(
            role,
            crate::elements::markdown::parse_markdown(&text.into()),
        )
    }

    /// Build a chat message from a service-layer thread message.
    pub fn from_thread_message(message: &goble_core::thread::ThreadMessage) -> Self {
        let role = if message.author.is_user() {
            ChatRole::User
        } else {
            ChatRole::Assistant
        };
        let author_name = message.author.participant_id().raw_id().to_string();
        let timestamp = message.created_at.to_rfc2822();
        Self::from_markdown(role, message.content.clone())
            .with_author_name(author_name)
            .with_timestamp(timestamp)
    }
}
