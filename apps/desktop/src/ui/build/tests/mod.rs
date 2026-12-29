//! Surface-focused submodules for the `ui::build` widget tests.
//!
//! Every test moved here from the former monolithic `tests.rs` with its name
//! unchanged; only the module path gained a surface segment. No test was
//! deleted. Where the shipped UI changed a shape, the expectation is updated
//! in place with a short note explaining what replaced the old assumption.

use super::*;
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{Element, EventContext};
use goble_ui::event::{DispatchedEvent, ModifiersState, BUTTON_SECONDARY};
use goble_ui::geometry::{rectf, RectF};
use goble_ui::platform::CursorKind;
use goble_ui::render::{RenderCommand, Renderer};
use goble_ui::test_util::render_element;

use crate::root_view::RootView;
use crate::state::{PaneSession, SideTabKind, UiState};
use crate::ui::{Pane, PaneKind, Space, SplitDir};
use goble_core::harness::ToolCallStatus;
use goble_ui::elements::{lane_column, resolve_content_width, LaneEdge};
use goble_ui::{ChatFragment, ChatMessage, ChatRole};

mod automations;
mod chat;
mod customizations;
mod files;
mod frame;
mod helpers;
mod layout;
mod native_controls;
mod overview;
mod photo_preview;
mod settings;
mod side_chat;
mod side_panel;
mod sidebar;
mod spotlight;
mod ssh_remote_transport;
mod ssh_window;
mod topbar;
