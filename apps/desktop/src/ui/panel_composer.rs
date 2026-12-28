//! The floating composer that lives OVER the fullscreen side panel.
//!
//! The side panel itself expands to the workspace area (the window's
//! maximized-side-panel mode), and the production composer floats above the
//! panel content — Files, Review, a file tab or the terminal. It is **the main
//! composer card**, not a bespoke mini layout: the same editor, footer, model
//! chip and spacing are drawn whether the card is at rest, has a sent side
//! question behind it, or is focused. The main pane's composer is never wired
//! to this state; it draws its ordinary card whenever the main pane is visible.
//!
//! After a side question the card does **not** grow a project/branch/environment
//! strip. The only extra row is the compact live status of the tool that is
//! executing right now (the shared [`TurnStatusFooter`]); with no tool in
//! flight the strip is absent, so the card keeps its main-composer geometry and
//! the panel content underneath never moves.
//!
//! The composer is a real [`ChatComposer`] routed to the side panel's own
//! conversation ([`SIDE_AGENT_PANE_ID`]), so typing, the send paths, the side
//! question origin and the app-owned focus/draft state are the product's, not a
//! preview-only shell.

use goble_ui::elements::chat_composer::{ChatComposer, AGENT_COMPOSER_BOTTOM_GUTTER};
use goble_ui::elements::interactive::contains;
use goble_ui::elements::{
    ApprovalMode, ContextUsage, Element, EventContext, LayoutContext, PaintContext, Point,
    SizeConstraint, TurnActivity, TurnStatus, TurnStatusFooter,
};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::{rectf, vec2f, RectF, Vector2F};

use crate::state::{SideTabKind, SIDE_AGENT_PANE_ID};
use crate::ui::chat::pane_session_snapshot;
use crate::ui::chrome::SIDE_TAB_TOPBAR_HEIGHT;
use crate::ui::{SideChatAction, UiActions, UiSnapshot};

/// The width the floating composer is laid out at. The card itself keeps the
/// normal composer gutter, so the visible field is the same 516 pt card a
/// 540 pt main pane draws.
pub(crate) const PANEL_COMPOSER_WIDTH: f32 = 540.0;
/// The air between the composer's bottom edge and the panel's bottom edge.
pub(crate) const PANEL_COMPOSER_BOTTOM_MARGIN: f32 = 18.0;
/// The composer's side gutter inside the panel. The card itself keeps the
/// normal composer gutter; this is only the overlay's own clamp on a very
/// narrow window.
const PANEL_COMPOSER_SIDE_MARGIN: f32 = 16.0;
/// The air between the live tool strip and the card under it.
const PANEL_COMPOSER_STRIP_GAP: f32 = 6.0;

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

/// The floating composer and, when a tool is executing, its live status strip,
/// laid over the panel that was built for the fullscreen content.
pub(crate) fn build_side_panel_composer_overlay(
    app: &goble_ui::elements::AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
    panel: Box<dyn Element>,
) -> Box<dyn Element> {
    let composer = build_fullscreen_panel_composer(app, state, actions);
    let mut overlay = SidePanelComposerOverlay::new(panel, composer);
    if let Some(strip) = build_fullscreen_panel_tool_strip(state) {
        overlay = overlay.with_activity(strip);
    }
    overlay.finish()
}

/// The side panel's own quick-ask input: the production composer, bound to the
/// reserved side pane. Every state draws the same normal card — the app-owned
/// focus flag only decides whether the editor holds the keyboard.
pub(crate) fn build_fullscreen_panel_composer(
    _app: &goble_ui::elements::AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    let session = pane_session_snapshot(state, SIDE_AGENT_PANE_ID);
    // The quick-ask input describes the conversation on screen, so its model and
    // approval policy are the active main pane's. (The reserved side pane's own
    // controls are never the thing being shown over a file/diff.)
    let controls = state
        .pane_controls
        .get(&state.active_pane_id)
        .or_else(|| state.pane_controls.get(&SIDE_AGENT_PANE_ID));
    let model = controls
        .map(|controls| controls.model.clone())
        .filter(|model| !model.trim().is_empty())
        .unwrap_or_else(|| state.selected_model.clone());
    // The approval/attach controls belong to the side conversation the draft is
    // actually sent to; the model label describes the main conversation on
    // screen.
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

    // The editor's caret, selection anchor and modal state are per-pane like
    // the main composer's. Sharing them is what keeps fast typing and clicks
    // in place across the per-frame rebuild: a private local caret would reset
    // to zero every frame and prepend each new character.
    let side_caret = side_controls.map(|controls| controls.caret.clone());
    let side_anchor = side_controls.map(|controls| controls.selection_anchor.clone());
    let side_vim = side_controls.map(|controls| controls.vim.clone());

    let on_side = actions.on_side_chat.clone();
    let on_side_change = on_side.clone();
    let on_side_focus = on_side.clone();
    let on_side_attach = on_side.clone();
    let on_side_image = on_side.clone();
    let on_side_remove = on_side.clone();
    let on_side_send = on_side.clone();
    let on_side_cmd_enter = on_side;
    let side_photo_focus = side_controls
        .map(|controls| controls.photo_focus.clone())
        .unwrap_or_default();
    let on_select_model = actions.on_select_model.clone();
    let on_select_approval = actions.on_select_approval_mode.clone();

    let mut composer = ChatComposer::new()
        .with_value(session.composer_draft.clone())
        .with_attachments(session.composer_attachments.clone())
        .with_photo_focus(side_photo_focus)
        .with_focused(state.side_composer_focused)
        // The floating panel composer must rest as the small unfocused pill
        // too; without this it always drew the full card even while blurred.
        .with_compact_rest(true)
        .with_enter_submits(!state.settings.send_with_cmd_enter)
        .with_model_label(model)
        .with_approval_mode(approval_mode)
        .with_approval_menu_open(approval_open)
        .with_approval_menu_highlight(approval_highlight)
        .with_attach_menu_open(attach_open)
        .with_attach_menu_highlight(attach_highlight)
        // The side question is a quick aside, not a workspace claim: it draws no
        // project/branch/environment/directory chips. Its only extra row is the
        // executing tool's live status (see the overlay).
        .with_context_above_editor(false)
        // The card sits in the same place the main chat composer would: the
        // conversation surface keeps the agent composer's tighter bottom gutter.
        .with_bottom_gutter(AGENT_COMPOSER_BOTTOM_GUTTER)
        .with_on_change(move |text| {
            (on_side_change.borrow_mut())(SideChatAction::Draft(text));
        })
        .with_on_focus_change(move |focused| {
            (on_side_focus.borrow_mut())(SideChatAction::Focus(focused));
        })
        .with_on_attach(move || {
            (on_side_attach.borrow_mut())(SideChatAction::Attach);
        })
        .with_on_image(move || {
            (on_side_image.borrow_mut())(SideChatAction::Image);
        })
        .with_on_remove_attachment(move |index| {
            (on_side_remove.borrow_mut())(SideChatAction::RemoveAttachment(index));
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
        });
    if let Some(caret) = side_caret {
        composer = composer.with_caret(caret);
    }
    if let Some(anchor) = side_anchor {
        composer = composer.with_anchor(anchor);
    }
    if state.vim_mode {
        if let Some(vim) = side_vim {
            composer = composer.with_vim(vim);
        }
    }
    composer = composer.with_clipboard(actions.clipboard.clone());
    // Empty side conversation: no ring until the conversation has content.
    let side_has_messages = !session.messages.is_empty();
    if state.context_quota_indicator && side_has_messages {
        composer = composer
            .with_context_usage(ContextUsage::new(
                session
                    .context_input
                    .or_else(|| session.usage_last_call.map(|usage| usage.input))
                    .unwrap_or(0),
                session.usage_context_window,
                session.context_breakdown,
            ))
            .with_context_menu_open(session.context_open.clone());
    }
    composer.finish()
}

/// The one extra row the floating card may show: the tool that is executing
/// right now, as its compact live state (spinner, action and elapsed time).
///
/// It deliberately carries no project/branch/environment/directory chips, no
/// count and no other turn phase: `Thinking…` or a finished turn leaves the
/// strip absent, and the card keeps its main-composer geometry. When several
/// tools are in flight the pane's live status names the first one, and the row
/// updates in place as calls start and finish.
fn build_fullscreen_panel_tool_strip(state: &UiSnapshot) -> Option<Box<dyn Element>> {
    let session = pane_session_snapshot(state, SIDE_AGENT_PANE_ID);
    let TurnStatus::Busy {
        activity: TurnActivity::Tool { name, arguments },
        elapsed,
        ..
    } = session.turn_status
    else {
        return None;
    };
    Some(
        TurnStatusFooter::new(TurnStatus::Busy {
            activity: TurnActivity::Tool { name, arguments },
            elapsed,
            // The strip is the tool, not a work counter: the header's work
            // chip already reports the rest of what is in flight.
            work_count: 0,
        })
        .finish(),
    )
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
    /// The live tool strip above the card, when a tool is executing.
    activity: Option<Box<dyn Element>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
    activity_size: Option<Vector2F>,
    activity_rect: Option<RectF>,
    composer_size: Option<Vector2F>,
    composer_rect: Option<RectF>,
}

impl SidePanelComposerOverlay {
    pub(crate) fn new(panel: Box<dyn Element>, composer: Box<dyn Element>) -> Self {
        Self {
            panel,
            composer,
            activity: None,
            size: None,
            origin: None,
            activity_size: None,
            activity_rect: None,
            composer_size: None,
            composer_rect: None,
        }
    }

    /// Add the executing tool's compact status row above the card. It never
    /// moves the card: the stack is bottom-anchored, so the strip grows upward
    /// over the panel content while the composer keeps its exact geometry.
    pub(crate) fn with_activity(mut self, activity: Box<dyn Element>) -> Self {
        self.activity = Some(activity);
        self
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
        let activity_size = self.activity.as_mut().map(|activity| {
            activity.layout(
                SizeConstraint::new(vec2f(width, 0.0), vec2f(width, max_height)),
                ctx,
                app,
            )
        });
        let strip_gap = if activity_size.is_some() {
            PANEL_COMPOSER_STRIP_GAP
        } else {
            0.0
        };
        let composer_max_height =
            (max_height - activity_size.unwrap_or_default().y - strip_gap).max(0.0);
        let composer_size = self.composer.layout(
            SizeConstraint::new(vec2f(width, 0.0), vec2f(width, composer_max_height)),
            ctx,
            app,
        );
        self.size = Some(size);
        self.activity_size = activity_size;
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
        // The card's bottom edge is fixed, so adding the tool strip above it
        // never moves the composer or the panel content under it.
        let y = origin.y + (size.y - composer_size.y - PANEL_COMPOSER_BOTTOM_MARGIN).max(0.0);
        if let (Some(activity), Some(activity_size)) = (self.activity.as_mut(), self.activity_size)
        {
            let activity_y = y - PANEL_COMPOSER_STRIP_GAP - activity_size.y;
            self.activity_rect = Some(rectf(x, activity_y, activity_size.x, activity_size.y));
            activity.paint(vec2f(x, activity_y), ctx, app);
        }
        self.composer_rect = Some(rectf(x, y, composer_size.x, composer_size.y));
        // Painted after the panel: the card sits above every file row, diff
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
        // is how the editor blurs, and TextArea reports that without consuming
        // the click, so the panel below still receives it.
        if self.composer.dispatch_event(event, ctx, app) {
            return true;
        }
        // A press inside the floating card's surface belongs to the composer
        // even when it misses the editor itself (the card's padding): it must
        // never fall through to the file/diff row underneath.
        if let DispatchedEvent::MouseDown { position, .. } = event {
            if self
                .composer_rect
                .is_some_and(|rect| contains(rect, *position))
            {
                return true;
            }
            // The live tool strip is part of the floating input's surface: a
            // press on it does not open the file row behind it.
            if self
                .activity_rect
                .is_some_and(|rect| contains(rect, *position))
            {
                return true;
            }
        }
        self.panel.dispatch_event(event, ctx, app)
    }
}
