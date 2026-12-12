//! The inline decision card (command approval and question decisions).
//!
//! When the harness suspends on a command — or asks a question with suggested
//! decisions — the request is part of the conversation: the card closes the
//! agent's output exactly where the command would run, and the turn stays
//! suspended until the user decides. It scrolls with the transcript instead of
//! pinning to the input.
//!
//! The card is the reference's decision composer: a bordered surface with an
//! icon + question header, an optional mono command/question block, numbered
//! decision rows (1–4), and a footer with the microphone, Skip and the primary
//! Submit control. The command block is syntax-coloured and click-to-edit. A
//! refusal focuses the follow-up editor, so "No" is an instruction to the
//! agent, not a dead end.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::elements::{
    AppContext, Axis, Border, Button, ButtonVariant, Code, ComposerButton, ConstrainedBox,
    Container, CrossAxisAlignment, EdgeInsets, Element, Expanded, Fill, Flex, HoverRow, Icon,
    KeyHandler, MainAxisAlignment, MainAxisSize, Padding, ScrollState, Scrollable, Text, TextArea,
    Tooltip,
};
use crate::event::ModifiersState;
use crate::platform::text_atlas::FontWeight;
use crate::theme::{ColorToken, SpacingToken};

use super::chat_composer::{
    CommandProposalUi, DecisionBlock, DecisionKind, DecisionOutcome, DecisionRequestUi,
    DecisionScope, DecisionVariant,
};

pub use super::chat_composer::{command_decision_variants, command_program, deny_variant};

/// The tallest the decision list grows before it scrolls. A long list of
/// variants is read in place without growing the card past a terminal pane.
pub const APPROVAL_BODY_MAX_HEIGHT: f32 = 180.0;

/// The tallest the editable command grows before it scrolls. A script with a
/// few lines still reads whole; a longer one keeps the card's height stable.
pub const APPROVAL_EDITOR_MAX_HEIGHT: f32 = 140.0;

/// The tallest the refusal/follow-up editor grows before it scrolls.
pub const APPROVAL_FOLLOW_UP_MAX_HEIGHT: f32 = 96.0;

/// Where a decision on the request goes: one [`DecisionOutcome`] per Submit or
/// Skip. The app turns it into the harness's `CommandDecision` (or a question
/// answer) and applies the variant's scope to the policy that owns it.
pub type DecisionHandler = Rc<RefCell<dyn FnMut(DecisionOutcome) + 'static>>;

/// The app-owned state the card edits through.
///
/// Every handle is owned outside the element, because the card is rebuilt every
/// frame: the selected variant, the viewports, the command text and where its
/// caret sits all have to survive that rebuild.
#[derive(Clone)]
pub struct CommandApprovalState {
    /// The decision row the card opened on.
    pub selection: Rc<RefCell<usize>>,
    /// The decision list's viewport.
    pub scroll: Rc<RefCell<ScrollState>>,
    /// The editable command's viewport.
    pub editor_scroll: Rc<RefCell<ScrollState>>,
    /// The command the user will run, seeded from the selected candidate and
    /// changed by typing.
    pub draft: Rc<RefCell<String>>,
    /// The insertion beam's character index into `draft`.
    pub caret: Rc<RefCell<usize>>,
    /// Whether the command block is open for editing. Clicking the block turns
    /// this on; the block reads as highlighted code until then.
    pub editing: Rc<RefCell<bool>>,
    /// The "tell the agent what to do instead" text a No variant carries.
    pub follow_up: Rc<RefCell<String>>,
    pub follow_up_caret: Rc<RefCell<usize>>,
    pub follow_up_scroll: Rc<RefCell<ScrollState>>,
    /// Whether the follow-up editor holds the keyboard. Selecting a No variant
    /// turns this on; selecting an allow variant turns it off.
    pub follow_up_focused: Rc<RefCell<bool>>,
    /// Whether the card takes the decision keys. The card is the pane's only
    /// typing surface while a request waits, so this stays on; a host that also
    /// draws a rich input hides that input instead of sharing the keys.
    pub field_focused: bool,
}

impl CommandApprovalState {
    pub fn new(
        selection: Rc<RefCell<usize>>,
        scroll: Rc<RefCell<ScrollState>>,
        editor_scroll: Rc<RefCell<ScrollState>>,
        draft: Rc<RefCell<String>>,
        caret: Rc<RefCell<usize>>,
    ) -> Self {
        Self {
            selection,
            scroll,
            editor_scroll,
            draft,
            caret,
            editing: Rc::default(),
            follow_up: Rc::default(),
            follow_up_caret: Rc::default(),
            follow_up_scroll: Rc::default(),
            follow_up_focused: Rc::default(),
            field_focused: true,
        }
    }
}

impl Default for CommandApprovalState {
    fn default() -> Self {
        Self {
            selection: Rc::new(RefCell::new(0)),
            scroll: Rc::new(RefCell::new(ScrollState::default())),
            editor_scroll: Rc::new(RefCell::new(ScrollState::default())),
            draft: Rc::new(RefCell::new(String::new())),
            caret: Rc::new(RefCell::new(0)),
            editing: Rc::default(),
            follow_up: Rc::default(),
            follow_up_caret: Rc::default(),
            follow_up_scroll: Rc::default(),
            follow_up_focused: Rc::default(),
            field_focused: true,
        }
    }
}

/// The approval card for `proposal`: the reference's decision composer. The
/// proposal's command is the optional block; the default variants are the four
/// reference decisions.
pub fn command_approval_card(
    proposal: &CommandProposalUi,
    state: &CommandApprovalState,
    on_decision: Option<DecisionHandler>,
    app: &AppContext,
) -> Box<dyn Element> {
    decision_card(&proposal.decision_request(), state, on_decision, app)
}

/// The same card for any decision request: a command approval or a question
/// with variants. `state` is the app-owned editing state, so a variant picked
/// before the per-frame rebuild is still the picked one and an edit survives
/// the next frame.
pub fn decision_card(
    request: &DecisionRequestUi,
    state: &CommandApprovalState,
    on_decision: Option<DecisionHandler>,
    app: &AppContext,
) -> Box<dyn Element> {
    let sm = app.theme.spacing_px(SpacingToken::Sm);
    let md = app.theme.spacing_px(SpacingToken::Md);

    let id = request.id.clone();
    let variants = request.variants.clone();
    let command = request.command_text().unwrap_or_default().to_string();
    let selection = state.selection.clone();
    let draft = state.draft.clone();
    let caret = state.caret.clone();
    let editor_scroll = state.editor_scroll.clone();
    let follow_up = state.follow_up.clone();
    let follow_up_focused = state.follow_up_focused.clone();
    let editing = state.editing.clone();

    let selected = selected_index(request, &state.selection);
    // One card instance settles one decision: a double click, or a click after
    // Enter already fired, cannot report the same choice twice. The app clears
    // the card on the first outcome, and the next rebuild starts fresh.
    let decided: Rc<Cell<bool>> = Rc::default();

    // Submit reads the live draft and follow-up when the click (or Enter)
    // lands, so an edit made in this same frame is what gets reported. The
    // selected variant decides whether the command travels with it.
    let submit: Rc<RefCell<dyn FnMut()>> = {
        let handler = on_decision.clone();
        let id = id.clone();
        let variants = variants.clone();
        let selection = selection.clone();
        let draft = draft.clone();
        let follow_up = follow_up.clone();
        let decided = decided.clone();
        Rc::new(RefCell::new(move || {
            let Some(cb) = handler.as_ref() else {
                return;
            };
            if decided.replace(true) {
                return;
            }
            let Some(variant) = variants.get(*selection.borrow() % variants.len().max(1)) else {
                return;
            };
            let follow_up = follow_up.borrow().trim().to_string();
            (cb.borrow_mut())(DecisionOutcome {
                request_id: id.clone(),
                command: variant
                    .is_allow()
                    .then(|| draft.borrow().clone())
                    .unwrap_or_default(),
                variant: variant.clone(),
                follow_up,
                dismissed: false,
            });
        }))
    };

    // Skip dismisses the request. The host still has to resume the suspended
    // turn, so the outcome is the refusal path without a chosen variant.
    let skip: Rc<RefCell<dyn FnMut()>> = {
        let handler = on_decision.clone();
        let id = id.clone();
        let decided = decided.clone();
        Rc::new(RefCell::new(move || {
            if decided.replace(true) {
                return;
            }
            if let Some(cb) = handler.as_ref() {
                (cb.borrow_mut())(DecisionOutcome {
                    request_id: id.clone(),
                    // Skip is not a variant choice; the host maps it to the
                    // same refusal the harness understands.
                    variant: super::chat_composer::deny_variant(),
                    command: String::new(),
                    follow_up: String::new(),
                    dismissed: true,
                });
            }
        }))
    };

    // Header: the request's icon, its question title, nothing else. The
    // controls live in the footer, where the reference puts them.
    let icon = match request.block {
        Some(DecisionBlock::Command { .. }) | None => "terminal-input",
        Some(DecisionBlock::Question { .. }) => "message-chat-square",
    };
    let header = Padding::new(
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(sm)
            .with_child(
                Icon::new(icon)
                    .with_size(15.0)
                    .with_theme_color(ColorToken::Accent, app)
                    .finish(),
            )
            .with_child(
                Expanded::new(
                    Text::new(request.title.clone())
                        .with_theme_color(ColorToken::Text, app)
                        .with_font_size(13.0)
                        .with_weight(FontWeight::SemiBold)
                        .with_max_lines(2)
                        .finish(),
                )
                .finish(),
            )
            .finish(),
        EdgeInsets::new(md, md, md, sm),
    )
    .finish();

    // The command/question block is optional per variant set. A command is
    // highlighted mono code at rest and an editor on click; a question is
    // prose. Both sit in the same inset within the card.
    let block: Option<Box<dyn Element>> = request.block.as_ref().map(|block| {
        let body = match block {
            DecisionBlock::Command { .. } => command_block(
                &draft,
                &caret,
                &editor_scroll,
                &editing,
                &follow_up_focused,
                &submit,
                app,
            ),
            DecisionBlock::Question { question } => Padding::new(
                Text::new(question.clone())
                    .with_theme_color(ColorToken::Text, app)
                    .with_font_size(12.5)
                    .with_line_height(1.45)
                    .finish(),
                EdgeInsets::new(md, sm, md, sm),
            )
            .finish(),
        };
        Padding::new(body, EdgeInsets::new(md, 0.0, md, sm)).finish()
    });

    // The numbered decision rows. One is active at rest; a click or digit
    // picks another. The list scrolls once it outgrows the card.
    let mut rows = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(2.0);
    for (index, variant) in variants.iter().enumerate() {
        let is_selected = index == selected;
        rows = rows.with_child(decision_row(
            variant,
            index,
            is_selected,
            &selection,
            &follow_up_focused,
            &editing,
            app,
        ));
    }
    let decision_label = Text::new("DECISION")
        .with_theme_color(ColorToken::Muted, app)
        .with_font_size(10.0)
        .with_weight(FontWeight::SemiBold)
        .finish();
    let decision_list = Padding::new(
        Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(sm)
            .with_child(Padding::new(decision_label, EdgeInsets::new(2.0, 0.0, 0.0, 2.0)).finish())
            .with_child(
                ConstrainedBox::new(
                    Scrollable::new(rows.finish(), Axis::Vertical)
                        .with_state(state.scroll.clone())
                        .with_fit_content(true)
                        .finish(),
                )
                .with_min_height(24.0)
                .with_max_height(APPROVAL_BODY_MAX_HEIGHT)
                .finish(),
            )
            .finish(),
        EdgeInsets::new(md, 0.0, md, sm),
    )
    .finish();

    // A No variant opens the follow-up editor under the decisions. It is the
    // place to tell the agent what to do instead; Submit carries its text.
    let follow_up_editor = follow_up_editor(
        &follow_up,
        &state.follow_up_caret,
        &state.follow_up_scroll,
        &follow_up_focused,
        &submit,
        app,
    );
    let follow_up_open = request
        .variants
        .get(selected)
        .is_some_and(|variant| variant.is_deny());
    let follow_up_block = follow_up_open
        .then(|| Padding::new(follow_up_editor, EdgeInsets::new(md, 0.0, md, sm)).finish());

    let footer = decision_footer(&skip, &submit, app);

    let mut column = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(header);
    if let Some(block) = block {
        column = column.with_child(block);
    }
    column = column.with_child(decision_list);
    if let Some(follow_up) = follow_up_block {
        column = column.with_child(follow_up);
    }
    column = column.with_child(footer);

    // Escape dismisses (or leaves the editor); digits pick a row unless a text
    // field owns the key; Enter submits from the card, while the editor itself
    // keeps Enter for submit and Shift+Enter for a newline.
    let key_handler = {
        let field_focused = state.field_focused;
        let skip = skip.clone();
        let submit = submit.clone();
        let selection = state.selection.clone();
        let variants = variants.clone();
        let editing = state.editing.clone();
        let follow_up_focused = state.follow_up_focused.clone();
        move |key: &str, modifiers: ModifiersState| -> bool {
            if !field_focused || modifiers.command || modifiers.ctrl || modifiers.alt {
                return false;
            }
            match key {
                "Escape" => {
                    if *follow_up_focused.borrow() {
                        *follow_up_focused.borrow_mut() = false;
                        return true;
                    }
                    if *editing.borrow() {
                        *editing.borrow_mut() = false;
                        return true;
                    }
                    (skip.borrow_mut())();
                    true
                }
                "Enter" => {
                    // The open text field's own submit carries the decision, so
                    // the card must not take Enter before the field sees it.
                    if *editing.borrow() || *follow_up_focused.borrow() {
                        return false;
                    }
                    (submit.borrow_mut())();
                    true
                }
                "ArrowUp" | "ArrowDown" => {
                    if *editing.borrow() || *follow_up_focused.borrow() || variants.is_empty() {
                        return false;
                    }
                    let count = variants.len();
                    let step = if key == "ArrowUp" { -1 } else { 1 };
                    let next =
                        (*selection.borrow() as isize + step).rem_euclid(count as isize) as usize;
                    *selection.borrow_mut() = next;
                    if variants[next].is_deny() {
                        *follow_up_focused.borrow_mut() = true;
                    }
                    true
                }
                _ if key.len() == 1 => {
                    // A focused editor owns the digits: they are text, not a
                    // row's number.
                    if *editing.borrow() || *follow_up_focused.borrow() {
                        return false;
                    }
                    let Some(digit) = key.chars().next().and_then(|c| c.to_digit(10)) else {
                        return false;
                    };
                    let index = digit as usize;
                    if (1..=variants.len()).contains(&index) {
                        *selection.borrow_mut() = index - 1;
                        if variants[index - 1].is_deny() {
                            *follow_up_focused.borrow_mut() = true;
                        }
                        return true;
                    }
                    false
                }
                _ => false,
            }
        }
    };

    // The card is the reference's bordered surface: the transcript's own
    // background shows through around it, the hairline and radius bound it.
    KeyHandler::new(
        Container::new(column.finish())
            .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
            .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
            .with_corner_radius(app.theme.radius_px())
            .finish(),
        key_handler,
    )
    .finish()
}

fn selected_index(request: &DecisionRequestUi, selection: &Rc<RefCell<usize>>) -> usize {
    match request.variants.len() {
        0 => 0,
        len => *selection.borrow() % len,
    }
}

/// The command block: highlighted mono code at rest (click to edit) or the
/// focused text field while editing. Both share the same inset card so the
/// block does not jump when the mode changes.
fn command_block(
    draft: &Rc<RefCell<String>>,
    caret: &Rc<RefCell<usize>>,
    editor_scroll: &Rc<RefCell<ScrollState>>,
    editing: &Rc<RefCell<bool>>,
    follow_up_focused: &Rc<RefCell<bool>>,
    submit: &Rc<RefCell<dyn FnMut()>>,
    app: &AppContext,
) -> Box<dyn Element> {
    let is_editing = *editing.borrow();
    let command = draft.borrow().clone();
    let body: Box<dyn Element> = if is_editing {
        let field = TextArea::new()
            .with_value(command)
            .with_placeholder("Type a command to run…")
            .with_multiline(true)
            .with_line_height(1.45)
            .with_min_height(0.0)
            .with_full_width(true)
            .with_focused(true)
            .with_blur_on_outside_click(false)
            .with_caret(caret.clone())
            .with_scroll_state(editor_scroll.clone())
            .with_on_change({
                let draft = draft.clone();
                move |text| *draft.borrow_mut() = text
            })
            .with_on_submit({
                let submit = submit.clone();
                move |_modifiers: ModifiersState| (submit.borrow_mut())()
            })
            .finish();
        ConstrainedBox::new(
            Scrollable::new(field, Axis::Vertical)
                .with_state(editor_scroll.clone())
                .with_fit_content(true)
                .finish(),
        )
        .with_min_height(26.0)
        .with_max_height(APPROVAL_EDITOR_MAX_HEIGHT)
        .finish()
    } else {
        let code = Code::new(command)
            .with_font_size(12.0)
            .with_line_height(1.5)
            .with_theme_color(ColorToken::Text, app)
            .with_highlight("bash")
            .finish();
        let edit_hint = Text::new("click to edit")
            .with_theme_color(ColorToken::Muted, app)
            .with_font_size(10.0)
            .with_max_lines(1)
            .finish();
        let row = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Start)
            .with_spacing(8.0)
            .with_child(
                Text::new("$")
                    .with_theme_color(ColorToken::Muted, app)
                    .with_font_size(12.0)
                    .finish(),
            )
            .with_child(Expanded::new(code).finish())
            .with_child(edit_hint)
            .finish();
        let click = {
            let editing = editing.clone();
            let follow_up_focused = follow_up_focused.clone();
            Rc::new(RefCell::new(move || {
                *editing.borrow_mut() = true;
                *follow_up_focused.borrow_mut() = false;
            }))
        };
        HoverRow::new(Padding::new(row, EdgeInsets::new(10.0, 8.0, 10.0, 8.0)).finish())
            .with_fill_width()
            .with_corner_radius(5.0)
            .with_on_click(move || (click.borrow_mut())())
            .finish()
    };
    Container::new(body)
        .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
        .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
        .with_corner_radius(6.0)
        .finish()
}

/// The follow-up editor a No variant opens.
fn follow_up_editor(
    follow_up: &Rc<RefCell<String>>,
    caret: &Rc<RefCell<usize>>,
    scroll: &Rc<RefCell<ScrollState>>,
    focused: &Rc<RefCell<bool>>,
    submit: &Rc<RefCell<dyn FnMut()>>,
    app: &AppContext,
) -> Box<dyn Element> {
    // Keep the beam at the end of any text the host seeded.
    let end = follow_up.borrow().chars().count();
    if *caret.borrow() > end {
        *caret.borrow_mut() = end;
    }
    let field = TextArea::new()
        .with_value(follow_up.borrow().clone())
        .with_placeholder("Tell the agent what to do instead…")
        .with_multiline(true)
        .with_line_height(1.4)
        .with_min_height(34.0)
        .with_full_width(true)
        .with_focused(*focused.borrow())
        .with_blur_on_outside_click(false)
        .with_caret(caret.clone())
        .with_scroll_state(scroll.clone())
        .with_on_change({
            let follow_up = follow_up.clone();
            let focused = focused.clone();
            move |text| {
                *follow_up.borrow_mut() = text;
                *focused.borrow_mut() = true;
            }
        })
        .with_on_submit({
            let submit = submit.clone();
            move |_modifiers: ModifiersState| (submit.borrow_mut())()
        })
        .finish();
    ConstrainedBox::new(
        Scrollable::new(field, Axis::Vertical)
            .with_state(scroll.clone())
            .with_fit_content(true)
            .finish(),
    )
    .with_min_height(34.0)
    .with_max_height(APPROVAL_FOLLOW_UP_MAX_HEIGHT)
    .finish()
}

/// One decision row: its number in a keycap and the label, with the active row
/// carrying the accent. The whole row is the hit target.
fn decision_row(
    variant: &DecisionVariant,
    index: usize,
    is_selected: bool,
    selection: &Rc<RefCell<usize>>,
    follow_up_focused: &Rc<RefCell<bool>>,
    editing: &Rc<RefCell<bool>>,
    app: &AppContext,
) -> Box<dyn Element> {
    let number = Container::new(
        Text::new(format!("{}", index + 1))
            .with_theme_color(
                if is_selected {
                    ColorToken::Accent
                } else {
                    ColorToken::Muted
                },
                app,
            )
            .with_font_size(10.5)
            .with_weight(FontWeight::Medium)
            .finish(),
    )
    .with_background(Fill::Solid(app.theme.color(ColorToken::Bg)))
    .with_border(
        Border::all(1.0).with_border_color(app.theme.color(if is_selected {
            ColorToken::Accent
        } else {
            ColorToken::Border
        })),
    )
    .with_corner_radius(4.0)
    .with_padding(EdgeInsets::new(7.0, 2.0, 7.0, 2.0))
    .finish();
    let row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(10.0)
        .with_child(number)
        .with_child(
            Expanded::new(
                Text::new(variant.label.clone())
                    .with_theme_color(
                        if is_selected {
                            ColorToken::Text
                        } else {
                            ColorToken::Muted
                        },
                        app,
                    )
                    .with_font_size(12.5)
                    .finish(),
            )
            .finish(),
        )
        .finish();

    let selection = selection.clone();
    let follow_up_focused = follow_up_focused.clone();
    let editing = editing.clone();
    let variant = variant.clone();
    // Clicking a row selects it. A refusal then opens its follow-up editor so
    // the user can type the instruction without another click.
    let on_click = move || {
        *selection.borrow_mut() = index;
        *editing.borrow_mut() = false;
        *follow_up_focused.borrow_mut() = variant.is_deny();
    };
    let row = HoverRow::new(Padding::new(row, EdgeInsets::new(9.0, 7.0, 9.0, 7.0)).finish())
        .with_fill_width()
        .with_selected(is_selected)
        .with_corner_radius(5.0)
        .with_on_click(on_click)
        .finish();
    Container::new(row)
        .with_background(Fill::Solid(if is_selected {
            app.theme.color(ColorToken::Selected)
        } else {
            app.theme.color(ColorToken::Surface)
        }))
        .with_border(
            Border::all(1.0).with_border_color(app.theme.color(if is_selected {
                ColorToken::Accent
            } else {
                ColorToken::Border
            })),
        )
        .with_corner_radius(5.0)
        .with_padding_uniform(1.0)
        .finish()
}

/// Footer: the microphone on the left, Skip and the primary Submit on the
/// right. No Run/Reject labels live anywhere on this surface.
fn decision_footer(
    skip: &Rc<RefCell<dyn FnMut()>>,
    submit: &Rc<RefCell<dyn FnMut()>>,
    app: &AppContext,
) -> Box<dyn Element> {
    let mic = ComposerButton::new(
        Icon::new("mic")
            .with_size(14.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_height(26.0)
    .with_h_pad(8.0)
    .with_outline(false)
    .with_on_click(|| {})
    .finish();
    let mic = Tooltip::new(mic, "Voice input".to_string()).finish();

    let skip_button = {
        let skip = skip.clone();
        ComposerButton::new(
            Text::new("Skip")
                .with_theme_color(ColorToken::Muted, app)
                .with_font_size(12.0)
                .finish(),
        )
        .with_height(26.0)
        .with_h_pad(10.0)
        .with_outline(false)
        .with_on_click(move || (skip.borrow_mut())())
        .finish()
    };
    let submit_button = {
        let submit = submit.clone();
        Button::new(
            Flex::row()
                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                .with_spacing(6.0)
                .with_child(
                    Text::new("Submit")
                        .with_theme_color(ColorToken::Bg, app)
                        .with_font_size(12.0)
                        .with_weight(FontWeight::Medium)
                        .finish(),
                )
                .with_child(
                    Icon::new("key-return")
                        .with_size(11.0)
                        .with_theme_color(ColorToken::Bg, app)
                        .finish(),
                )
                .finish(),
        )
        .with_variant(ButtonVariant::Primary)
        .with_on_click(move || (submit.borrow_mut())())
        .finish()
    };

    Padding::new(
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_main_axis_alignment(MainAxisAlignment::Start)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(4.0)
            .with_child(mic)
            .with_child(Expanded::new(crate::elements::Empty::new().finish()).finish())
            .with_child(skip_button)
            .with_child(submit_button)
            .finish(),
        EdgeInsets::new(10.0, 6.0, 10.0, 8.0),
    )
    .finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elements::{AppContext, EventContext};
    use crate::event::DispatchedEvent;
    use crate::geometry::vec2f;
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    fn proposal(candidates: &[&str]) -> CommandProposalUi {
        CommandProposalUi::new(
            "call-1",
            candidates.iter().map(|c| c.to_string()).collect(),
            "~/Projects/goble",
        )
    }

    fn state_for(proposal: &CommandProposalUi) -> CommandApprovalState {
        let draft = proposal.candidates.first().cloned().unwrap_or_default();
        CommandApprovalState {
            caret: Rc::new(RefCell::new(draft.chars().count())),
            draft: Rc::new(RefCell::new(draft)),
            ..CommandApprovalState::default()
        }
    }

    fn texts(commands: &[RenderCommand]) -> Vec<String> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    fn outcomes() -> (Rc<RefCell<Vec<DecisionOutcome>>>, DecisionHandler) {
        let outcomes: Rc<RefCell<Vec<DecisionOutcome>>> = Rc::default();
        let sink = outcomes.clone();
        let handler: DecisionHandler = Rc::new(RefCell::new(move |outcome| {
            sink.borrow_mut().push(outcome);
        }));
        (outcomes, handler)
    }

    fn click_text(
        element: &mut Box<dyn Element>,
        commands: &[RenderCommand],
        text: &str,
        app: &AppContext,
    ) {
        let origin = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    text: drawn,
                    origin,
                    ..
                } if drawn == text => Some(*origin),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{text:?} is drawn"));
        let mut ctx = EventContext::default();
        element.dispatch_event(
            &DispatchedEvent::MouseUp {
                position: vec2f(origin.x + 2.0, origin.y + 4.0),
                button: 0,
            },
            &mut ctx,
            app,
        );
    }

    fn key(element: &mut Box<dyn Element>, app: &AppContext, name: &str) -> bool {
        element.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: name.to_string(),
                modifiers: ModifiersState::none(),
            },
            &mut EventContext::default(),
            app,
        )
    }

    #[test]
    fn a_single_command_offers_the_four_reference_decisions() {
        let proposal = proposal(&["echo hello"]);
        let state = state_for(&proposal);
        let app = AppContext::default();
        let mut element = command_approval_card(&proposal, &state, None, &app);
        let commands = render_element(&mut element, vec2f(640.0, 500.0), &app);
        let drawn = texts(&commands);

        for expected in [
            "OK if I run this command and read the output?",
            "echo",
            " hello",
            "DECISION",
            "1",
            "Yes, allow this time",
            "2",
            "Yes, and always allow 'echo' in this conversation",
            "3",
            "Yes, and always allow 'echo'",
            "4",
            "No (tell the agent what to do instead)",
            "click to edit",
            "Skip",
            "Submit",
        ] {
            assert!(
                drawn.iter().any(|text| text == expected),
                "{expected:?} is drawn: {drawn:?}"
            );
        }
        for old in ["Run", "Reject"] {
            assert!(
                !drawn.iter().any(|text| text == old),
                "the old {old:?} label is gone: {drawn:?}"
            );
        }
        assert!(
            commands.iter().any(
                |command| matches!(command, RenderCommand::DrawIcon { name, .. } if name == "mic")
            ),
            "the footer carries the microphone"
        );
    }

    #[test]
    fn the_same_card_serves_a_question_with_decisions() {
        let request = DecisionRequestUi::question(
            "ask-1",
            "Which environment should I deploy to?",
            &["staging".to_string(), "production".to_string()],
        );
        let state = CommandApprovalState::default();
        let app = AppContext::default();
        let mut element = decision_card(&request, &state, None, &app);
        let commands = render_element(&mut element, vec2f(640.0, 500.0), &app);
        let drawn = texts(&commands);
        for expected in [
            "Which environment should I deploy to?",
            "1",
            "staging",
            "2",
            "production",
            "3",
            "No (tell the agent what to do instead)",
            "Submit",
            "Skip",
        ] {
            assert!(
                drawn.iter().any(|text| text == expected),
                "{expected:?} is drawn: {drawn:?}"
            );
        }
    }

    #[test]
    fn digits_pick_each_decision_and_submit_reports_it_once() {
        let proposal = proposal(&["echo hello"]);
        let (outcomes, handler) = outcomes();
        let app = AppContext::default();
        for (digit, label, scope, kind) in [
            (
                "1",
                "Yes, allow this time",
                DecisionScope::Once,
                DecisionKind::Allow,
            ),
            (
                "2",
                "Yes, and always allow 'echo' in this conversation",
                DecisionScope::Conversation,
                DecisionKind::Allow,
            ),
            (
                "3",
                "Yes, and always allow 'echo'",
                DecisionScope::Always,
                DecisionKind::Allow,
            ),
            (
                "4",
                "No (tell the agent what to do instead)",
                DecisionScope::Once,
                DecisionKind::Deny,
            ),
        ] {
            let state = state_for(&proposal);
            let mut element = command_approval_card(&proposal, &state, Some(handler.clone()), &app);
            render_element(&mut element, vec2f(640.0, 500.0), &app);
            assert!(key(&mut element, &app, digit), "digit {digit} picks a row");
            assert_eq!(
                *state.selection.borrow(),
                digit.parse::<usize>().unwrap() - 1
            );
            let commands = render_element(&mut element, vec2f(640.0, 500.0), &app);
            click_text(&mut element, &commands, "Submit", &app);
            let recorded = outcomes.borrow();
            let last = recorded.last().expect("a decision was recorded");
            assert_eq!(last.variant.label, label);
            assert_eq!(last.variant.scope, scope);
            assert_eq!(last.variant.kind, kind);
            assert_eq!(recorded.len(), digit.parse::<usize>().unwrap());
            assert!(!last.dismissed);
        }
    }

    #[test]
    fn no_focuses_the_follow_up_and_submit_carries_what_the_user_typed() {
        let proposal = proposal(&["echo hello"]);
        let state = state_for(&proposal);
        let (outcomes, handler) = outcomes();
        let app = AppContext::default();
        let mut element = command_approval_card(&proposal, &state, Some(handler.clone()), &app);
        render_element(&mut element, vec2f(640.0, 500.0), &app);

        assert!(key(&mut element, &app, "4"));
        assert!(*state.follow_up_focused.borrow(), "No opens the follow-up");
        // The next frame rebuilds the card with the follow-up editor; real
        // frames do this too, and the focused field takes the keystrokes.
        element = command_approval_card(&proposal, &state, Some(handler), &app);
        render_element(&mut element, vec2f(640.0, 500.0), &app);
        for ch in "use printf instead".chars() {
            element.dispatch_event(
                &DispatchedEvent::KeyDown {
                    key: ch.to_string(),
                    modifiers: ModifiersState::none(),
                },
                &mut EventContext::default(),
                &app,
            );
        }
        assert_eq!(state.follow_up.borrow().as_str(), "use printf instead");
        let commands = render_element(&mut element, vec2f(640.0, 500.0), &app);
        click_text(&mut element, &commands, "Submit", &app);
        let recorded = outcomes.borrow();
        let last = recorded.last().expect("a refusal was recorded");
        assert!(last.variant.is_deny());
        assert_eq!(last.follow_up, "use printf instead");
        assert!(last.command.is_empty());
    }

    #[test]
    fn clicking_the_command_opens_the_editor_and_an_edit_travels_with_allow() {
        let proposal = proposal(&["echo hello"]);
        let state = state_for(&proposal);
        let (outcomes, handler) = outcomes();
        let app = AppContext::default();
        let mut element = command_approval_card(&proposal, &state, Some(handler.clone()), &app);
        let commands = render_element(&mut element, vec2f(640.0, 500.0), &app);
        click_text(&mut element, &commands, "echo", &app);
        assert!(*state.editing.borrow(), "the code block opens on click");
        element = command_approval_card(&proposal, &state, Some(handler), &app);
        render_element(&mut element, vec2f(640.0, 500.0), &app);
        for ch in [" ", "w", "o", "r", "l", "d"] {
            element.dispatch_event(
                &DispatchedEvent::KeyDown {
                    key: ch.to_string(),
                    modifiers: ModifiersState::none(),
                },
                &mut EventContext::default(),
                &app,
            );
        }
        assert_eq!(state.draft.borrow().as_str(), "echo hello world");
        let commands = render_element(&mut element, vec2f(640.0, 500.0), &app);
        click_text(&mut element, &commands, "Submit", &app);
        let recorded = outcomes.borrow();
        assert_eq!(
            recorded.last().map(|outcome| outcome.command.as_str()),
            Some("echo hello world")
        );
        assert!(recorded.last().is_some_and(|outcome| outcome.allows()));
    }

    #[test]
    fn skip_dismisses_without_choosing_a_variant() {
        let proposal = proposal(&["echo hello"]);
        let state = state_for(&proposal);
        let (outcomes, handler) = outcomes();
        let app = AppContext::default();
        let mut element = command_approval_card(&proposal, &state, Some(handler), &app);
        let commands = render_element(&mut element, vec2f(640.0, 500.0), &app);
        click_text(&mut element, &commands, "Skip", &app);
        let recorded = outcomes.borrow();
        let last = recorded.last().expect("Skip reports dismissal");
        assert!(last.dismissed);
        assert!(last.variant.is_deny());
        assert_eq!(recorded.len(), 1);
    }

    #[test]
    fn the_card_keeps_its_inner_padding_and_a_narrow_width_keeps_the_footer() {
        let proposal = proposal(&["git status --short --branch --untracked-files=all"]);
        let state = state_for(&proposal);
        let app = AppContext::default();
        let mut element = command_approval_card(&proposal, &state, None, &app);
        let commands = render_element(&mut element, vec2f(280.0, 500.0), &app);
        let x = |needle: &str| {
            commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if text == needle => {
                        Some(origin.x)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{needle:?} is drawn"))
        };
        let title = x("OK if I run this command and read the output?");
        let submit = x("Submit");
        assert!(title >= 12.0, "the header is inset: {title}");
        assert!(submit < 280.0, "Submit stays inside the card: {submit}");
    }
}
