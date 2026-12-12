//! The conversation card and the DSH-parity Workspaces sidebar rows.
//!
//! Split from the former single source into cohesive submodules: the models and
//! pure helpers, the app-owned interaction state, layout, painting, the row
//! event/menu behaviour, and the tests. Only the module layout changed; the
//! public item APIs and the tests are the same.

use std::cell::RefCell;
use std::rc::Rc;

use chrono::{DateTime, Utc};

use crate::color::ColorU;
use crate::elements::interactive::{contains, handle_mouse_event, InteractiveState};
use crate::elements::text::measure_text;
use crate::elements::{
    popover, AppContext, AppMark, Border, ConstrainedBox, Container, CrossAxisAlignment,
    EdgeInsets, Element, Empty, EventContext, Expanded, Fill, Flex, HoverRow, Icon, LayoutContext,
    MainAxisAlignment, MainAxisSize, MenuClose, MenuId, MenuPointer, Padding, PaintContext, Point,
    SizeConstraint, Stack, Text, TopbarButton,
};
use crate::event::DispatchedEvent;
use crate::geometry::{rectf, vec2f, RectF, Vector2F};
use crate::platform::text_atlas::{wrapped_lines, FontWeight};
use crate::theme::{ColorToken, FontFamily, SpacingToken};

mod layout;
mod model;
mod paint;
mod rows;
mod state;

#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "tests/sidebar_workspaces.rs"]
mod sidebar_workspaces_tests;

pub use model::*;
pub use paint::card_bounds;
pub(crate) use paint::clamp_to_lines;
pub use state::AgentCardUi;

use model::{SessionQuick, SidebarMarqueeTitle, WorkspaceQuick};
use paint::sidebar_hover_card;
use rows::{
    abbreviate_home, beside_square, menu_row_padding, pointer_inside, pointer_position,
    sidebar_menu_row, sidebar_menu_tray, sidebar_menu_width, SidebarTraySeparator,
};
