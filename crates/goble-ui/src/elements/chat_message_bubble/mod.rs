//! Transcript bubble: an assistant/user message and the tool calls it carries.
//!
//! One module per surface: the bubble itself ([`bubble`]), the tool-call rows
//! ([`tool_call`]), the bodies those rows unfold to ([`tool_body`]), the
//! numbered read view ([`read_excerpt`]) and the quote rail a quoted row is
//! drawn with ([`quote_rail`]). The re-exports below keep the module's public
//! path (`elements::chat_message_bubble::ChatMessageBubble`) unchanged.

mod bubble;
mod code_card;
pub(crate) mod image;
pub(crate) mod plan_card;
mod quote_rail;
mod shimmer;
mod read_excerpt;
#[cfg(test)]
mod tests;
mod tool_block_gesture;
mod tool_body;
mod tool_call;

pub use bubble::ChatMessageBubble;
pub use plan_card::build_plan_card;
pub use image::{
    decode_image_bytes_cancellable, decode_image_path, decode_image_path_cancellable,
    image_extension_supported, image_format_label,
    wait_for_image_decodes, DecodedImage, FileImageView, ImageCacheStats, ImageDecodeError,
    ImageFitMode, ImagePreview, ImagePreviewState,
};
pub(crate) use quote_rail::QuoteRail;
pub(crate) use tool_call::{live_activity_label, tool_fold_targets, ToolFoldTarget};

#[cfg(test)]
pub(crate) use quote_rail::QUOTE_RAIL_WIDTH;
#[cfg(test)]
pub(crate) use read_excerpt::read_excerpt;
