//! Transcript cards: the questions an agent asked, a command it ran, and the
//! work-thread steps a completed turn reports.
//!
//! These are the data the transcript cards draw, not the cards themselves: a
//! message carries one of these values as a [`super::ChatFragmentKind`], and
//! [`ChatMessageBubble`](crate::elements::chat_message_bubble::ChatMessageBubble)
//! gives it the expandable, 1 px-border card shape. Keeping the values here
//! means a harness adapter, a preview and a test all build the same card from
//! the same constructors.
//!
//! Every card carries a `key`: the app-owned fold map is keyed by it, so a card
//! the user opened stays open across the per-frame element rebuild.

/// One question in a [`QuestionsCard`]: the question in bold, with the muted
/// description (the recommended answer, a hint) under it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub question: String,
    pub description: String,
    /// The options the question offers, when the tool supplied a list. The
    /// description remains the recommended option's own words.
    pub options: Vec<String>,
    /// The answer the user chose, once the question is answered. It replaces
    /// the muted prompt/recommended line under the question.
    pub answer: Option<String>,
}

impl Question {
    pub fn new(question: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            question: question.into(),
            description: description.into(),
            options: Vec::new(),
            answer: None,
        }
    }

    /// Record the chosen answer (one label, a comma-joined multi-selection, or
    /// the user's own text) in the question's muted line.
    pub fn with_answer(mut self, answer: impl Into<String>) -> Self {
        self.answer = Some(answer.into());
        self
    }

    /// Attach the question's option rows.
    pub fn with_options(mut self, options: Vec<String>) -> Self {
        self.options = options;
        self
    }

    /// A question with no description row.
    pub fn plain(question: impl Into<String>) -> Self {
        Self::new(question, "")
    }
}

/// A card of questions the agent asked in one go (the reference's
/// "N questions" card).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuestionsCard {
    pub key: String,
    pub questions: Vec<Question>,
}

impl QuestionsCard {
    pub fn new(key: impl Into<String>, questions: Vec<Question>) -> Self {
        Self {
            key: key.into(),
            questions,
        }
    }

    /// Build a card from `(question, description)` pairs.
    pub fn from_pairs<K, I, Q, D>(key: K, questions: I) -> Self
    where
        K: Into<String>,
        I: IntoIterator<Item = (Q, D)>,
        Q: Into<String>,
        D: Into<String>,
    {
        Self::new(
            key,
            questions
                .into_iter()
                .map(|(question, description)| Question::new(question, description))
                .collect(),
        )
    }

    pub fn len(&self) -> usize {
        self.questions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.questions.is_empty()
    }

    /// Read the questions a tool call's arguments carry. Both shapes occur: a
    /// `questions` array (one card per ask) and a single `question`. Returns
    /// `None` when the arguments carry no question at all.
    pub fn from_json(key: impl Into<String>, arguments: &str) -> Option<Self> {
        let value: serde_json::Value = serde_json::from_str(arguments).ok()?;
        let items = match value.get("questions") {
            Some(serde_json::Value::Array(items)) => items.as_slice(),
            _ => std::slice::from_ref(&value),
        };
        let questions: Vec<Question> = items
            .iter()
            .filter_map(|item| {
                let question = item
                    .get("question")
                    .or_else(|| item.get("header"))
                    .and_then(|value| value.as_str())?
                    .trim()
                    .to_string();
                if question.is_empty() {
                    return None;
                }
                let options: Vec<String> = item
                    .get("options")
                    .and_then(|value| value.as_array())
                    .map(|options| {
                        options
                            .iter()
                            .filter_map(|option| {
                                option
                                    .get("label")
                                    .and_then(|value| value.as_str())
                                    .map(str::trim)
                                    .filter(|label| !label.is_empty())
                                    .map(str::to_string)
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let description = item
                    .get("description")
                    .and_then(|value| value.as_str())
                    .map(str::trim)
                    .filter(|text| !text.is_empty())
                    .map(str::to_string)
                    .or_else(|| recommended_option(item))
                    .unwrap_or_default();
                Some(Question::new(question, description).with_options(options))
            })
            .collect();
        (!questions.is_empty()).then(|| Self::new(key, questions))
    }

    /// Read a stored `ask_user` call into the card the transcript rebuilds once
    /// the question is answered.
    ///
    /// `arguments` is the call's own payload and `result` is the answer the
    /// harness recorded for it. The card is only answered when the result has
    /// text: a call that is still waiting has no answer to draw, and the live
    /// ask panel owns that state. The answer may be one label, a
    /// multi-selection, or the user's own typed text; it becomes the card's one
    /// muted line, never a body row or a second copy of the prompt.
    pub fn from_answered_ask(key: impl Into<String>, arguments: &str, result: &str) -> Option<Self> {
        let mut card = Self::from_json(key, arguments)?;
        let answers = ask_answer_texts(result);
        if answers.is_empty() {
            return None;
        }
        if card.questions.len() == answers.len() {
            for (question, answer) in card.questions.iter_mut().zip(answers) {
                question.answer = Some(answer);
            }
        } else if let Some(first) = card.questions.first_mut() {
            // The harness asks one question per turn; a payload that lists
            // several but carries one answer line still draws that answer once.
            first.answer = Some(answers.join(" · "));
        }
        Some(card)
    }
}

/// The answer text carried by an `ask_user` result.
///
/// The harness records it as `Answer to question '<q>': <answer>`; a provider
/// that returns JSON may instead name it `answer`/`response`/`text` or carry an
/// `answers` array. A credential note appended by the resume path is not part of
/// the answer and is dropped. Every line is kept on the card's single answer
/// line, joined with a comma.
fn ask_answer_texts(result: &str) -> Vec<String> {
    let trimmed = result.trim();
    let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed) else {
        return one_answer(trimmed);
    };
    if let Some(text) = value.as_str() {
        return one_answer(text);
    }
    if let Some(answers) = value.get("answers").and_then(|value| value.as_array()) {
        let answers: Vec<String> = answers
            .iter()
            .filter_map(|answer| answer.as_str().map(one_answer))
            .flatten()
            .collect();
        if !answers.is_empty() {
            return answers;
        }
    }
    for key in ["answer", "response", "text", "selected", "value", "result"] {
        match value.get(key) {
            Some(serde_json::Value::String(text)) => return one_answer(text),
            Some(serde_json::Value::Array(items)) => {
                let answers: Vec<String> = items
                    .iter()
                    .filter_map(|item| item.as_str().map(one_answer))
                    .flatten()
                    .collect();
                if !answers.is_empty() {
                    return answers;
                }
            }
            _ => {}
        }
    }
    one_answer(trimmed)
}

/// One result string, stripped of the harness's question prefix and the
/// credential note the resume path appends, as the one line the card draws.
fn one_answer(text: &str) -> Vec<String> {
    let text = text.trim();
    let text = text
        .strip_prefix("Answer to question '")
        .and_then(|rest| rest.split_once("': ").map(|(_question, answer)| answer))
        .unwrap_or(text);
    let text = text
        .split("\nCredential stored as ")
        .next()
        .unwrap_or(text);
    let line = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    (!line.is_empty()).then_some(line).into_iter().collect()
}

/// The first option's own words, when a question names no description: the
/// reference's muted line is the recommended answer, and the first option is
/// what the tool recommends.
fn recommended_option(item: &serde_json::Value) -> Option<String> {
    let option = item
        .get("options")
        .and_then(|value| value.as_array())
        .and_then(|options| options.first())?;
    let label = option.get("label").and_then(|value| value.as_str())?;
    match option.get("description").and_then(|value| value.as_str()) {
        Some(description) if !description.trim().is_empty() => {
            Some(format!("({label}) {}", description.trim()))
        }
        _ => Some(format!("({label})")),
    }
}

/// A terminal command the agent ran: the command line in the header and its
/// output in the scrollable body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalCommandCard {
    pub key: String,
    pub command: String,
    pub output: String,
}

impl TerminalCommandCard {
    pub fn new(
        key: impl Into<String>,
        command: impl Into<String>,
        output: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            command: command.into(),
            output: output.into(),
        }
    }

    /// A command whose output has not arrived yet.
    pub fn running(key: impl Into<String>, command: impl Into<String>) -> Self {
        Self::new(key, command, "")
    }

    pub fn with_output(mut self, output: impl Into<String>) -> Self {
        self.output = output.into();
        self
    }

    pub fn is_empty(&self) -> bool {
        self.output.trim().is_empty()
    }

    /// Read a command card from a tool call's arguments and result: the
    /// `command` / `cmd` argument names the line, the result is its output.
    pub fn from_json(
        key: impl Into<String>,
        arguments: &str,
        result: Option<&str>,
    ) -> Option<Self> {
        let value: serde_json::Value = serde_json::from_str(arguments).ok()?;
        let command = value
            .get("command")
            .or_else(|| value.get("cmd"))
            .or_else(|| value.get("script"))
            .and_then(|value| value.as_str())?
            .trim()
            .to_string();
        if command.is_empty() {
            return None;
        }
        Some(Self::new(key, command, result.unwrap_or_default()))
    }
}

/// How one work-thread step stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkStepStatus {
    Done,
    Active,
    Pending,
}

/// One step in a [`WorkThread`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkStep {
    pub text: String,
    pub status: WorkStepStatus,
}

impl WorkStep {
    pub fn new(text: impl Into<String>, status: WorkStepStatus) -> Self {
        Self {
            text: text.into(),
            status,
        }
    }

    pub fn done(text: impl Into<String>) -> Self {
        Self::new(text, WorkStepStatus::Done)
    }

    pub fn active(text: impl Into<String>) -> Self {
        Self::new(text, WorkStepStatus::Active)
    }

    pub fn pending(text: impl Into<String>) -> Self {
        Self::new(text, WorkStepStatus::Pending)
    }
}

/// The work a turn did, as the transcript's "Worked for X › n/m steps" block.
///
/// The collapsed row states the elapsed time and the done/total count; opening
/// it draws the full checklist. Done steps carry the check circle, the active
/// step its running mark, and pending steps an empty circle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkThread {
    pub key: String,
    /// The elapsed time as the row states it, already humanised (`10m`, `1h 4m`).
    pub elapsed: String,
    pub steps: Vec<WorkStep>,
}

impl WorkThread {
    pub fn new(key: impl Into<String>, elapsed: impl Into<String>, steps: Vec<WorkStep>) -> Self {
        Self {
            key: key.into(),
            elapsed: elapsed.into(),
            steps,
        }
    }

    pub fn done_count(&self) -> usize {
        self.steps
            .iter()
            .filter(|step| step.status == WorkStepStatus::Done)
            .count()
    }

    pub fn total(&self) -> usize {
        self.steps.len()
    }

    /// Whether any step is still running, which the header's mark states.
    pub fn is_running(&self) -> bool {
        self.steps
            .iter()
            .any(|step| step.status == WorkStepStatus::Active)
    }

    /// A synthetic thread built from a turn's status line: every step the turn
    /// recorded, in order. `done` is the count already finished; the step at
    /// that index is active while `running`.
    pub fn from_status<K, E, I, T>(key: K, elapsed: E, steps: I, done: usize, running: bool) -> Self
    where
        K: Into<String>,
        E: Into<String>,
        I: IntoIterator<Item = T>,
        T: Into<String>,
    {
        let steps = steps
            .into_iter()
            .enumerate()
            .map(|(index, text)| {
                let status = if index < done {
                    WorkStepStatus::Done
                } else if index == done && running {
                    WorkStepStatus::Active
                } else {
                    WorkStepStatus::Pending
                };
                WorkStep::new(text.into(), status)
            })
            .collect();
        Self::new(key, elapsed, steps)
    }
}
