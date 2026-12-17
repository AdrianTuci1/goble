//! The plan an agent produced for a turn: its title and its steps.
//!
//! A plan is not a separate kind of message: the harness records it as a tool
//! call, and this module parses that call into the one value the transcript
//! card and the app's Artifacts list both read. The conventions this accepts are
//! the plan tools the reference harnesses expose:
//!
//! * `update_plan` / `todo_write` with a whole-list `todos`/`plan` array, each
//!   item carrying `content`/`step` and a `pending | in_progress | completed`
//!   status (the codex/claude-code/DSH shape), and
//! * `exit_plan_mode` with a Markdown `plan` document whose checklist and
//!   headings are the steps.
//!
//! Keeping the parser here (beside [`ToolCall`]) means a harness adapter, the
//! app's artifact list, a preview and a test all derive the same plan from the
//! same call instead of each inventing a shape.

use serde_json::Value;

use super::tool_call::ToolCall;

/// The prefix every plan artifact's synthetic path carries. A plan is not a
/// file on disk, but the Artifacts list and its opener are path-keyed, so the
/// plan gets a stable, recognisable path in that same list.
pub const PLAN_ARTIFACT_PREFIX: &str = "plan:";

/// Where one step stands. The plan tools' own three-state vocabulary.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PlanStepStatus {
    /// Not started.
    #[default]
    Pending,
    /// The step the agent is working on now.
    InProgress,
    /// Finished.
    Done,
}

impl PlanStepStatus {
    /// Read a tool's status word. Unknown and absent values are pending, which
    /// is the only safe default for work that has not reported progress.
    pub fn from_wire(value: &str) -> Self {
        match value
            .trim()
            .to_ascii_lowercase()
            .replace(['-', ' '], "_")
            .as_str()
        {
            "in_progress" | "inprogress" | "active" | "running" | "started" => Self::InProgress,
            "completed" | "complete" | "done" | "finished" | "success" => Self::Done,
            _ => Self::Pending,
        }
    }

    /// The word the plan card states beside the step.
    pub fn label(self) -> &'static str {
        match self {
            Self::Pending => "Pending",
            Self::InProgress => "In progress",
            Self::Done => "Done",
        }
    }

    pub fn is_done(self) -> bool {
        self == Self::Done
    }

    pub fn is_in_progress(self) -> bool {
        self == Self::InProgress
    }
}

/// One step of a plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanStep {
    pub content: String,
    pub status: PlanStepStatus,
}

impl PlanStep {
    pub fn new(content: impl Into<String>, status: PlanStepStatus) -> Self {
        Self {
            content: content.into(),
            status,
        }
    }

    pub fn pending(content: impl Into<String>) -> Self {
        Self::new(content, PlanStepStatus::Pending)
    }

    pub fn in_progress(content: impl Into<String>) -> Self {
        Self::new(content, PlanStepStatus::InProgress)
    }

    pub fn done(content: impl Into<String>) -> Self {
        Self::new(content, PlanStepStatus::Done)
    }
}

/// A plan produced by an agent turn: the title the card draws and the ordered
/// steps with their statuses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatPlan {
    /// The call id (or a stable fallback) the plan was parsed from. The card's
    /// open action and the artifact path both key off it.
    pub key: String,
    /// The plan's title: the tool's title/explanation, or the Markdown
    /// document's first heading, or `Plan`.
    pub title: String,
    /// The plan's prose description, when the tool supplied one.
    pub description: String,
    pub steps: Vec<PlanStep>,
}

impl ChatPlan {
    /// Parse the newest plan call among `calls`. A turn updates its list in
    /// place, so the last call is the standing plan.
    pub fn from_tool_calls(calls: &[ToolCall]) -> Option<Self> {
        calls
            .iter()
            .rev()
            .find_map(|call| Self::from_tool_call(call))
    }

    /// Parse one call, when it is a plan tool. A malformed or empty plan yields
    /// `None` rather than an empty card.
    pub fn from_tool_call(call: &ToolCall) -> Option<Self> {
        if !Self::is_plan_tool(&call.name) {
            return None;
        }
        let key = if call.id.trim().is_empty() {
            format!("{}#plan", call.name)
        } else {
            call.id.clone()
        };
        Self::from_arguments(&key, &call.arguments)
    }

    /// Parse a plan from a tool call's JSON arguments, with a caller-supplied
    /// key. The app uses this for a live event, whose call has not been stored
    /// yet.
    pub fn from_arguments(key: &str, arguments: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(arguments).ok()?;
        Self::from_value(key, &value)
    }

    /// Whether `name` is one of the plan tools. Harness spellings differ, so a
    /// namespaced or prefixed name (`mcp__plan__update_plan`) is accepted when
    /// its final segment is one of the known tool names.
    pub fn is_plan_tool(name: &str) -> bool {
        let normalized = name
            .trim()
            .to_ascii_lowercase()
            .replace(['-', ':', '.', '/', ' '], "_");
        let tail = normalized.rsplit('_').take(2).collect::<Vec<_>>();
        let tail = tail.into_iter().rev().collect::<Vec<_>>().join("_");
        matches!(
            normalized.as_str(),
            "update_plan"
                | "todo_write"
                | "todos_write"
                | "write_todos"
                | "set_plan"
                | "plan"
                | "exit_plan_mode"
        ) || matches!(
            tail.as_str(),
            "update_plan" | "todo_write" | "todos_write" | "write_todos" | "set_plan"
        )
    }

    /// The path this plan occupies in the conversation's artifact list.
    pub fn artifact_path(&self) -> String {
        format!("{PLAN_ARTIFACT_PREFIX}{}", self.key)
    }

    pub fn total(&self) -> usize {
        self.steps.len()
    }

    pub fn done_count(&self) -> usize {
        self.steps
            .iter()
            .filter(|step| step.status.is_done())
            .count()
    }

    pub fn active_count(&self) -> usize {
        self.steps
            .iter()
            .filter(|step| step.status.is_in_progress())
            .count()
    }

    /// The plan's own status: done when every step is done, in progress once
    /// any step has started, pending before that. A plan with no steps is
    /// pending (it should not have been parsed in the first place).
    pub fn status(&self) -> PlanStepStatus {
        if !self.steps.is_empty() && self.steps.iter().all(|step| step.status.is_done()) {
            return PlanStepStatus::Done;
        }
        if self.steps.iter().any(|step| !step.status.is_done()) && self.done_count() > 0
            || self.active_count() > 0
        {
            return PlanStepStatus::InProgress;
        }
        PlanStepStatus::Pending
    }

    /// A short, honest status line for the Artifacts row and the card header.
    pub fn progress(&self) -> String {
        format!(
            "{}/{} · {}",
            self.done_count(),
            self.total(),
            self.status().label()
        )
    }

    fn from_value(key: &str, value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let fallback_title = string_field(
            object,
            &["title", "name", "summary", "explanation", "description"],
        );
        let description =
            string_field(object, &["summary", "description", "explanation"]).unwrap_or_default();
        if let Some(array) = ["todos", "plan", "steps", "items"]
            .iter()
            .find_map(|field| object.get(*field).and_then(Value::as_array))
        {
            let steps: Vec<PlanStep> = array.iter().filter_map(step_from_value).collect();
            if !steps.is_empty() {
                return Some(Self {
                    key: key.to_string(),
                    title: fallback_title.unwrap_or_else(|| "Plan".to_string()),
                    description,
                    steps,
                });
            }
        }
        // `exit_plan_mode` (and some plan modes) carry one Markdown document.
        // The checklist items and headings are its steps.
        let markdown = object
            .get("plan")
            .and_then(Value::as_str)
            .or_else(|| object.get("document").and_then(Value::as_str))?;
        let (markdown_title, steps) = parse_markdown_plan(markdown);
        if steps.is_empty() {
            return None;
        }
        Some(Self {
            key: key.to_string(),
            title: fallback_title
                .or(markdown_title)
                .unwrap_or_else(|| "Plan".to_string()),
            description,
            steps,
        })
    }
}

fn string_field(object: &serde_json::Map<String, Value>, fields: &[&str]) -> Option<String> {
    fields.iter().find_map(|field| {
        object
            .get(*field)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| value.lines().next().unwrap_or(value).trim().to_string())
    })
}

fn step_from_value(value: &Value) -> Option<PlanStep> {
    match value {
        Value::String(text) => {
            let text = text.trim();
            (!text.is_empty()).then(|| PlanStep::pending(text))
        }
        Value::Object(object) => {
            let content = string_field(
                object,
                &[
                    "content",
                    "step",
                    "task",
                    "title",
                    "text",
                    "description",
                    "label",
                ],
            )?;
            let status = if object
                .get("checked")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                PlanStepStatus::Done
            } else {
                object
                    .get("status")
                    .and_then(Value::as_str)
                    .map(PlanStepStatus::from_wire)
                    .unwrap_or_default()
            };
            Some(PlanStep::new(content, status))
        }
        _ => None,
    }
}

/// Read a Markdown plan: its first heading is the title, its checklist/list
/// items are the steps, and when it has no list the headings after the first
/// are the steps. An entirely prose plan becomes one pending step, so the card
/// still has something to show.
fn parse_markdown_plan(markdown: &str) -> (Option<String>, Vec<PlanStep>) {
    let mut title: Option<String> = None;
    let mut steps: Vec<PlanStep> = Vec::new();
    let mut prose: Option<String> = None;
    let mut in_fence = false;
    for raw in markdown.lines() {
        let line = raw.trim();
        if line.starts_with("```") || line.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence || line.is_empty() {
            continue;
        }
        if line.starts_with('#') {
            let text = line.trim_start_matches('#').trim();
            if text.is_empty() {
                continue;
            }
            if title.is_none() {
                title = Some(text.to_string());
            } else {
                steps.push(PlanStep::pending(text));
            }
            continue;
        }
        let (checked, rest) = if let Some(rest) = line.strip_prefix("- [ ] ") {
            (None, Some(rest))
        } else if let Some(rest) = line
            .strip_prefix("- [x] ")
            .or_else(|| line.strip_prefix("- [X] "))
        {
            (Some(PlanStepStatus::Done), Some(rest))
        } else if let Some(rest) = line
            .strip_prefix("- ")
            .or_else(|| line.strip_prefix("* "))
            .or_else(|| line.strip_prefix("+ "))
        {
            (None, Some(rest))
        } else {
            (None, None)
        };
        if let Some(rest) = rest {
            let text = rest.trim();
            if !text.is_empty() {
                steps.push(PlanStep::new(text, checked.unwrap_or_default()));
            }
            continue;
        }
        // A numbered list is a plan step too.
        if let Some((marker, rest)) = line.split_once(". ") {
            if !marker.is_empty() && marker.chars().all(|character| character.is_ascii_digit()) {
                let text = rest.trim();
                if !text.is_empty() {
                    steps.push(PlanStep::pending(text));
                }
                continue;
            }
        }
        if prose.is_none() {
            prose = Some(line.to_string());
        }
    }
    if steps.is_empty() {
        if let Some(prose) = prose {
            steps.push(PlanStep::pending(prose));
        }
    }
    (title, steps)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(id: &str, name: &str, arguments: &str) -> ToolCall {
        ToolCall {
            id: id.to_string(),
            name: name.to_string(),
            arguments: arguments.to_string(),
            status: goble_core::harness::ToolCallStatus::Finished,
            result: None,
            diff: None,
            auto_approved_sensitive: false,
        }
    }

    #[test]
    fn update_plan_parses_the_title_and_three_state_steps() {
        let plan = ChatPlan::from_tool_call(&call(
            "p1",
            "update_plan",
            r#"{"explanation":"Ship the artifact","plan":[{"step":"Parse the call","status":"completed"},{"step":"Render the card","status":"in_progress"},{"step":"Add tests","status":"pending"}]}"#,
        ))
        .expect("a plan");
        assert_eq!(plan.title, "Ship the artifact");
        assert_eq!(plan.total(), 3);
        assert_eq!(plan.done_count(), 1);
        assert_eq!(plan.active_count(), 1);
        assert_eq!(plan.status(), PlanStepStatus::InProgress);
        assert_eq!(plan.steps[2].status, PlanStepStatus::Pending);
        assert_eq!(plan.steps[1].status.label(), "In progress");
    }

    #[test]
    fn todo_write_uses_the_content_field_and_completed_status() {
        let plan = ChatPlan::from_tool_call(&call(
            "p2",
            "todo_write",
            r#"{"todos":[{"content":"Read the repo","status":"completed"},{"content":"Write code","status":"in_progress"}]}"#,
        ))
        .expect("a plan");
        assert_eq!(plan.title, "Plan");
        assert_eq!(plan.steps[0].content, "Read the repo");
        assert_eq!(plan.steps[0].status, PlanStepStatus::Done);
        assert_eq!(plan.steps[1].status, PlanStepStatus::InProgress);
    }

    #[test]
    fn exit_plan_mode_parses_a_markdown_plan_document() {
        let plan = ChatPlan::from_tool_call(&call(
            "p3",
            "exit_plan_mode",
            r##"{"plan":"# Ship the plan artifact\n\n- [x] Parse the call\n- [ ] Render the card\n- [ ] Add tests\n"}"##,
        ))
        .expect("a plan");
        assert_eq!(plan.title, "Ship the plan artifact");
        assert_eq!(plan.done_count(), 1);
        assert_eq!(plan.total(), 3);
    }

    #[test]
    fn the_newest_plan_call_wins_and_other_tools_are_ignored() {
        let calls = vec![
            call(
                "p1",
                "update_plan",
                r#"{"plan":[{"step":"one","status":"pending"}]}"#,
            ),
            call("read", "read_file", r#"{"path":"src/lib.rs"}"#),
            call(
                "p2",
                "update_plan",
                r#"{"plan":[{"step":"one","status":"completed"}]}"#,
            ),
        ];
        let plan = ChatPlan::from_tool_calls(&calls).expect("a plan");
        assert_eq!(plan.key, "p2");
        assert_eq!(plan.done_count(), 1);
        assert!(ChatPlan::from_tool_calls(&calls[1..2]).is_none());
    }

    /// A plan run is the same list rewritten in place: the first call starts
    /// it, the next marks the current step active, and the last settles every
    /// step done. The card reads each rewrite as live progress.
    #[test]
    fn a_plan_run_transitions_pending_active_done() {
        let steps = |statuses: &[&str]| {
            let items: Vec<String> = statuses
                .iter()
                .zip(["Record", "Render", "Test"])
                .map(|(status, step)| format!(r#"{{"step":"{step}","status":"{status}"}}"#))
                .collect();
            call(
                "p-run",
                "update_plan",
                &format!(r#"{{"plan":[{}]}}"#, items.join(",")),
            )
        };
        let plan = ChatPlan::from_tool_call(&steps(&["pending", "pending", "pending"]))
            .expect("the starting plan");
        assert_eq!(plan.active_count(), 0);
        assert_eq!(plan.progress(), "0/3 · Pending");

        let plan = ChatPlan::from_tool_call(&steps(&["in_progress", "pending", "pending"]))
            .expect("the active plan");
        assert_eq!(plan.active_count(), 1);
        assert_eq!(plan.progress(), "0/3 · In progress");

        let plan = ChatPlan::from_tool_call(&steps(&["completed", "in_progress", "pending"]))
            .expect("the advancing plan");
        assert_eq!(plan.done_count(), 1);
        assert_eq!(plan.progress(), "1/3 · In progress");

        let plan = ChatPlan::from_tool_call(&steps(&["completed", "completed", "completed"]))
            .expect("the finished plan");
        assert_eq!(plan.progress(), "3/3 · Done");
        assert!(plan.steps.iter().all(|step| step.status.is_done()));
    }

    #[test]
    fn a_namespaced_plan_tool_is_still_a_plan() {
        assert!(ChatPlan::is_plan_tool("mcp__plan__update_plan"));
        assert!(ChatPlan::is_plan_tool("Todo-Write"));
        assert!(!ChatPlan::is_plan_tool("read_file"));
    }

    #[test]
    fn a_malformed_or_empty_plan_yields_no_card() {
        assert!(ChatPlan::from_tool_call(&call("p", "update_plan", "not json")).is_none());
        assert!(ChatPlan::from_tool_call(&call("p", "update_plan", r#"{"plan":[]}"#)).is_none());
        assert!(
            ChatPlan::from_tool_call(&call("p", "read_file", r#"{"plan":[{"step":"x"}]}"#))
                .is_none()
        );
    }

    #[test]
    fn the_artifact_path_is_stable_and_prefixed() {
        let plan = ChatPlan::from_tool_call(&call(
            "call-9",
            "update_plan",
            r#"{"plan":[{"step":"x","status":"pending"}]}"#,
        ))
        .expect("a plan");
        assert_eq!(plan.artifact_path(), "plan:call-9");
        assert_eq!(plan.progress(), "0/1 · Pending");
    }
}
