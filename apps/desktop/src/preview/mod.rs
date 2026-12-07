//! Native media previews for the side panel.
//!
//! [`video`] is the in-process MJPEG/AVI decoder and its worker protocol. The
//! tab/view state lives in `state::ui_state::preview`, and the element tree in
//! `ui::preview`; both compose the `goble-ui` image/video preview elements.

pub mod video;
