use std::hash::{Hash, Hasher};

use super::*;

/// How long ago an RFC3339 timestamp was, when it parses. A row that cannot
/// read its start states no elapsed time rather than guessing one.
pub(crate) fn elapsed_since(started_at: &str) -> Option<std::time::Duration> {
    let ts = DateTime::parse_from_rfc3339(started_at).ok()?;
    let secs = Utc::now()
        .signed_duration_since(ts.with_timezone(&Utc))
        .num_seconds()
        .max(0);
    Some(std::time::Duration::from_secs(secs as u64))
}

/// How long a finished span took, from its two RFC3339 timestamps. A span
/// whose stamps cannot be read, or that ends before it starts, states no
/// duration rather than guessing one.
pub(crate) fn elapsed_between(started_at: &str, finished_at: &str) -> Option<std::time::Duration> {
    let start = DateTime::parse_from_rfc3339(started_at).ok()?;
    let end = DateTime::parse_from_rfc3339(finished_at).ok()?;
    let secs = end.signed_duration_since(start).num_seconds();
    (secs >= 0).then(|| std::time::Duration::from_secs(secs as u64))
}

/// Format an RFC3339 timestamp as a short relative "time ago" label (e.g.
/// "40 min ago"). Falls back to the raw string when it cannot be parsed.
pub(crate) fn time_ago(updated_at: &str) -> String {
    match DateTime::parse_from_rfc3339(updated_at) {
        Ok(ts) => {
            let now = Utc::now();
            let dur = now.signed_duration_since(ts.with_timezone(&Utc));
            let secs = dur.num_seconds().max(0);
            if secs < 60 {
                "just now".to_string()
            } else if secs < 3600 {
                format!("{} min ago", secs / 60)
            } else if secs < 86400 {
                format!("{}h ago", secs / 3600)
            } else if secs < 172800 {
                "Yesterday".to_string()
            } else {
                format!("{} days ago", secs / 86400)
            }
        }
        Err(_) => updated_at.to_string(),
    }
}

/// Short human label for a workflow [`Trigger`], e.g. `cron 0 12 * * *`.
pub(crate) fn trigger_label(trigger: &Trigger) -> String {
    match trigger {
        Trigger::Manual => "manual".to_string(),
        Trigger::Cron { expression } => format!("cron {expression}"),
        Trigger::Http { path } => format!("http {path}"),
        Trigger::Heartbeat { interval_seconds } => format!("heartbeat {interval_seconds}s"),
    }
}

/// The output a stored `role="tool"` row carries. The harness writes a tool
/// result as `"<call_id>\n<output>"`, so the first line names the call the body
/// belongs to and everything after it is the output.
pub(crate) fn tool_result_body(content: &str) -> String {
    content
        .split_once('\n')
        .map_or("", |(_call, body)| body)
        .trim_end()
        .to_string()
}

/// The live turn-status footer's state for one pane, read from the pane's own
/// runtime plus the workspace's running executions and the pane's own live
/// sub-agent children (C1's live data).
///
/// The busy activity is resolved from what is genuinely under way: a pending
/// approval, a pending question, an in-flight tool call — the row its own family
/// gives it, or the child it is waiting on when the call spawned one — or, with
/// none of those, the model's phase, read from the reasoning rows this turn has
/// produced: none yet means the model has not started streaming, an open newest
/// row means it is still reasoning, a closed one means it is writing. `elapsed`
/// is the age of the observed turn start; a turn whose start was not observed
/// reports `None` rather than an invented time. The busy count is the same work
/// the topbar and the pane header count: the pane's non-hidden tool calls, its
/// running sub-agent children and the workspace's executions, with a spawn call
/// folded into the child it is awaiting.
pub(crate) fn pane_turn_status(
    rt: Option<&PaneRuntime>,
    executions: usize,
    sub_agents: usize,
) -> TurnStatus {
    let Some(rt) = rt else {
        // A pane with no runtime yet has no turn of its own; the workspace's
        // running executions are still in flight.
        return still_running_status(0, executions, sub_agents);
    };
    // A hidden lookup is still running, but it is not work the user sees:
    // counting it would name a tool the transcript does not draw. A plan call
    // is the same: its card is the surface, so the plane's phase stays
    // `Thinking` / `Responding` while the plan is recorded instead of flashing
    // an `Update plan` tool action.
    let is_work = |call: &&goble_ui::elements::chat_content::ToolCall| {
        !is_hidden_tool(&call.name)
            && !goble_ui::elements::chat_content::ChatPlan::is_plan_tool(&call.name)
    };
    let in_flight = rt.in_flight_tools.values().filter(is_work).count();
    // A spawn call and the child it awaits are one unit of work: while the
    // child is running it is the child that is counted, not the call as well.
    let doubled = rt
        .in_flight_tools
        .values()
        .filter(is_work)
        .filter(|call| {
            rt.sub_agents
                .values()
                .any(|record| record.row.is_running() && record.parent_call_id == call.id)
        })
        .count();
    if rt.busy {
        let activity = if rt.pending_command.is_some() {
            TurnActivity::WaitingOnApproval
        } else if rt.pending_ask.is_some() {
            TurnActivity::WaitingOnQuestion
        } else if let Some(call) = rt
            .in_flight_tools
            .values()
            .filter(is_work)
            .min_by(|a, b| a.id.cmp(&b.id))
        {
            // A spawn is awaited: while its call is in flight the turn is doing
            // nothing but waiting on the child, so the child is what it names.
            if tool_kind_for(&call.name) == ToolKind::SubAgent {
                let record = rt
                    .sub_agents
                    .values()
                    .find(|record| record.parent_call_id == call.id);
                TurnActivity::WaitingOnSubAgent {
                    description: record.map(|record| record.row.description.clone()),
                    activity: record
                        .and_then(|record| record.row.activity_segment().map(str::to_string)),
                }
            } else {
                TurnActivity::Tool {
                    name: call.name.clone(),
                    arguments: call.arguments.clone(),
                }
            }
        } else if rt.reasoning.is_empty() {
            TurnActivity::WaitingForResponse
        } else if rt.reasoning.last().map(|row| !row.done).unwrap_or(false) {
            TurnActivity::Thinking
        } else {
            TurnActivity::Responding
        };
        return TurnStatus::Busy {
            activity,
            elapsed: rt.turn_started_at.map(|started| started.elapsed()),
            work_count: (in_flight + executions + sub_agents).saturating_sub(doubled),
        };
    }

    still_running_status(in_flight.saturating_sub(doubled), executions, sub_agents)
}

/// The idle-with-work state: one entry per kind that is really running, in the
/// order Command, Execution, SubAgent, or [`TurnStatus::Idle`] (zero height)
/// when nothing is.
pub(crate) fn still_running_status(
    in_flight: usize,
    executions: usize,
    sub_agents: usize,
) -> TurnStatus {
    let mut kinds = Vec::new();
    if in_flight > 0 {
        kinds.push(WorkKindCount {
            kind: WorkKind::Command,
            count: in_flight,
        });
    }
    if executions > 0 {
        kinds.push(WorkKindCount {
            kind: WorkKind::Execution,
            count: executions,
        });
    }
    if sub_agents > 0 {
        kinds.push(WorkKindCount {
            kind: WorkKind::SubAgent,
            count: sub_agents,
        });
    }
    if kinds.is_empty() {
        TurnStatus::Idle
    } else {
        TurnStatus::StillRunning { kinds }
    }
}

/// The call id a `role="tool"` row belongs to: the harness writes the result
/// row as `"<call_id>\n<output>"`, so the first line names the call. It is what
/// lets the row be folded into the call it belongs to instead of drawn as a
/// segment of its own.
pub(crate) fn tool_result_call_id(content: &str) -> &str {
    content.split('\n').next().unwrap_or("").trim()
}

/// One store row plus the message it parsed into. Remembered per row id so a
/// refresh can tell an unchanged row from an edited one.
#[derive(Clone, Debug)]
pub(crate) struct CachedMessage {
    role: String,
    content: String,
    tool_calls: Option<String>,
    created_at: String,
    revision: u64,
    message: Rc<ChatMessage>,
}

impl CachedMessage {
    fn parse(row: &goble_desktop_service::ChatMessage) -> Self {
        let revision = chat_row_revision(row);
        let message = parse_chat_row(row);
        Self {
            role: row.role.clone(),
            content: row.content.clone(),
            tool_calls: row.tool_calls.clone(),
            created_at: row.created_at.clone(),
            revision,
            message: Rc::new(message),
        }
    }

    /// Whether `row` still carries the fields this entry was parsed from. An
    /// edit to any of them (a streaming delta appends to `content`) invalidates
    /// the entry so the message is re-parsed.
    pub(crate) fn matches(&self, row: &goble_desktop_service::ChatMessage) -> bool {
        self.role == row.role
            && self.content == row.content
            && self.tool_calls == row.tool_calls
            && self.created_at == row.created_at
    }
}

/// One resolved output group before it is cached: the row indices that produce
/// it, in store order. Consecutive tool-only assistant steps and the tool
/// result rows folded into their calls belong to the same group, so an edit to
/// one row rebuilds only that reply group and every other group is reused.
struct RowGroup {
    rows: Vec<usize>,
}

impl RowGroup {
    fn signature(
        &self,
        rows: &[goble_desktop_service::ChatMessage],
        parsed: &[Option<Rc<CachedMessage>>],
    ) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        for &index in &self.rows {
            let revision = parsed[index]
                .as_ref()
                .map(|cached| cached.revision)
                .unwrap_or_else(|| chat_row_revision(&rows[index]));
            revision.hash(&mut hasher);
        }
        hasher.finish()
    }
}

/// Parse-once-per-change cache for one pane's transcript.
///
/// Each store row is parsed into a [`ChatMessage`] once and remembered under its
/// row id together with the row fields it was parsed from. A refresh re-parses
/// only the rows whose content (or role / tool calls / timestamp) changed and
/// reuses every other message, so a frame that carries no new delta does no
/// parsing at all. Entries for rows that disappeared are dropped.
///
/// The resolved output is cached by row group as well: an unchanged transcript
/// reuses every group's merged/projected/summarised messages without re-running
/// [`merge_tool_chains`], [`hide_internal_tools`], [`promote_answered_questions`]
/// or `summarize_tool_calls`, and a streaming delta rebuilds only the reply
/// group whose row changed.
#[derive(Clone, Debug, Default)]
pub struct MessageParseCache {
    entries: HashMap<String, Rc<CachedMessage>>,
    groups: HashMap<u64, Vec<ChatMessage>>,
    parses: u64,
    rebuilds: u64,
    reuses: u64,
}

impl MessageParseCache {
    /// Build the transcript for `rows` (in store order), re-parsing only the
    /// rows whose content changed since the previous call.
    ///
    /// A `role="tool"` row whose call a preceding row already carries is folded
    /// into that call rather than becoming a message of its own: the call's
    /// output is that row's body, and the agent's reply is where it is read. So
    /// an agent's call is one continuous row in its reply and never a terminal
    /// block — a block belongs to a command the user ran, which the pane builds.
    pub fn resolve(&mut self, rows: &[goble_desktop_service::ChatMessage]) -> Vec<ChatMessage> {
        let previous_entries = std::mem::take(&mut self.entries);
        let previous_groups = std::mem::take(&mut self.groups);
        let mut entries: HashMap<String, Rc<CachedMessage>> = HashMap::with_capacity(rows.len());
        let mut parsed: Vec<Option<Rc<CachedMessage>>> = vec![None; rows.len()];
        let mut groups: Vec<RowGroup> = Vec::new();
        // The group each persisted call was drawn in, by call id: a following
        // result row folds into that group's call instead of becoming a row.
        let mut call_sites: HashMap<String, usize> = HashMap::new();
        // The last raw message's group and whether it is an assistant message
        // with calls, which is what a tool-only assistant step merges into.
        let mut last_message: Option<(usize, bool)> = None;

        for (index, row) in rows.iter().enumerate() {
            // The hidden system context a Side Question is given at its start
            // is request material, not a turn either side took: it must never
            // be drawn as prose in the side transcript.
            if row.role == "context" {
                continue;
            }
            if row.role == "tool" {
                let call_id = tool_result_call_id(&row.content);
                if let Some(&group_index) = call_sites.get(call_id) {
                    groups[group_index].rows.push(index);
                    continue;
                }
            }
            let cached = match previous_entries.get(&row.id) {
                Some(cached) if cached.matches(row) => Rc::clone(cached),
                _ => {
                    self.parses += 1;
                    Rc::new(CachedMessage::parse(row))
                }
            };
            entries.insert(row.id.clone(), Rc::clone(&cached));
            let message = &cached.message;
            let tool_only = message.role == ChatRole::Assistant
                && !message.tool_calls.is_empty()
                && message.fragments.is_empty();
            let merge_into = if tool_only {
                last_message.and_then(|(group_index, assistant_has_calls)| {
                    assistant_has_calls.then_some(group_index)
                })
            } else {
                None
            };
            let group_index = match merge_into {
                Some(group_index) => {
                    groups[group_index].rows.push(index);
                    group_index
                }
                None => {
                    let group_index = groups.len();
                    groups.push(RowGroup { rows: vec![index] });
                    group_index
                }
            };
            for call in &message.tool_calls {
                call_sites.insert(call.id.clone(), group_index);
            }
            last_message = Some((
                group_index,
                message.role == ChatRole::Assistant && !message.tool_calls.is_empty(),
            ));
            parsed[index] = Some(Rc::clone(&cached));
        }

        let mut resolved_groups: HashMap<u64, Vec<ChatMessage>> =
            HashMap::with_capacity(groups.len());
        let mut messages: Vec<ChatMessage> = Vec::with_capacity(rows.len());
        for group in &groups {
            let signature = group.signature(rows, &parsed);
            let resolved = match previous_groups.get(&signature) {
                Some(cached) => {
                    self.reuses += 1;
                    cached.clone()
                }
                None => {
                    self.rebuilds += 1;
                    build_group(rows, &parsed, &group.rows)
                }
            };
            resolved_groups.insert(signature, resolved.clone());
            messages.extend(resolved);
        }
        self.entries = entries;
        self.groups = resolved_groups;
        messages
    }

    /// How many rows this cache has parsed. Test observability for the
    /// parse-once-per-change contract; not read by the app.
    pub fn parse_count(&self) -> u64 {
        self.parses
    }

    /// How many reply groups were rebuilt (merged/projected/summarised).
    /// Unchanged groups are reused instead.
    pub fn rebuild_count(&self) -> u64 {
        self.rebuilds
    }

    /// How many reply groups reused a cached resolved output.
    pub fn reuse_count(&self) -> u64 {
        self.reuses
    }
}

/// Resolve one row group exactly as the full transcript would, parsing nothing
/// (the rows were already parsed into `parsed`), and reusing unchanged groups
/// elsewhere.
fn build_group(
    rows: &[goble_desktop_service::ChatMessage],
    parsed: &[Option<Rc<CachedMessage>>],
    indices: &[usize],
) -> Vec<ChatMessage> {
    let mut messages: Vec<ChatMessage> = Vec::new();
    // Where each persisted call was drawn, by call id: the index of the
    // message carrying it and of the call inside that message.
    let mut call_sites: HashMap<String, (usize, usize)> = HashMap::new();
    for &index in indices {
        let row = &rows[index];
        if row.role == "context" {
            continue;
        }
        let call_id = (row.role == "tool").then(|| tool_result_call_id(&row.content));
        if let Some((message_index, call_index)) =
            call_id.and_then(|id| call_sites.get(id).copied())
        {
            let call = &mut messages[message_index].tool_calls[call_index];
            let body = tool_result_body(&row.content);
            if !body.is_empty() && call.result.as_deref().unwrap_or("").is_empty() {
                call.result = Some(body);
            }
            // A result row is the last thing the harness wrote for that
            // call, so it is the run's observed end until a later step
            // says otherwise.
            messages[message_index].work_finished_at = Some(row.created_at.clone());
            continue;
        }
        let cached = parsed[index]
            .as_ref()
            .expect("a row in a group was parsed before the group was built");
        let message = (*cached.message).clone();
        for (call_index, call) in message.tool_calls.iter().enumerate() {
            call_sites.insert(call.id.clone(), (messages.len(), call_index));
        }
        messages.push(message);
    }
    let mut messages = promote_answered_questions(hide_internal_tools(merge_tool_chains(messages)));
    // The run's summary is a stored part of the turn, not a rendering
    // choice: both interface layouts get it here, and the Knowledge Work
    // view only decides whether to draw it.
    for message in &mut messages {
        if message.tool_calls.is_empty() {
            continue;
        }
        if message.work_started_at.is_none() {
            message.work_started_at = message.timestamp.clone();
        }
        if message.work_finished_at.is_none() {
            message.work_finished_at = message.timestamp.clone();
        }
        message.work_summary = Some(goble_ui::elements::chat_content::summarize_tool_calls(
            &message.tool_calls,
        ));
    }
    messages
}

/// Collapse the agent's tool-only steps into the reply they belong to.
///
/// The harness writes one assistant row per execution step: a preamble with
/// calls, then a tool-only row per following step, then the final answer. Drawn
/// one bubble at a time, a chain of ten calls becomes ten separate blocks with
/// no shared run and an empty bubble between each pair. Grok-build keeps the
/// whole chain in the reply it advances, so the steps merge into the first
/// assistant message that carries calls: its prose leads, then every call of
/// the chain, and the run grouping sees the chain as one sequence. A step that
/// carries prose of its own starts a new reply, which is where grok-build's
/// agent message also ends the run.
fn merge_tool_chains(messages: Vec<ChatMessage>) -> Vec<ChatMessage> {
    let mut merged: Vec<ChatMessage> = Vec::with_capacity(messages.len());
    for message in messages {
        let tool_only = message.role == ChatRole::Assistant
            && !message.tool_calls.is_empty()
            && message.fragments.is_empty();
        if tool_only {
            let started = message.work_started_at.clone();
            let finished = message
                .work_finished_at
                .clone()
                .or_else(|| message.timestamp.clone());
            if let Some(previous) = merged.last_mut() {
                if previous.role == ChatRole::Assistant && !previous.tool_calls.is_empty() {
                    previous.tool_calls.extend(message.tool_calls);
                    if previous.work_started_at.is_none() {
                        previous.work_started_at = started;
                    }
                    if finished.is_some() {
                        previous.work_finished_at = finished;
                    }
                    restamp_live_calls(previous);
                    continue;
                }
            }
        }
        merged.push(message);
    }
    merged
}

/// Drop the harness's internal lookups (`search_store`, `credentials`,
/// `user_guide`) from a built transcript. Their results were already folded
/// into the call they answer, so removing the call takes the whole row with it;
/// an assistant step that carried nothing but hidden calls is not a bubble.
fn hide_internal_tools(messages: Vec<ChatMessage>) -> Vec<ChatMessage> {
    messages
        .into_iter()
        .filter_map(|mut message| {
            message
                .tool_calls
                .retain(|call| !is_hidden_tool(&call.name));
            let empty = message.role == ChatRole::Assistant
                && message.fragments.is_empty()
                && message.tool_calls.is_empty();
            (!empty).then_some(message)
        })
        .collect()
}

/// Rebuild an answered `ask_user` call as the transcript's questions card.
///
/// The question is a card while it waits and stays a card once it is answered:
/// the answer is the `ask_user` call's result, so the app reads it back out of
/// the stored row and hands the card the chosen label(s) or the user's own
/// text. The call itself is removed from the tool rows, or the same prompt
/// would still be drawn as a tool row beside the card. A call with no recorded
/// answer stays a row: only an answer the store actually carries is promoted.
fn promote_answered_questions(messages: Vec<ChatMessage>) -> Vec<ChatMessage> {
    messages
        .into_iter()
        .filter_map(|mut message| {
            let mut cards = Vec::new();
            message.tool_calls.retain(|call| {
                if call.name != "ask_user" {
                    return true;
                }
                let Some(result) = call
                    .result
                    .as_deref()
                    .map(str::trim)
                    .filter(|result| !result.is_empty())
                else {
                    return true;
                };
                match goble_ui::elements::chat_content::QuestionsCard::from_answered_ask(
                    format!("ask-user:{}", call.id),
                    &call.arguments,
                    result,
                ) {
                    Some(card) => {
                        cards.push(card);
                        false
                    }
                    None => true,
                }
            });
            for card in cards {
                message.fragments.push(ChatFragment::questions(card));
            }
            let empty = message.role == ChatRole::Assistant
                && message.fragments.is_empty()
                && message.tool_calls.is_empty();
            (!empty).then_some(message)
        })
        .collect()
}

/// Whether this message is the synthetic reasoning block [`overlay_reasoning`]
/// inserts, rather than a row the store wrote.
pub(crate) fn is_reasoning_overlay(message: &ChatMessage) -> bool {
    message.role == ChatRole::Assistant
        && message.tool_calls.is_empty()
        && !message.fragments.is_empty()
        && message.fragments.iter().all(|fragment| {
            matches!(
                fragment.kind,
                goble_ui::elements::chat_content::ChatFragmentKind::Reasoning { .. }
            )
        })
}

/// Convert a live `chat:tool` event into the renderable [`ToolCall`] the
/// transcript overlay uses.
pub(crate) fn tool_call_from_event(call: &goble_desktop_service::ToolCallEvent) -> ToolCall {
    ToolCall {
        id: call.id.clone(),
        name: call.name.clone(),
        arguments: serde_json::to_string(&call.arguments).unwrap_or_default(),
        status: call.status,
        result: call.result.clone(),
        // The live event carries no diff; the persisted record the next
        // `chat:updated` re-reads does, and the row draws it from there.
        diff: None,
        auto_approved_sensitive: call.auto_approved_sensitive,
    }
}

/// Overlay a pane's in-flight calls on the transcript built from persisted
/// rows: a call already present is updated to its live record, and a call not
/// yet persisted is attached to the trailing assistant message (or a fresh one)
/// so it renders while it runs. Only running calls are held, so a persisted
/// terminal state is never overwritten.
///
/// A live record that carries no result yet keeps the one the transcript
/// already had, so the output folded in from a persisted result row is not lost
/// for the rest of the call's run.
pub(crate) fn overlay_in_flight(
    messages: &mut Vec<ChatMessage>,
    in_flight: &HashMap<String, ToolCall>,
) {
    if in_flight.is_empty() {
        return;
    }
    // Rows whose calls changed: their plan projection and row-cache revision
    // are restamped once, after every call has been applied.
    let mut touched: Vec<usize> = Vec::new();
    for call in in_flight.values() {
        // The harness's own lookups are not drawn (see `hide_internal_tools`),
        // so an in-flight one must not flash into the reply either.
        if is_hidden_tool(&call.name) {
            continue;
        }
        let mut found = false;
        for (index, message) in messages.iter_mut().enumerate() {
            if let Some(existing) = message.tool_calls.iter_mut().find(|c| c.id == call.id) {
                let carried = call
                    .result
                    .is_none()
                    .then(|| existing.result.clone())
                    .flatten();
                *existing = call.clone();
                if existing.result.is_none() {
                    existing.result = carried;
                }
                stamp_live_work_start(message);
                touched.push(index);
                found = true;
                break;
            }
        }
        if found {
            continue;
        }
        // The synthetic reasoning block is not a reply, and a previous turn's
        // assistant row above the newest user prompt must never host the new
        // turn's call. Attach only to an assistant row after the newest user
        // prompt (or a fresh row appended after that prompt), otherwise the
        // call would be drawn inside the thinking block or above the prompt.
        let turn_start = messages
            .iter()
            .rposition(|message| message.role == ChatRole::User)
            .map(|index| index + 1)
            .unwrap_or(0);
        let target = messages
            .iter()
            .enumerate()
            .skip(turn_start)
            .rev()
            .find(|(_, m)| m.role == ChatRole::Assistant && !is_reasoning_overlay(m))
            .map(|(index, _)| index);
        match target {
            Some(index) => {
                messages[index].tool_calls.push(call.clone());
                stamp_live_work_start(&mut messages[index]);
                touched.push(index);
            }
            None => {
                let mut message = ChatMessage::new(ChatRole::Assistant, Vec::new());
                message.tool_calls.push(call.clone());
                stamp_live_work_start(&mut message);
                let index = live_assistant_insert_index(messages);
                messages.insert(index, message);
                touched.push(index);
            }
        }
    }
    touched.sort_unstable();
    touched.dedup();
    for index in touched {
        if let Some(message) = messages.get_mut(index) {
            restamp_live_calls(message);
        }
    }
}

/// Where a fresh live assistant row belongs: immediately after the newest user
/// prompt (and any live reasoning block already anchored there), never above
/// that prompt or beside the previous turn's assistant row.
fn live_assistant_insert_index(messages: &[ChatMessage]) -> usize {
    let Some(prompt) = messages
        .iter()
        .rposition(|message| message.role == ChatRole::User)
    else {
        return messages.len();
    };
    let mut index = prompt + 1;
    while index < messages.len() && is_reasoning_overlay(&messages[index]) {
        index += 1;
    }
    index
}

/// Overlay a call's terminal transition on the transcript built from persisted
/// rows. A plan or tool that finished in the same frame it started (or whose
/// store re-read has not landed yet) must still show its final status, result
/// and arguments — and a plan rewrite must reach the card immediately instead
/// of staying on the previous running snapshot.
pub(crate) fn overlay_terminal_call(messages: &mut Vec<ChatMessage>, call: &ToolCall) {
    if is_hidden_tool(&call.name) {
        return;
    }
    let mut touched = None;
    for (index, message) in messages.iter_mut().enumerate() {
        if let Some(existing) = message.tool_calls.iter_mut().find(|c| c.id == call.id) {
            let diff = call.diff.clone().or_else(|| existing.diff.clone());
            let mut updated = existing.clone();
            if !call.name.trim().is_empty() {
                updated.name = call.name.clone();
            }
            if !call.arguments.trim().is_empty() && call.arguments != "null" {
                updated.arguments = call.arguments.clone();
            }
            updated.status = call.status;
            if call.result.is_some() {
                updated.result = call.result.clone();
            }
            updated.diff = diff;
            *existing = updated;
            touched = Some(index);
            break;
        }
    }
    let Some(index) = touched else {
        return;
    };
    if let Some(message) = messages.get_mut(index) {
        if message.work_started_at.is_none() {
            message.work_started_at = Some(Utc::now().to_rfc3339());
        }
        restamp_live_calls(message);
    }
}

/// Stamp a live turn's observed start on the message the overlay is building.
/// The persisted row carries the store's `created_at`; before that row lands the
/// app still knows when it first saw the call running, so the compact work
/// header can state a real `Working for …` instead of an unclocked `Working…`.
/// Only the first stamp wins: every later overlay frame leaves it alone.
fn stamp_live_work_start(message: &mut ChatMessage) {
    if message.work_started_at.is_none() {
        message.work_started_at = Some(Utc::now().to_rfc3339());
    }
}

/// A live overlay mutates a parsed message's calls in place, so a row cache
/// keyed only by the parsed revision would keep drawing the old call (or miss a
/// call that just started). Re-derive the plan and stamp a revision from the
/// calls' own content: the same calls hash to the same revision (no rebuild on
/// an unchanged frame), and a new status/argument/result changes it (the next
/// frame draws the update immediately).
fn restamp_live_calls(message: &mut ChatMessage) {
    message.refresh_plan();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    use std::hash::{Hash, Hasher};
    message.role.hash(&mut hasher);
    message.id.hash(&mut hasher);
    message.timestamp.hash(&mut hasher);
    for call in &message.tool_calls {
        call.id.hash(&mut hasher);
        call.name.hash(&mut hasher);
        call.arguments.hash(&mut hasher);
        (call.status as u8).hash(&mut hasher);
        call.result.hash(&mut hasher);
        call.diff.hash(&mut hasher);
    }
    message.revision = hasher.finish();
}

/// Overlay the pane's accumulated reasoning steps on the transcript as their
/// own block at the start of the turn.
///
/// The harness plans first and executes after, so the block sits directly after
/// the newest user message instead of riding the trailing assistant message:
/// there it would migrate down the transcript on every execution step and end
/// up under the tools it drove. The synthetic block is replaced on every call,
/// so a live delta or a refresh never duplicates it.
///
/// The block belongs to the current turn opened by the newest user prompt,
/// never to the previous turn's assistant row or above that prompt. When a new
/// turn starts, [`PaneRuntime::apply_reasoning`] replaces these rows and
/// [`crate::state::UiState::begin_turn`] clears them, so the anchor is always
/// the newest prompt.
///
/// Only the rows of the conversation on screen are drawn: a pane holds its own
/// conversation and the children it spawned, and a child's thinking is that
/// child's record, never a block in the parent's transcript. A row with no text
/// yet is a step that has not said anything — a `started` before its first
/// delta, or a planning step whose reply was all tool calls — so it draws no
/// block either, instead of an empty `Thought` under the user's message.
pub(crate) fn overlay_reasoning(
    messages: &mut Vec<ChatMessage>,
    conversation_id: &str,
    reasoning: &[ReasoningRow],
) {
    messages.retain(|message| !is_reasoning_overlay(message));
    let rows: Vec<&ReasoningRow> = reasoning
        .iter()
        .filter(|row| row.chat_id == conversation_id)
        .filter(|row| !row.text.trim().is_empty())
        .collect();
    if rows.is_empty() {
        return;
    }
    let fragments: Vec<ChatFragment> = rows
        .into_iter()
        .map(|row| {
            ChatFragment::reasoning(
                reasoning_row_key(&row.chat_id, row.step),
                row.mode.clone(),
                row.text.clone(),
                row.done,
            )
        })
        .collect();
    let index = reasoning_anchor(messages);
    messages.insert(index, ChatMessage::new(ChatRole::Assistant, fragments));
}

/// The index after the newest user prompt: the current turn's reasoning block
/// always lands below the newest prompt, never on the previous turn's row or
/// above a later user message.
fn reasoning_anchor(messages: &[ChatMessage]) -> usize {
    messages
        .iter()
        .rposition(|message| message.role == ChatRole::User)
        .map(|index| index + 1)
        .unwrap_or(0)
}

/// The app-owned expand-state key for one reasoning step. It is stable while
/// the step's text streams, so a row the user opened stays open.
pub(crate) fn reasoning_row_key(chat_id: &str, step: usize) -> String {
    format!("{chat_id}:{step}")
}

/// Parse one stored row into a [`ChatMessage`]: Markdown, with tool-call
/// metadata attached.
///
/// A `role="tool"` row reaches here only when no preceding row carries the call
/// it belongs to — a transcript whose assistant row was dropped, or one written
/// by a build that stored results without their call. Its body is then the
/// agent's own output, so it is drawn as the agent's prose surface and never as
/// a terminal block: a block is what a command the user ran is drawn as.
/// A cheap revision for one parsed row: every field the renderer reads is
/// hashed once, when the row is parsed. The transcript's row cache compares it
/// across frames, so a streaming delta invalidates exactly one message row.
pub(crate) fn chat_row_revision(row: &goble_desktop_service::ChatMessage) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    row.id.hash(&mut hasher);
    row.role.hash(&mut hasher);
    row.content.hash(&mut hasher);
    row.tool_calls.hash(&mut hasher);
    row.created_at.hash(&mut hasher);
    hasher.finish()
}

/// The marker `with_attachments` appends after a non-empty prompt.
const ATTACHED_FILES_HEADER: &str = "\n\nAttached files:\n";
/// The marker `with_attachments` writes when the files are the whole prompt.
const ATTACHMENT_ONLY_HEADER: &str = "The user submitted these files with no message:\n";

/// The file path named by one stored `- <path> (<kind>, <size>)` line.
fn attachment_line_path(line: &str) -> Option<String> {
    let rest = line.strip_prefix("- ")?;
    let trimmed = rest.trim_end();
    let suffix_start = trimmed.rfind(" (")?;
    if !trimmed.ends_with(')') {
        return None;
    }
    let path = &trimmed[..suffix_start];
    (!path.is_empty()).then(|| path.to_string())
}

/// Split the attachment block into any lines that stay visible, the photo
/// paths rendered as frames above the bubble, and the non-image paths rendered
/// as icon+basename tags above the bubble.
fn split_attachment_lines(block: &str) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut kept = Vec::new();
    let mut photos = Vec::new();
    let mut files = Vec::new();
    for line in block.lines() {
        if line.trim().is_empty() {
            continue;
        }
        if let Some(path) = attachment_line_path(line) {
            if goble_ui::elements::is_photo_attachment(&path) {
                photos.push(path);
            } else {
                files.push(path);
            }
            continue;
        }
        kept.push(line.to_string());
    }
    (kept, photos, files)
}

/// The attached files parsed out of a stored user message.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct ParsedUserAttachments {
    /// The remaining prose that a bubble should display.
    pub display: String,
    /// Photo paths, rendered as photo frames above the bubble.
    pub photos: Vec<String>,
    /// Non-image paths, rendered as icon+basename tags above the bubble.
    pub files: Vec<String>,
}

impl ParsedUserAttachments {
    fn empty(content: &str) -> Self {
        Self {
            display: content.to_string(),
            photos: Vec::new(),
            files: Vec::new(),
        }
    }

    fn has_attachments(&self) -> bool {
        !self.photos.is_empty() || !self.files.is_empty()
    }
}

/// Parse the `Attached files:` block `with_attachments` writes into a stored
/// user message. Photo paths become photo frames above the bubble, non-image
/// paths become icon+basename file tags above the bubble, and neither raw path
/// stays in the visible bubble text. The stored content itself is untouched, so
/// the model still receives the exact file list.
pub(crate) fn parse_user_attachments(content: &str) -> ParsedUserAttachments {
    if let Some(position) = content.rfind(ATTACHED_FILES_HEADER) {
        let body = &content[..position];
        let block = &content[position + ATTACHED_FILES_HEADER.len()..];
        let (kept, photos, files) = split_attachment_lines(block);
        if photos.is_empty() && files.is_empty() {
            return ParsedUserAttachments::empty(content);
        }
        let mut display = body.trim_end().to_string();
        if !kept.is_empty() {
            display.push_str("\n\nAttached files:\n");
            for line in kept {
                display.push_str(&line);
                display.push('\n');
            }
            display = display.trim_end().to_string();
        }
        return ParsedUserAttachments {
            display,
            photos,
            files,
        };
    }
    if let Some(rest) = content.strip_prefix(ATTACHMENT_ONLY_HEADER) {
        let (kept, photos, files) = split_attachment_lines(rest);
        if photos.is_empty() && files.is_empty() {
            return ParsedUserAttachments::empty(content);
        }
        if kept.is_empty() {
            return ParsedUserAttachments {
                display: String::new(),
                photos,
                files,
            };
        }
        let mut display = String::from(ATTACHMENT_ONLY_HEADER);
        for line in kept {
            display.push_str(&line);
            display.push('\n');
        }
        return ParsedUserAttachments {
            display: display.trim_end().to_string(),
            photos,
            files,
        };
    }
    ParsedUserAttachments::empty(content)
}

/// Compatibility wrapper for callers that only care about photo attachments.
pub(crate) fn parse_user_photo_attachments(content: &str) -> (String, Vec<String>) {
    let parsed = parse_user_attachments(content);
    (parsed.display, parsed.photos)
}

pub(crate) fn parse_chat_row(row: &goble_desktop_service::ChatMessage) -> ChatMessage {
    // A note from the harness itself — a compaction, say — is drawn as a quiet
    // line, never as prose either side wrote.
    if row.role == "notice" {
        let mut message = ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::notice(row.content.clone())],
        )
        .with_timestamp(row.created_at.clone())
        .with_identity(row.id.clone(), chat_row_revision(row));
        if let Some(tc) = row.tool_calls.as_deref() {
            message = message.with_tool_calls(ToolCall::from_llm_json(tc));
        }
        return message;
    }
    let role = match row.role.as_str() {
        "user" => ChatRole::User,
        "tool" => ChatRole::Tool,
        _ => ChatRole::Assistant,
    };
    let mut message = if role == ChatRole::Tool {
        ChatMessage::new(
            role,
            vec![ChatFragment::code_block(
                None,
                tool_result_body(&row.content),
            )],
        )
    } else if role == ChatRole::User {
        let parsed = parse_user_attachments(&row.content);
        let mut message = if parsed.display.trim().is_empty() {
            ChatMessage::new(role, Vec::new())
        } else {
            ChatMessage::from_markdown(role, parsed.display)
        };
        if !parsed.photos.is_empty() {
            message = message.with_photo_attachments(parsed.photos);
        }
        if !parsed.files.is_empty() {
            message = message.with_file_attachments(parsed.files);
        }
        message
    } else {
        ChatMessage::from_markdown(role, row.content.clone())
    };
    // The row's creation time is kept on the message: a conversation's `!`
    // commands are placed among these rows by it, so the transcript keeps the
    // order the user saw the turn happen in.
    message = message
        .with_timestamp(row.created_at.clone())
        .with_identity(row.id.clone(), chat_row_revision(row));
    if let Some(tc) = row.tool_calls.as_deref() {
        message = message.with_tool_calls(ToolCall::from_llm_json(tc));
    }
    if !message.tool_calls.is_empty() {
        message.work_started_at = Some(row.created_at.clone());
    }
    message
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A harness notice reaches the transcript as one quiet note, never as
    /// prose either side wrote and never as Markdown the user could mistake
    /// for the agent's words.
    #[test]
    fn a_notice_row_becomes_a_notice_fragment() {
        let row = goble_desktop_service::ChatMessage {
            id: "n1".to_string(),
            role: "notice".to_string(),
            content: "Context 82% full. Compacting…".to_string(),
            tool_calls: None,
            created_at: "2026-01-01T00:00:00Z".to_string(),
        };
        let message = parse_chat_row(&row);
        assert_eq!(message.role, ChatRole::Assistant);
        assert_eq!(message.fragments.len(), 1);
        assert_eq!(
            message.fragments[0].kind,
            goble_ui::elements::chat_content::ChatFragmentKind::Notice(
                "Context 82% full. Compacting…".to_string()
            )
        );
    }

    /// A stored user message with attachments splits its `Attached files:`
    /// block: image paths become transcript photo frames in order and
    /// non-image paths become file tags, while neither raw path stays in the
    /// visible prose.
    #[test]
    fn user_rows_parse_photo_attachments_out_of_the_stored_block() {
        let dir = tempfile::tempdir().expect("tempdir");
        let photo = dir.path().join("shot.png");
        std::fs::write(&photo, [0x89, b'P', b'N', b'G', 0, 1]).expect("image");
        let tall = dir.path().join("tall.webp");
        std::fs::write(&tall, [0x52, b'I', b'F', b'F', 0]).expect("image");
        let notes = dir.path().join("notes.md");
        std::fs::write(&notes, "notes\n").expect("notes");
        let content = crate::runtime::with_attachments(
            "look at these",
            &[
                photo.to_string_lossy().to_string(),
                notes.to_string_lossy().to_string(),
                tall.to_string_lossy().to_string(),
            ],
        );
        let parsed = parse_user_attachments(&content);
        assert_eq!(
            parsed.photos,
            vec![
                photo.to_string_lossy().to_string(),
                tall.to_string_lossy().to_string()
            ],
            "photo paths are kept in submission order"
        );
        assert_eq!(
            parsed.files,
            vec![notes.to_string_lossy().to_string()],
            "non-image paths are kept for the file tags, in order"
        );
        assert_eq!(parsed.display, "look at these");
        assert!(
            !parsed.display.contains("Attached files:")
                && !parsed.display.contains(&notes.to_string_lossy().to_string()),
            "no attachment path or header is duplicated in the bubble text: {}",
            parsed.display
        );
        let row = goble_desktop_service::ChatMessage {
            id: "u1".to_string(),
            role: "user".to_string(),
            content,
            tool_calls: None,
            created_at: "2026-01-01T00:00:00Z".to_string(),
        };
        let message = parse_chat_row(&row);
        assert_eq!(message.photo_attachments.len(), 2);
        assert_eq!(message.file_attachments.len(), 1);
        assert!(message.file_attachments[0].ends_with("notes.md"));
        let visible = format!("{:?}", message.fragments);
        assert!(visible.contains("look at these"), "{visible}");
        assert!(
            !visible.contains("shot.png")
                && !visible.contains("tall.webp")
                && !visible.contains(&notes.to_string_lossy().to_string()),
            "attachment paths are not duplicated into the displayed fragments: {visible}"
        );
    }

    /// An attachment-only image draft has no visible text: the stored
    /// `The user submitted these files with no message:` line goes away and
    /// only the photo paths remain for the transcript's photo frames.
    #[test]
    fn an_attachment_only_photo_row_has_no_duplicated_text() {
        let dir = tempfile::tempdir().expect("tempdir");
        let photo = dir.path().join("only.jpg");
        std::fs::write(&photo, [0xff, 0xd8, 0xff, 0xd9]).expect("image");
        let content = crate::runtime::with_attachments(
            "",
            &[photo.to_string_lossy().to_string()],
        );
        let (display, photos) = parse_user_photo_attachments(&content);
        assert_eq!(display, "", "no raw attachment header remains in the bubble");
        assert_eq!(photos, vec![photo.to_string_lossy().to_string()]);
        let row = goble_desktop_service::ChatMessage {
            id: "u2".to_string(),
            role: "user".to_string(),
            content,
            tool_calls: None,
            created_at: "2026-01-01T00:00:00Z".to_string(),
        };
        let message = parse_chat_row(&row);
        assert!(message.fragments.is_empty());
        assert_eq!(message.photo_attachments.len(), 1);
    }

    /// Mixed attachment-only drafts lift both kinds out of the visible text:
    /// the photo into the frame list and the non-image file into its tag list.
    #[test]
    fn mixed_attachment_only_drafts_lift_all_attachments() {
        let content = "The user submitted these files with no message:\n- /tmp/a.png (binary file, 7 B)\n- /tmp/notes.txt (text file, 6 B)\n";
        let parsed = parse_user_attachments(content);
        assert_eq!(parsed.photos, vec!["/tmp/a.png".to_string()]);
        assert_eq!(parsed.files, vec!["/tmp/notes.txt".to_string()]);
        assert_eq!(parsed.display, "");
    }

    /// A stored prompt with only non-image files still lifts them out into
    /// file tags; the persisted content keeps the raw block for the model, but
    /// the visible chat text never names the filesystem path.
    #[test]
    fn non_image_attachment_rows_become_file_tags() {
        let content = "read this\n\nAttached files:\n- /tmp/notes.md (text file, 6 B)\n";
        let parsed = parse_user_attachments(content);
        assert!(parsed.photos.is_empty());
        assert_eq!(parsed.files, vec!["/tmp/notes.md".to_string()]);
        assert_eq!(parsed.display, "read this");
        let row = goble_desktop_service::ChatMessage {
            id: "u-files".to_string(),
            role: "user".to_string(),
            content: content.to_string(),
            tool_calls: None,
            created_at: "2026-01-01T00:00:00Z".to_string(),
        };
        let message = parse_chat_row(&row);
        assert_eq!(message.file_attachments, vec!["/tmp/notes.md".to_string()]);
        let visible = format!("{:?}", message.fragments);
        assert!(visible.contains("read this"), "{visible}");
        assert!(!visible.contains("/tmp/notes.md"), "{visible}");
    }

    /// A history reload goes through the same parse cache: an unchanged stored
    /// user row reuses the parsed message and keeps its photo attachments in
    /// the same order, without re-adding the image path to the bubble text.
    #[test]
    fn history_reload_keeps_parsed_photo_attachments() {
        let content = crate::runtime::with_attachments(
            "history photo",
            &["/tmp/history-one.png".to_string(), "/tmp/history-two.jpg".to_string()],
        );
        let rows = vec![goble_desktop_service::ChatMessage {
            id: "u-history".to_string(),
            role: "user".to_string(),
            content,
            tool_calls: None,
            created_at: "2026-01-01T00:00:00Z".to_string(),
        }];
        let mut cache = MessageParseCache::default();
        let first = cache.resolve(&rows);
        let second = cache.resolve(&rows);
        for messages in [&first, &second] {
            assert_eq!(messages.len(), 1);
            assert_eq!(
                messages[0].photo_attachments,
                vec![
                    "/tmp/history-one.png".to_string(),
                    "/tmp/history-two.jpg".to_string()
                ]
            );
            let text: String = messages[0]
                .fragments
                .iter()
                .filter_map(|fragment| match &fragment.kind {
                    goble_ui::elements::chat_content::ChatFragmentKind::Text(text) => {
                        Some(text.as_str())
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("");
            assert!(text.contains("history photo"));
            assert!(!text.contains("history-one.png") && !text.contains("history-two.jpg"));
        }
    }

    /// A path containing spaces and parentheses still parses to the exact
    /// stored path, because the metadata suffix is matched from the end.
    #[test]
    fn attachment_paths_with_spaces_and_parentheses_parse() {
        let content = "look\n\nAttached files:\n- /tmp/my photo (1).png (binary file, 7 B)\n";
        let (display, photos) = parse_user_photo_attachments(content);
        assert_eq!(photos, vec!["/tmp/my photo (1).png".to_string()]);
        assert_eq!(display, "look");
    }

    /// An assistant file mention survives history parsing and becomes a real
    /// mention when a streaming row receives its final delta.
    #[test]
    fn an_assistant_file_mention_reparses_when_the_stream_finalizes() {
        use goble_ui::elements::chat_content::ChatFragmentKind;
        let row = |content: &str| goble_desktop_service::ChatMessage {
            id: "a-mention".to_string(),
            role: "assistant".to_string(),
            content: content.to_string(),
            tool_calls: None,
            created_at: "2026-01-01T00:00:00Z".to_string(),
        };
        let mut cache = MessageParseCache::default();
        let partial_row = row("See `crates/goble-ui/src/lib.rs");
        let partial = cache.resolve(std::slice::from_ref(&partial_row));
        assert_eq!(partial.len(), 1);
        assert!(
            partial[0].fragments.iter().all(|fragment| !matches!(
                fragment.kind,
                ChatFragmentKind::Code(_)
            )),
            "an unfinished inline-code mention is not parsed as code yet"
        );

        let final_row = row("See `crates/goble-ui/src/lib.rs:42` for the seam.");
        let finalized = cache.resolve(std::slice::from_ref(&final_row));
        assert!(
            finalized[0].fragments.iter().any(|fragment| matches!(
                &fragment.kind,
                ChatFragmentKind::Code(code) if code == "crates/goble-ui/src/lib.rs:42"
            )),
            "the final delta reparses the complete mention: {:?}",
            finalized[0].fragments
        );
        assert_eq!(cache.parse_count(), 2, "the changed streaming row reparsed");

        // History goes through the same parser and keeps the mention code run.
        let stored = parse_chat_row(&final_row);
        assert_eq!(stored.fragments, finalized[0].fragments);
        assert_eq!(
            stored.fragments,
            goble_ui::elements::chat_content::ChatMessage::from_markdown(
                goble_ui::elements::chat_content::ChatRole::Assistant,
                "See `crates/goble-ui/src/lib.rs:42` for the seam."
            )
            .fragments
        );
    }

    /// A settled span measures start to finish, so a run's printed duration
    /// stops when it stopped rather than growing with the wall clock.
    #[test]
    fn a_finished_span_keeps_the_duration_it_ran_for() {
        assert_eq!(
            elapsed_between("2026-01-01T00:00:00Z", "2026-01-01T00:03:20Z"),
            Some(std::time::Duration::from_secs(200))
        );
        assert_eq!(
            elapsed_between("2026-01-01T00:03:20Z", "2026-01-01T00:00:00Z"),
            None,
            "a span that ends before it starts states nothing"
        );
    }
}
