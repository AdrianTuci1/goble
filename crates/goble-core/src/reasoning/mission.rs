use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use anyhow::Result;
use chrono::Utc;
use futures::{Stream, StreamExt};

use crate::harness::{
    arc_to_sender_ref, command_candidates, command_is_sensitive_or_external, execute_tool_call,
    harness_system_prompt, harness_tool_definitions, review_command, run_until_cancelled,
    ChatToolCall, CommandPolicy, HarnessEvent, PermissionMode, ReviewDecision, ThinkingMode,
    ToolCallStatus, ToolTurnContext, WebSearchConfig, COMMAND_TOOL,
};
use crate::llm::{
    CompletionRequest, CompletionStreamEvent, LlmProvider, LlmToolCall, Message, Role,
    ToolDefinition,
};
use crate::mcp_manager::McpManager;
use crate::protocol::DesktopMessage;
use crate::store::Store;
use crate::subagent_run::SubAgentHost;
use crate::worker::WorkerId;

use super::classify::{extract_ask_user, is_orchestration_goal};
use super::compaction::{self, COMPACT_AT_PERCENT};
use super::history::build_history;
use super::persist::{
    load_or_create_mission, persist_mission, persist_reasoning_step, persist_tool_call_records,
};
use super::prompts::{build_execution_prompt, build_reasoning_prompt};
use super::tools::build_reasoning_tools;
use super::types::{
    MissionState, ReasoningDecision, ReasoningStep, MAX_EXECUTION_STEPS, MAX_REASONING_STEPS,
};

fn parse_reasoning_tool_calls(
    tool_calls: &[LlmToolCall],
    mode: &mut ThinkingMode,
) -> (ReasoningDecision, Vec<String>) {
    // A planning reply that calls no decision tool at all is the model's answer,
    // so the turn executes with it. Reading it as "keep thinking" makes the loop
    // ask the same question again and again — the model answers in prose, the
    // panel shows nothing, and the conversation stays busy until the step cap.
    let mut decision = if tool_calls.is_empty() {
        ReasoningDecision::Execute
    } else {
        ReasoningDecision::Continue
    };
    let mut focus_notes = Vec::new();

    for call in tool_calls {
        match call.name.as_str() {
            "set_thinking_mode" => {
                if let Some(m) = call.arguments["mode"].as_str() {
                    if let Ok(new_mode) = m.parse() {
                        *mode = new_mode;
                    }
                }
            }
            "continue_thinking" => {
                decision = ReasoningDecision::Continue;
                if let Some(focus) = call.arguments["focus"].as_str() {
                    focus_notes.push(focus.to_string());
                }
            }
            "execute" => {
                decision = ReasoningDecision::Execute;
            }
            "ask_user" => {
                decision = ReasoningDecision::AskUser;
            }
            "create_mission" | "update_mission" => {
                decision = ReasoningDecision::Continue;
            }
            _ => {}
        }
    }

    (decision, focus_notes)
}

/// Run one harness turn. Crate-private: it takes the crate-private
/// [`SubAgentHost`] a `spawn_subagent` call registers its child with, and only
/// `Harness::run_turn` drives it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_mission_turn(
    store: Store,
    runner: Arc<dyn crate::harness::CommandRunner>,
    llm: Arc<dyn LlmProvider>,
    deploy_sender: Option<Arc<dyn Fn(&WorkerId, DesktopMessage) -> Result<()> + Send + Sync>>,
    mcp_manager: McpManager,
    cancel: Arc<AtomicBool>,
    workspace_dir: std::path::PathBuf,
    docs_dir: std::path::PathBuf,
    chat_id: String,
    prompt: String,
    provider: String,
    model: String,
    reasoning_enabled: bool,
    _auto_approve: bool,
    permission_mode: PermissionMode,
    web_search: WebSearchConfig,
    context_window: Option<u64>,
    max_parallel_tool_calls: u32,
    subagents: SubAgentHost,
) -> Pin<Box<dyn Stream<Item = HarnessEvent> + Send>> {
    Box::pin(async_stream::stream! {
        let now = Utc::now().to_rfc3339();
        if let Err(e) = store.insert_chat_message(
            &uuid::Uuid::new_v4().to_string(),
            &chat_id,
            "user",
            &prompt,
            None,
            &now,
        ) {
            yield HarnessEvent::Error(e.to_string());
            return;
        }
        // The rest of the turn does not care that the prompt just arrived: a
        // command approval resumes the very same mission, with the tool result
        // already in its history and no new user message to add.
        let mut inner = run_mission(
            store,
            runner,
            llm,
            deploy_sender,
            mcp_manager,
            cancel,
            workspace_dir,
            docs_dir,
            chat_id,
            prompt,
            provider,
            model,
            reasoning_enabled,
            _auto_approve,
            permission_mode,
            web_search,
            context_window,
            max_parallel_tool_calls,
            subagents,
        );
        while let Some(event) = inner.next().await {
            yield event;
        }
    })
}

/// Advance an existing mission from its persisted state, without adding a user
/// message. A new turn reaches this through [`run_mission_turn`]; a resumed
/// command reaches it directly, so the model sees the command's result and
/// answers instead of the turn ending on the approval.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_mission(
    store: Store,
    runner: Arc<dyn crate::harness::CommandRunner>,
    llm: Arc<dyn LlmProvider>,
    deploy_sender: Option<Arc<dyn Fn(&WorkerId, DesktopMessage) -> Result<()> + Send + Sync>>,
    mcp_manager: McpManager,
    cancel: Arc<AtomicBool>,
    workspace_dir: std::path::PathBuf,
    docs_dir: std::path::PathBuf,
    chat_id: String,
    prompt: String,
    provider: String,
    model: String,
    reasoning_enabled: bool,
    _auto_approve: bool,
    permission_mode: PermissionMode,
    web_search: WebSearchConfig,
    context_window: Option<u64>,
    max_parallel_tool_calls: u32,
    subagents: SubAgentHost,
) -> Pin<Box<dyn Stream<Item = HarnessEvent> + Send>> {
    Box::pin(async_stream::stream! {
        let mut mission = match load_or_create_mission(&store, &chat_id, &prompt) {
            Ok(m) => m,
            Err(e) => {
                yield HarnessEvent::Error(e.to_string());
                return;
            }
        };

        yield HarnessEvent::MissionUpdated {
            mission_id: mission.id.clone(),
            status: mission.status.clone(),
        };

        let mut mode = ThinkingMode::Direct;
        if !mission.reasoning_steps.is_empty() {
            mode = mission.reasoning_steps.last().unwrap().mode;
        }

        let mut tools = harness_tool_definitions();
        if subagents.cua.is_some() {
            tools.push(crate::harness::computer_use_tool_definition());
        }
        // A turn that never enters reasoning (a plain question, not a mission)
        // would otherwise have no way to ask the user anything: the panel would
        // never open and the model would write its options as prose.
        tools.push(super::tools::ask_user_tool());
        if let Ok(mcp_tools) = mcp_manager.refresh_from_store(&store) {
            tools.extend(mcp_tools);
        }
        tools.push(McpManager::generic_mcp_call_tool());

        let reasoning_tools = build_reasoning_tools();
        let enable_reasoning = reasoning_enabled && (is_orchestration_goal(&mission.goal) || !mission.reasoning_steps.is_empty() || mission.pending_ask.is_some());

        // The window is watched across the whole turn. A restored conversation
        // can already be near it before its first call, so the stored rows are
        // estimated up front; each provider-reported prompt then replaces the
        // estimate. The estimate is kept even without a configured window: the
        // provider's body cap is the other ceiling, and the growth rule below
        // needs a size to grow from.
        let mut last_input_tokens = store
            .list_chat_messages(&chat_id)
            .map(|rows| compaction::stored_rows_tokens(&rows))
            .unwrap_or(0);
        let mut compact_again_above = 0u64;
        let mut compaction_failed = false;
        let window = context_window.filter(|window| *window > 0);
        if let Some(window) = window {
            if last_input_tokens.saturating_mul(100) / window >= COMPACT_AT_PERCENT {
                let run = compaction::compact(
                    &store,
                    &chat_id,
                    &*llm,
                    &provider,
                    &model,
                    compaction::CompactionTrigger::Window {
                        window,
                        used: last_input_tokens,
                    },
                )
                .await;
                let after = run.after_tokens;
                for event in run.events {
                    yield event;
                }
                match after {
                    Some(after) => note_compaction(
                        after,
                        Some(window),
                        &mut last_input_tokens,
                        &mut compact_again_above,
                    ),
                    None => compaction_failed = true,
                }
            }
        }

        let mut reasoning_step = 0usize;
        let mut pending_decision = ReasoningDecision::Execute;

        if enable_reasoning {
            while reasoning_step < MAX_REASONING_STEPS {
                if cancel.load(Ordering::Relaxed) {
                    yield HarnessEvent::Error("cancelled".to_string());
                    return;
                }

                let shape = TurnRequest {
                    store: &store,
                    chat_id: &chat_id,
                    mission: &mission,
                    provider: &provider,
                    model: &model,
                    reasoning_tools: &reasoning_tools,
                    tools: &tools,
                    mode,
                    stationarity_nudge: false,
                };
                let mut request = shape.reasoning().await;

                // The endpoint's body cap is not the token window: a
                // conversation carrying a couple of large tool results is
                // refused with 413 while its token count is still low, so the
                // body is measured before it is sent and the same compaction
                // runs on its size.
                if !compaction_failed && last_input_tokens > compact_again_above {
                    if let Some(trigger) = compaction::payload_trigger(&request) {
                        let (events, after) = shape.compact_for(&*llm, trigger).await;
                        for event in events {
                            yield event;
                        }
                        match after {
                            Some(after) => {
                                note_compaction(
                                    after,
                                    window,
                                    &mut last_input_tokens,
                                    &mut compact_again_above,
                                );
                                request = shape.reasoning().await;
                            }
                            None => compaction_failed = true,
                        }
                    }
                }

                yield HarnessEvent::ReasoningStarted {
                    step: reasoning_step,
                    mode: mode.as_str().to_string(),
                };

                // One retry, after compacting, when the endpoint refuses the
                // body's size: its own cap can be below ours. A second refusal
                // is the turn's error, as before.
                let mut breakdown = request.context_breakdown();
                let mut attempt = llm.complete_stream(request.clone()).await;
                let refused = matches!(
                    &attempt,
                    Err(e) if crate::llm::is_payload_too_large(&e.to_string())
                );
                if refused {
                    let trigger = compaction::CompactionTrigger::Payload {
                        bytes: compaction::request_bytes(&request),
                        cap: compaction::MAX_REQUEST_BYTES,
                    };
                    let (events, after) = shape.compact_for(&*llm, trigger).await;
                    for event in events {
                        yield event;
                    }
                    if let Some(after) = after {
                        note_compaction(
                            after,
                            window,
                            &mut last_input_tokens,
                            &mut compact_again_above,
                        );
                        request = shape.reasoning().await;
                    }
                    breakdown = request.context_breakdown();
                    attempt = llm.complete_stream(request).await;
                }

                let mut stream = match attempt {
                    Ok(s) => s,
                    Err(e) => {
                        yield HarnessEvent::Error(e.to_string());
                        return;
                    }
                };

                let mut content = String::new();
                let mut tool_calls = Vec::new();
                while let Some(event) = stream.next().await {
                    if cancel.load(Ordering::Relaxed) {
                        yield HarnessEvent::Error("cancelled".to_string());
                        return;
                    }
                    match event {
                        CompletionStreamEvent::AssistantDelta(delta) => {
                            content.push_str(&delta);
                            yield HarnessEvent::ReasoningDelta(delta);
                        }
                        // The planning reply is read as JSON; a thinking
                        // model's chain of thought is not part of that plan.
                        CompletionStreamEvent::ReasoningDelta(_) => {}
                        CompletionStreamEvent::ToolCalls(calls) => {
                            tool_calls = calls;
                        }
                        CompletionStreamEvent::Usage(usage) => {
                            last_input_tokens = usage.input;
                            if let Err(e) =
                                store.set_chat_context(&chat_id, usage.input, breakdown)
                            {
                                log::warn!("could not record context accounting: {e}");
                            }
                            yield HarnessEvent::TokenUsage {
                                chat_id: chat_id.clone(),
                                input: usage.input,
                                cached: usage.cached,
                                output: usage.output,
                            };
                        }
                        CompletionStreamEvent::Done => break,
                        CompletionStreamEvent::Error(message) => {
                            yield HarnessEvent::Error(message);
                            return;
                        }
                    }
                }

                let (decision, _focus) = parse_reasoning_tool_calls(&tool_calls, &mut mode);
                let step = ReasoningStep {
                    step: reasoning_step,
                    mode,
                    content: content.clone(),
                    decision: decision.clone(),
                    tool_calls: tool_calls.clone(),
                };
                if let Err(e) = persist_reasoning_step(&store, &mission.id, &step) {
                    yield HarnessEvent::Error(e.to_string());
                    return;
                }
                mission.reasoning_steps.push(step);

                yield HarnessEvent::ReasoningDone {
                    step: reasoning_step,
                    mode: mode.as_str().to_string(),
                    content: content.clone(),
                    decision: serde_json::to_string(&decision).unwrap_or_default(),
                };

                if decision == ReasoningDecision::Execute || decision == ReasoningDecision::Done {
                    pending_decision = decision;
                    break;
                }

                // A question is not an approval: the command gate never answers for
                // the user, so an `ask_user` always suspends the turn and
                // reaches the user.
                if decision == ReasoningDecision::AskUser {
                    if let Some(ask) = extract_ask_user(&tool_calls) {
                        let now = Utc::now().to_rfc3339();
                        if let Err(e) = store.insert_pending_ask(
                            &ask.id,
                            &chat_id,
                            Some(&mission.id),
                            &ask.question,
                            &ask.quick_replies.join("\n"),
                            "pending",
                            &now,
                            &now,
                        ) {
                            yield HarnessEvent::Error(e.to_string());
                            return;
                        }
                        mission.pending_ask = Some(ask.clone());
                        yield HarnessEvent::AskUser {
                            question: ask.question,
                            quick_replies: ask.quick_replies,
                        };
                        return;
                    }
                }

                reasoning_step += 1;
                if reasoning_step >= MAX_REASONING_STEPS {
                    pending_decision = ReasoningDecision::Execute;
                    break;
                }
            }

            if pending_decision == ReasoningDecision::Done {
                yield HarnessEvent::Done;
                return;
            }
        } // end if enable_reasoning

        // Execution phase
        // The main agent's conversation sits at depth 0 of the sub-agent tree;
        // a child it spawns runs deeper (S2).
        let turn_ctx = ToolTurnContext {
            chat_id: &chat_id,
            provider: &provider,
            model: &model,
            depth: 0,
            host: &subagents,
            skills_dirs: &subagents.skills_dirs,
        };
        let mut execution_iteration = 0;
        // Action stationarity: how many rounds in a row asked for the same
        // batch, and that batch's signature. A model stuck on one call is
        // nudged, then stopped, instead of spending the iteration budget on
        // the same failing call (grok-build's own turn guard).
        let mut identical_tool_rounds = 0u32;
        let mut last_tool_batch: Option<Vec<(String, String)>> = None;

        loop {
            if cancel.load(Ordering::Relaxed) {
                yield HarnessEvent::Error("cancelled".to_string());
                return;
            }
            if execution_iteration >= MAX_EXECUTION_STEPS {
                yield HarnessEvent::Error("too many execution iterations".to_string());
                return;
            }
            execution_iteration += 1;

            if let Some(window) = window {
                let full = last_input_tokens.saturating_mul(100) / window >= COMPACT_AT_PERCENT;
                if full && !compaction_failed && last_input_tokens > compact_again_above {
                    let run = compaction::compact(
                        &store,
                        &chat_id,
                        &*llm,
                        &provider,
                        &model,
                        compaction::CompactionTrigger::Window {
                            window,
                            used: last_input_tokens,
                        },
                    )
                    .await;
                    let after = run.after_tokens;
                    for event in run.events {
                        yield event;
                    }
                    match after {
                        Some(after) => note_compaction(
                            after,
                            Some(window),
                            &mut last_input_tokens,
                            &mut compact_again_above,
                        ),
                        None => compaction_failed = true,
                    }
                }
            }

            let shape = TurnRequest {
                store: &store,
                chat_id: &chat_id,
                mission: &mission,
                provider: &provider,
                model: &model,
                reasoning_tools: &reasoning_tools,
                tools: &tools,
                mode,
                stationarity_nudge: identical_tool_rounds >= NUDGE_AFTER_IDENTICAL_TOOL_ROUNDS,
            };
            let mut request = shape.execution().await;

            // The same body cap the reasoning loop watches. A tool result the
            // turn just stored can be the row that tips a conversation over
            // it, so every request is measured, not only the first.
            if !compaction_failed && last_input_tokens > compact_again_above {
                if let Some(trigger) = compaction::payload_trigger(&request) {
                    let (events, after) = shape.compact_for(&*llm, trigger).await;
                    for event in events {
                        yield event;
                    }
                    match after {
                        Some(after) => {
                            note_compaction(
                                after,
                                window,
                                &mut last_input_tokens,
                                &mut compact_again_above,
                            );
                            request = shape.execution().await;
                        }
                        None => compaction_failed = true,
                    }
                }
            }

            let mut breakdown = request.context_breakdown();
            let mut attempt = llm.complete_stream(request.clone()).await;
            let refused = matches!(
                &attempt,
                Err(e) if crate::llm::is_payload_too_large(&e.to_string())
            );
            if refused {
                let trigger = compaction::CompactionTrigger::Payload {
                    bytes: compaction::request_bytes(&request),
                    cap: compaction::MAX_REQUEST_BYTES,
                };
                let (events, after) = shape.compact_for(&*llm, trigger).await;
                for event in events {
                    yield event;
                }
                if let Some(after) = after {
                    note_compaction(
                        after,
                        window,
                        &mut last_input_tokens,
                        &mut compact_again_above,
                    );
                    request = shape.execution().await;
                }
                breakdown = request.context_breakdown();
                attempt = llm.complete_stream(request).await;
            }

            let mut stream = match attempt {
                Ok(s) => s,
                Err(e) => {
                    yield HarnessEvent::Error(e.to_string());
                    return;
                }
            };

            let mut assistant_content = String::new();
            // The thinking model's chain of thought for this reply. DeepSeek
            // rejects the iteration that follows when the assistant turn it
            // just answered is replayed without it, so it is stored beside the
            // message as it streams.
            let mut assistant_reasoning = String::new();
            let mut tool_calls = Vec::new();
            // Stream the assistant reply into a single chat message row as deltas
            // arrive, so the renderer can show it progressively instead of only at
            // the end of the turn. The message id is kept to attach tool-call
            // metadata once the stream finishes.
            let mut assistant_msg_id: Option<String> = None;
            while let Some(event) = stream.next().await {
                if cancel.load(Ordering::Relaxed) {
                    yield HarnessEvent::Error("cancelled".to_string());
                    break;
                }
                match event {
                    CompletionStreamEvent::AssistantDelta(delta) => {
                        assistant_content.push_str(&delta);
                        match &assistant_msg_id {
                            Some(id) => {
                                if let Err(e) = store.append_chat_message_content(id, &delta) {
                                    yield HarnessEvent::Error(e.to_string());
                                    return;
                                }
                            }
                            None => {
                                let id = uuid::Uuid::new_v4().to_string();
                                if let Err(e) = store.insert_chat_message(
                                    &id,
                                    &chat_id,
                                    "assistant",
                                    &delta,
                                    None,
                                    &Utc::now().to_rfc3339(),
                                ) {
                                    yield HarnessEvent::Error(e.to_string());
                                    return;
                                }
                                assistant_msg_id = Some(id);
                            }
                        }
                        yield HarnessEvent::AssistantDelta(delta);
                    }
                    CompletionStreamEvent::ReasoningDelta(delta) => {
                        assistant_reasoning.push_str(&delta);
                    }
                    CompletionStreamEvent::ToolCalls(calls) => {
                        tool_calls = calls;
                    }
                    CompletionStreamEvent::Usage(usage) => {
                        last_input_tokens = usage.input;
                        if let Err(e) =
                            store.set_chat_context(&chat_id, usage.input, breakdown)
                        {
                            log::warn!("could not record context accounting: {e}");
                        }
                        yield HarnessEvent::TokenUsage {
                            chat_id: chat_id.clone(),
                            input: usage.input,
                            cached: usage.cached,
                            output: usage.output,
                        };
                    }
                    CompletionStreamEvent::Done => break,
                    CompletionStreamEvent::Error(message) => {
                        yield HarnessEvent::Error(message);
                        return;
                    }
                }
            }

            if !assistant_reasoning.is_empty() {
                if let Some(id) = &assistant_msg_id {
                    if let Err(e) = store.set_chat_message_reasoning(id, &assistant_reasoning) {
                        yield HarnessEvent::Error(e.to_string());
                        return;
                    }
                }
            }

            if tool_calls.is_empty() {
                break;
            }
            let signature = tool_batch_signature(&tool_calls);
            if last_tool_batch.as_ref() == Some(&signature) {
                identical_tool_rounds += 1;
            } else {
                identical_tool_rounds = 1;
                last_tool_batch = Some(signature);
            }
            // A silent repeat adds no information: the model asked the same
            // question without saying anything new, so the turn ends here
            // rather than asking it again.
            if identical_tool_rounds > 1 && assistant_content.trim().is_empty() {
                break;
            }
            if identical_tool_rounds >= MAX_IDENTICAL_TOOL_ROUNDS {
                let names: Vec<&str> = tool_calls.iter().map(|call| call.name.as_str()).collect();
                yield HarnessEvent::Error(format!(
                    "the model repeated the same tool call{} ({}) {} times in a row; the turn was stopped",
                    if tool_calls.len() == 1 { "" } else { "s" },
                    names.join(", "),
                    identical_tool_rounds
                ));
                return;
            }

            // Attach tool-call metadata to the streamed message, or create the
            // tool-call-only assistant message, so the next iteration's history
            // carries the calls. The records carry a lifecycle status that is
            // rewritten as each call runs, so a call is readable from the store
            // while the turn is still in flight instead of only once it ends.
            let mut call_records: Vec<ChatToolCall> =
                tool_calls.iter().map(ChatToolCall::planned).collect();
            let tool_calls_json = serde_json::to_string(&call_records).unwrap_or_default();
            match &assistant_msg_id {
                Some(id) => {
                    if let Err(e) = store.set_chat_message_tool_calls(id, &tool_calls_json) {
                        yield HarnessEvent::Error(e.to_string());
                        return;
                    }
                }
                None => {
                    let id = uuid::Uuid::new_v4().to_string();
                    if let Err(e) = store.insert_chat_message(
                        &id,
                        &chat_id,
                        "assistant",
                        "",
                        Some(&tool_calls_json),
                        &Utc::now().to_rfc3339(),
                    ) {
                        yield HarnessEvent::Error(e.to_string());
                        return;
                    }
                    assistant_msg_id = Some(id);
                }
            }
            // A reply that carried only calls and thinking has no message row
            // until the block above creates one; its chain of thought is
            // stored now, with the calls it planned.
            if !assistant_reasoning.is_empty() {
                if let Some(id) = &assistant_msg_id {
                    if let Err(e) = store.set_chat_message_reasoning(id, &assistant_reasoning) {
                        yield HarnessEvent::Error(e.to_string());
                        return;
                    }
                }
            }

            // A step made only of independent, non-suspending tools runs with
            // the Plugins → Agent Loop parallelism cap. A `run_command` or
            // `ask_user` call keeps the sequential path below: it gates or
            // suspends the turn, so its order relative to the other calls is
            // part of the turn's meaning.
            if tool_calls.len() > 1
                && max_parallel_tool_calls > 1
                && tool_calls.iter().all(|call| parallel_safe_tool(&call.name))
            {
                let limit = max_parallel_tool_calls as usize;
                let mut cancelled = false;
                for start in (0..tool_calls.len()).step_by(limit) {
                    if cancel.load(Ordering::Relaxed) {
                        yield HarnessEvent::Error("cancelled".to_string());
                        cancelled = true;
                        break;
                    }
                    let end = (start + limit).min(tool_calls.len());
                    for index in start..end {
                        call_records[index].status = ToolCallStatus::Running;
                        if let Some(id) = &assistant_msg_id {
                            if let Err(e) = persist_tool_call_records(&store, id, &call_records) {
                                yield HarnessEvent::Error(e.to_string());
                                return;
                            }
                        }
                        let call = &tool_calls[index];
                        yield HarnessEvent::ToolCallStarted {
                            id: call.id.clone(),
                            name: call.name.clone(),
                            arguments: call.arguments.clone(),
                            auto_approved_sensitive: false,
                        };
                    }
                    let batch: Vec<(usize, LlmToolCall)> = (start..end)
                        .map(|index| (index, tool_calls[index].clone()))
                        .collect();
                    let sender_ref = deploy_sender.as_ref().map(|f| arc_to_sender_ref(f));
                    let outcomes = execute_parallel_batch(
                        &store,
                        &*runner,
                        sender_ref,
                        &mcp_manager,
                        &workspace_dir,
                        &docs_dir,
                        batch,
                        &web_search,
                        &turn_ctx,
                        limit,
                    )
                    .await;
                    for (index, result) in outcomes {
                        let call = &tool_calls[index];
                        match result {
                            Ok(outcome) => {
                                let value = outcome.output;
                                let tool_result_text = format!("{}\n{}", call.id, value);
                                if let Err(e) = store.insert_chat_message(
                                    &uuid::Uuid::new_v4().to_string(),
                                    &chat_id,
                                    "tool",
                                    &tool_result_text,
                                    None,
                                    &Utc::now().to_rfc3339(),
                                ) {
                                    yield HarnessEvent::Error(e.to_string());
                                    return;
                                }
                                call_records[index].status = ToolCallStatus::Finished;
                                call_records[index].result = Some(value.clone());
                                call_records[index].diff = outcome.diff;
                                if let Some(id) = &assistant_msg_id {
                                    if let Err(e) =
                                        persist_tool_call_records(&store, id, &call_records)
                                    {
                                        yield HarnessEvent::Error(e.to_string());
                                        return;
                                    }
                                }
                                yield HarnessEvent::ToolCallFinished {
                                    id: call.id.clone(),
                                    result: value,
                                };
                            }
                            Err(e) => {
                                let error_text = format!("{}\n{}", call.id, e);
                                if let Err(e2) = store.insert_chat_message(
                                    &uuid::Uuid::new_v4().to_string(),
                                    &chat_id,
                                    "tool",
                                    &error_text,
                                    None,
                                    &Utc::now().to_rfc3339(),
                                ) {
                                    yield HarnessEvent::Error(e2.to_string());
                                    return;
                                }
                                call_records[index].status = ToolCallStatus::Error;
                                call_records[index].result = Some(e.to_string());
                                if let Some(id) = &assistant_msg_id {
                                    if let Err(e2) =
                                        persist_tool_call_records(&store, id, &call_records)
                                    {
                                        yield HarnessEvent::Error(e2.to_string());
                                        return;
                                    }
                                }
                                yield HarnessEvent::ToolCallError {
                                    id: call.id.clone(),
                                    message: e.to_string(),
                                };
                            }
                        }
                    }
                }
                if cancelled {
                    return;
                }
                continue;
            }

            for (index, call) in tool_calls.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    yield HarnessEvent::Error("cancelled".to_string());
                    break;
                }
                // `ask_user` in execution suspends the turn like the command
                // gate does: the model hands the user numbered options, the
                // panel collects the answer, and the same mission resumes with
                // it. The call is not a real tool result, so it is dropped from
                // the planned batch — the assistant message must not carry
                // `tool_calls` the next request has no response for.
                if call.name == "ask_user" {
                    if let Some(ask) = extract_ask_user(std::slice::from_ref(call)) {
                        call_records.truncate(index);
                        if let Some(id) = &assistant_msg_id {
                            if let Err(e) = persist_tool_call_records(&store, id, &call_records) {
                                yield HarnessEvent::Error(e.to_string());
                                return;
                            }
                        }
                        let now = Utc::now().to_rfc3339();
                        if let Err(e) = store.insert_pending_ask(
                            &ask.id,
                            &chat_id,
                            Some(&mission.id),
                            &ask.question,
                            &ask.quick_replies.join("\n"),
                            "pending",
                            &now,
                            &now,
                        ) {
                            yield HarnessEvent::Error(e.to_string());
                            return;
                        }
                        mission.pending_ask = Some(ask.clone());
                        yield HarnessEvent::AskUser {
                            question: ask.question,
                            quick_replies: ask.quick_replies,
                        };
                        return;
                    }
                }

                // The selected mode decides this call before its body runs.
                // Default asks only for sensitive/external commands; Auto has
                // the same-model reviewer decide and surfaces a refusal to the
                // user; Full access runs; Requires review asks every time.
                let mut asks_user = false;
                // Whether this command is sensitive and the mode let it run
                // without asking: the one case the tool row marks with a
                // shield. A sensitive command that suspends for the user is
                // not auto-run, and an ordinary command never carries it.
                let mut auto_approved_sensitive = false;
                if call.name == COMMAND_TOOL {
                    let command = command_candidates(call).into_iter().next().unwrap_or_default();
                    let sensitive = command_is_sensitive_or_external(&command);
                    match permission_mode.command_policy(&command) {
                        CommandPolicy::Run => auto_approved_sensitive = sensitive,
                        CommandPolicy::Ask => asks_user = true,
                        CommandPolicy::AutoReview => {
                            match review_command(
                                &*llm,
                                &provider,
                                &model,
                                call,
                                &workspace_dir,
                            )
                            .await
                            {
                                Ok(ReviewDecision::Allow) => {
                                    auto_approved_sensitive = sensitive;
                                    log::info!(
                                        "auto approval allowed command in chat {chat_id}: {command}"
                                    );
                                }
                                Ok(ReviewDecision::Deny(reason)) => {
                                    log::info!(
                                        "auto approval denied command in chat {chat_id}; surfacing it to the user: {reason:?}"
                                    );
                                    asks_user = true;
                                }
                                Err(error) => {
                                    log::warn!(
                                        "auto approval failed in chat {chat_id}; surfacing the command to the user: {error}"
                                    );
                                    asks_user = true;
                                }
                            }
                        }
                    }
                }

                call_records[index].status = ToolCallStatus::Running;
                call_records[index].auto_approved_sensitive = auto_approved_sensitive;
                if let Some(id) = &assistant_msg_id {
                    if let Err(e) = persist_tool_call_records(&store, id, &call_records) {
                        yield HarnessEvent::Error(e.to_string());
                        return;
                    }
                }
                yield HarnessEvent::ToolCallStarted {
                    id: call.id.clone(),
                    name: call.name.clone(),
                    arguments: call.arguments.clone(),
                    auto_approved_sensitive,
                };
                if asks_user {
                    let candidates = command_candidates(call);
                    if candidates.is_empty() {
                        // An empty command has no approval card to show; fail
                        // the call instead of leaving the turn suspended on a
                        // blank proposal.
                        let message = "the command proposal was empty and was not run";
                        let error_text = format!("{}\n{message}", call.id);
                        let _ = store.insert_chat_message(
                            &uuid::Uuid::new_v4().to_string(),
                            &chat_id,
                            "tool",
                            &error_text,
                            None,
                            &Utc::now().to_rfc3339(),
                        );
                        call_records[index].status = ToolCallStatus::Error;
                        call_records[index].result = Some(message.to_string());
                        if let Some(id) = &assistant_msg_id {
                            let _ = persist_tool_call_records(&store, id, &call_records);
                        }
                        yield HarnessEvent::ToolCallError {
                            id: call.id.clone(),
                            message: message.to_string(),
                        };
                        continue;
                    }
                    let cwd = workspace_dir.display().to_string();
                    let now = Utc::now().to_rfc3339();
                    let candidates_json = match serde_json::to_string(&candidates) {
                        Ok(json) => json,
                        Err(e) => {
                            yield HarnessEvent::Error(e.to_string());
                            return;
                        }
                    };
                    let message_id = assistant_msg_id.clone().unwrap_or_default();
                    // The model planned this whole batch in one assistant
                    // message, and this call suspends the batch: the calls after
                    // it never run. Drop their records, or the message would
                    // carry `tool_calls` with no tool responses and every later
                    // model request would be rejected. The continuation
                    // re-plans them from this command's result.
                    call_records.truncate(index + 1);
                    if let Some(id) = &assistant_msg_id {
                        if let Err(e) = persist_tool_call_records(&store, id, &call_records) {
                            yield HarnessEvent::Error(e.to_string());
                            return;
                        }
                    }
                    if let Err(e) = store.insert_pending_command(
                        &call.id,
                        &chat_id,
                        &message_id,
                        &candidates_json,
                        &cwd,
                        "pending",
                        &now,
                        &now,
                    ) {
                        yield HarnessEvent::Error(e.to_string());
                        return;
                    }
                    yield HarnessEvent::CommandProposed {
                        id: call.id.clone(),
                        candidates,
                        cwd,
                    };
                    return;
                }

                let sender_ref = deploy_sender.as_ref().map(|f| arc_to_sender_ref(f));
                // Race the tool call against the turn's cancel flag. A shell
                // command in flight is dropped when the turn is cancelled, and
                // its drop guard kills the whole process group instead of
                // waiting out the 60 s command timeout.
                let result = match run_until_cancelled(
                    execute_tool_call(&store, &*runner, sender_ref, &mcp_manager, &workspace_dir, &docs_dir, call, &web_search, &turn_ctx),
                    || cancel.load(Ordering::Relaxed),
                )
                .await
                {
                    Some(result) => result,
                    None => {
                        yield HarnessEvent::Error("cancelled".to_string());
                        return;
                    }
                };
                match result {
                    Ok(outcome) => {
                        let value = outcome.output;
                        let tool_result_text = format!("{}\n{}", call.id, value);
                        if let Err(e) = store.insert_chat_message(
                            &uuid::Uuid::new_v4().to_string(),
                            &chat_id,
                            "tool",
                            &tool_result_text,
                            None,
                            &Utc::now().to_rfc3339(),
                        ) {
                            yield HarnessEvent::Error(e.to_string());
                            return;
                        }
                        call_records[index].status = ToolCallStatus::Finished;
                        call_records[index].result = Some(value.clone());
                        call_records[index].diff = outcome.diff;
                        if let Some(id) = &assistant_msg_id {
                            if let Err(e) = persist_tool_call_records(&store, id, &call_records) {
                                yield HarnessEvent::Error(e.to_string());
                                return;
                            }
                        }
                        yield HarnessEvent::ToolCallFinished { id: call.id.clone(), result: value };
                    }
                    Err(e) => {
                        // The row carries the call id and the message only: the
                        // outcome is the call's `status`, persisted below, not a
                        // prefix in this text.
                        let error_text = format!("{}\n{}", call.id, e);
                        if let Err(e2) = store.insert_chat_message(
                            &uuid::Uuid::new_v4().to_string(),
                            &chat_id,
                            "tool",
                            &error_text,
                            None,
                            &Utc::now().to_rfc3339(),
                        ) {
                            yield HarnessEvent::Error(e2.to_string());
                            return;
                        }
                        call_records[index].status = ToolCallStatus::Error;
                        call_records[index].result = Some(e.to_string());
                        if let Some(id) = &assistant_msg_id {
                            if let Err(e2) = persist_tool_call_records(&store, id, &call_records) {
                                yield HarnessEvent::Error(e2.to_string());
                                return;
                            }
                        }
                        yield HarnessEvent::ToolCallError { id: call.id.clone(), message: e.to_string() };
                    }
                }
            }
        }

        mission.status = "done".to_string();
        if let Err(e) = persist_mission(&store, &mission) {
            yield HarnessEvent::Error(e.to_string());
            return;
        }
        yield HarnessEvent::MissionUpdated {
            mission_id: mission.id.clone(),
            status: mission.status.clone(),
        };
        yield HarnessEvent::Done;
    })
}

/// The request a turn is about to send, and what a compaction rebuilds it
/// from. A compacted conversation replaces the turns a request carried with
/// the model's summary of them, so the request is built from the history as it
/// stands at that moment: the same shape, read again.
struct TurnRequest<'a> {
    store: &'a Store,
    chat_id: &'a str,
    mission: &'a MissionState,
    provider: &'a str,
    model: &'a str,
    reasoning_tools: &'a [ToolDefinition],
    tools: &'a [ToolDefinition],
    mode: ThinkingMode,
    /// Whether the execution prompt carries the stationarity reminder.
    stationarity_nudge: bool,
}

impl TurnRequest<'_> {
    /// The planning request: the planner's prompts and its own tool set.
    async fn reasoning(&self) -> CompletionRequest {
        let history = build_history(
            self.store,
            self.chat_id,
            self.mission,
            self.reasoning_tools,
            self.tools,
            self.mode,
        )
        .await;
        CompletionRequest::new(self.provider, self.model)
            .with_system(harness_system_prompt())
            .with_system(build_reasoning_prompt(
                self.mode,
                &self.mission.goal,
                &self.mission.reasoning_steps,
            ))
            .with_messages(history)
            .with_tools(self.reasoning_tools.to_vec())
    }

    /// The execution request: the execution prompt and the harness tools.
    async fn execution(&self) -> CompletionRequest {
        let mut history = build_history(
            self.store,
            self.chat_id,
            self.mission,
            self.reasoning_tools,
            self.tools,
            self.mode,
        )
        .await;
        history.push(Message {
            role: Role::System,
            content: build_execution_prompt(&self.mission.goal, &self.mission.reasoning_steps),
            tool_calls: None,
            tool_call_id: None,
            tool_status: None,
            reasoning_content: None,
            images: Vec::new(),
        });
        if self.stationarity_nudge {
            history.push(Message {
                role: Role::System,
                content: STATIONARITY_NUDGE.to_string(),
                tool_calls: None,
                tool_call_id: None,
                tool_status: None,
                reasoning_content: None,
                images: Vec::new(),
            });
        }
        CompletionRequest::new(self.provider, self.model)
            .with_system(harness_system_prompt())
            .with_messages(history)
            .with_tools(self.tools.to_vec())
    }

    /// Compact the conversation for `trigger`, as the events the caller
    /// streams and the token count the next request continues from. `None`
    /// means the compaction failed, so the request goes out as it stands.
    async fn compact_for(
        &self,
        llm: &dyn LlmProvider,
        trigger: compaction::CompactionTrigger,
    ) -> (Vec<HarnessEvent>, Option<u64>) {
        let run = compaction::compact(
            self.store,
            self.chat_id,
            llm,
            self.provider,
            self.model,
            trigger,
        )
        .await;
        (run.events, run.after_tokens)
    }
}

/// Record what a compaction left behind: the token count the conversation now
/// continues from, and the size it has to grow back to before another summary.
/// A tenth of the window (a tenth of the count itself when no window is
/// configured) keeps a summary that is still large from being compacted again
/// in the same breath.
fn note_compaction(
    after: u64,
    window: Option<u64>,
    last_input_tokens: &mut u64,
    compact_again_above: &mut u64,
) {
    *last_input_tokens = after;
    let growth = window.map_or(after / 10, |window| window / 10);
    *compact_again_above = after.saturating_add(growth);
}

/// How many rounds in a row may ask for the same batch before the model is
/// reminded, and after how many the turn ends instead of burning the iteration
/// budget on one call. grok-build's turn guard uses the same shape: a nudge,
/// then a hard stop.
const NUDGE_AFTER_IDENTICAL_TOOL_ROUNDS: u32 = 2;
const MAX_IDENTICAL_TOOL_ROUNDS: u32 = 4;

/// The reminder a stuck turn reads before its next request: the model has to
/// change the call or stop and say what is blocking it.
const STATIONARITY_NUDGE: &str = "You have called the same tool with the same arguments several times in a row and appear to be stuck. Change the call or its arguments, or stop and tell the user what is blocking you. The turn ends automatically if the identical call keeps repeating.";

/// Whether a tool may run beside its siblings in one step. Read-only tools and
/// sub-agent spawns are independent; a mutation, a credential write or a
/// deploy touches shared state and keeps the sequential path.
fn parallel_safe_tool(name: &str) -> bool {
    matches!(
        name,
        "read_file"
            | "codebase_search"
            | "list_entities"
            | "search_store"
            | "web_search"
            | "read_url"
            | "user_guide"
            | "git_status"
            | "git_diff"
            | "list_mcp_servers"
            | "search_mcp_servers"
            | "discover_mcp_tools"
            | "get_execution_status"
            | "list_credentials"
            | "list_principals"
            | "memory_read"
            | "update_plan"
            | "spawn_subagent"
    )
}

/// Run one chunk of independent tool calls at most `limit` at a time and return
/// their outcomes in the model's call order. The calls borrow the turn's
/// store/runner/host for the duration of the batch.
#[allow(clippy::too_many_arguments)]
async fn execute_parallel_batch(
    store: &Store,
    runner: &dyn crate::harness::CommandRunner,
    deploy_sender: Option<&(dyn Fn(&WorkerId, DesktopMessage) -> Result<()> + Send + Sync)>,
    mcp_manager: &McpManager,
    workspace_dir: &std::path::Path,
    docs_dir: &std::path::Path,
    calls: Vec<(usize, LlmToolCall)>,
    web_search: &WebSearchConfig,
    turn: &ToolTurnContext<'_>,
    limit: usize,
) -> Vec<(usize, Result<crate::harness::ToolOutcome>)> {
    let futures = calls.into_iter().map(|(index, call)| {
        let turn = turn.clone();
        let web_search = web_search.clone();
        async move {
            let result = execute_tool_call(
                store,
                runner,
                deploy_sender,
                mcp_manager,
                workspace_dir,
                docs_dir,
                &call,
                &web_search,
                &turn,
            )
            .await;
            (index, result)
        }
    });
    let mut outcomes: Vec<_> = futures::stream::iter(futures)
        .buffer_unordered(limit.max(1))
        .collect()
        .await;
    outcomes.sort_by_key(|(index, _)| *index);
    outcomes
}

/// One tool batch as the stationarity guard compares it: order-insensitive,
/// and object keys sorted, so a reordered batch or a re-serialized argument
/// object is still the same calls.
fn tool_batch_signature(calls: &[LlmToolCall]) -> Vec<(String, String)> {
    let mut signature: Vec<(String, String)> = calls
        .iter()
        .map(|call| (call.name.clone(), canonical_json(&call.arguments)))
        .collect();
    signature.sort();
    signature
}

fn canonical_json(value: &serde_json::Value) -> String {
    serde_json::to_string(&sorted_json(value)).unwrap_or_default()
}

fn sorted_json(value: &serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Object(map) => {
            let mut entries: Vec<_> = map.iter().collect();
            entries.sort_by(|(a, _), (b, _)| a.cmp(b));
            serde_json::Value::Object(
                entries
                    .into_iter()
                    .map(|(key, value)| (key.clone(), sorted_json(value)))
                    .collect(),
            )
        }
        serde_json::Value::Array(items) => {
            serde_json::Value::Array(items.iter().map(sorted_json).collect())
        }
        other => other.clone(),
    }
}
