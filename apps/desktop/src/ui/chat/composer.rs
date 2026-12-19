use std::cell::RefCell;
use std::rc::Rc;

use goble_ui::elements::{
    popover, slash_menu_open, AppContext, ComposerOverlay, Element, OverlayPanelState,
    ShortcutHint, SlashMenu,
};
use goble_ui::ChatComposer;

use crate::state::PaneControls;
use crate::terminal::{classify_input, InputClass};
use crate::ui::palette::slash_accept;

use super::super::{UiActions, UiSnapshot};
use super::pane_session_snapshot;

/// The rich input a terminal pane pins to the bottom of its pty.
///
/// It is the very [`ChatComposer`] the chat surface draws — one widget, the same
/// controls, the same send affordance (Enter submits), in the same place at the
/// bottom — wired to this pane's own session instead of a transcript's, the way
/// `ChatView`'s composer is wired for a chat pane.
///
/// Enter runs the draft as a shell command in this pane's own PTY — the same
/// thing the grid above the bar does with a line typed there, and the shell side
/// of the model the chat composer carries, where a `!`-prefixed draft is a
/// command. Cmd/Ctrl+Enter opens the pane's harness and starts a new
/// conversation; from there the agent view's composer takes prompts.
///
/// `focused` is the pane's decision, not the composer's: the shell pane's rich
/// input is the only place a command can be typed, so it holds the keyboard
/// whenever the pane is active and no full-screen program owns the screen.
///
/// The agent's own environment controls are left out deliberately (the harness
/// pill, the model selector and the attach button), because they describe a
/// turn this bar never runs. What it keeps above the editor is the shell's own
/// context: the working directory and the branch.
///
/// A command the harness suspended on is a card at the end of the pane's
/// output, in the shell view as in the agent view: leaving the agent view while
/// the turn is suspended keeps the decision in front of the user, and this
/// bar's own keys decide the same proposal.
pub(crate) fn build_terminal_composer(
    state: &UiSnapshot,
    actions: &UiActions,
    pane_id: u64,
    focused: bool,
    agent: Option<&'static goble_core::harness::HarnessSpec>,
    placeholder: String,
) -> (Box<dyn Element>, Rc<RefCell<OverlayPanelState>>) {
    let session = pane_session_snapshot(state, pane_id);
    let controls = state
        .pane_controls
        .get(&pane_id)
        .cloned()
        .unwrap_or_else(|| {
            PaneControls::new(
                state.selected_model.clone(),
                state.approval_mode,
                String::new(),
            )
        });
    // Where this pane's shell is: the host a submitted `ssh` line bound it to
    // (S1), read from the session the binding lives in rather than from a copy.
    // A pane at a local shell has no entry, so its bar draws no chip.
    let ssh_session = state.terminal.borrow().ssh_session(pane_id).cloned();

    let on_composer_change = actions.on_composer_change.clone();
    let on_composer_focus = actions.on_composer_focus_change.clone();
    let on_stop = actions.on_stop.clone();
    let on_command_decision = actions.on_command_decision.clone();
    let on_slash_move = actions.on_slash_move.clone();
    let on_slash_close = actions.on_slash_close.clone();
    let on_slash_dismiss = actions.on_slash_dismiss.clone();
    // The same two gestures drive the list itself, which this bar draws above
    // the composer rather than inside it.
    let on_slash_move_menu = on_slash_move.clone();
    let on_slash_close_menu = on_slash_close.clone();

    let on_activate_for_send = actions.on_pane_activate.clone();
    let on_run_shell_command = actions.on_run_shell_command.clone();
    let on_agent_prompt = actions.on_agent_prompt.clone();
    let agent_name = agent.map(|spec| spec.name);
    // The custom harness the bar is the prompt line of: its mark names the
    // agent in the footer, where a native turn would draw its model and
    // approval controls.
    let agent_harness = agent.map(|spec| spec.id);
    let on_activate_for_cmd = actions.on_pane_activate.clone();
    let on_harness_mode_for_cmd = actions.on_set_pane_harness_mode.clone();
    let on_cmd_enter = actions.on_cmd_enter.clone();
    let on_activate_for_focus = actions.on_pane_activate.clone();
    // A gesture on the bar's discrete controls (stop, a command row) names the
    // pane its control belongs to before the app-wide action runs: the stop and
    // the command list resolve the pane through `active_pane_id` when they fire,
    // and the bar was built for this pane, so it says which one that is.
    let on_activate_for_stop = actions.on_pane_activate.clone();
    let on_activate_for_slash = actions.on_pane_activate.clone();
    // The folder chip names the directory, not its whole path: the reference
    // shows the project's last segment over the editor.
    let folder_path = crate::state::display_path(&session.composer_path);
    let folder_label = std::path::Path::new(&folder_path)
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| folder_path.clone());

    let mut composer = ChatComposer::new()
        .with_value(session.composer_draft.clone())
        // The surface names what the line is for: the terminal builder hands a
        // plain shell "Run any command"; a CLI harness's prompt line keeps its
        // own "Message <agent>…" copy.
        .with_placeholder(placeholder)
        // The bar owns the pane's keyboard while the pane is active and the
        // screen still belongs to the shell; a background pane's input never
        // swallows the keys the active pane needs.
        .with_focused(focused)
        .with_enter_submits(!state.settings.send_with_cmd_enter)
        // A suspended command is a card over this bar: until the user decides,
        // the bar is not a typing surface, so typing cannot go to the shell
        // while the harness waits.
        .with_disabled(session.pending_command.is_some())
        // The rich input is the shell pane's only typing surface: a click on
        // the output above it must not blur the editor.
        .with_blur_on_outside_click(false)
        .with_caret(controls.caret.clone())
        .with_dir_label(folder_label)
        // Where the pane's shell is, when the `ssh` line the user submitted
        // bound it to a host: the chip over the editor names it, and a local
        // shell draws no chip at all.
        .with_ssh_session(ssh_session)
        .with_stop_visible(session.agent_busy)
        // The attach (`+`) card's app-owned state, when the bar offers one.
        .with_attach_menu_open(controls.attach_menu_open.clone())
        .with_attach_menu_highlight(controls.attach_menu_highlight.clone())
        // The shell's own context — this pane's working directory and its git
        // branch — rides above the editor: it describes the command line below
        // it, the way the shell prompt does.
        .with_context_above_editor(true)
        // The bar is the pane's own bottom surface, so it spans the pane: no
        // gutter of its own between the input and the pane's side edges.
        .with_edge_to_edge(true)
        // The bar is not a floating card: it is the pane's bottom band. The
        // outer box runs the pane's full width, square against the shell output
        // above it, and only its bottom corners carry the pane card's own radius
        // — the same radius `panes.rs` draws the panel with, so the band's bottom
        // follows the panel's rounded bottom. The inner input keeps its radius
        // and stretches with the band (the terminal composer, not the agent
        // one: this builder is the shell's).
        .with_bottom_band(crate::ui::panes::WINDOW_CORNER_RADIUS)
        // What the bar answers, written where the bar is: under a CLI agent the
        // bar is that agent's prompt line, so Enter is the whole instruction.
        // At a plain shell Cmd/Ctrl+Enter is the one gesture that leaves the
        // shell (it opens the agent on a new conversation).
        .with_hints(match agent_name {
            Some(name) => vec![ShortcutHint::new(&["↵"], format!("send to {name}"))],
            None => vec![ShortcutHint::new(&["⌘", "↵"], "new conversation")],
        })
        .with_on_change(move |text| (on_composer_change.borrow_mut())(text))
        .with_on_send(move |text| {
            (on_activate_for_send.borrow_mut())(pane_id);
            match agent {
                // A CLI agent owns the pane's screen: the rich input is its
                // prompt line, and the line goes to its own stdin exactly as
                // warp-new's rich input does. The agent answers in its native
                // TUI above the bar.
                Some(_) => (on_agent_prompt.borrow_mut())(pane_id, text),
                // No agent: Enter at the shell's bar runs the draft as a command
                // in this pane's own PTY — the shell's side of the warp-new
                // input model, where the agent composer's `!cmd` is the same
                // thing.
                None => {
                    if let Some(InputClass::TerminalCommand(command)) = classify_input(&text, false)
                    {
                        (on_run_shell_command.borrow_mut())(pane_id, command);
                    }
                }
            }
        })
        .with_on_cmd_enter(move |text| {
            // Cmd/Ctrl+Enter starts a new conversation here, the same gesture
            // the chat pane's composer carries.
            (on_activate_for_cmd.borrow_mut())(pane_id);
            (on_harness_mode_for_cmd.borrow_mut())(pane_id, true);
            (on_cmd_enter.borrow_mut())(text);
        })
        .with_on_focus_change(move |focused| {
            if focused {
                (on_activate_for_focus.borrow_mut())(pane_id);
            }
            (on_composer_focus.borrow_mut())(focused);
        })
        .with_on_stop(move || {
            (on_activate_for_stop.borrow_mut())(pane_id);
            (on_stop.borrow_mut())()
        });
    // A CLI harness owns its own model and approval policy, so its footer shows
    // the harness's mark (the name of what answers) where the native agent's
    // surface shows the model switcher. The hint above the editor names the
    // same agent, and the mark's tooltip names it again.
    if let Some(harness) = agent_harness {
        composer = composer.with_agent_harness(harness);
    }
    // A suspended command is the bar while it lasts: the same approval
    // surface the agent view draws, answering the same decision handler.
    if let Some(proposal) = session.pending_command.clone() {
        composer = composer.with_proposal(proposal);
    }
    composer = composer
        .with_proposal_selection(session.command_selection.clone())
        .with_on_decision(move |outcome| (on_command_decision.borrow_mut())(pane_id, outcome));

    // The bar's own band: `/` lists the harness's commands, `$` its skills and
    // `@` the paths under the working directory, narrowed by what was typed
    // after the prefix. The same band the agent view draws, in place.
    let draft_commands =
        crate::ui::palette::draft_commands(state, actions, &session.composer_draft);
    let draft_query = crate::ui::palette::draft_query(&session.composer_draft).unwrap_or_default();
    let slash_filtered = crate::ui::palette::matching_slash_commands(&draft_commands, &draft_query);
    let slash_items = crate::ui::palette::slash_items(&slash_filtered);
    let on_composer_insert = actions.on_composer_insert.clone();
    let accept = Rc::new(RefCell::new(crate::ui::palette::slash_accept(
        slash_filtered.clone(),
        on_slash_close,
        on_composer_insert.clone(),
    )));
    composer = composer
        .with_slash_menu(
            slash_items.clone(),
            controls.slash_index.clone(),
            controls.slash_dismissed.clone(),
        )
        .with_on_slash_move(move |index| (on_slash_move.borrow_mut())(index))
        .with_on_slash_accept(move |index| {
            (on_activate_for_slash.borrow_mut())(pane_id);
            (accept.borrow_mut())(index);
        })
        .with_on_slash_dismiss(move || (on_slash_dismiss.borrow_mut())());

    // Modal editing is the user's choice, and the mode state is this pane's own
    // (see `PaneControls::vim`).
    if state.vim_mode {
        composer = composer.with_vim(controls.vim.clone());
    }
    // The app's system clipboard serves both the vim registers (`"+y`) and the
    // plain copy/cut/paste chords: Cmd/Ctrl+V into the shell's rich input must
    // insert the clipboard, not fall through to the key encoder.
    composer = composer.with_clipboard(actions.clipboard.clone());

    // warp-new context pills, the shell's own two: this pane's working
    // directory and its git branch, each routing to this pane's controls. There
    // is no harness pill and no model here — a shell command runs on neither;
    // both belong to the agent view this bar opens with Cmd/Ctrl+Enter, which
    // shows the harness at the top and the model under its editor.
    if let Some(context) = state.composer_context.get(&pane_id) {
        let on_select_harness = actions.on_select_harness.clone();
        if !context.harness_label.trim().is_empty() {
            let harness_ids = context.harness_ids.clone();
            composer = composer
                .with_harness_label(context.harness_label.clone())
                .with_harness_icon(context.harness_icon);
            if !context.harness_items.is_empty() {
                composer = composer
                    .with_harness_menu(
                        context.harness_items.clone(),
                        context.harness_menu_open.clone(),
                        move |idx| {
                            if let Some(id) = harness_ids.get(idx) {
                                if !id.is_empty() {
                                    (on_select_harness.borrow_mut())(pane_id, id.clone());
                                }
                            }
                        },
                    )
                    .with_harness_submenu_state(
                        context.harness_submenu_index.clone(),
                        context.harness_submenu_highlight.clone(),
                        context.harness_submenu_keyboard.clone(),
                    );
            }
        }
        let dir_ids = context.dir_ids.clone();
        let on_select_dir = actions.on_select_dir.clone();
        let on_bind_project = actions.on_bind_project.clone();
        let on_clear_project = actions.on_clear_project.clone();
        composer = composer.with_dir_menu(
            context.dir_items.clone(),
            context.dir_menu_open.clone(),
            move |idx| {
                let Some(id) = dir_ids.get(idx) else {
                    return;
                };
                if id.as_str() == crate::ui::COMPOSER_NEW_PROJECT {
                    (on_bind_project.borrow_mut())();
                } else if id.as_str() == crate::ui::COMPOSER_CLEAR_PROJECT {
                    (on_clear_project.borrow_mut())();
                } else {
                    (on_select_dir.borrow_mut())(pane_id, id.clone());
                }
            },
        );
        composer = composer.with_dir_menu_scroll(context.dir_menu_scroll.clone());
        composer = composer.with_dir_menu_highlight(context.dir_menu_highlight.clone());
        if !context.branch_label.is_empty() {
            let branch_ids = context.branch_ids.clone();
            let on_select_branch = actions.on_select_branch.clone();
            composer = composer
                .with_branch_label(context.branch_label.clone())
                .with_branch_menu(
                    context.branch_items.clone(),
                    context.branch_menu_open.clone(),
                    move |idx| {
                        if let Some(id) = branch_ids.get(idx) {
                            // The header has no id; the worktree row carries
                            // its own action, so only real branches route here.
                            if !id.is_empty() && id != crate::ui::COMPOSER_NEW_WORKTREE {
                                (on_select_branch.borrow_mut())(pane_id, id.clone());
                            }
                        }
                    },
                )
                .with_branch_menu_highlight(context.branch_menu_highlight.clone());
        }
        if let Some(diff) = context.diff.clone() {
            let open = actions.on_diff_panel.clone();
            composer = composer
                .with_diff_menu(diff, context.diff_menu_open.clone())
                .with_diff_menu_scroll(context.diff_menu_scroll.clone())
                .with_diff_open(move |file| {
                    (open.borrow_mut())(pane_id, crate::ui::DiffPanelAction::Open(file))
                });
        }
    }

    // The command list the draft is typing is drawn over the whole bar, above
    // it — over the instruction strip the composer carries at its bottom — the
    // way grok-build puts it over the prompt.
    let composer = composer.finish();
    let overlay = Rc::new(RefCell::new(OverlayPanelState::default()));
    if session.pending_command.is_some()
        || !slash_menu_open(&session.composer_draft, *controls.slash_dismissed.borrow())
    {
        return (composer, overlay);
    }
    // The card is one of the window's menus: opening it dismisses any other
    // menu, a press outside it closes it, and the pointer over its rows belongs
    // to it (the composer's draft keeps it open until dismissed otherwise).
    let dismiss = controls.slash_dismissed.clone();
    let slash_close: goble_ui::elements::MenuClose =
        Rc::new(RefCell::new(move || *dismiss.borrow_mut() = true));
    let menu = SlashMenu::new(slash_items, controls.slash_index.clone())
        .with_scroll(controls.slash_scroll.clone())
        .with_menu("composer.slash", slash_close)
        .with_on_move(move |index| (on_slash_move_menu.borrow_mut())(index))
        .with_on_accept(slash_accept(
            slash_filtered,
            on_slash_close_menu,
            on_composer_insert,
        ));
    // The card is an overlay anchored above the input, exactly like the chat
    // view's composer panels: the bar keeps the composer's own height and the
    // shell's pty keeps every row it had, whether the list is up or down.
    let overlay = Rc::new(RefCell::new(OverlayPanelState::default()));
    let composer = ComposerOverlay::new(composer, Some(menu.finish()))
        .with_gap(popover::GAP)
        .with_shared_state(Rc::clone(&overlay))
        .finish();
    (composer, overlay)
}
/// The approval card for the command this pane's harness is suspended on, with
/// the height the pane reserves for it so its pty keeps the rows it can see.
/// The card closes the shell's output exactly where the command would run, so a
/// turn suspended behind it stays visible after the user leaves the agent view
/// for the shell.
pub(crate) struct PendingApproval {
    pub element: Box<dyn Element>,
    pub height: f32,
}

pub(crate) fn build_pending_approval(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
    pane_id: u64,
) -> Option<PendingApproval> {
    use goble_ui::theme::SpacingToken;

    let session = pane_session_snapshot(state, pane_id);
    let proposal = session.pending_command.as_ref()?;
    let on_command_decision = actions.on_command_decision.clone();
    let handler: goble_ui::elements::DecisionHandler = Rc::new(RefCell::new(
        move |outcome: goble_ui::elements::DecisionOutcome| {
            (on_command_decision.borrow_mut())(pane_id, outcome);
        },
    ));
    let element = goble_ui::elements::command_approval_card(
        proposal,
        &goble_ui::elements::CommandApprovalState {
            selection: session.command_selection.clone(),
            scroll: session.command_scroll.clone(),
            editor_scroll: session.command_editor_scroll.clone(),
            draft: session.command_draft.clone(),
            caret: session.command_caret.clone(),
            editing: session.command_editing.clone(),
            follow_up: session.command_follow_up.clone(),
            follow_up_caret: session.command_follow_up_caret.clone(),
            follow_up_scroll: session.command_follow_up_scroll.clone(),
            follow_up_focused: session.command_follow_up_focused.clone(),
            // A terminal pane has no follow-up input of its own while the
            // command waits, so the card always holds the keyboard.
            field_focused: true,
        },
        Some(handler),
        app,
    );
    // The reference card's own bands: the icon/title header, the command
    // block (the editor's line count when it is open, the highlighted code
    // otherwise), the DECISION label and rows, the follow-up editor a No
    // variant opens, and the footer. The pane reserves the height so its pty
    // keeps the rows it can see; the card itself still caps and scrolls.
    let sm = app.theme.spacing_px(SpacingToken::Sm);
    let md = app.theme.spacing_px(SpacingToken::Md);
    let decisions = proposal.decisions();
    let rows = decisions.len();
    let variants =
        (18.0 + rows as f32 * 31.0 + 4.0).clamp(24.0, goble_ui::elements::APPROVAL_BODY_MAX_HEIGHT);
    let lines = session.command_draft.borrow().matches('\n').count() + 1;
    let editor =
        (lines as f32 * 18.0 + 18.0).clamp(38.0, goble_ui::elements::APPROVAL_EDITOR_MAX_HEIGHT);
    let selected = *session.command_selection.borrow();
    let selected_is_deny = decisions
        .get(selected % rows.max(1))
        .is_some_and(|variant| variant.is_deny());
    let follow_up = if selected_is_deny { 34.0 + md } else { 0.0 };
    let header = md + 20.0 + sm;
    let footer = 6.0 + 28.0 + 8.0;
    let height = header + editor + variants + follow_up + footer + sm;
    Some(PendingApproval { element, height })
}
