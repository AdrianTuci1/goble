use std::cell::RefCell;
use std::rc::Rc;

use super::composer::ChatComposer;

/// How far a decision reaches.
///
/// `Once` answers only the request in front of the user; `Conversation` writes
/// the allow to the pane's conversation policy; `Always` writes it to the
/// app-wide policy, so the same program stops asking on every conversation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DecisionScope {
    #[default]
    Once,
    Conversation,
    Always,
}

impl DecisionScope {
    pub fn label(self) -> &'static str {
        match self {
            Self::Once => "once",
            Self::Conversation => "conversation",
            Self::Always => "always",
        }
    }
}

/// Whether a variant allows or refuses the request.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DecisionKind {
    #[default]
    Allow,
    Deny,
}

/// One decision the user can submit: the row's wording and what choosing it
/// means. A variant is not a command: the same model serves a command approval
/// and a question, and the command/question itself is the request, not the
/// decision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecisionVariant {
    pub id: String,
    pub label: String,
    pub scope: DecisionScope,
    pub kind: DecisionKind,
    /// Text that rides with the decision when it is submitted (a refusal's
    /// "tell the agent what to do instead" is the live editor's text; this is
    /// the optional fixed note a host supplies with the variant).
    pub follow_up: Option<String>,
}

impl DecisionVariant {
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        scope: DecisionScope,
        kind: DecisionKind,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            scope,
            kind,
            follow_up: None,
        }
    }

    pub fn with_follow_up(mut self, follow_up: impl Into<String>) -> Self {
        self.follow_up = Some(follow_up.into());
        self
    }

    pub fn allow_once(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self::new(id, label, DecisionScope::Once, DecisionKind::Allow)
    }

    pub fn allow_conversation(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self::new(id, label, DecisionScope::Conversation, DecisionKind::Allow)
    }

    pub fn allow_always(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self::new(id, label, DecisionScope::Always, DecisionKind::Allow)
    }

    pub fn deny(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self::new(id, label, DecisionScope::Once, DecisionKind::Deny)
    }

    pub fn is_allow(&self) -> bool {
        self.kind == DecisionKind::Allow
    }

    pub fn is_deny(&self) -> bool {
        self.kind == DecisionKind::Deny
    }
}

/// The request the decisions answer. The block is optional because a variant
/// set can be a plain question with no command/code to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecisionBlock {
    /// A command the harness proposed and will run if allowed. The command is
    /// mono and syntax-coloured, and clicking it opens the editable field.
    Command { command: String, cwd: String },
    /// A question the agent asked.
    Question { question: String },
}

impl DecisionBlock {
    pub fn command(command: impl Into<String>, cwd: impl Into<String>) -> Self {
        Self::Command {
            command: command.into(),
            cwd: cwd.into(),
        }
    }

    pub fn question(question: impl Into<String>) -> Self {
        Self::Question {
            question: question.into(),
        }
    }
}

/// A renderable decision request: one title, an optional command/question
/// block and the numbered variants. The card that draws it is the same for a
/// command approval and a question.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct DecisionRequestUi {
    pub id: String,
    pub title: String,
    pub block: Option<DecisionBlock>,
    pub variants: Vec<DecisionVariant>,
}

impl DecisionRequestUi {
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        block: Option<DecisionBlock>,
        variants: Vec<DecisionVariant>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            block,
            variants,
        }
    }

    /// A command approval with the reference's four decisions. The command is
    /// the first context for the labels; the card edits the live draft, so an
    /// edit made in the field is what the allow submits.
    pub fn command(
        id: impl Into<String>,
        command: impl Into<String>,
        cwd: impl Into<String>,
    ) -> Self {
        let command = command.into();
        let cwd = cwd.into();
        let variants = command_decision_variants(&command);
        Self {
            id: id.into(),
            title: "OK if I run this command and read the output?".to_string(),
            block: Some(DecisionBlock::Command { command, cwd }),
            variants,
        }
    }

    /// A question the agent asked, with each quick reply as an allow variant
    /// and the reference's No row closing the list.
    pub fn question(
        id: impl Into<String>,
        question: impl Into<String>,
        replies: &[String],
    ) -> Self {
        let question = question.into();
        let mut variants: Vec<DecisionVariant> = replies
            .iter()
            .enumerate()
            .map(|(index, reply)| {
                DecisionVariant::allow_once(format!("reply-{}", index + 1), reply.clone())
            })
            .collect();
        variants.push(deny_variant());
        Self {
            id: id.into(),
            // The question itself is the block; the header names what the
            // card is, so the text is not drawn twice.
            title: "The agent needs your decision".to_string(),
            block: Some(DecisionBlock::Question { question }),
            variants,
        }
    }

    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    pub fn with_block(mut self, block: Option<DecisionBlock>) -> Self {
        self.block = block;
        self
    }

    pub fn with_variants(mut self, variants: Vec<DecisionVariant>) -> Self {
        self.variants = variants;
        self
    }

    /// The command the request carries, if it is a command approval.
    pub fn command_text(&self) -> Option<&str> {
        match &self.block {
            Some(DecisionBlock::Command { command, .. }) => Some(command),
            _ => None,
        }
    }
}

/// The reference's four decisions for a command: once, conversation, always,
/// then the refusal that opens the follow-up editor. `command` names the
/// program the two always-allow rows would remember.
pub fn command_decision_variants(command: &str) -> Vec<DecisionVariant> {
    let program = command_program(command);
    vec![
        DecisionVariant::allow_once("allow-once", "Yes, allow this time"),
        DecisionVariant::allow_conversation(
            "allow-conversation",
            format!("Yes, and always allow '{program}' in this conversation"),
        ),
        DecisionVariant::allow_always("allow-always", format!("Yes, and always allow '{program}'")),
        deny_variant(),
    ]
}

pub fn deny_variant() -> DecisionVariant {
    DecisionVariant::deny("deny", "No (tell the agent what to do instead)")
}

/// The program a command starts, as an always-allow policy names it. A command
/// that cannot be parsed falls back to its own trimmed text, so the policy is
/// never broader than what was shown.
pub fn command_program(command: &str) -> String {
    let command = command.trim();
    let word = command.split_whitespace().next().unwrap_or_default();
    let word = word.rsplit(['/', '\\']).next().unwrap_or(word).trim();
    word.trim_matches(|c: char| matches!(c, '"' | '\'' | '`'))
        .to_string()
}

/// The renderable state of a command the harness proposed and is waiting on
/// (A6's `CommandProposed`): the call it suspended, the candidate command lines
/// and the directory they would run in. Candidate generation is a model call
/// and stays in the harness; the card only renders what it is handed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandProposalUi {
    pub id: String,
    pub candidates: Vec<String>,
    pub cwd: String,
    /// Optional header wording when the host supplies one; the card falls back
    /// to the reference's command question.
    pub title: String,
    /// Optional question block. A command proposal leaves it `None`; the same
    /// card draws it when the request is a question.
    pub question: Option<String>,
    /// Explicit decision variants when the host has a richer set than the
    /// command's default four. Empty means "derive the reference four".
    pub variants: Vec<DecisionVariant>,
}

impl CommandProposalUi {
    pub fn new(id: impl Into<String>, candidates: Vec<String>, cwd: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            candidates,
            cwd: cwd.into(),
            title: String::new(),
            question: None,
            variants: Vec::new(),
        }
    }

    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    pub fn with_question(mut self, question: impl Into<String>) -> Self {
        self.question = Some(question.into());
        self
    }

    pub fn with_variants(mut self, variants: Vec<DecisionVariant>) -> Self {
        self.variants = variants;
        self
    }

    /// The command the card starts editing.
    pub fn command(&self) -> String {
        self.candidates.first().cloned().unwrap_or_default()
    }

    /// The decisions this proposal offers, derived from the command when the
    /// host supplied none.
    pub fn decisions(&self) -> Vec<DecisionVariant> {
        if self.variants.is_empty() {
            command_decision_variants(&self.command())
        } else {
            self.variants.clone()
        }
    }

    /// The generic request the decision card draws. The block prefers the
    /// question when one was supplied; otherwise it is the command.
    pub fn decision_request(&self) -> DecisionRequestUi {
        let title = if self.title.is_empty() {
            "OK if I run this command and read the output?".to_string()
        } else {
            self.title.clone()
        };
        let block = match &self.question {
            Some(question) => Some(DecisionBlock::question(question.clone())),
            None => Some(DecisionBlock::command(self.command(), self.cwd.clone())),
        };
        DecisionRequestUi {
            id: self.id.clone(),
            title,
            block,
            variants: self.decisions(),
        }
    }
}

impl ChatComposer {
    /// Hold the command the harness is waiting on, so the composer answers the
    /// proposal's keys (1–4 pick a decision, Enter submits, Esc skips) while
    /// its normal surface stays put. The approval itself is a card at the end
    /// of the transcript; the input is the keyboard the decision arrives
    /// through.
    pub fn with_proposal(mut self, proposal: CommandProposalUi) -> Self {
        self.proposal = Some(proposal);
        self
    }

    /// Set the app-owned selection index. Like the footer menus' `open` flags
    /// this state must live outside the element, which is rebuilt every frame.
    pub fn with_proposal_selection(mut self, selected: Rc<RefCell<usize>>) -> Self {
        self.proposal_selected = selected;
        self
    }

    /// Report the user's decision on a proposal as a [`DecisionOutcome`], so
    /// the host can apply the variant's scope and resume the suspended turn.
    pub fn with_on_decision<F: FnMut(DecisionOutcome) + 'static>(mut self, callback: F) -> Self {
        self.on_decision = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn proposal(&self) -> Option<&CommandProposalUi> {
        self.proposal.as_ref()
    }

    /// The decision Enter would submit, as the proposal currently stands.
    pub fn selected_decision(&self) -> Option<DecisionVariant> {
        self.proposal_handles()?.selected_variant()
    }

    /// The candidate command line the selected decision would allow.
    pub fn selected_candidate(&self) -> Option<String> {
        self.proposal_handles()?.selected_candidate()
    }

    /// Proposal-mode keys, taken before the editor sees them: digits pick a
    /// decision and Enter submits it; Escape skips. Typing still edits the
    /// draft, so the line a follow-up carries is the user's own.
    pub(super) fn handle_proposal_key(&mut self, event: &crate::event::DispatchedEvent) -> bool {
        if !self.focused || self.proposal.is_none() {
            return false;
        }
        // A typed follow-up and a queued one both take the keys: the card
        // decides only while the input is empty and nothing waits to be sent.
        if !self.value.borrow().is_empty() || self.queued_prompt_present {
            return false;
        }
        let crate::event::DispatchedEvent::KeyDown { key, modifiers } = event else {
            return false;
        };
        if modifiers.command || modifiers.ctrl || modifiers.alt {
            return false;
        }
        match key.as_str() {
            "Escape" => self.skip_decision(),
            "Enter" => self.submit_decision(),
            key if key.len() == 1 => key
                .chars()
                .next()
                .and_then(|c| c.to_digit(10))
                .filter(|digit| (1..=9).contains(digit))
                .is_some_and(|digit| {
                    // A digit is a decision key while the proposal waits: one
                    // past the last row is swallowed rather than typed into the
                    // empty composer behind the card.
                    self.select_decision(digit as usize - 1);
                    true
                }),
            _ => false,
        }
    }

    fn select_decision(&mut self, index: usize) -> bool {
        match self.proposal_handles() {
            Some(handles) if index < handles.variants.len() => {
                *handles.selected.borrow_mut() = index;
                true
            }
            _ => false,
        }
    }

    fn submit_decision(&mut self) -> bool {
        self.proposal_handles().map(|h| h.submit()).unwrap_or(false)
    }

    fn skip_decision(&mut self) -> bool {
        self.proposal_handles().map(|h| h.skip()).unwrap_or(false)
    }

    /// The shared handles a proposal gesture acts on, or `None` in ordinary
    /// composer mode. Both the keyboard path and the transcript card's
    /// closures act on the same app-owned selection and callback, so a click
    /// and a key produce the same payload.
    pub(super) fn proposal_handles(&self) -> Option<ProposalHandles> {
        let proposal = self.proposal.as_ref()?;
        Some(ProposalHandles {
            id: proposal.id.clone(),
            variants: proposal.decisions(),
            command: proposal.command(),
            selected: self.proposal_selected.clone(),
            on_decision: self.on_decision.clone(),
        })
    }
}

/// One submitted decision, in the UI's own vocabulary. The app maps it to the
/// harness's `CommandDecision` (or to a question answer) and applies `scope` to
/// the policy that owns it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecisionOutcome {
    pub request_id: String,
    pub variant: DecisionVariant,
    /// The command as it stood when Submit was pressed; empty for a question.
    pub command: String,
    /// The live text typed into the refusal/follow-up editor.
    pub follow_up: String,
    /// True for the footer's Skip: dismiss the request without choosing a
    /// variant. It still has to resume the suspended turn, so the host maps it
    /// to a refusal.
    pub dismissed: bool,
}

impl DecisionOutcome {
    pub fn allows(&self) -> bool {
        self.variant.is_allow()
    }
}

/// The state a proposal gesture acts on: the selected variant and the callback
/// the decision is reported through. The shared `Rc`s are why a selection made
/// in one frame is still the selection in the next.
#[derive(Clone)]
pub(super) struct ProposalHandles {
    id: String,
    variants: Vec<DecisionVariant>,
    command: String,
    selected: Rc<RefCell<usize>>,
    on_decision: Option<Rc<RefCell<dyn FnMut(DecisionOutcome) + 'static>>>,
}

impl ProposalHandles {
    fn selected_index(&self) -> usize {
        match self.variants.len() {
            0 => 0,
            len => *self.selected.borrow() % len,
        }
    }

    fn selected_variant(&self) -> Option<DecisionVariant> {
        self.variants.get(self.selected_index()).cloned()
    }

    pub(super) fn selected_candidate(&self) -> Option<String> {
        let variant = self.selected_variant()?;
        variant.is_allow().then(|| self.command.clone())
    }

    /// Submit the selected decision. Returns false when the host wired no
    /// decision handler, so the key is not swallowed.
    fn submit(&self) -> bool {
        let Some(cb) = self.on_decision.clone() else {
            return false;
        };
        let Some(variant) = self.selected_variant() else {
            return false;
        };
        (cb.borrow_mut())(DecisionOutcome {
            request_id: self.id.clone(),
            command: variant
                .is_allow()
                .then(|| self.command.clone())
                .unwrap_or_default(),
            variant,
            follow_up: String::new(),
            dismissed: false,
        });
        true
    }

    /// Skip the request; the host turns it into a refusal so the suspended
    /// turn is not left waiting.
    fn skip(&self) -> bool {
        let Some(cb) = self.on_decision.clone() else {
            return false;
        };
        (cb.borrow_mut())(DecisionOutcome {
            request_id: self.id.clone(),
            variant: deny_variant(),
            command: String::new(),
            follow_up: String::new(),
            dismissed: true,
        });
        true
    }
}
