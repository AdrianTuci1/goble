//! The chat pane's anchored composer overlay lives with the shared elements:
//! the terminal pane and the chat pane both hang their composer menus above the
//! input without taking a row of the layout. Kept as a module here so the
//! chat view's own code and tests name the surface their transcript draws.
pub(crate) use crate::elements::composer_overlay::{ComposerOverlay, OverlayPanelState};
