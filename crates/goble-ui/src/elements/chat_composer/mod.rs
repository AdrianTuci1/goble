//! The agent composer: the rich input bar and the command-proposal card.
//!
//! One module per surface: the input bar itself ([`composer`]) and the command
//! the harness proposed and is waiting on ([`proposal`]). The re-exports below
//! keep the module's public paths (`elements::chat_composer::ChatComposer`,
//! `elements::chat_composer::CommandProposalUi`) unchanged.

mod band;
mod composer;
mod diff;
mod hints_row;
mod proposal;
#[cfg(test)]
mod tests;

/// The words the model control reads while no model is configured. The element
/// that draws the label owns them; the app re-exports this constant rather than
/// keeping a copy that could drift.
pub use composer::MODEL_NOT_CONFIGURED;
pub use composer::{
    ChatComposer, QueuedInsertChip, AGENT_COMPOSER_BOTTOM_GUTTER, AGENT_COMPOSER_PLACEHOLDER,
    COMPACT_COMPOSER_CARD_RADIUS, COMPACT_COMPOSER_MAX_PILL_WIDTH, COMPACT_COMPOSER_PAD_X,
    COMPACT_COMPOSER_PAD_Y,
    COMPOSER_BAND_BOTTOM_INSET, COMPOSER_BAR_RESERVED_HEIGHT, COMPOSER_CARD_GUTTER,
    COMPOSER_CARD_INSET, COMPOSER_CARD_RADIUS, COMPOSER_CARD_RESERVED_HEIGHT,
    COMPOSER_CONTEXT_BAND_HEIGHT, COMPOSER_CONTEXT_ROW_GAP, COMPOSER_CONTEXT_ROW_HEIGHT,
    COMPOSER_CONTEXT_ROW_INSET, COMPOSER_EDITOR_MAX_HEIGHT, COMPOSER_EDITOR_MIN_HEIGHT,
    COMPOSER_FOOTER_GAP, COMPOSER_FOOTER_HEIGHT, COMPOSER_HINTS_GAP, COMPOSER_HINTS_ROW_HEIGHT,
    COMPOSER_INPUT_MIN_HEIGHT, COMPOSER_INPUT_RADIUS, COMPOSER_SEND_SIZE, CONTEXT_CHIP_GAP,
    CONTEXT_CHIP_ROW_GAP, MINI_COMPOSER_CARD_RADIUS, MINI_COMPOSER_CHIP_GAP,
    MINI_COMPOSER_MAX_PILL_WIDTH, MINI_COMPOSER_MAX_WIDTH, MINI_COMPOSER_PAD_X,
    MINI_COMPOSER_PAD_Y, TERMINAL_COMPOSER_PLACEHOLDER,
};
pub use diff::{DiffFileStat, DiffSummary};
pub use proposal::{
    command_decision_variants, command_program, deny_variant, CommandProposalUi, DecisionBlock,
    DecisionKind, DecisionOutcome, DecisionRequestUi, DecisionScope, DecisionVariant,
};
