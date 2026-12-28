//! Agent chat tab: identity header + message transcript + composer.
//!
//! One module per surface of a pane: the agent view itself ([`agent`]), the
//! pane's topbar ([`header`]), the terminal pane's rich input ([`composer`]),
//! the sub-agent child view ([`sub_agent`]), the workflow-runs view
//! ([`workflow`]) and the pane's overlay sheets ([`overlays`]). What the
//! surfaces share — this pane's chat snapshot and the relay that carries a
//! fragment's action out of the view — lives here.

use std::cell::RefCell;
use std::rc::Rc;

use goble_ui::ChatAction;

use super::{PaneChatSnapshot, UiSnapshot};

mod agent;
mod header;
mod overlays;
mod sub_agent;
mod workflow;

pub(crate) use agent::build_agent_chat;
pub(crate) use header::{
    build_agent_header, build_agent_header_with, HeaderSlots, PaneHeading, HEADER_CONTROL_HEIGHT,
};
pub(crate) use overlays::{
    build_agent_error, build_chat_panel_overlay, build_onboarding_tip, build_workspace_choice,
};
pub(crate) use sub_agent::build_sub_agent_child_view;
pub(crate) use workflow::build_workflow_view;

/// Relay a transcript fragment's action to the app: a link's `OpenUrl` is handed
/// to `on_open_url`, the app's guarded external-URL opener; a block's own copy
/// control to `on_copy_text`, the transcript's clipboard sink; a file mention to
/// `on_open_file`, which opens the path in a file pane; and a sub-agent card's
/// controls to the pane-bound handlers that enter and stop the child. A surface
/// with no child handlers (`None`) simply draws the card's controls inert.
fn chat_action_relay(
    on_open_url: Rc<RefCell<dyn FnMut(String)>>,
    on_copy_text: Rc<RefCell<dyn FnMut(String)>>,
    on_insert_code_block: Rc<RefCell<dyn FnMut(Option<String>, String)>>,
    on_open_file: Rc<RefCell<dyn FnMut(String)>>,
    on_open_sub_agent: Option<Rc<RefCell<dyn FnMut(String)>>>,
    on_stop_sub_agent: Option<Rc<RefCell<dyn FnMut(String)>>>,
    on_stop_tool: Option<Rc<RefCell<dyn FnMut(String)>>>,
) -> impl FnMut(ChatAction) + 'static {
    move |action| match action {
        ChatAction::OpenUrl(url) => (on_open_url.borrow_mut())(url),
        ChatAction::CopyText(text) => (on_copy_text.borrow_mut())(text),
        ChatAction::InsertCodeBlock { language, code } => {
            (on_insert_code_block.borrow_mut())(language, code)
        }
        ChatAction::OpenFile(path) => (on_open_file.borrow_mut())(path),
        ChatAction::OpenSubAgent(child_id) => {
            if let Some(callback) = on_open_sub_agent.as_ref() {
                (callback.borrow_mut())(child_id);
            }
        }
        ChatAction::StopSubAgent(child_id) => {
            if let Some(callback) = on_stop_sub_agent.as_ref() {
                (callback.borrow_mut())(child_id);
            }
        }
        ChatAction::StopTool(call_id) => {
            if let Some(callback) = on_stop_tool.as_ref() {
                (callback.borrow_mut())(call_id);
            }
        }
        ChatAction::ShowOrigin(_) | ChatAction::RunCommand(_) | ChatAction::Custom(_) => {}
    }
}

/// Resolve a transcript file target against the pane's working directory,
/// keeping any `:line` / `:line:col` mention position the action carried.
/// Absolute paths are used as they are; relative paths resolve inside `cwd`.
pub(crate) fn resolve_chat_file_target(cwd: &str, path: &str) -> String {
    use goble_ui::path_util;
    let (raw_path, position) = goble_ui::elements::chat_content::split_file_position(path);
    let resolved = if path_util::is_absolute(raw_path) {
        raw_path.to_string()
    } else {
        path_util::join(cwd, raw_path)
    };
    match position {
        Some(goble_ui::elements::chat_content::FilePosition {
            line,
            column: Some(column),
        }) => format!("{resolved}:{line}:{column}"),
        Some(goble_ui::elements::chat_content::FilePosition { line, column: None }) => {
            format!("{resolved}:{line}")
        }
        None => resolved,
    }
}

/// This pane's own chat data, falling back to the global active view for a pane
/// that somehow has no entry yet (so the first frame still reads sane values).
pub(crate) fn pane_session_snapshot(state: &UiSnapshot, pane_id: u64) -> PaneChatSnapshot {
    state
        .pane_chat
        .get(&pane_id)
        .cloned()
        .unwrap_or_else(|| PaneChatSnapshot {
            conversation_id: state.selected_id.clone().unwrap_or_default(),
            messages: state.chat_messages.clone(),
            history_has_more: false,
            history_status: goble_ui::elements::HistoryLoadStatus::Idle,
            composer_draft: state.composer_draft.clone(),
            composer_path: state.composer_path.clone(),
            composer_focused: if pane_id == crate::state::SIDE_AGENT_PANE_ID {
                state.side_composer_focused
            } else {
                state.composer_focused
            },
            // A pane with no snapshot entry draws no connection line; it is only
            // ever a pane that has not been refreshed yet, never a viewer pane
            // whose state went missing.
            worker: None,
            composer_attachments: Vec::new(),
            side_origin: None,
            queued_insert: None,
            reveal: None,
            pending_ask: state.pending_ask.clone(),
            pending_command: None,
            command_selection: Rc::new(RefCell::new(0)),
            command_scroll: Rc::new(RefCell::new(goble_ui::ScrollState::default())),
            command_draft: Rc::new(RefCell::new(String::new())),
            command_caret: Rc::new(RefCell::new(0)),
            command_editor_scroll: Rc::new(RefCell::new(goble_ui::ScrollState::default())),
            command_editing: Rc::default(),
            command_follow_up: Rc::default(),
            command_follow_up_caret: Rc::default(),
            command_follow_up_scroll: Rc::default(),
            command_follow_up_focused: Rc::default(),
            queued_prompts: state.queued_prompts.clone(),
            queued_messages_collapsed: false,
            agent_busy: state.agent_busy,
            turn_status: goble_ui::TurnStatus::Idle,
            sub_agents: std::collections::HashMap::new(),
            running_work: Vec::new(),
            running_work_open: Rc::new(RefCell::new(false)),
            work_dock: Vec::new(),
            work_dock_phase: 0.0,
            turn_error: None,
            sub_agent_view: None,
            workflow_view: None,
            scroll: Rc::new(RefCell::new(goble_ui::ScrollState::following())),
            text_selection: Rc::new(RefCell::new(goble_ui::TranscriptSelection::default())),
            usage: Default::default(),
            usage_last_call: None,
            usage_calls: 0,
            context_input: None,
            context_breakdown: None,
            context_open: Rc::new(RefCell::new(false)),
            usage_context_window: None,
            usage_open: Rc::new(RefCell::new(false)),
            changed_files_open: Rc::new(RefCell::new(false)),
        })
}

#[cfg(test)]
mod relay_tests {
    use super::*;

    /// A file row's click reaches the pane's open-file handler, and a running
    /// command's Stop reaches the pane-bound stop handler: the transcript owns
    /// actions, never a second file/terminal implementation.
    #[test]
    fn a_chat_file_target_resolves_relative_paths_and_keeps_its_line_suffix() {
        assert_eq!(
            resolve_chat_file_target("/workspace", "crates/goble-ui/src/lib.rs:42"),
            "/workspace/crates/goble-ui/src/lib.rs:42"
        );
        assert_eq!(
            resolve_chat_file_target("/workspace", "/tmp/notes.md:7:3"),
            "/tmp/notes.md:7:3"
        );
        assert_eq!(
            resolve_chat_file_target("/workspace", "docs/notes.md"),
            "/workspace/docs/notes.md"
        );
        assert_eq!(
            resolve_chat_file_target(r"C:\work\project", r"src\lib.rs:42"),
            r"C:\work\project\src\lib.rs:42"
        );
        assert_eq!(
            resolve_chat_file_target(r"C:\work\project", r"\\server\share\lib.rs:7:3"),
            r"\\server\share\lib.rs:7:3"
        );
        assert_eq!(
            resolve_chat_file_target(r"C:\work\project", r"D:/other/lib.rs:2"),
            "D:/other/lib.rs:2",
            "an already-absolute drive path keeps its spelling"
        );
    }

    #[test]
    fn file_and_stop_actions_reach_the_apps_handlers() {
        let opened = Rc::new(RefCell::new(Vec::<String>::new()));
        let stopped = Rc::new(RefCell::new(Vec::<String>::new()));
        let inserted = Rc::new(RefCell::new(Vec::<(Option<String>, String)>::new()));
        let open_recorder = opened.clone();
        let stop_recorder = stopped.clone();
        let insert_recorder = inserted.clone();
        let noop = || Rc::new(RefCell::new(|_: String| {}));
        let mut relay = chat_action_relay(
            Rc::new(RefCell::new(|_: String| {})),
            noop(),
            Rc::new(RefCell::new(
                move |language: Option<String>, code: String| {
                    insert_recorder.borrow_mut().push((language, code));
                },
            )),
            Rc::new(RefCell::new(move |path: String| {
                open_recorder.borrow_mut().push(path);
            })),
            None,
            None,
            Some(Rc::new(RefCell::new(move |call_id: String| {
                stop_recorder.borrow_mut().push(call_id);
            }))),
        );

        relay(ChatAction::OpenFile("src/lib.rs".to_string()));
        relay(ChatAction::StopTool("call-1".to_string()));
        relay(ChatAction::InsertCodeBlock {
            language: Some("bash".to_string()),
            code: "cargo test".to_string(),
        });
        assert_eq!(
            opened.borrow().as_slice(),
            &["src/lib.rs".to_string()],
            "OpenFile reaches the pane's file opener"
        );
        assert_eq!(
            stopped.borrow().as_slice(),
            &["call-1".to_string()],
            "StopTool reaches the pane's stop handler"
        );
        assert_eq!(
            inserted.borrow().as_slice(),
            &[(Some("bash".to_string()), "cargo test".to_string())],
            "InsertCodeBlock reaches the composer's block insertion"
        );
    }
}
