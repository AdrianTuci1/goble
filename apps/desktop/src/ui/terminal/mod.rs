//! Terminal pane element.
//!
//! Paints a PTY-backed shell as its history: one section per command, each
//! headed by the directory it ran in and the time it took (the block view), with
//! the newest section sitting on the shared rich input bar the chat surface also
//! draws. A full-screen program owns its screen instead, so the alternate screen
//! — and a shell whose integration has not delimited a block yet — is painted as
//! the real cell grid the session reports. While the pane's harness is open it
//! draws the shared agent view instead — see [`build_terminal`].
//!
//! The pane owns no blocking I/O: every layout frame it lazily ensures a session
//! exists for the pane, tells it the grid size the pane measured and paints what
//! it reports back.
//!
//! One module per surface of the pane: the tree it builds (`build`), the keys
//! and pointer events it routes (`input`), its [`Element`] impl (`element`), the
//! conversation cards left in its block list (`cards`) and the live cell-grid
//! surface (`surface`), which paints alacritty runs directly and records where
//! the grid landed. The block a pane's own command draws as (`blocks`) is the
//! same block the transcript draws. What the surfaces share — the pane's own
//! view, its callbacks and the grid metrics — stays here.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use goble_terminal::blocks::BlockView;
use goble_terminal::MouseButton;
use goble_ui::elements::{
    Element, OverlayPanelState, Point, TerminalBlockPlumbing, TerminalLineGeometry,
};
use goble_ui::geometry::Vector2F;
use goble_ui::ScrollState;

use crate::terminal::TerminalRegistry;

use cards::{CardInfo, CardRect};
use surface::GridGeometry;

mod blocks;
mod build;
mod cards;
mod element;
mod input;
mod surface;

#[cfg(test)]
mod tests;

pub use blocks::{executed_command_block, executed_command_block_at, section_data};
pub use build::{build_terminal, build_terminal_dock};

pub const FONT_SIZE: f32 = 12.0;
pub const LINE_HEIGHT: f32 = 1.35;

/// The id the terminal's right-click menu registers under in the window's one
/// open-menu state, so an outside press or Escape dismisses it like every other
/// menu.
pub(super) const TERMINAL_CONTEXT_MENU_ID: &str = "terminal.context";

/// How far the pointer must travel before a press becomes a drag: a click that
/// moves a point or two still selects nothing and leaves no caret.
const DRAG_THRESHOLD: f32 = 3.0;

struct TerminalView {
    terminal: Rc<RefCell<TerminalRegistry>>,
    pane_id: u64,
    cwd: String,
    active: bool,
    /// The filter this pane's block list is drawn through: the terminal, or one
    /// conversation's agent view.
    view: BlockView,
    /// The shared rich input bar pinned to the bottom of the pane, taken by the
    /// frame that draws it (the tree is rebuilt from scratch every frame).
    bar: Option<Box<dyn Element>>,
    /// The floating panels the bar's menus painted last frame (the slash/@
    /// list above the shell's rich input). The pane routes a pointer or wheel
    /// over one of them before the block view behind it, exactly as the chat
    /// pane does for its own composer overlay.
    composer_overlay: Option<Rc<RefCell<OverlayPanelState>>>,
    /// The approval card for a command this pane's harness is suspended on,
    /// drawn at the end of the shell's output with the height the pane reserved
    /// for it. Taken by the frame that draws it, like the bar.
    approval: Option<(Box<dyn Element>, f32)>,
    /// Whether a command approval is waiting, read before the card is handed
    /// to the tree. While it waits the card owns the keyboard: the shell bar
    /// and the pty get no keys.
    approval_pending: bool,
    /// Why the pane last refused the switch into agent mode, when it refused.
    /// The pane stayed on its shell, so the reason is drawn over that shell —
    /// the chord never does nothing silently. Taken by the frame that draws it,
    /// like the bar, and handed back by that frame's build.
    harness_refusal: Option<String>,
    /// Whether the bar's editor holds the keyboard, so the pane hands keys to
    /// the bar instead of encoding them for the shell. While they disagree the
    /// grid keeps the keys, which is what a click on the grid restores.
    composer_focused: bool,
    /// Whether this pane is only the live cell grid: the bottom dock and the
    /// side panel's Terminal tab are a full-screen terminal, not a block view.
    /// The grid paints the alacritty runs and the pane skips the block list,
    /// the conversation cards and the composer entirely.
    grid_only: bool,
    on_activate: Rc<RefCell<dyn FnMut(u64)>>,
    on_route: Rc<RefCell<dyn FnMut(u64, String)>>,
    on_harness_mode: Rc<RefCell<dyn FnMut(u64, bool)>>,
    on_open_agent_view: Rc<RefCell<dyn FnMut(u64, String)>>,
    /// A line submitted at the shell's own prompt, before the mirror clears —
    /// the path that binds a typed `ssh` line and notices `exit` when the user
    /// types in the grid instead of the rich input bar.
    on_shell_submit: Rc<RefCell<dyn FnMut(u64, String)>>,
    /// The app's copy path (the same handler a terminal block's copy button
    /// uses), fired by Cmd+C, `y` in copy mode and a search bar's copy.
    on_copy: Rc<RefCell<dyn FnMut(String)>>,
    /// Where the grid ended up, written by the grid as it paints; a pointer
    /// event is turned into a cell against this, not against a second guess at
    /// the flex layout.
    geometry: Rc<RefCell<Option<GridGeometry>>>,
    /// The conversation cards drawn in the terminal view this frame, with where
    /// each landed, so a click on a card reopens its conversation.
    cards: Rc<RefCell<Vec<CardRect>>>,
    /// What the app's conversation list knows about the conversations those
    /// cards stand for. The block the pane keeps carries only their identity.
    conversation_info: HashMap<String, CardInfo>,
    /// Where each block line landed this frame, so a drag over the block view
    /// selects the text the user is actually pointing at.
    block_geometry: Rc<RefCell<Vec<TerminalLineGeometry>>>,
    /// The scroll offset of the pane's command sections (its block view), owned
    /// by app state so a scrollback position the user chose survives the
    /// per-frame rebuild.
    scroll: Rc<RefCell<ScrollState>>,
    /// How the pane draws a terminal block: the app-owned per-block filter map,
    /// this pane's whole-history filter and the app's copy handler.
    plumbing: TerminalBlockPlumbing,
    /// The button held down, so motion is reported as a drag while it is.
    pressed: Option<MouseButton>,
    /// The last cell the pointer was over. A wheel event carries no position,
    /// and a release can arrive after the pointer left the pane.
    last_cell: Option<(usize, usize)>,
    /// Where the primary button went down. A drag begins its selection at this
    /// point, not at the first motion; a release without travel is a click and
    /// selects nothing.
    press_position: Option<Vector2F>,
    /// Where the pointer was last seen, which is how a wheel event — which has
    /// no position of its own — is attributed to this pane.
    pointer: Option<Vector2F>,
    root: Option<Box<dyn Element>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

/// The mouse button an event id means: the platform layer numbers them left,
/// right, then everything else as middle.
fn mouse_button(id: u32) -> Option<MouseButton> {
    match id {
        0 => Some(MouseButton::Left),
        1 => Some(MouseButton::Right),
        2 => Some(MouseButton::Middle),
        _ => None,
    }
}
