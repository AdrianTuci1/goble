//! The floating composer that lives OVER the fullscreen side panel.
//!
//! The correction to the earlier mini-composer work: the MAIN chat composer is
//! not the mini one. The side panel itself expands to the workspace area (the
//! window's maximized-side-panel mode), and a compact "Ask anything" composer
//! floats above the panel content — Files, Review, a file tab or the terminal.
//! It rests as a small pill without a microphone, extends after a sent side
//! question with the compact context/tool strip, and expands to the normal card
//! while focused. The main pane's composer is never wired to this state; it
//! draws its ordinary card whenever the main pane is visible.
//!
//! The composer is a real [`ChatComposer`] routed to the side panel's own
//! conversation ([`SIDE_AGENT_PANE_ID`]), so typing, the send paths, the side
//! question origin and the app-owned focus/draft state are the product's, not a
//! preview-only shell.

use goble_ui::elements::chat_composer::ChatComposer;
use goble_ui::elements::interactive::contains;
use goble_ui::elements::{
    ApprovalMode, Element, EventContext, LayoutContext, PaintContext, Point, SizeConstraint,
};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::{rectf, vec2f, RectF, Vector2F};

use crate::state::{SideTabKind, SIDE_AGENT_PANE_ID};
use crate::ui::chat::pane_session_snapshot;
use crate::ui::chrome::SIDE_TAB_TOPBAR_HEIGHT;
use crate::ui::{SideChatAction, UiActions, UiSnapshot};

/// The width the floating composer is laid out at. It is deliberately below the
/// composer's mini-width threshold (560 pt) so the not-focused state really is
/// the compact pill; the focused card keeps this as its normal width (the pill
/// is centred inside it at its own caps).
pub(crate) const PANEL_COMPOSER_WIDTH: f32 = 540.0;
/// The air between the composer's bottom edge and the panel's bottom edge.
pub(crate) const PANEL_COMPOSER_BOTTOM_MARGIN: f32 = 18.0;
/// The composer's side gutter inside the panel. The card itself keeps the
/// normal composer gutter; this is only the overlay's own clamp on a very
/// narrow window.
const PANEL_COMPOSER_SIDE_MARGIN: f32 = 16.0;

/// Whether the side panel is in the state that owns the floating composer: the
/// panel is open, at its maximized/fullscreen width, and is showing panel
/// content rather than the Agent tab's own (normal) chat composer. The Agent tab
/// is excluded so the panel never draws two composers at once.
pub(crate) fn fullscreen_panel_composer_visible(state: &UiSnapshot) -> bool {
    if !state.right_sidebar_open || !state.side_panel_maximized || state.responsive.secondary_hidden
    {
        return false;
    }
    let kind = state
        .side_tabs
        .get(state.active_side_tab)
        .copied()
        .unwrap_or(SideTabKind::Overview);
    kind != SideTabKind::Agent
}

/// The side panel's own quick-ask input: the production composer, bound to the
/// reserved side pane, resting as the mini until the app-owned focus flag says
/// the user pressed it.
pub(crate) fn build_fullscreen_panel_composer(
    _app: &goble_ui::elements::AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    let session = pane_session_snapshot(state, SIDE_AGENT_PANE_ID);
    // The quick-ask input describes the conversation on screen, so its model,
    // branch and approval policy are the active main pane's. (The reserved side
    // pane's own controls are never the thing being shown over a file/diff.)
    let controls = state
        .pane_controls
        .get(&state.active_pane_id)
        .or_else(|| state.pane_controls.get(&SIDE_AGENT_PANE_ID));
    let model = controls
        .map(|controls| controls.model.clone())
        .filter(|model| !model.trim().is_empty())
        .unwrap_or_else(|| state.selected_model.clone());
    // The context strip is about the conversation on screen, so the side
    // question borrows the active pane's project/branch labels. The side pane
    // itself has no workspace row while its Agent tab is open.
    let context = state
        .composer_context
        .get(&SIDE_AGENT_PANE_ID)
        .or_else(|| state.composer_context.get(&state.active_pane_id));
    let dir_label = context
        .map(|context| context.dir_label.clone())
        .filter(|label| !label.trim().is_empty())
        .unwrap_or_else(|| {
            std::path::Path::new(&session.composer_path)
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default()
        });
    let branch_label = context
        .map(|context| context.branch_label.clone())
        .filter(|label| !label.trim().is_empty())
        .or_else(|| controls.map(|controls| controls.branch.clone()))
        .unwrap_or_default();
    // The approval/attach controls belong to the side conversation the draft is
    // actually sent to; the model label and project/branch context describe the
    // main conversation on screen.
    let side_controls = state.pane_controls.get(&SIDE_AGENT_PANE_ID).or(controls);
    let approval_mode: ApprovalMode = side_controls
        .map(|controls| controls.approval_mode)
        .unwrap_or_default();
    let approval_open = side_controls
        .map(|controls| controls.approval_menu_open.clone())
        .unwrap_or_default();
    let approval_highlight = side_controls
        .map(|controls| controls.approval_menu_highlight.clone())
        .unwrap_or_default();
    let attach_open = side_controls
        .map(|controls| controls.attach_menu_open.clone())
        .unwrap_or_default();
    let attach_highlight = side_controls
        .map(|controls| controls.attach_menu_highlight.clone())
        .unwrap_or_default();

    let extended = !session.messages.is_empty();
    let on_side = actions.on_side_chat.clone();
    let on_side_change = on_side.clone();
    let on_side_focus = on_side.clone();
    let on_side_attach = on_side.clone();
    let on_side_send = on_side.clone();
    let on_side_cmd_enter = on_side;
    let on_select_model = actions.on_select_model.clone();
    let on_select_approval = actions.on_select_approval_mode.clone();

    ChatComposer::new()
        .with_value(session.composer_draft.clone())
        .with_attachments(session.composer_attachments.clone())
        .with_focused(state.side_composer_focused)
        .with_mini_composer(true)
        .with_mini_extended(extended)
        // A side question is a quick aside; the normal context row stays folded
        // away, and the extended mini brings the project/branch back as its
        // compact after-send strip.
        .with_mini_context(extended)
        .with_dir_label(dir_label)
        .with_branch_label(branch_label)
        .with_model_label(model)
        .with_approval_mode(approval_mode)
        .with_approval_menu_open(approval_open)
        .with_approval_menu_highlight(approval_highlight)
        .with_attach_menu_open(attach_open)
        .with_attach_menu_highlight(attach_highlight)
        .with_context_above_editor(false)
        .with_edge_to_edge(true)
        // The mini is the product's compact state; it must never grow the mic
        // control, so no voice callback is wired on either state.
        .with_on_change(move |text| {
            (on_side_change.borrow_mut())(SideChatAction::Draft(text));
        })
        .with_on_focus_change(move |focused| {
            (on_side_focus.borrow_mut())(SideChatAction::Focus(focused));
        })
        .with_on_attach(move || {
            (on_side_attach.borrow_mut())(SideChatAction::Attach);
        })
        .with_on_send(move |text| {
            (on_side_send.borrow_mut())(SideChatAction::Send(text));
        })
        .with_on_cmd_enter(move |text| {
            (on_side_cmd_enter.borrow_mut())(SideChatAction::Send(text));
        })
        .with_on_select_model(move || (on_select_model.borrow_mut())())
        .with_on_select_approval_mode(move |mode| {
            (on_select_approval.borrow_mut())(SIDE_AGENT_PANE_ID, mode);
        })
        .finish()
}

/// Lay the floating composer over the side panel content: the panel keeps the
/// whole surface and the composer is a positioned overlay, not a flex child, so
/// nothing about the Files/Review/tree layout moves. The composer paints after
/// the panel (z-order above the content) and only takes pointer events inside
/// its own card; a press outside it still reaches the panel and blurs the
/// editor, exactly like a floating input.
pub(crate) struct SidePanelComposerOverlay {
    panel: Box<dyn Element>,
    composer: Box<dyn Element>,
    size: Option<Vector2F>,
    origin: Option<Point>,
    composer_size: Option<Vector2F>,
    composer_rect: Option<RectF>,
}

impl SidePanelComposerOverlay {
    pub(crate) fn new(panel: Box<dyn Element>, composer: Box<dyn Element>) -> Self {
        Self {
            panel,
            composer,
            size: None,
            origin: None,
            composer_size: None,
            composer_rect: None,
        }
    }

    pub(crate) fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for SidePanelComposerOverlay {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &goble_ui::elements::AppContext,
    ) -> Vector2F {
        let size = self
            .panel
            .layout(SizeConstraint::tight(constraint.max), ctx, app);
        // The panel has already inset the content to the sheet. Keep the
        // floating card inside it on both axes, and never let the card reach the
        // panel's content topbar: the composer may be tall while focused, so it
        // is bounded below that row rather than clipped by it.
        let width = PANEL_COMPOSER_WIDTH.min((size.x - PANEL_COMPOSER_SIDE_MARGIN * 2.0).max(0.0));
        let max_height =
            (size.y - SIDE_TAB_TOPBAR_HEIGHT - PANEL_COMPOSER_BOTTOM_MARGIN * 2.0).max(0.0);
        let composer_size = self.composer.layout(
            SizeConstraint::new(vec2f(width, 0.0), vec2f(width, max_height)),
            ctx,
            app,
        );
        self.size = Some(size);
        self.composer_size = Some(composer_size);
        size
    }

    fn paint(
        &mut self,
        origin: Vector2F,
        ctx: &mut PaintContext,
        app: &goble_ui::elements::AppContext,
    ) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        self.panel.paint(origin, ctx, app);
        let size = self.size.unwrap_or_default();
        let composer_size = self.composer_size.unwrap_or_default();
        let x = origin.x + (size.x - composer_size.x).max(0.0) / 2.0;
        let y = origin.y + (size.y - composer_size.y - PANEL_COMPOSER_BOTTOM_MARGIN).max(0.0);
        self.composer_rect = Some(rectf(x, y, composer_size.x, composer_size.y));
        // Painted after the panel: the pill sits above every file row, diff
        // band and tree row, and the panel's own topbar stays above it in the
        // layout because the overlay is bounded below that row.
        self.composer.paint(vec2f(x, y), ctx, app);
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    fn dispatch_event(
        &mut self,
        event: &DispatchedEvent,
        ctx: &mut EventContext,
        app: &goble_ui::elements::AppContext,
    ) -> bool {
        // The composer is topmost. Give it every event first: an outside press
        // is how the editor blurs back to the mini, and TextArea reports that
        // without consuming the click, so the panel below still receives it.
        if self.composer.dispatch_event(event, ctx, app) {
            return true;
        }
        // A press inside the floating card's surface belongs to the composer
        // even when it misses the editor itself (the pill's padding): it must
        // never fall through to the file/diff row underneath.
        if let DispatchedEvent::MouseDown { position, .. } = event {
            if self
                .composer_rect
                .is_some_and(|rect| contains(rect, *position))
            {
                return true;
            }
        }
        self.panel.dispatch_event(event, ctx, app)
    }
}
