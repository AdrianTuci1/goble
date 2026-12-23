//! The global Inbox: approvals and questions the agent is waiting on, plus the
//! terminal reports of turns and sub-agents.
//!
//! Items are event-derived (see [`super::agents`]); nothing here invents an
//! item for a state no event reported. The list is app-wide — one pane's
//! approval is reachable while another pane is on screen — and
//! [`UiState::jump_to_inbox_item`] is the action that takes the user back to the
//! pane the item belongs to.

use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};

use super::*;

/// How long a finished turn's announcement stays at the bottom-right of the
/// window before it puts itself away. Long enough to read a title, short enough
/// that it never becomes furniture. Each card carries its own deadline so a
/// stack of announcements drains one card at a time.
pub const ANNOUNCEMENT_LIFETIME: Duration = Duration::from_secs(6);
/// How long the next-oldest card keeps its own visible time after the card in
/// front of it leaves. Near-simultaneous announcements get staggered deadlines
/// with at least this gap so a burst never vanishes as a group.
pub const ANNOUNCEMENT_STAGGER: Duration = Duration::from_secs(2);

/// One live announcement: the inbox report it names and the moment its card
/// leaves the bottom-right stack on its own.
#[derive(Clone, Debug)]
pub struct AnnouncementEntry {
    pub item_id: String,
    pub until: Instant,
    /// When the card was raised, used to order it against the session toast in
    /// the same stack (oldest first, newest last/front).
    pub shown_at: Instant,
}

/// What an [`InboxItem`] is. The kind decides the row's label and colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InboxKind {
    /// The harness suspended on a command and is waiting for a decision.
    Approval,
    /// The agent asked the user a question.
    Question,
    /// A turn completed successfully.
    Done,
    /// A turn ended in an error.
    Error,
    /// A sub-agent failed.
    Agent,
    /// A background sub-agent finished successfully.
    Task,
}

impl InboxKind {
    /// The word the overlay draws beside the row.
    pub fn label(self) -> &'static str {
        match self {
            Self::Approval => "APPROVAL",
            Self::Question => "QUESTION",
            Self::Done => "DONE",
            Self::Error => "ERROR",
            Self::Agent => "AGENT",
            Self::Task => "TASK",
        }
    }
}

/// One thing the global Inbox holds. `pane_id` is what [`UiState::jump_to_inbox_item`]
/// focuses; `space_id` is the space the pane was in when the item was raised (a
/// jump re-locates the pane, because spaces reorder).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InboxItem {
    pub id: String,
    pub pane_id: u64,
    pub space_id: usize,
    pub conversation_id: String,
    pub kind: InboxKind,
    pub title: String,
    pub detail: String,
    pub created_at: DateTime<Utc>,
    pub acknowledged: bool,
}

impl InboxItem {
    /// Build an unacknowledged item. The caller supplies the id when it has one
    /// worth deduping on; [`UiState::raise_inbox`] allocates one otherwise.
    pub fn new(
        id: impl Into<String>,
        pane_id: u64,
        space_id: usize,
        conversation_id: impl Into<String>,
        kind: InboxKind,
        title: impl Into<String>,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            pane_id,
            space_id,
            conversation_id: conversation_id.into(),
            kind,
            title: title.into(),
            detail: detail.into(),
            created_at: Utc::now(),
            acknowledged: false,
        }
    }

    /// Whether this report is announced at the bottom-right of the window when
    /// it arrives. A turn that finished or failed is; an approval or a question
    /// already stops the pane that raised it, and a sub-agent's own note stays
    /// in the list.
    pub fn announces(&self) -> bool {
        matches!(
            self.kind,
            InboxKind::Done | InboxKind::Task | InboxKind::Error
        )
    }
}

impl UiState {
    /// Add an item to the inbox, newest first. Returns whether it was added.
    ///
    /// Dedupe is two-fold: an item with the same id is never added twice, and
    /// an unacknowledged item already covering the same conversation and kind
    /// is not duplicated — one approval per conversation, one question, and so
    /// on. An acknowledged item does not suppress the next report of its kind.
    pub fn push_inbox(&mut self, item: InboxItem) -> bool {
        if self.inbox.iter().any(|existing| existing.id == item.id) {
            return false;
        }
        if !item.conversation_id.is_empty()
            && self.inbox.iter().any(|existing| {
                !existing.acknowledged
                    && existing.kind == item.kind
                    && existing.conversation_id == item.conversation_id
            })
        {
            return false;
        }
        self.inbox.insert(0, item);
        self.inbox_index = 0;
        self.inbox_error = None;
        // A finished or failed turn is also announced: the report is the one
        // thing worth saying while the user is looking somewhere else.
        if self.inbox[0].announces() {
            let id = self.inbox[0].id.clone();
            self.announce(&id);
        }
        // A newly accepted report also drives the OS notification/sound
        // backend (or its injected test double). Duplicate pushes returned
        // above never reach this, so one event cannot alert twice.
        let item = self.inbox[0].clone();
        self.dispatch_agent_alert(&item);
        true
    }

    /// Raise an event-derived item on a pane, allocating its id. The title and
    /// detail are the words the overlay draws; they come from the event, never
    /// from a guess about what the event probably meant.
    pub fn raise_inbox(
        &mut self,
        pane_id: u64,
        conversation_id: impl Into<String>,
        kind: InboxKind,
        title: impl Into<String>,
        detail: impl Into<String>,
    ) -> String {
        let id = format!("inbox-{}", self.next_inbox_id);
        self.next_inbox_id += 1;
        let space_id = self
            .space_index_of_pane(pane_id)
            .unwrap_or(self.active_space);
        self.push_inbox(InboxItem {
            id: id.clone(),
            pane_id,
            space_id,
            conversation_id: conversation_id.into(),
            kind,
            title: title.into(),
            detail: detail.into(),
            created_at: Utc::now(),
            acknowledged: false,
        });
        id
    }

    /// Acknowledge one item. Returns whether the item existed and was unread.
    pub fn ack_inbox(&mut self, id: &str) -> bool {
        let Some(item) = self.inbox.iter_mut().find(|item| item.id == id) else {
            return false;
        };
        if item.acknowledged {
            return false;
        }
        item.acknowledged = true;
        true
    }

    /// Acknowledge every item. Returns how many were unread.
    pub fn ack_all(&mut self) -> usize {
        let mut acked = 0;
        for item in &mut self.inbox {
            if !item.acknowledged {
                item.acknowledged = true;
                acked += 1;
            }
        }
        acked
    }

    /// Settle the prompt reports a pane no longer waits on: an approval or a
    /// question that has been answered stays in the Inbox, acknowledged, so
    /// the dashboard stops naming a turn that has moved on. `kinds` names the
    /// reports that are settled; matching is by pane or by conversation,
    /// because a report is raised from the event's chat id and the pane may
    /// have been bound to it after the fact.
    pub fn settle_inbox_prompts(
        &mut self,
        pane_id: u64,
        conversation_id: &str,
        kinds: &[InboxKind],
    ) {
        for item in &mut self.inbox {
            if !item.acknowledged
                && kinds.contains(&item.kind)
                && (item.pane_id == pane_id || item.conversation_id == conversation_id)
            {
                item.acknowledged = true;
            }
        }
    }

    /// How many items have not been acknowledged.
    pub fn unread_inbox_count(&self) -> usize {
        self.inbox.iter().filter(|item| !item.acknowledged).count()
    }

    /// Move to the space and pane an item belongs to. `index` is a position in
    /// the list as the overlay draws it (newest first), which is the same order
    /// `self.inbox` holds. Returns whether the jump landed; a pane that has
    /// since been closed leaves the overlay open and records why.
    pub fn jump_to_inbox_item(&mut self, index: usize) -> bool {
        let Some(item) = self.inbox.get(index) else {
            self.inbox_error = Some("No inbox item is selected.".to_string());
            return false;
        };
        let pane_id = item.pane_id;
        let Some(space_id) = self.space_index_of_pane(pane_id) else {
            self.inbox_error = Some(format!(
                "Pane {pane_id} is no longer open; the item has nothing to jump to."
            ));
            return false;
        };
        self.inbox_error = None;
        if let Some(item) = self.inbox.get_mut(index) {
            item.space_id = space_id;
        }
        self.active_space = space_id;
        self.spaces[space_id].recompute_layout();
        self.active_pane_id = pane_id;
        self.current_tab = AppTab::Chat;
        self.sync_active_view();
        true
    }

    /// Drop every item a pane owns when that pane closes.
    pub fn prune_inbox_for_pane(&mut self, pane_id: u64) {
        let before = self.inbox.len();
        self.inbox.retain(|item| item.pane_id != pane_id);
        if self.inbox.len() != before {
            self.clamp_inbox_index();
            self.inbox_error = None;
        }
        // Announcements whose item just left with its pane have nothing to
        // point at; drop only those cards, keeping the rest of the stack.
        if !self.announcements.is_empty() {
            let inbox = &self.inbox;
            self.announcements
                .retain(|entry| inbox.iter().any(|item| item.id == entry.item_id));
            if self.announcements.is_empty() {
                *self.toast_stack_focused.borrow_mut() = false;
            }
        }
    }

    /// Put an item in the announcement stack for [`ANNOUNCEMENT_LIFETIME`].
    ///
    /// The newest report becomes the front card (the top of `announcements`);
    /// older live cards remain behind it until their own deadlines run out.
    /// Its deadline is pushed at least [`ANNOUNCEMENT_STAGGER`] past the
    /// latest live card's deadline so a burst of reports still expires one
    /// card at a time, oldest first.
    pub fn announce(&mut self, id: &str) {
        let now = Instant::now();
        self.announcements.retain(|entry| entry.item_id != id);
        let latest = self.announcements.iter().map(|entry| entry.until).max();
        let until = match latest {
            Some(latest) => (now + ANNOUNCEMENT_LIFETIME).max(latest + ANNOUNCEMENT_STAGGER),
            None => now + ANNOUNCEMENT_LIFETIME,
        };
        self.announcements.insert(
            0,
            AnnouncementEntry {
                item_id: id.to_string(),
                until,
                shown_at: now,
            },
        );
    }

    /// The newest item being announced, while it is still in the list.
    pub fn announcement_item(&self) -> Option<&InboxItem> {
        let id = self.announcements.first()?.item_id.as_str();
        self.inbox.iter().find(|item| item.id == id)
    }

    /// Put one card away by the report it names. The item itself stays in the
    /// inbox.
    pub fn dismiss_announcement(&mut self, id: &str) {
        self.announcements.retain(|entry| entry.item_id != id);
        self.clear_toast_stack_focus_if_empty();
    }

    /// Clear the stack by hand, leaving every report in the inbox.
    pub fn dismiss_all_announcements(&mut self) {
        self.announcements.clear();
        self.clear_toast_stack_focus_if_empty();
    }

    /// Drop the oldest announcement once its own time is up. Called once a
    /// frame, before the snapshot is taken, so the frame clock's own ticks are
    /// what end the cards.
    ///
    /// `announcements` is newest-first, so the oldest live card sits at the
    /// back. Only that one card may leave in a frame; the next-oldest card is
    /// kept for at least [`ANNOUNCEMENT_STAGGER`] so the shrinking stack stays
    /// readable instead of collapsing through a frame stall.
    pub fn expire_announcement(&mut self) {
        let now = Instant::now();
        let inbox = &self.inbox;
        self.announcements
            .retain(|entry| inbox.iter().any(|item| item.id == entry.item_id));
        if self
            .announcements
            .last()
            .is_some_and(|entry| now >= entry.until)
        {
            self.announcements.pop();
            if let Some(next) = self.announcements.last_mut() {
                let earliest = now + ANNOUNCEMENT_STAGGER;
                if next.until < earliest {
                    next.until = earliest;
                }
            }
        }
        self.clear_toast_stack_focus_if_empty();
    }

    /// Jump to the pane the announced item belongs to, and put that card away.
    /// A report whose pane has closed falls back to the list's own error and
    /// opens the inbox so the reason is visible.
    pub fn jump_to_announcement(&mut self, id: &str) -> bool {
        let index = self.inbox.iter().position(|item| item.id == id);
        self.dismiss_announcement(id);
        let Some(index) = index else {
            return false;
        };
        self.inbox_index = index;
        let landed = self.jump_to_inbox_item(index);
        if !landed {
            self.inbox_open = true;
        }
        landed
    }

    /// Keep the stack's keyboard-focus/expanded state from outliving its last
    /// card.
    pub(super) fn clear_toast_stack_focus_if_empty(&mut self) {
        if self.announcements.is_empty() && self.toast.is_none() {
            *self.toast_stack_focused.borrow_mut() = false;
        }
    }

    /// The space holding `pane_id`, if any.
    pub fn space_index_of_pane(&self, pane_id: u64) -> Option<usize> {
        self.spaces.iter().position(|space| {
            space.root.contains_leaf(pane_id)
                || space.floating.iter().any(|pane| pane.pane_id == pane_id)
        })
    }

    /// Keep the selection inside the list after items leave it.
    pub fn clamp_inbox_index(&mut self) {
        self.inbox_index = if self.inbox.is_empty() {
            0
        } else {
            self.inbox_index.min(self.inbox.len() - 1)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Pane, PaneAgentState, PaneSession, Space, TurnOutcome};
    use crate::terminal::{TerminalMode, TuiAgent};

    use super::super::agents::tui_agent_state;

    fn proposal(
        chat_id: &str,
        id: &str,
        command: &str,
    ) -> goble_desktop_service::CommandProposedEvent {
        goble_desktop_service::CommandProposedEvent {
            chat_id: chat_id.to_string(),
            id: id.to_string(),
            candidates: vec![command.to_string()],
            cwd: "/workspace".to_string(),
        }
    }

    #[test]
    fn begin_turn_reports_working() {
        let mut state = UiState::mock();
        state.begin_turn(1);
        assert_eq!(state.pane_agent_state(1), PaneAgentState::Working);
    }

    #[test]
    fn a_command_proposal_reports_needs_input_and_raises_an_approval() {
        let mut state = UiState::mock();
        state.apply_command_proposed(&proposal("c1", "call-1", "git status"));
        assert_eq!(state.pane_agent_state(1), PaneAgentState::NeedsInput);
        assert_eq!(state.inbox.len(), 1);
        let item = &state.inbox[0];
        assert_eq!(item.kind, InboxKind::Approval);
        assert_eq!(item.pane_id, 1);
        assert_eq!(item.conversation_id, "c1");
        assert_eq!(item.detail, "git status");
        assert!(!item.acknowledged);
    }

    #[test]
    fn an_ask_reports_needs_input_and_raises_a_question() {
        let mut state = UiState::mock();
        state.apply_ask_user("c1", "Deploy?", vec!["yes".to_string()]);
        assert_eq!(state.pane_agent_state(1), PaneAgentState::NeedsInput);
        assert_eq!(
            state
                .pane_runtime
                .get(&1)
                .and_then(|rt| rt.pending_ask.as_ref())
                .map(|ask| ask.question.as_str()),
            Some("Deploy?")
        );
        assert_eq!(state.inbox[0].kind, InboxKind::Question);
        assert_eq!(state.inbox[0].detail, "Deploy?");
    }

    #[test]
    fn a_successful_finish_reports_done_and_raises_a_done_item() {
        let mut state = UiState::mock();
        state.begin_turn(1);
        state.finish_turn(1, TurnOutcome::Success);
        assert_eq!(state.pane_agent_state(1), PaneAgentState::Done);
        assert_eq!(state.inbox[0].kind, InboxKind::Done);
    }

    #[test]
    fn a_failed_finish_reports_errored_and_raises_an_error_item() {
        let mut state = UiState::mock();
        state.begin_turn(1);
        state.finish_turn(1, TurnOutcome::Failed(Some("boom".to_string())));
        assert_eq!(state.pane_agent_state(1), PaneAgentState::Errored);
        assert_eq!(state.inbox[0].kind, InboxKind::Error);
        assert_eq!(state.inbox[0].detail, "boom");
    }

    #[test]
    fn a_terminal_error_reports_errored() {
        let mut state = UiState::mock();
        state.begin_turn(1);
        state.apply_turn_error("c1", "model overloaded");
        assert_eq!(state.pane_agent_state(1), PaneAgentState::Errored);
        assert_eq!(state.inbox[0].kind, InboxKind::Error);
        assert_eq!(state.inbox[0].detail, "model overloaded");
        assert_eq!(
            state
                .pane_runtime
                .get(&1)
                .and_then(|rt| rt.turn_error.as_deref()),
            Some("model overloaded"),
            "the transcript carries the reason the turn failed"
        );
    }

    #[test]
    fn a_new_turn_clears_the_previous_error() {
        let mut state = UiState::mock();
        state.begin_turn(1);
        state.apply_turn_error("c1", "model overloaded");
        state.begin_turn(1);
        assert_eq!(
            state
                .pane_runtime
                .get(&1)
                .and_then(|rt| rt.turn_error.as_deref()),
            None
        );
    }

    #[test]
    fn a_successful_turn_clears_the_previous_error() {
        let mut state = UiState::mock();
        state.begin_turn(1);
        state.apply_turn_error("c1", "model overloaded");
        state.begin_turn(1);
        state.finish_turn(1, TurnOutcome::Success);
        assert_eq!(
            state
                .pane_runtime
                .get(&1)
                .and_then(|rt| rt.turn_error.as_deref()),
            None
        );
    }

    #[test]
    fn a_finish_does_not_erase_a_pending_approval() {
        let mut state = UiState::mock();
        state.apply_command_proposed(&proposal("c1", "call-1", "rm -rf build"));
        state.finish_turn(1, TurnOutcome::Success);
        let rt = state.pane_runtime.get(&1).expect("the pane's runtime");
        assert!(
            rt.pending_command.is_some(),
            "the approval is still waiting for the user"
        );
        assert_eq!(rt.agent_state, PaneAgentState::NeedsInput);
        assert_eq!(
            state
                .inbox
                .iter()
                .filter(|item| item.kind == InboxKind::Approval)
                .count(),
            1,
            "no Done item is invented while the approval is pending"
        );
        assert!(!state.inbox.iter().any(|item| item.kind == InboxKind::Done));
    }

    #[test]
    fn approving_a_command_immediately_reports_working() {
        let mut state = UiState::mock();
        state.begin_turn(1);
        state.apply_command_proposed(&proposal("c1", "call-1", "git status"));
        assert_eq!(state.pane_agent_state(1), PaneAgentState::NeedsInput);

        state.resume_command_decision(1, "call-1");

        let rt = state.pane_runtime.get(&1).expect("the pane's runtime");
        assert!(
            rt.pending_command.is_none() && rt.command_selection.is_none(),
            "the decision clears the card"
        );
        assert!(rt.busy, "the resumed turn is running");
        assert_eq!(rt.agent_state, PaneAgentState::Working);
    }

    #[test]
    fn skipping_a_question_immediately_reports_working() {
        let mut state = UiState::mock();
        state.apply_ask_user("c1", "Deploy?", vec!["yes".to_string()]);
        assert_eq!(state.pane_agent_state(1), PaneAgentState::NeedsInput);

        state.skip_pending_ask(1);

        let rt = state.pane_runtime.get(&1).expect("the pane's runtime");
        assert!(rt.pending_ask.is_none(), "the skipped card is gone");
        assert!(rt.busy, "the resumed turn is running");
        assert_eq!(rt.agent_state, PaneAgentState::Working);
    }

    /// The dashboard groups a conversation under "Awaiting your input" from
    /// its unread question, so a question the user has already settled must
    /// stop being unread the moment the card goes. It stays in the Inbox,
    /// marked read: nothing about it is still waiting.
    #[test]
    fn a_settled_question_stops_being_unread() {
        let mut state = UiState::mock();
        state.apply_ask_user("c1", "Deploy?", Vec::new());
        assert_eq!(state.unread_inbox_count(), 1);

        state.skip_pending_ask(1);

        assert_eq!(
            state.unread_inbox_count(),
            0,
            "the answered question is read, so the row is not awaiting"
        );
        assert_eq!(state.inbox.len(), 1, "the report stays in the list");
    }

    /// The same for an approval: once the command is decided, the report is
    /// settled even though the card and the turn have moved on.
    #[test]
    fn a_settled_approval_stops_being_unread() {
        let mut state = UiState::mock();
        state.begin_turn(1);
        state.apply_command_proposed(&proposal("c1", "call-1", "git status"));
        assert_eq!(state.unread_inbox_count(), 1);

        state.resume_command_decision(1, "call-1");

        assert_eq!(state.unread_inbox_count(), 0);
        assert_eq!(state.inbox.len(), 1);
    }

    /// A turn that ends with nothing pending settles whatever prompt report the
    /// pane still holds, which is the case the dashboard showed stuck.
    #[test]
    fn a_finished_turn_settles_a_stale_prompt_report() {
        let mut state = UiState::mock();
        state.apply_ask_user("c1", "Deploy?", Vec::new());
        // The card was dismissed outside the two settle paths the app owns
        // (here: the pane's runtime cleared by a rebind), leaving the report.
        state.pane_runtime.get_mut(&1).unwrap().pending_ask = None;

        state.finish_turn(1, TurnOutcome::Success);

        assert!(
            state
                .inbox
                .iter()
                .filter(|item| item.kind == InboxKind::Question)
                .all(|item| item.acknowledged),
            "the finished turn settles the question report"
        );
    }

    #[test]
    fn stopping_a_turn_immediately_reports_idle() {
        let mut state = UiState::mock();
        state.begin_turn(1);
        state.apply_command_proposed(&proposal("c1", "call-1", "git status"));

        state.stop_turn(1);

        let rt = state.pane_runtime.get(&1).expect("the pane's runtime");
        assert!(!rt.busy, "the cancelled turn is no longer running");
        assert!(rt.turn_started_at.is_none(), "the elapsed clock is dropped");
        assert!(
            rt.pending_command.is_none(),
            "the suspended approval belongs to the cancelled turn"
        );
        assert_eq!(rt.agent_state, PaneAgentState::Idle);
    }

    #[test]
    fn a_failed_subagent_raises_an_agent_item() {
        let mut state = UiState::mock();
        state.apply_subagent_finished(&goble_desktop_service::SubAgentFinishedEvent {
            chat_id: "c1".to_string(),
            subagent_id: "child-1".to_string(),
            status: "failed".to_string(),
            output: None,
            error: Some("budget exhausted".to_string()),
            duration_ms: 1200,
            turns: 2,
            tool_calls: 3,
            tokens: 100,
        });
        assert_eq!(state.inbox[0].kind, InboxKind::Agent);
        assert_eq!(state.inbox[0].detail, "budget exhausted");
    }

    /// Finished and failed turns are announced; approvals and questions are
    /// not. Multiple announcements stay live, newest first, for the stack.
    #[test]
    fn a_finished_turn_is_announced_and_a_waiting_one_is_not() {
        let mut state = UiState::mock();
        assert!(
            state.announcements.is_empty(),
            "a fresh state announces nothing"
        );

        state.raise_inbox(1, "c1", InboxKind::Approval, "approve", "git status");
        assert!(
            state.announcements.is_empty(),
            "an approval stops its own pane and is not a finish notice"
        );

        let first = state.raise_inbox(1, "c2", InboxKind::Done, "done", "2 files");
        assert_eq!(
            state.announcements.first().map(|entry| entry.item_id.as_str()),
            Some(first.as_str())
        );
        let second = state.raise_inbox(1, "c3", InboxKind::Error, "failed", "refused");
        assert_eq!(
            state.announcements.len(),
            2,
            "the earlier card stays in the stack behind the newest one"
        );
        assert_eq!(
            state.announcements[0].item_id, second,
            "the newest report is the front card"
        );
        assert_eq!(state.announcements[1].item_id, first);
        assert_eq!(
            state.announcement_item().map(|item| item.kind),
            Some(InboxKind::Error)
        );
    }

    /// Dismissing one card leaves the report in the inbox and the other cards
    /// alone; each card's own deadline ends it.
    #[test]
    fn the_announcement_is_dismissed_by_hand_or_by_its_deadline() {
        let mut state = UiState::mock();
        let first = state.raise_inbox(1, "c1", InboxKind::Done, "done", "2 files");
        let second = state.raise_inbox(1, "c2", InboxKind::Task, "task done", "audit clean");
        state.dismiss_announcement(&second);
        assert_eq!(
            state
                .announcements
                .iter()
                .map(|entry| entry.item_id.as_str())
                .collect::<Vec<_>>(),
            vec![first.as_str()],
            "dismissing the front card exposes the one behind it"
        );
        assert_eq!(state.inbox.len(), 2, "the reports stay in the list");

        let third = state.raise_inbox(1, "c3", InboxKind::Error, "failed", "refused");
        // The oldest live card (`first`, now at the back) expires first.
        state.announcements[1].until = Instant::now();
        state.expire_announcement();
        assert_eq!(
            state
                .announcements
                .iter()
                .map(|entry| entry.item_id.as_str())
                .collect::<Vec<_>>(),
            vec![third.as_str()],
            "only the oldest expired card leaves"
        );
        assert_eq!(state.inbox.len(), 3);

        state.dismiss_all_announcements();
        assert!(state.announcements.is_empty());
        assert!(state.inbox.len() == 3, "clearing the stack keeps the inbox");
    }

    /// A burst of stacked announcements drains one at a time, oldest first,
    /// and the remaining cards keep their own readable time after each leaves.
    #[test]
    fn stacked_announcements_expire_one_at_a_time_oldest_first() {
        let mut state = UiState::mock();
        let first = state.raise_inbox(1, "c1", InboxKind::Done, "first", "done");
        let second = state.raise_inbox(1, "c2", InboxKind::Task, "second", "done");
        let third = state.raise_inbox(1, "c3", InboxKind::Error, "third", "failed");
        let ids = |state: &UiState| {
            state
                .announcements
                .iter()
                .map(|entry| entry.item_id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ids(&state),
            vec![third.clone(), second.clone(), first.clone()]
        );
        {
            let oldest = &state.announcements[2];
            let middle = &state.announcements[1];
            let newest = &state.announcements[0];
            assert!(
                middle.until.duration_since(oldest.until) >= ANNOUNCEMENT_STAGGER,
                "near-simultaneous cards are staggered so they do not expire together"
            );
            assert!(
                newest.until.duration_since(middle.until) >= ANNOUNCEMENT_STAGGER,
                "the front card keeps its own visible time after the middle card"
            );
        }

        // Even if several deadlines have already passed, a single call lets
        // only the oldest card leave and gives the next one a readable window.
        state.announcements[1].until = Instant::now();
        state.announcements[2].until = Instant::now();
        state.expire_announcement();
        assert_eq!(ids(&state), vec![third.clone(), second.clone()]);
        let next_until = state.announcements[1].until;
        assert!(
            next_until.duration_since(Instant::now())
                >= ANNOUNCEMENT_STAGGER - Duration::from_millis(50),
            "the card behind gets its own visible time after the oldest leaves"
        );
        state.expire_announcement();
        assert_eq!(
            ids(&state),
            vec![third.clone(), second.clone()],
            "the next card does not vanish in the same frame"
        );

        state.announcements[1].until = Instant::now() - Duration::from_millis(1);
        state.expire_announcement();
        assert_eq!(ids(&state), vec![third.clone()]);
        assert!(state.announcements[0].until > Instant::now());

        state.announcements[0].until = Instant::now() - Duration::from_millis(1);
        state.expire_announcement();
        assert!(state.announcements.is_empty());
        assert_eq!(state.inbox.len(), 3, "the reports stay in the inbox");
    }

    /// Closing a pane removes only the announcement cards that pointed at its
    /// reports, keeping the rest of the stack.
    #[test]
    fn closing_a_pane_prunes_only_its_announcement_cards() {
        let mut state = UiState::mock();
        state.raise_inbox(1, "c1", InboxKind::Done, "one", "done");
        state.raise_inbox(2, "c2", InboxKind::Done, "two", "done");
        assert_eq!(state.announcements.len(), 2);
        state.forget_pane(1);
        assert_eq!(state.announcements.len(), 1);
        assert_eq!(state.inbox[0].pane_id, 2);
    }

    /// Jumping from the banner is the row's own jump: it selects the item,
    /// switches to its space and puts the banner away.
    #[test]
    fn jumping_from_the_announcement_lands_on_the_items_pane() {
        let mut state = UiState::mock();
        state.spaces = vec![
            Space::new(
                "A",
                Pane::Leaf {
                    id: 1,
                    kind: crate::ui::PaneKind::Chat,
                },
            ),
            Space::new(
                "B",
                Pane::Leaf {
                    id: 2,
                    kind: crate::ui::PaneKind::Chat,
                },
            ),
        ];
        state.active_space = 0;
        state.active_pane_id = 1;
        state.pane_sessions.insert(
            2,
            PaneSession {
                conversation_id: "c2".to_string(),
                draft: String::new(),
                path: "/b".to_string(),
                daemon_session_id: String::new(),
            },
        );
        let jumped = state.raise_inbox(2, "c2", InboxKind::Done, "done", "2 files changed");
        assert!(state.jump_to_announcement(&jumped));
        assert_eq!(state.active_space, 1);
        assert_eq!(state.active_pane_id, 2);
        assert!(
            state.announcements.is_empty(),
            "the card is spent on the jump"
        );
    }

    #[test]
    fn push_dedupes_by_id_and_by_conversation_kind() {
        let mut state = UiState::mock();
        let first = state.raise_inbox(1, "c1", InboxKind::Approval, "one", "git status");
        assert_eq!(state.inbox.len(), 1);
        state.raise_inbox(1, "c1", InboxKind::Approval, "two", "git diff");
        assert_eq!(
            state.inbox.len(),
            1,
            "the same conversation and kind is one item"
        );
        state.push_inbox(InboxItem::new(
            first,
            1,
            0,
            "c2",
            InboxKind::Error,
            "same id",
            "detail",
        ));
        assert_eq!(state.inbox.len(), 1, "the same id is never added twice");
        // Once acknowledged, a new report of the same kind is a new item.
        state.ack_all();
        state.raise_inbox(1, "c1", InboxKind::Approval, "three", "git show");
        assert_eq!(state.inbox.len(), 2);
    }

    #[test]
    fn ack_marks_one_and_ack_all_marks_the_rest() {
        let mut state = UiState::mock();
        let first = state.raise_inbox(1, "c1", InboxKind::Approval, "a", "a");
        state.raise_inbox(1, "c2", InboxKind::Question, "b", "b");
        assert_eq!(state.unread_inbox_count(), 2);
        assert!(state.ack_inbox(&first));
        assert!(
            !state.ack_inbox(&first),
            "the same item is acknowledged once"
        );
        assert_eq!(state.unread_inbox_count(), 1);
        assert_eq!(state.ack_all(), 1);
        assert_eq!(state.unread_inbox_count(), 0);
    }

    #[test]
    fn jump_switches_to_the_items_space_and_pane() {
        let mut state = UiState::mock();
        state.spaces = vec![
            Space::new(
                "A",
                Pane::Leaf {
                    id: 1,
                    kind: crate::ui::PaneKind::Chat,
                },
            ),
            Space::new(
                "B",
                Pane::Leaf {
                    id: 2,
                    kind: crate::ui::PaneKind::Chat,
                },
            ),
        ];
        state.active_space = 0;
        state.active_pane_id = 1;
        state.pane_sessions.insert(
            2,
            PaneSession {
                conversation_id: "c2".to_string(),
                draft: String::new(),
                path: "/b".to_string(),
                daemon_session_id: String::new(),
            },
        );
        state.raise_inbox(2, "c2", InboxKind::Approval, "approve", "git status");
        assert_eq!(state.inbox[0].space_id, 1);
        assert!(state.jump_to_inbox_item(0));
        assert_eq!(state.active_space, 1);
        assert_eq!(state.active_pane_id, 2);
        assert_eq!(state.current_tab, AppTab::Chat);
    }

    #[test]
    fn a_jump_to_a_closed_pane_reports_the_failure() {
        let mut state = UiState::mock();
        state.raise_inbox(99, "gone", InboxKind::Approval, "approve", "git status");
        assert!(!state.jump_to_inbox_item(0));
        assert!(
            state.inbox_error.is_some(),
            "the overlay can say why it did not land"
        );
    }

    #[test]
    fn closing_a_pane_prunes_its_inbox_items() {
        let mut state = UiState::mock();
        state.raise_inbox(1, "c1", InboxKind::Approval, "approve", "git status");
        state.raise_inbox(2, "c2", InboxKind::Question, "ask", "which branch?");
        assert_eq!(state.inbox.len(), 2);
        state.forget_pane(1);
        assert_eq!(state.inbox.len(), 1);
        assert_eq!(state.inbox[0].pane_id, 2);
        state.forget_pane(2);
        assert!(state.inbox.is_empty());
        assert_eq!(state.inbox_index, 0);
    }

    #[test]
    fn a_tui_agent_is_working_while_a_command_runs_and_idle_at_a_prompt() {
        let mode = TerminalMode::Agent(TuiAgent::Codex);
        assert_eq!(tui_agent_state(&mode, true), Some(PaneAgentState::Working));
        assert_eq!(tui_agent_state(&mode, false), Some(PaneAgentState::Idle));
        assert_eq!(tui_agent_state(&TerminalMode::Shell, true), None);
    }

    #[test]
    fn a_tui_agent_pane_folds_its_terminal_mode_into_the_stored_state() {
        let mut state = UiState::mock();
        state
            .terminal
            .borrow_mut()
            .set_mode(1, TerminalMode::Agent(TuiAgent::Codex));
        state.refresh_tui_agent_states();
        assert_eq!(
            state.pane_agent_state(1),
            PaneAgentState::Idle,
            "an agent mode with no command under way is at its prompt"
        );
    }

    /// A background child that ends successfully raises a task item: nothing
    /// else tells the user it finished, because its turn may have ended long
    /// before the child did.
    #[test]
    fn a_background_subagent_completion_raises_a_task_item() {
        let mut state = UiState::mock();
        state.apply_subagent_spawned(&goble_desktop_service::SubAgentSpawnedEvent {
            chat_id: "c1".to_string(),
            subagent_id: "child-1".to_string(),
            subagent_type: "reviewer".to_string(),
            description: "audit the migration".to_string(),
            parent_call_id: "call-spawn".to_string(),
            run_in_background: true,
        });
        state.apply_subagent_finished(&goble_desktop_service::SubAgentFinishedEvent {
            chat_id: "c1".to_string(),
            subagent_id: "child-1".to_string(),
            status: "completed".to_string(),
            output: Some("audit clean\nsecond line".to_string()),
            error: None,
            duration_ms: 1200,
            turns: 2,
            tool_calls: 3,
            tokens: 100,
        });
        assert_eq!(state.inbox[0].kind, InboxKind::Task);
        assert_eq!(state.inbox[0].title, "Sub-agent finished");
        assert_eq!(
            state.inbox[0].detail, "audit the migration · audit clean",
            "the item names the child and the first line it answered"
        );
        assert_eq!(state.inbox[0].pane_id, 1);
    }

    /// A foreground child's answer is already the spawn call's result in the
    /// parent transcript, so its completion raises nothing.
    #[test]
    fn a_foreground_subagent_completion_raises_nothing() {
        let mut state = UiState::mock();
        state.apply_subagent_spawned(&goble_desktop_service::SubAgentSpawnedEvent {
            chat_id: "c1".to_string(),
            subagent_id: "child-1".to_string(),
            subagent_type: "reviewer".to_string(),
            description: "audit the migration".to_string(),
            parent_call_id: "call-spawn".to_string(),
            run_in_background: false,
        });
        state.apply_subagent_finished(&goble_desktop_service::SubAgentFinishedEvent {
            chat_id: "c1".to_string(),
            subagent_id: "child-1".to_string(),
            status: "completed".to_string(),
            output: Some("audit clean".to_string()),
            error: None,
            duration_ms: 1200,
            turns: 2,
            tool_calls: 3,
            tokens: 100,
        });
        assert!(state.inbox.is_empty());
    }
}
